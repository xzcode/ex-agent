#!/usr/bin/env python3
"""Install this build and exercise native inputs plus an authenticated real service task."""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import time
import xml.etree.ElementTree as ET
from pathlib import Path
from android_fixture_trust import trusted_emulator_ca
from native_service_fixture import NativeServiceFixture

APP = "com.exzone.agent.mobile"
REDACTIONS = []


def redact(value) -> str:
    result = str(value)
    for secret in REDACTIONS:
        result = result.replace(secret, "[test credential]")
    return result


def adb(*arguments: str, timeout: int = 45) -> str:
    result = subprocess.run(["adb", *arguments], check=True, text=True, capture_output=True, timeout=timeout)
    return result.stdout


def hierarchy(evidence: Path) -> ET.Element:
    # Android's default dump only includes the active window, excluding error popups.
    adb("shell", "uiautomator", "dump", "--windows", "/sdcard/ex-agent-mobile-smoke.xml")
    source = adb("shell", "cat", "/sdcard/ex-agent-mobile-smoke.xml")
    evidence.write_text(redact(source))
    return ET.fromstring(source)


def wait_for(predicate, label: str, evidence: Path, timeout: int = 35) -> ET.Element:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        tree = hierarchy(evidence)
        if predicate(tree):
            print("Reached " + label, flush=True)
            return tree
        time.sleep(0.5)
    raise RuntimeError("Native Android UI did not reach " + label)


def app_nodes(tree: ET.Element):
    return (item for item in tree.iter("node") if item.get("package") == APP)


def node(tree: ET.Element, key: str, value: str) -> ET.Element:
    return next(item for item in app_nodes(tree) if item.get(key) == value)


def field_value(tree: ET.Element, description: str, value: str) -> bool:
    return any(item.get("content-desc") == description and item.get("text") == value
               for item in app_nodes(tree))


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


def labelled(tree: ET.Element, label: str) -> ET.Element | None:
    return next((item for item in app_nodes(tree)
                 if item.get("text") == label or item.get("content-desc") == label), None)


