#!/usr/bin/env python3
"""Run XCUITest against the real iOS app and a normally trusted EX Agent service."""
from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts/native"))
from https_fixture import Fixture

spec = importlib.util.spec_from_file_location("ios_connection_smoke", ROOT / "scripts/mobile/mobile-ios-smoke.py")
connection_smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(connection_smoke)
simctl = connection_smoke.simctl
APP = "com.exzone.agent.mobile"
RUNNER = "com.exzone.agent.mobile.uitests.xctrunner"


def sanitized_test_output(output: str, token: str) -> str:
    # XCTest abbreviates long typeText values, so replacing the full token alone
    # does not redact the credential prefix in its SecureTextField action log.
    output = output.replace(token, "[redacted]")
    return re.sub(r"(?m)(\bType )(['\"])[^\r\n]*?\2(?= into [^\r\n]*SecureTextField\b)",
                  r"\1'[redacted]'", output)


def test_command(arguments: list[str], token: str, log: Path) -> None:
    """Never publish the private test credential in command output or exceptions."""
    try:
        result = subprocess.run(arguments, text=True, capture_output=True, timeout=900)
    except subprocess.TimeoutExpired as error:
        def decoded(value):
            return value.decode("utf-8", errors="replace") if isinstance(value, bytes) else value or ""
        output = decoded(error.stdout) + "\n" + decoded(error.stderr)
        log.write_text(sanitized_test_output(output, token))
        raise RuntimeError("Native iOS task test exceeded 900 seconds; sanitized build log retained") from None
    log.write_text(sanitized_test_output(result.stdout + "\n" + result.stderr, token))
    if result.returncode:
        raise RuntimeError("Native iOS task test failed; see sanitized authenticated-task.log")


def observe_failed_sessions(fixture: Fixture, output: Path) -> None:
    """Observe the still-live service; never create, resume or submit a session."""
    snapshot = {"schema": "ex-agent-ios-session-state/v1",
                "capture": "fixture-alive-after-test-failure", "status": "unavailable"}
    try:
        page = fixture._read_api("/v1/sessions")  # This helper performs GET only.
        sessions = page.get("sessions")
        if not isinstance(sessions, list) or len(sessions) > 100 or not isinstance(page.get("has_more"), bool):
            raise ValueError("Unexpected session observation")
        allowed = {"idle", "running", "waiting_approval", "completed", "failed", "cancelled", "unknown"}
        states = {}
        for session in sessions:
            state = session.get("view", {}).get("state")
            state = state if isinstance(state, str) and state in allowed else "unknown"
            states[state] = states.get(state, 0) + 1
        snapshot.update({"status": "observed", "observed_sessions": len(sessions),
                         "has_more": page["has_more"], "states": states})
    except Exception:
        # Never serialize service response bodies or exception details into evidence.
        pass
    try:
        (output / "auth-session-state.json").write_text(json.dumps(snapshot, indent=2) + "\n", encoding="utf-8")
    except OSError:
        pass


def run_native_test(arguments: list[str], fixture: Fixture, output: Path) -> None:
    try:
        test_command(arguments, fixture.token, output / "authenticated-task.log")
    except Exception:
        observe_failed_sessions(fixture, output)
        raise


