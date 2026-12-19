#!/usr/bin/env python3
"""Exercise the installed Android WebView through normally trusted local HTTPS."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import uuid
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts/native"))
from https_fixture import Fixture

APP = "com.exzone.agent.mobile"
SECRET = ""


def clean(value: str) -> str:
    return value.replace(SECRET, "[redacted]") if SECRET else value


def adb_result(*arguments: str, timeout: int = 60) -> subprocess.CompletedProcess[str]:
    try:
        return subprocess.run(["adb", *arguments], text=True, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        raise RuntimeError("Android device command exceeded its deadline") from None


def adb(*arguments: str, timeout: int = 60, check: bool = True) -> str:
    result = adb_result(*arguments, timeout=timeout)
    if check and result.returncode:
        raise RuntimeError(f"Android device command failed (exit {result.returncode}): "
                           + clean(result.stderr + result.stdout))
    return result.stdout


def hierarchy(path: Path) -> ET.Element:
    for attempt in range(1, 4):
        # Only observation is retried. A fresh owned path for every attempt
        # prevents an earlier dump from satisfying any native UI assertion.
        remote = "/sdcard/ex-agent-auth-smoke-" + uuid.uuid4().hex + ".xml"
        command = ["adb", "shell", "uiautomator", "dump", "--windows", remote]
        try:
            try:
                result = subprocess.run(command, text=True, encoding="utf-8", errors="replace",
                                        capture_output=True, timeout=60)
            except subprocess.TimeoutExpired:
                raise RuntimeError("Android UI hierarchy observation exceeded its deadline") from None
            if result.returncode == 0:
                source = adb("shell", "cat", remote)
                tree = ET.fromstring(source)
                path.write_text(clean(source), encoding="utf-8")
                return tree
            completed = "UI hierchary dumped to: " + remote
            if result.stdout.strip() != completed or result.stderr.strip():
                raise RuntimeError("Android UI hierarchy command failed with exit code "
                                   + str(result.returncode) + ": " + clean(result.stderr + result.stdout))
            record = {"observation": path.name, "attempt": attempt,
                      "exit_code": result.returncode,
                      "reason": "dump reported completion but exited nonzero",
                      "retry": attempt < 3}
            with (path.parent / "auth-dump-retries.jsonl").open("a", encoding="utf-8") as log:
                log.write(json.dumps(record) + "\n")
            if attempt == 3:
                raise RuntimeError("Android UI hierarchy observation failed after three completion-status attempts")
        finally:
            # This pathname is unique to this attempt. No app input, session,
            # service request, or other device file is replayed or removed.
            adb("shell", "rm", "-f", remote, timeout=30, check=False)
        time.sleep(1)
    raise RuntimeError("Android UI hierarchy observation did not complete")


def nodes(tree: ET.Element):
    return (item for item in tree.iter("node") if item.get("package") == APP)


def find(tree: ET.Element, label: str) -> ET.Element | None:
    return next((item for item in nodes(tree)
                 if item.get("enabled") == "true" and item.get("clickable") == "true"
                 and label in [item.get("text"), item.get("content-desc"), item.get("resource-id")]), None)


def field(tree: ET.Element, description: str) -> ET.Element | None:
    return next((item for item in nodes(tree)
                 if item.get("class") == "android.widget.EditText"
                 and item.get("enabled") == "true" and item.get("clickable") == "true"
                 and item.get("content-desc") == description), None)


def field_value(tree: ET.Element, description: str, value: str) -> bool:
    item = field(tree, description)
    return item is not None and item.get("text") == value


def task_composer(tree: ET.Element) -> ET.Element | None:
    # Android's WebView accessibility dump can omit a textarea's HTML id,
    # aria-label and placeholder. Match its actual native role only inside
    # the selected conversation, with no dialog and an actual submit control.
    seen = set()
    for view in nodes(tree):
        if view in seen or view.get("class") != "android.webkit.WebView":
            continue
        children = list(nodes(view))
        seen.update(children)
        if any(item.get("class") == "android.app.Dialog" for item in children):
            continue
        if not any(re.fullmatch(r"session-[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}",
                                item.get("text", "")) for item in children):
            continue
        if not any(item.get("class") == "android.widget.Button"
                   and item.get("text") == "Send task" for item in children):
            continue
        inputs = [item for item in children if item.get("class") == "android.widget.EditText"
                  and item.get("enabled") == "true" and item.get("clickable") == "true"
                  and item.get("password") == "false"]
        if len(inputs) == 1:
            return inputs[0]
    return None


def keyboard_visible(tree: ET.Element) -> bool:
    return any(window.get("type") == "TYPE_INPUT_METHOD" for window in tree.iter("window"))


def completed_task_context(tree: ET.Element) -> bool:
    items = list(nodes(tree))
    return (not keyboard_visible(tree)
            and not any(item.get("class") == "android.app.Dialog" for item in items)
            and any(item.get("class") == "android.view.View" and item.get("text") == "/chain" for item in items)
            and any(item.get("text") == "Completed" for item in items))


def visible_final_answer(tree: ET.Element) -> bool:
    if not completed_task_context(tree):
        return False
    # Read actual native accessibility text on the Results page. A number in
    # another pane or the task title cannot satisfy the final-answer check.
    values = [item.get("text", "").strip() for item in nodes(tree)]
    heading = next((index for index, value in enumerate(values) if value.casefold() == "final answer"), None)
    if heading is None:
        return False
    section = values[heading + 1:]
    end = next((index for index, value in enumerate(section) if value.casefold() == "tool results"), len(section))
    return any(re.sub(r"\s+", "", value) == "结果：600" for value in section[:end])


def wait_for(predicate, label: str, path: Path, seconds: int = 60) -> ET.Element:
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        tree = hierarchy(path)
        if predicate(tree):
            print("Native Android reached " + label, flush=True)
            return tree
        time.sleep(0.6)
    raise RuntimeError("Native Android did not reach " + label)


def tap(item: ET.Element | None) -> None:
    if item is None:
        raise RuntimeError("Required Android control is absent")
    bounds = [int(value) for value in re.findall(r"\d+", item.get("bounds", ""))]
    if len(bounds) != 4:
        raise RuntimeError("Android control has invalid bounds")
    left, top, right, bottom = bounds
    if right <= left or bottom <= top:
        raise RuntimeError("Android control is not visibly tappable")
    adb("shell", "input", "tap", str((left + right) // 2), str((top + bottom) // 2))


def screenshot(path: Path) -> dict:
    result = subprocess.run(["adb", "exec-out", "screencap", "-p"],
                            check=True, capture_output=True, timeout=30)
    if not result.stdout.startswith(b"\x89PNG\r\n\x1a\n"):
        raise RuntimeError("Android task evidence is not an original PNG")
    path.write_bytes(result.stdout)
    return {"file": path.name, "bytes": len(result.stdout),
            "sha256": hashlib.sha256(result.stdout).hexdigest()}


def capture_failure(output: Path) -> list[str]:
    errors = []
    for capture in [lambda: hierarchy(output / "auth-failure.xml"),
                    lambda: screenshot(output / "auth-failure.png")]:
        try:
            capture()
        except Exception as error:
            errors.append(clean(str(error)))
    return errors


class EmulatorTrust:
    """Add a temporary root to a disposable emulator's normal system CA store.

    No application TLS code, network security config, or verification callback is
    changed. Android 14+ reads roots in the Conscrypt APEX. Bind the augmented
    store in init/zygote namespaces before launching this app; retain all roots.
    """
    def __init__(self, certificate: Path):
        self.certificate = certificate
        self.staging = "/data/local/tmp/ex-agent-ca-" + uuid.uuid4().hex
        self.mounts: list[tuple[str, str, str]] = []
        self.ca_name = ""
        self.store = ""
        self.digest = hashlib.sha256(certificate.read_bytes()).hexdigest()

    def __enter__(self):
        serial = adb("get-serialno").strip()
        if (os.environ.get("GITHUB_ACTIONS") != "true"
                or re.fullmatch(r"emulator-\d+", serial) is None
                or adb("shell", "getprop", "ro.kernel.qemu").strip() != "1"):
            raise RuntimeError("System trust enrollment is restricted to the owned CI emulator")
        adb("root")
        adb("wait-for-device")
        if adb("shell", "id", "-u").strip() != "0":
            raise RuntimeError("The disposable emulator must support adb root for normal system trust enrollment")
        self.store = "/apex/com.android.conscrypt/cacerts"
        exists = subprocess.run(["adb", "shell", "test", "-d", self.store], capture_output=True, timeout=30).returncode == 0
        if not exists:
            self.store = "/system/etc/security/cacerts"
        adb("shell", "test", "-d", self.store)
        subject_hash = subprocess.run(["openssl", "x509", "-in", str(self.certificate),
                                      "-subject_hash_old", "-noout"], check=True,
                                     text=True, capture_output=True, timeout=30).stdout.strip()
        if not re.fullmatch(r"[0-9a-f]{8}", subject_hash):
            raise RuntimeError("Unexpected CA subject hash")
        names = set(adb("shell", "ls", "-1", self.store).split())
        index = 0
        while subject_hash + "." + str(index) in names:
            index += 1
        self.ca_name = subject_hash + "." + str(index)
        label_match = re.search(r"u:object_r:[A-Za-z0-9_]+:s0", adb("shell", "ls", "-Zd", self.store))
        if not label_match:
            raise RuntimeError("Cannot preserve the emulator system CA SELinux context")
        label = label_match.group(0)
        adb("shell", "mkdir", "-m", "755", self.staging)
        adb("shell", "cp", "-a", self.store + "/.", self.staging + "/")
        adb("push", str(self.certificate), self.staging + "/" + self.ca_name)
        adb("shell", "chmod", "644", self.staging + "/" + self.ca_name)
        adb("shell", "chown", "-R", "0:0", self.staging)
        adb("shell", "chcon", "-R", label, self.staging)
        pids = {"1"}
        for process in ["zygote", "zygote64", "webview_zygote", "webview_zygote64"]:
            pids.update(value for value in adb("shell", "pidof", process, check=False).split() if value.isdigit())
        if pids == {"1"}:
            raise RuntimeError("No Android zygote was found for the trust enrollment")
        seen_namespaces: set[str] = set()
        try:
            for pid in sorted(pids, key=int):
                namespace = adb("shell", "readlink", "/proc/" + pid + "/ns/mnt").strip()
                if namespace in seen_namespaces:
                    continue
                seen_namespaces.add(namespace)
                command = ["shell", "nsenter", "--mount=/proc/" + pid + "/ns/mnt", "--"]
                visible = adb(*command, "sha256sum", self.store + "/" + self.ca_name, check=False).split()
                if not visible or visible[0] != self.digest:
                    adb(*command, "mount", "-o", "bind", self.staging, self.store)
                    self.mounts.append((pid, namespace, self.store))
                verified = adb(*command, "sha256sum", self.store + "/" + self.ca_name).split()
                if not verified or verified[0] != self.digest:
                    raise RuntimeError("Emulator system root enrollment readback failed")
            return self
        except Exception:
            self.__exit__(None, None, None)
            raise

    def metadata(self) -> dict:
        return {"method": "temporary system root in owned emulator mount namespaces",
                "store": self.store, "ca_sha256": self.digest, "tls_verification": "platform-default",
                "application_trust_configuration": "unchanged"}

    def __exit__(self, *_):
        errors = []
        for pid, namespace, target in reversed(self.mounts):
            current = adb("shell", "readlink", "/proc/" + pid + "/ns/mnt", check=False).strip()
            if current != namespace:
                continue
            command = ["shell", "nsenter", "--mount=/proc/" + pid + "/ns/mnt", "--"]
            visible = adb(*command, "sha256sum", target + "/" + self.ca_name, check=False).split()
            if visible and visible[0] == self.digest:
                try:
                    adb(*command, "umount", target)
                except Exception as error:
                    errors.append(str(error))
        self.mounts.clear()
        adb("shell", "rm", "-rf", self.staging)
        if errors:
            raise RuntimeError("Temporary emulator trust cleanup failed: " + "; ".join(errors))


def exercise(origin: str, token: str, output: Path) -> dict:
    global SECRET
    SECRET = token
    adb("shell", "am", "force-stop", APP)
    adb("shell", "pm", "clear", APP)
    adb("shell", "am", "start", "-W", "-n", APP + "/.MainActivity")
    tree = wait_for(lambda t: field(t, "HTTPS address") is not None,
                    "the native HTTPS connection form", output / "auth-01-native.xml")
    tap(field(tree, "Connection name"))
    adb("shell", "input", "text", "NativeAndroid")
    tree = wait_for(lambda t: field_value(t, "Connection name", "NativeAndroid"),
                    "the actual connection name input", output / "auth-02-name.xml")
    tap(field(tree, "HTTPS address"))
    wait_for(lambda t: (item := field(t, "HTTPS address")) is not None
                      and item.get("focused") == "true",
             "focus in the actual HTTPS address input", output / "auth-02-address-focus.xml")
    adb("shell", "input", "text", origin)
    wait_for(lambda t: field_value(t, "Connection name", "NativeAndroid")
                      and field_value(t, "HTTPS address", origin),
             "the exact HTTPS origin in its own input", output / "auth-02-address-entered.xml")
    adb("shell", "input", "keyevent", "4")
    tree = wait_for(lambda t: find(t, "Save and connect") is not None
                             and field_value(t, "Connection name", "NativeAndroid")
                             and field_value(t, "HTTPS address", origin),
                    "the native connect action", output / "auth-03-connect.xml")
    tap(find(tree, "Save and connect"))
    tree = wait_for(lambda t: any(n.get("password") == "true" for n in nodes(t)),
                    "the actual HTTPS WebView sign-in form", output / "auth-04-login.xml")
    tap(next(n for n in nodes(tree) if n.get("password") == "true"))
    adb("shell", "input", "text", token)
    adb("shell", "input", "keyevent", "4")
    tree = wait_for(lambda t: find(t, "Connect workspace") is not None,
                    "the secure workspace sign-in action", output / "auth-05-login-ready.xml")
    tap(find(tree, "Connect workspace"))
    tree = wait_for(lambda t: find(t, "New conversation") is not None,
                    "the authenticated EX Agent workspace", output / "auth-06-workspace.xml")
    tap(find(tree, "New conversation"))
    tree = wait_for(lambda t: find(t, "Create conversation") is not None,
                    "the actual new-conversation dialog", output / "auth-07-session.xml")
    tap(find(tree, "Create conversation"))
    tree = wait_for(lambda t: task_composer(t) is not None, "the task composer", output / "auth-08-composer.xml")
    session_ids = {item.get("text") for item in nodes(tree)
                   if re.fullmatch(r"session-[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}", item.get("text", ""))}
    if len(session_ids) != 1:
        raise RuntimeError("The native UI did not identify exactly one selected conversation")
    session_id = session_ids.pop()
    tap(task_composer(tree))
    wait_for(lambda t: (item := task_composer(t)) is not None and item.get("focused") == "true",
             "focus in the actual task composer", output / "auth-08-composer-focus.xml")
    adb("shell", "input", "text", "/chain")
    wait_for(lambda t: (item := task_composer(t)) is not None and item.get("text") == "/chain",
             "the exact task in the actual composer", output / "auth-08-task-entered.xml")
    adb("shell", "input", "keyevent", "4")
    tree = wait_for(lambda t: find(t, "Send task") is not None
                             and not keyboard_visible(t)
                             and (item := task_composer(t)) is not None and item.get("text") == "/chain",
                    "the task submit control", output / "auth-09-send.xml")
    tap(find(tree, "Send task"))
    tree = wait_for(lambda t: completed_task_context(t) and find(t, "Results") is not None,
                    "the completed /chain conversation before opening its results",
                    output / "android-conversation.xml", seconds=90)
    conversation_image = screenshot(output / "android-conversation.png")
    tap(find(tree, "Results"))
    wait_for(visible_final_answer, "the actual Results page Final answer and result 600",
             output / "android-task.xml", seconds=60)
    if not adb("shell", "pidof", APP).strip():
        raise RuntimeError("The application did not remain running after its native task")
    return {"session_id": session_id, "taskScreenshot": screenshot(output / "android-task.png"),
            "conversationScreenshot": conversation_image,
            "verificationPath": "native conversation context -> Results navigation -> Final answer 600"}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--service", type=Path, required=True)
    parser.add_argument("--assets", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    args = parser.parse_args()
    subprocess.run([sys.executable, str(ROOT / "scripts/mobile/mobile-android-smoke.py"),
                    "--apk", str(args.apk.resolve()), "--output", str(args.output.resolve()),
                    "--revision", args.revision], check=True)
    result_path = args.output / "result.json"
    result = json.loads(result_path.read_text(encoding="utf-8"))
    if result.get("sourceRevision") != args.revision or result.get("installed") is not True:
        raise RuntimeError("The installed Android evidence does not match this source")
    webview = adb_result("shell", "dumpsys", "webviewupdate")
    (args.output / "android-webview.txt").write_text(clean(webview.stdout + webview.stderr), encoding="utf-8")
    failure_captured = False
    diagnostic_errors = []
    try:
        # This private directory is deliberately outside every evidence upload path.
        with tempfile.TemporaryDirectory(prefix="ex-agent-android-fixture-") as private:
            with Fixture(args.service.resolve(), args.assets.resolve(), Path(private)) as fixture:
                with EmulatorTrust(fixture.ca_certificate) as trust:
                    adb("reverse", "tcp:" + str(fixture.port), "tcp:" + str(fixture.port))
                    try:
                        native_ui = exercise(fixture.origin, fixture.token, args.output)
                        task_image = native_ui["taskScreenshot"]
                        native_task = fixture.verify_native_chain(ROOT, args.revision)
                        if native_task.get("session_id") != native_ui["session_id"]:
                            raise RuntimeError("The service receipt belongs to a different conversation than the native UI")
                        fixture_metadata = fixture.public_metadata()
                        trust_metadata = trust.metadata()
                    except Exception:
                        # Preserve the failing page before force-stop and trust teardown.
                        diagnostic_errors = capture_failure(args.output)
                        failure_captured = True
                        raise
                    finally:
                        adb("shell", "am", "force-stop", APP)
                        adb("reverse", "--remove", "tcp:" + str(fixture.port))
        result.update({"remoteAuthenticatedTask": "passed", "taskScreenshot": task_image,
                       "conversationScreenshot": native_ui["conversationScreenshot"],
                       "nativeTask": native_task,
                       "authenticatedTask": {"prompt": "/chain", "visibleResult": "600",
                         "uiSessionId": native_ui["session_id"], "verificationPath": native_ui["verificationPath"],
                         "actualWebViewControls": "passed", "fixture": fixture_metadata, "trust": trust_metadata}})
        result_path.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
        print(json.dumps({"platform": "android", "authenticated_native_task": "passed",
                          "sourceRevision": args.revision, "taskScreenshot": task_image}))
    except Exception as error:
        if not failure_captured:
            diagnostic_errors = capture_failure(args.output)
        (args.output / "auth-failure.json").write_text(json.dumps({"status": "failed",
            "sourceRevision": args.revision, "error": clean(str(error)),
            "diagnosticErrors": diagnostic_errors}, indent=2) + "\n", encoding="utf-8")
        raise RuntimeError(clean(str(error))) from None


if __name__ == "__main__":
    main()
