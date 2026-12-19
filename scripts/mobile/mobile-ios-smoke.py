#!/usr/bin/env python3
"""Boot an owned simulator, install/launch the compiled app, then retain native UI evidence."""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import shlex
import shutil
import subprocess
import time
import uuid
from pathlib import Path
from native_service_fixture import NativeServiceFixture, sha256

APP = "com.exzone.agent.mobile"


def logged_command(arguments: tuple[str, ...], timeout: int, log: Path) -> str:
    """Keep the first-boot deadline while publishing each captured progress update."""
    def decoded(value: bytes | str | None) -> str:
        return value.decode("utf-8", errors="replace") if isinstance(value, bytes) else value or ""

    published = [0, 0]

    def record(stdout: bytes | str | None, stderr: bytes | str | None) -> None:
        streams = [decoded(stdout), decoded(stderr)]
        log.write_text(streams[0] + "\n" + streams[1])
        for index, value in enumerate(streams):
            if len(value) > published[index]:
                print(value[published[index]:], end="", flush=True)
                published[index] = len(value)

    deadline = time.monotonic() + timeout
    with subprocess.Popen(list(arguments), text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as process:
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                process.kill()
                stdout, stderr = process.communicate(timeout=15)
                record(stdout, stderr)
                raise RuntimeError(f"{shlex.join(arguments)} timed out after {timeout}s; partial progress retained in {log}")
            try:
                stdout, stderr = process.communicate(timeout=min(15, remaining))
                record(stdout, stderr)
                if process.returncode:
                    raise RuntimeError(f"{shlex.join(arguments)} exited {process.returncode}\n{stdout}\n{stderr}")
                return stdout
            except subprocess.TimeoutExpired as error:
                record(error.stdout, error.stderr)


def command(*arguments: str, timeout: int = 120, log: Path | None = None) -> str:
    if log is not None:
        return logged_command(arguments, timeout, log)
    try:
        result = subprocess.run(list(arguments), text=True, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired as error:
        def decoded(value: bytes | str | None) -> str:
            return value.decode("utf-8", errors="replace") if isinstance(value, bytes) else value or ""
        details = decoded(error.stdout) + "\n" + decoded(error.stderr)
        raise RuntimeError(f"{shlex.join(arguments)} timed out after {timeout}s\n{details}") from error
    if result.returncode:
        raise RuntimeError(f"{shlex.join(arguments)} exited {result.returncode}\n{result.stdout}\n{result.stderr}")
    return result.stdout


def simctl(*arguments: str, timeout: int = 120, log: Path | None = None) -> str:
    return command("xcrun", "simctl", *arguments, timeout=timeout, log=log)


def select_phone(runtimes: list[dict], types: list[dict], devices: dict) -> tuple[dict, dict]:
    available = [runtime for runtime in runtimes if runtime.get("isAvailable") and ".iOS-" in runtime["identifier"]]
    available.sort(key=lambda item: tuple(int(part) for part in item["version"].split(".")), reverse=True)
    for runtime in available:
        supported = {item["identifier"] for item in runtime.get("supportedDeviceTypes", [])}
        if not supported:
            # Older simctl versions expose compatibility through the installed devices instead.
            # We only read these devices; installation and launch use a newly created owned UUID.
            supported = {item["deviceTypeIdentifier"] for item in devices.get(runtime["identifier"], [])
                         if item.get("isAvailable") and item.get("deviceTypeIdentifier")}
        phones = [item for item in types if item["identifier"] in supported
                  and item["name"].startswith("iPhone ") and "Max" not in item["name"]]
        if phones:
            def rank(item: dict) -> tuple[int, bool, str]:
                generation = re.search(r"^iPhone (\d+)", item["name"])
                return (int(generation.group(1)) if generation else 0, "Pro" in item["name"], item["name"])
            return runtime, max(phones, key=rank)
    raise RuntimeError("No available iOS runtime reports a compatible iPhone device type; see simulator-inventory.json")


def visible_screenshot(device: str, language: str, pid: str, checker: Path, output: Path) -> dict:
    """Retain early frames and require two visible frames within one 120-second deadline."""
    frames = output / ("frames-" + language)
    frames.mkdir()
    summary = output / ("visibility-" + language + ".json")
    deadline = time.monotonic() + 120
    attempts = []
    consecutive = 0

    def budget(limit: int = 120) -> float:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise RuntimeError("The 120-second native visibility deadline expired")
        return min(limit, remaining)

    try:
        while True:
            executable = command("ps", "-p", pid, "-o", "command=", timeout=budget(15))
            if "EXAgentMobile.app/EXAgentMobile" not in executable:
                raise RuntimeError("The application stopped while waiting for visible UI")
            frame = frames / f"frame-{len(attempts) + 1:03d}.png"
            simctl("io", device, "screenshot", str(frame.resolve()), timeout=budget())
            content = frame.read_bytes()
            if not content.startswith(b"\x89PNG\r\n\x1a\n"):
                raise RuntimeError("Simulator screenshot is not a PNG")
            report = json.loads(command(str(checker.resolve()), str(frame.resolve()), language, timeout=budget(30)))
            frame.with_suffix(".json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
            checks = report.get("checks", {})
            valid = report.get("language") == language and report.get("valid") is True and all(
                checks.get(key) is True for key in ["brandTitle", "pageTitle", "localizedCTA", "systemBannerClear"])
            attempts.append({"file": str(frame.relative_to(output)), "sha256": hashlib.sha256(content).hexdigest(),
                             "valid": valid, "checks": checks})
            consecutive = consecutive + 1 if valid else 0
            summary.write_text(json.dumps({"language": language, "status": "observing", "attempts": attempts}, indent=2) + "\n")
            print(f"{language} native frame {len(attempts)}: {json.dumps(checks)}; consecutive visible frames {consecutive}/2", flush=True)
            if consecutive == 2:
                executable = command("ps", "-p", pid, "-o", "command=", timeout=budget(15))
                if "EXAgentMobile.app/EXAgentMobile" not in executable:
                    raise RuntimeError("The application stopped before visible screenshot acceptance")
                destination = output / ("ios-connections-" + language + ".png")
                shutil.copyfile(frame, destination)
                result = {"language": language, "status": "passed", "consecutiveVisibleFrames": consecutive,
                          "finalScreenshot": destination.name, "sha256": hashlib.sha256(content).hexdigest(), "attempts": attempts}
                summary.write_text(json.dumps(result, indent=2) + "\n")
                return {"visibility": "passed", "consecutiveVisibleFrames": consecutive,
                        "screenshot": destination.name, "sha256": result["sha256"]}
            time.sleep(min(3, budget()))
    except Exception as error:
        summary.write_text(json.dumps({"language": language, "status": "failed", "error": str(error), "attempts": attempts}, indent=2) + "\n")
        raise


def authenticated_task(args, device: str) -> dict:
    """Drive the production SwiftUI/WKWebView app through a separate XCTest runner."""
    root = Path(__file__).resolve().parents[2]
    fixture_file = root / "apps/mobile/ios/EXAgentMobileUITests/NativeFixture.json"
    if fixture_file.exists():
        raise RuntimeError("Refusing to replace another native fixture resource")
    derived = args.app.resolve().parents[3]
    project = root / "apps/mobile/ios/EXAgentMobile.xcodeproj"
    with NativeServiceFixture(root, args.service_binary, args.revision) as fixture:
        simctl("keychain", device, "add-root-cert", str(fixture.ca))
        fixture_file.write_text(json.dumps({"origin": fixture.origin, "token": fixture.token,
                                            "revision": args.revision}) + "\n")
        fixture_file.chmod(0o600)
        try:
            common = ["xcodebuild", "-project", str(project), "-scheme", "EXAgentMobile",
                      "-configuration", "Debug", "-sdk", "iphonesimulator",
                      "-destination", "platform=iOS Simulator,id=" + device,
                      "-derivedDataPath", str(derived), "CODE_SIGNING_ALLOWED=NO",
                      "EX_AGENT_BUILD_REVISION=" + args.revision]
            for phase, extra in [
                ("build-for-testing", []),
                ("test-without-building", ["-parallel-testing-enabled", "NO",
                  "-maximum-concurrent-test-simulator-destinations", "1",
                  "-only-testing:EXAgentMobileUITests/NativeTaskTests/testAuthenticatedTaskInTheActualApplication"]),
            ]:
                log = args.output / ("native-task-" + phase + ".log")
                # Xcode may include test input in diagnostics; publish only a scrubbed log.
                with (fixture.directory / (phase + ".log")).open("wb") as stream:
                    process = subprocess.Popen([*common, *extra, phase], stdout=stream, stderr=subprocess.STDOUT)
                    deadline = time.monotonic() + 600
                    while process.poll() is None and time.monotonic() < deadline:
                        time.sleep(1)
                    if process.poll() is None:
                        process.kill()
                        process.wait(timeout=20)
                    contents = (fixture.directory / (phase + ".log")).read_text(errors="replace")
                    log.write_text(contents.replace(fixture.token, "[test credential]"))
                    if process.returncode != 0:
                        raise RuntimeError("Native iOS " + phase + " failed; see its scrubbed log")
                print("Completed native iOS " + phase, flush=True)
            runner = Path(simctl("get_app_container", device, APP + ".uitests.xctrunner", "data").strip())
            native_result = json.loads((runner / "Documents/native-task-result.json").read_text())
            if native_result != {"status": "passed", "authenticated_native_task": "passed",
                                 "result": "600", "revision": args.revision}:
                raise RuntimeError("Native XCTest did not confirm this build's authenticated task")
            picture = runner / "Documents/ios-task.png"
            if not picture.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"):
                raise RuntimeError("Native task screenshot is missing")
            shutil.copyfile(picture, args.output / "ios-task.png")
            installed = Path(simctl("get_app_container", device, APP, "app").strip())
            if sha256(installed / "EXAgentMobile") != sha256(args.app / "EXAgentMobile"):
                raise RuntimeError("The tested simulator app differs from the packaged application")
            task = fixture.verify_chain()
            task.update({"screenshot": "ios-task.png", "system_trust": "temporary_owned_simulator_ca",
                         "installed_executable_sha256": sha256(installed / "EXAgentMobile")})
        finally:
            fixture_file.unlink(missing_ok=True)
            subprocess.run(["xcrun", "simctl", "terminate", device, APP], capture_output=True, timeout=30)
    return task


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--app", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--service-binary", type=Path, required=True)
    parser.add_argument("--visibility-checker", type=Path, required=True)
    args = parser.parse_args()
    if not args.visibility_checker.is_file():
        parser.error("Compile scripts/mobile-ios-visibility.swift and pass its executable as --visibility-checker")
    args.output.mkdir(parents=True, exist_ok=False)
    runtimes = json.loads(simctl("list", "runtimes", "--json"))["runtimes"]
    types = json.loads(simctl("list", "devicetypes", "--json"))["devicetypes"]
    devices = json.loads(simctl("list", "devices", "--json"))["devices"]
    (args.output / "simulator-inventory.json").write_text(json.dumps({"runtimes": runtimes, "deviceTypes": types, "devices": devices}, indent=2) + "\n")
    runtime, phone = select_phone(runtimes, types, devices)
    device = simctl("create", "EX-Agent-mobile-" + str(uuid.uuid4()), phone["identifier"], runtime["identifier"]).strip()
    (args.output / "selected-simulator.json").write_text(json.dumps({"sourceRevision": args.revision,
        "runtime": runtime["identifier"], "deviceType": phone["identifier"], "ownedDevice": device}, indent=2) + "\n")
    try:
        print(f"Booting owned {phone['name']} on {runtime['name']}; first-boot deadline is 480s", flush=True)
        simctl("boot", device)
        boot = simctl("bootstatus", device, "-b", timeout=480, log=args.output / "bootstatus.log")
        if "Data Migration Failed" in boot:
            raise RuntimeError("Simulator reported Data Migration Failed; see bootstatus.log")
        print("Simulator boot completed; installing the compiled application", flush=True)
        simctl("ui", device, "appearance", "light")
        simctl("install", device, str(args.app.resolve()))
        launches = []
        for locale, language in [("en_US", "en"), ("zh_CN", "zh-Hans")]:
            output = simctl("launch", "--terminate-running-process", device, APP, "-AppleLanguages", "(" + language + ")", "-AppleLocale", locale)
            match = re.search(re.escape(APP) + r":\s*(\d+)", output)
            if not match:
                raise RuntimeError("Simulator did not return an application PID")
            pid = match.group(1)
            time.sleep(2)
            executable = command("ps", "-p", pid, "-o", "command=")
            if "EXAgentMobile.app/EXAgentMobile" not in executable:
                raise RuntimeError("The installed simulator application did not remain running")
            visible = visible_screenshot(device, language, pid, args.visibility_checker, args.output)
            launches.append({"language": language, "launch": "passed", "remainedRunning": True, **visible})
        native_task = authenticated_task(args, device)
        result = {"sourceRevision": args.revision, "platform": "ios-simulator", "runtime": runtime["identifier"],
                  "deviceType": phone["identifier"], "installed": True, "launches": launches,
                  "physicalDevice": "NOT_RUN", "liveProvider": "NOT_RUN", "remoteAuthenticatedTask": "passed",
                  "nativeTask": native_task}
        (args.output / "result.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result))
    finally:
        subprocess.run(["xcrun", "simctl", "shutdown", device], capture_output=True, timeout=45)
        subprocess.run(["xcrun", "simctl", "delete", device], check=True, capture_output=True, timeout=45)


if __name__ == "__main__":
    main()