def copy_stage_evidence(documents: Path, output: Path) -> None:
    """Keep bounded original images and geometry-only pre-gesture metadata."""
    def bounded(path: Path, limit: int) -> bytes:
        with path.open("rb") as stream:
            data = stream.read(limit + 1)
        if len(data) > limit:
            raise ValueError("Stage evidence exceeds its limit")
        return data

    fields = {"schema", "phase", "webviews", "matchingButtons", "frame", "webFrame",
              "applicationFrame", "enabled", "hittable", "center"}
    for phase in ("after-login", "before-create"):
        try:
            metadata = json.loads(bounded(documents / f"native-{phase}.json", 16 * 1024))
            if (set(metadata) != fields or metadata["schema"] != "ex-agent-ios-step/v1"
                    or metadata["phase"] != phase):
                raise ValueError("Unexpected stage metadata")
            for key in ("frame", "webFrame", "applicationFrame", "center"):
                values = metadata[key]
                expected = 2 if key == "center" else 4
                if (not isinstance(values, list) or len(values) != expected
                        or any(type(value) not in (int, float) or not -100000 < value < 100000 for value in values)):
                    raise ValueError("Invalid stage geometry")
            if (any(type(metadata[key]) is not bool for key in ("enabled", "hittable"))
                    or any(type(metadata[key]) is not int or not 0 <= metadata[key] <= 1000
                           for key in ("webviews", "matchingButtons"))):
                raise ValueError("Invalid stage control state")
            image = bounded(documents / f"native-{phase}.png", 16 * 1024 * 1024)
            if not image.startswith(b"\x89PNG\r\n\x1a\n"):
                raise ValueError("Stage screenshot is not a PNG")
            (output / f"ios-{phase}.png").write_bytes(image)
            (output / f"ios-{phase}.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
        except (OSError, ValueError, TypeError, KeyError):
            # Diagnostics do not replace or relax the original native assertion.
            pass


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--service", type=Path, required=True)
    parser.add_argument("--app", type=Path, required=True)
    parser.add_argument("--assets", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    args = parser.parse_args()
    result_path = args.output / "result.json"
    result = json.loads(result_path.read_text())
    if result.get("sourceRevision") != args.revision or result.get("installed") is not True:
        raise RuntimeError("The initial installed iOS evidence does not match this source")
    fixture_resource = ROOT / "apps/mobile/ios/EXAgentMobileUITests/NativeFixture.json"
    if fixture_resource.exists():
        raise RuntimeError("A private iOS fixture resource already exists; refusing to overwrite it")
    runtimes = json.loads(simctl("list", "runtimes", "--json"))["runtimes"]
    types = json.loads(simctl("list", "devicetypes", "--json"))["devicetypes"]
    devices = json.loads(simctl("list", "devices", "--json"))["devices"]
    runtime, phone = connection_smoke.select_phone(runtimes, types, devices)
    device = simctl("create", "EX-Agent-task-" + str(uuid.uuid4()),
                    phone["identifier"], runtime["identifier"]).strip()
    if not re.fullmatch(r"[0-9A-Fa-f-]{36}", device):
        raise RuntimeError("Simulator did not return a valid owned device identity")
    owned_resource = False
    try:
        simctl("boot", device)
        boot = simctl("bootstatus", device, "-b", timeout=480, log=args.output / "task-bootstatus.log")
        if "Data Migration Failed" in boot:
            raise RuntimeError("Simulator reported migration failure during native task boot")
        simctl("ui", device, "appearance", "light")
        # All certificates, keys, xctest build products and results stay outside evidence uploads.
        with tempfile.TemporaryDirectory(prefix="ex-agent-ios-fixture-") as private:
            private_path = Path(private)
            with Fixture(args.service.resolve(), args.assets.resolve(), private_path) as fixture:
                simctl("keychain", device, "add-root-cert", str(fixture.ca_certificate.resolve()))
                descriptor = os.open(fixture_resource, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
                owned_resource = True
                with os.fdopen(descriptor, "w") as stream:
                    json.dump({"origin": fixture.origin, "token": fixture.token, "revision": args.revision}, stream)
                arguments = ["xcodebuild", "test", "-project", str(ROOT / "apps/mobile/ios/EXAgentMobile.xcodeproj"),
                             "-scheme", "EXAgentMobile", "-configuration", "Debug", "-sdk", "iphonesimulator",
                             "-destination", "platform=iOS Simulator,id=" + device,
                             "-parallel-testing-enabled", "NO",
                             "-only-testing:EXAgentMobileUITests",
                             "-derivedDataPath", str(private_path / "DerivedData"),
                             "-resultBundlePath", str(private_path / "NativeTask.xcresult"),
                             "CODE_SIGNING_ALLOWED=NO", "EX_AGENT_BUILD_REVISION=" + args.revision]
                run_native_test(arguments, fixture, args.output)
                container = Path(simctl("get_app_container", device, RUNNER, "data").strip())
                copy_stage_evidence(container / "Documents", args.output)
                native_result = json.loads((container / "Documents/native-task-result.json").read_text())
                if (native_result.get("status") != "passed"
                        or native_result.get("authenticated_native_task") != "passed"
                        or native_result.get("revision") != args.revision
                        or native_result.get("result") != "600"):
                    raise RuntimeError("XCUITest did not report the exact-source visible completed task")
                source_image = container / "Documents/ios-task.png"
                image_bytes = source_image.read_bytes()
                if not image_bytes.startswith(b"\x89PNG\r\n\x1a\n"):
                    raise RuntimeError("iOS task evidence is not an original XCTest PNG")
                destination = args.output / "ios-task.png"
                shutil.copyfile(source_image, destination)
                task_image = {"file": destination.name, "bytes": len(image_bytes),
                              "sha256": hashlib.sha256(image_bytes).hexdigest()}
                installed = Path(simctl("get_app_container", device, APP, "app").strip())
                tested_app = private_path / "DerivedData/Build/Products/Debug-iphonesimulator/EXAgentMobile.app"
                installed_digest = hashlib.sha256((installed / "EXAgentMobile").read_bytes()).hexdigest()
                if installed_digest != hashlib.sha256((tested_app / "EXAgentMobile").read_bytes()).hexdigest():
                    raise RuntimeError("The installed simulator executable differs from the tested build")
                expected_product = ROOT / "target/mobile-ios/simulator/Build/Products/Debug-iphonesimulator/EXAgentMobile.app"
                if args.app.resolve() != expected_product.resolve() or args.app.is_symlink():
                    raise RuntimeError("The simulator packaging destination is not this CI-owned build product")
                # Publish the exact tested app, whose UI-test-only credential resource
                # remains in the separate Runner bundle in the private build directory.
                replacement = expected_product.with_name("EXAgentMobile-tested.app")
                if replacement.exists():
                    raise RuntimeError("An earlier tested simulator staging app already exists")
                subprocess.run(["ditto", str(tested_app), str(replacement)], check=True, timeout=90)
                if hashlib.sha256((replacement / "EXAgentMobile").read_bytes()).hexdigest() != installed_digest:
                    raise RuntimeError("The copied simulator executable differs from the installed app")
                shutil.rmtree(expected_product)
                replacement.rename(expected_product)
                native_task = fixture.verify_native_chain(ROOT, args.revision)
                native_task["installed_executable_sha256"] = installed_digest
                fixture_metadata = fixture.public_metadata()
                # The fixture JSON is intentionally not part of either the application
                # target or distributed simulator/device builds.
                fixture_resource.unlink()
                owned_resource = False
        result.update({"remoteAuthenticatedTask": "passed", "taskScreenshot": task_image,
                       "nativeTask": native_task,
                       "authenticatedTask": {"prompt": "/chain", "visibleResult": "600",
                         "actualWebViewControls": "passed", "fixture": fixture_metadata,
                         "trust": {"method": "simctl keychain add-root-cert in owned simulator",
                                   "tls_verification": "platform-default",
                                   "application_trust_configuration": "unchanged"}}})
    except Exception as error:
        captured = False
        try:
            container = Path(simctl("get_app_container", device, RUNNER, "data").strip()) / "Documents"
            copy_stage_evidence(container, args.output)
            source = container / "native-auth-state.png"
            if source.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"):
                shutil.copyfile(source, args.output / "auth-failure.png")
                captured = True
            controls = container / "native-auth-controls.json"
            if controls.is_file():
                shutil.copyfile(controls, args.output / "auth-controls.json")
        except Exception:
            pass
        if not captured:
            try:
                simctl("io", device, "screenshot", str((args.output / "auth-failure.png").resolve()))
            except Exception:
                pass
        (args.output / "auth-failure.json").write_text(json.dumps({"status": "failed",
            "sourceRevision": args.revision, "error": str(error)}, indent=2) + "\n")
        raise
    finally:
        if owned_resource:
            fixture_resource.unlink()
        subprocess.run(["xcrun", "simctl", "shutdown", device], capture_output=True, timeout=45)
        subprocess.run(["xcrun", "simctl", "delete", device], check=True, capture_output=True, timeout=45)
    result_path.write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps({"platform": "ios", "authenticated_native_task": "passed",
                      "sourceRevision": args.revision, "taskScreenshot": task_image}))


if __name__ == "__main__":
    main()