def authenticated_task(args) -> dict:
    root = Path(__file__).resolve().parents[2]
    with NativeServiceFixture(root, args.service_binary, args.revision) as fixture:
        REDACTIONS.append(fixture.token)
        adb("shell", "am", "force-stop", APP)
        with trusted_emulator_ca(fixture.ca, adb) as trust:
            adb("reverse", "tcp:" + str(fixture.port), "tcp:" + str(fixture.port))
            try:
                adb("shell", "am", "start", "-W", "-n", APP + "/.MainActivity")
                tree = wait_for(lambda view: any(item.get("content-desc") == "HTTPS address" for item in app_nodes(view)),
                                "native HTTPS connection", args.output / "08-https-connection.xml")
                tap(node(tree, "content-desc", "Connection name"))
                adb("shell", "input", "text", "NativeAndroid")
                tree = hierarchy(args.output / "09-native-name.xml")
                tap(node(tree, "content-desc", "HTTPS address"))
                adb("shell", "input", "text", fixture.origin)
                adb("shell", "input", "keyevent", "4")
                tree = wait_for(lambda view: field_value(view, "HTTPS address", fixture.origin),
                                "the exact HTTPS origin", args.output / "10-https-origin.xml")
                tap(node(tree, "text", "Save and connect"))
                tree = wait_for(lambda view: any(item.get("password") == "true" for item in app_nodes(view)),
                                "real service authentication", args.output / "11-authentication.xml", timeout=70)
                password = next(item for item in app_nodes(tree) if item.get("password") == "true")
                tap(password)
                adb("shell", "input", "text", fixture.token)
                adb("shell", "input", "keyevent", "4")
                tree = hierarchy(args.output / "12-ready-to-authenticate.xml")
                connect = labelled(tree, "Connect workspace")
                if connect is None:
                    raise RuntimeError("The actual service connect action is missing")
                tap(connect)
                tree = wait_for(lambda view: labelled(view, "New conversation") is not None,
                                "authenticated workbench", args.output / "13-authenticated.xml", timeout=60)
                tap(labelled(tree, "New conversation"))
                tree = wait_for(lambda view: labelled(view, "Create conversation") is not None,
                                "new conversation options", args.output / "14-new-conversation.xml")
                tap(labelled(tree, "Create conversation"))
                prompt_label = "Describe the task you want to complete…"
                tree = wait_for(lambda view: labelled(view, prompt_label) is not None,
                                "actual task composer", args.output / "15-composer.xml")
                tap(labelled(tree, prompt_label))
                adb("shell", "input", "text", "/chain")
                adb("shell", "input", "keyevent", "4")
                tree = wait_for(lambda view: labelled(view, "Send task") is not None,
                                "task submission", args.output / "16-before-submit.xml")
                tap(labelled(tree, "Send task"))
                tree = wait_for(lambda view: any("600" in item.get("text", "") for item in app_nodes(view))
                                and any("/chain" in item.get("text", "") for item in app_nodes(view)),
                                "the native task result and original input", args.output / "17-task-completed.xml", timeout=75)
                screenshot(args.output / "android-task.png")
                result = {**fixture.verify_chain(), **trust, "screenshot": "android-task.png"}
                # verify_chain's evidence gains the real exit code only after the context exits.
                task = fixture.task
            finally:
                adb("shell", "am", "force-stop", APP)
                adb("reverse", "--remove", "tcp:" + str(fixture.port))
    result.update(task)
    return result


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--service-binary", type=Path, required=True)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    adb("wait-for-device")
    adb("install", "-r", str(args.apk.resolve()), timeout=90)
    try:
        adb("shell", "am", "start", "-W", "-n", APP + "/.MainActivity")
        tree = wait_for(lambda view: any(item.get("content-desc") == "HTTPS address" for item in app_nodes(view)),
                        "the connection page", args.output / "01-connections.xml")
        assert any(item.get("text") == "EX Agent" for item in app_nodes(tree))
        screenshot(args.output / "android-connections.png")
        tap(node(tree, "content-desc", "Connection name"))
        adb("shell", "input", "text", "Preview")
        tree = wait_for(lambda view: field_value(view, "Connection name", "Preview"),
                        "the actual name input", args.output / "02-name-entered.xml")
        screenshot(args.output / "02-name-entered.png")
        tap(node(tree, "content-desc", "HTTPS address"))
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
        tap(node(tree, "content-desc", "Connection name"))
        tree = wait_for(lambda view: any(item.get("content-desc") == "Connection name" and item.get("focused") == "true"
                                        for item in app_nodes(view)),
                        "the name focus after address rejection", args.output / "06-error-blur-focus.xml")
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
        native_task = authenticated_task(args)
        result = {"sourceRevision": args.revision, "platform": "android-emulator", "installed": True,
                  "nativeConnectionPage": "passed", "httpAddressRejectedBeforeWebView": "passed",
                  "inlineErrorPersistsAfterBlur": "passed",
                  "liveProvider": "NOT_RUN", "physicalDevice": "NOT_RUN", "remoteAuthenticatedTask": "passed",
                  "nativeTask": native_task}
        (args.output / "result.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result))
    except Exception as error:
        diagnostics = []
        for capture in [lambda: hierarchy(args.output / "failure.xml"), lambda: screenshot(args.output / "failure.png")]:
            try:
                capture()
            except Exception as capture_error:
                diagnostics.append(redact(capture_error))
        (args.output / "failure.json").write_text(json.dumps({"sourceRevision": args.revision,
            "status": "failed", "error": redact(error), "diagnosticErrors": diagnostics}, indent=2) + "\n")
        raise RuntimeError(redact(error)) from None
    finally:
        adb("shell", "am", "force-stop", APP)


if __name__ == "__main__":
    main()
