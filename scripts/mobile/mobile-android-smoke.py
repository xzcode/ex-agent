#!/usr/bin/env python3
"""Install this build in the CI emulator and exercise the native connection form."""
from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import time
import xml.etree.ElementTree as ET
from pathlib import Path

APP = "com.exzone.agent.mobile"


def adb(*arguments: str, timeout: int = 45) -> str:
    result = subprocess.run(["adb", *arguments], check=True, text=True, capture_output=True, timeout=timeout)
    return result.stdout


def hierarchy(evidence: Path) -> ET.Element:
    # Android's default dump only includes the active window, excluding error popups.
    adb("shell", "uiautomator", "dump", "--windows", "/sdcard/ex-agent-mobile-smoke.xml")
    source = adb("shell", "cat", "/sdcard/ex-agent-mobile-smoke.xml")
    evidence.write_text(source)
    return ET.fromstring(source)


def wait_for(predicate, label: str, evidence: Path, *, allow_launcher_anr: bool = False) -> ET.Element:
    deadline = time.monotonic() + 25
    launcher_dismissed = False
    while time.monotonic() < deadline:
        tree = hierarchy(evidence)
        if allow_launcher_anr:
            alerts = [item for item in tree.iter("node") if item.get("package") == "android"
                      and item.get("resource-id") == "android:id/alertTitle"]
            launcher = next((item for item in alerts if item.get("text") == "Pixel Launcher isn't responding"), None)
            if launcher is not None:
                if launcher_dismissed:
                    raise RuntimeError("The owned emulator Pixel Launcher ANR recurred")
                window = next((item for item in tree.iter("window")
                               if item.get("title") == "Pixel Launcher isn't responding"), None)
                close = next((item for item in tree.iter("node") if item.get("package") == "android"
                              and item.get("resource-id") == "android:id/aerr_close"
                              and item.get("enabled") == "true" and item.get("clickable") == "true"), None)
                if window is None or close is None:
                    raise RuntimeError("The launcher dialog did not match the exact CI recovery policy")
                shutil.copyfile(evidence, evidence.parent / "emulator-launcher-anr.xml")
                screenshot(evidence.parent / "emulator-launcher-anr.png")
                tap(close)
                launcher_dismissed = True
                adb("shell", "am", "start", "-W", "-n", APP + "/.MainActivity")
                continue
            if any("isn't responding" in item.get("text", "") for item in alerts):
                raise RuntimeError("An application ANR blocked native acceptance")
        if predicate(tree):
            print("Reached " + label, flush=True)
            return tree
        time.sleep(0.5)
    raise RuntimeError("Native Android UI did not reach " + label)


def app_nodes(tree: ET.Element):
    return (item for item in tree.iter("node") if item.get("package") == APP)


def node(tree: ET.Element, key: str, value: str) -> ET.Element:
    return next(item for item in app_nodes(tree) if item.get(key) == value)


def editable_field(tree: ET.Element, description: str) -> ET.Element | None:
    matches = [item for item in app_nodes(tree)
               if item.get("class") == "android.widget.EditText"
               and item.get("content-desc") == description
               and item.get("enabled") == "true" and item.get("focusable") == "true"]
    return matches[0] if len(matches) == 1 else None


def field_value(tree: ET.Element, description: str, value: str) -> bool:
    item = editable_field(tree, description)
    return item is not None and item.get("text") == value


def focus_field(tree: ET.Element, description: str, evidence: Path) -> ET.Element:
    item = editable_field(tree, description)
    if item is None:
        raise RuntimeError("Expected one enabled native input: " + description)
    tap(item)
    # Observe the exact native editor after the focus/keyboard transition before typing.
    # Input is sent once; an incomplete value still fails the exact readback gate.
    return wait_for(
        lambda view: (candidate := editable_field(view, description)) is not None
        and candidate.get("focused") == "true",
        "the focused " + description + " input", evidence)


def tap(item: ET.Element) -> None:
    numbers = [int(value) for value in re.findall(r"\d+", item.attrib["bounds"])]
    left, top, right, bottom = numbers
    assert right > left and bottom > top, "Cannot tap an empty or off-screen native node"
    adb("shell", "input", "tap", str((left + right) // 2), str((top + bottom) // 2))


def screenshot(path: Path) -> None:
    result = subprocess.run(["adb", "exec-out", "screencap", "-p"], check=True, capture_output=True, timeout=30)
    path.write_bytes(result.stdout)
    if not result.stdout.startswith(b"\x89PNG\r\n\x1a\n"):
        raise RuntimeError("Android screenshot is not a PNG")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    adb("wait-for-device")
    adb("install", "-r", str(args.apk.resolve()), timeout=90)
    try:
        adb("shell", "am", "start", "-W", "-n", APP + "/.MainActivity")
        tree = wait_for(lambda view: any(item.get("content-desc") == "HTTPS address" for item in app_nodes(view)),
                        "the connection page", args.output / "01-connections.xml", allow_launcher_anr=True)
        assert any(item.get("text") == "EX Agent" for item in app_nodes(tree))
        screenshot(args.output / "android-connections.png")
        tree = focus_field(tree, "Connection name", args.output / "01-name-focused.xml")
        adb("shell", "input", "text", "Preview")
        tree = wait_for(lambda view: field_value(view, "Connection name", "Preview"),
                        "the actual name input", args.output / "02-name-entered.xml")
        screenshot(args.output / "02-name-entered.png")
        tree = focus_field(tree, "HTTPS address", args.output / "02-address-focused.xml")
        adb("shell", "input", "text", "http://example.invalid")
        tree = wait_for(lambda view: field_value(view, "Connection name", "Preview")
                        and field_value(view, "HTTPS address", "http://example.invalid"),
                        "the actual HTTP address input", args.output / "03-address-entered.xml")
        screenshot(args.output / "03-address-entered.png")
        adb("shell", "input", "keyevent", "4")
        tree = wait_for(lambda view: any(item.get("text") == "Save and connect" for item in app_nodes(view))
                        and field_value(view, "Connection name", "Preview")
                        and field_value(view, "HTTPS address", "http://example.invalid"),
                        "the connect action with the original inputs", args.output / "04-before-connect.xml")
        screenshot(args.output / "04-before-connect.png")
        tap(node(tree, "text", "Save and connect"))
        tree = wait_for(lambda view: any("Enter an HTTPS origin" in item.get("text", "") for item in app_nodes(view)),
                        "the HTTP-address rejection", args.output / "05-http-rejected.xml")
        assert not any(item.get("class") == "android.webkit.WebView" for item in tree.iter("node"))
        assert adb("shell", "pidof", APP).strip()
        screenshot(args.output / "android-invalid-address.png")
        tree = focus_field(tree, "Connection name", args.output / "06-error-blur-focus.xml")
        adb("shell", "input", "keyevent", "4")
        tree = wait_for(lambda view: field_value(view, "Connection name", "Preview")
                        and field_value(view, "HTTPS address", "http://example.invalid")
                        and any(item.get("content-desc") == "HTTPS address" and item.get("focused") == "false"
                                for item in app_nodes(view))
                        and any("Enter an HTTPS origin" in item.get("text", "")
                                for window in view.iter("window") if window.get("title") == "EX Agent"
                                for item in app_nodes(window)),
                        "the persistent inline error after leaving the address", args.output / "07-inline-after-blur.xml")
        assert not any(item.get("class") == "android.webkit.WebView" for item in tree.iter("node"))
        assert adb("shell", "pidof", APP).strip()
        screenshot(args.output / "android-inline-after-blur.png")
        result = {"sourceRevision": args.revision, "platform": "android-emulator", "installed": True,
                  "emulatorLauncherRecovery": "dismissed_once" if (args.output / "emulator-launcher-anr.png").exists() else "not_observed",
                  "nativeConnectionPage": "passed", "httpAddressRejectedBeforeWebView": "passed",
                  "inlineErrorPersistsAfterBlur": "passed",
                  "liveProvider": "NOT_RUN", "physicalDevice": "NOT_RUN", "remoteAuthenticatedTask": "NOT_RUN"}
        (args.output / "result.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result))
    except Exception as error:
        diagnostics = []
        for capture in [lambda: hierarchy(args.output / "failure.xml"), lambda: screenshot(args.output / "failure.png")]:
            try:
                capture()
            except Exception as capture_error:
                diagnostics.append(str(capture_error))
        (args.output / "failure.json").write_text(json.dumps({"sourceRevision": args.revision,
            "status": "failed", "error": str(error), "diagnosticErrors": diagnostics}, indent=2) + "\n")
        raise
    finally:
        adb("shell", "am", "force-stop", APP)


if __name__ == "__main__":
    main()
