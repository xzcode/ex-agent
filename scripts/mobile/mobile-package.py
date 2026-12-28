#!/usr/bin/env python3
"""Verify actual native build identities and package them without claiming store signing."""
from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import plistlib
import re
import shutil
import subprocess
import tempfile
import tomllib
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

APP = "com.exzone.agent.mobile"
VERSION = "1.1.0-rc.6"


def run(*arguments: str) -> str:
    return subprocess.run(list(arguments), check=True, capture_output=True, text=True).stdout.strip()


def checksum(path: Path) -> dict:
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    path.with_name(path.name + ".sha256").write_text(digest + "  " + path.name + "\n")
    return {"file": path.name, "bytes": path.stat().st_size, "sha256": digest}


def copy_runtime_notices(inventory: Path, output: Path) -> dict:
    """Preserve embedded legal files from the exact runtime archives resolved by Gradle."""
    artifacts = json.loads(inventory.read_text())
    if not artifacts or not isinstance(artifacts, list):
        raise ValueError("Android runtime artifact inventory is empty or invalid")
    notices = output / "third-party-notices"
    notices.mkdir()
    records = []
    activity_license = False
    for source in artifacts:
        archive_path = Path(source)
        if archive_path.suffix not in {".jar", ".aar"}:
            raise ValueError(f"Unexpected runtime archive: {archive_path.name}")
        digest = hashlib.sha256(archive_path.read_bytes()).hexdigest()
        directory = notices / (re.sub(r"[^A-Za-z0-9._-]", "_", archive_path.stem) + "-" + digest[:12])
        legal = []

        def preserve(archive: zipfile.ZipFile, prefix: str = "") -> None:
            nonlocal activity_license
            for name in sorted(archive.namelist()):
                if re.fullmatch(r"(?:LICENSE|NOTICE)(?:[._-].*)?", Path(name).name, flags=re.IGNORECASE):
                    directory.mkdir(exist_ok=True)
                    content = archive.read(name)
                    destination = directory / (f"{len(legal) + 1:03d}-" + re.sub(r"[^A-Za-z0-9._-]", "_", Path(name).name))
                    destination.write_bytes(content)
                    legal.append({"archiveEntry": prefix + name, "file": str(destination.relative_to(output)),
                                  "sha256": hashlib.sha256(content).hexdigest(), "bytes": len(content)})
                    if name == "META-INF/androidx/activity/activity/LICENSE.txt":
                        activity_license = True

        with zipfile.ZipFile(archive_path) as archive:
            preserve(archive)
            if archive_path.suffix == ".aar":
                for name in archive.namelist():
                    if name == "classes.jar" or (name.startswith("libs/") and name.endswith(".jar")):
                        with zipfile.ZipFile(io.BytesIO(archive.read(name))) as nested:
                            preserve(nested, name + "!/")
        records.append({"artifact": archive_path.name, "sha256": digest, "embeddedLegalFiles": legal})
    if not activity_license:
        raise ValueError("The actual AndroidX Activity license is missing from the resolved runtime artifacts")
    manifest = notices / "manifest.json"
    manifest.write_text(json.dumps({"source": "Gradle debugRuntimeClasspath", "artifacts": records}, indent=2) + "\n")
    return {"file": str(manifest.relative_to(output)), "sha256": hashlib.sha256(manifest.read_bytes()).hexdigest(),
            "runtimeArchives": len(records), "embeddedLegalFiles": sum(len(item["embeddedLegalFiles"]) for item in records)}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("platform", choices=["android", "ios"])
    parser.add_argument("--revision", required=True)
    parser.add_argument("--smoke-result", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--apk", type=Path)
    parser.add_argument("--runtime-artifacts", type=Path)
    parser.add_argument("--simulator-app", type=Path)
    parser.add_argument("--device-archive", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    if not re.fullmatch(r"[0-9a-f]{40}", args.revision) or run("git", "-C", str(root), "rev-parse", "HEAD") != args.revision:
        raise SystemExit("Native package source must be the checked-out exact commit")
    with (root / "Cargo.toml").open("rb") as stream:
        root_version = tomllib.load(stream)["workspace"]["package"]["version"]
    if VERSION != root_version:
        raise ValueError("Native package version differs from the root workspace version")
    rc = re.fullmatch(r"(\d+\.\d+\.\d+)-rc\.(\d+)", VERSION)
    if not rc:
        raise ValueError("Mobile development distribution requires a release candidate version")
    system_version, build_number = rc.groups()
    smoke = json.loads(args.smoke_result.read_text())
    if smoke.get("sourceRevision") != args.revision or smoke.get("installed") is not True:
        raise ValueError("Native installation smoke does not identify this source")
    if args.platform == "android":
        for key in ["nativeConnectionPage", "httpAddressRejectedBeforeWebView", "inlineErrorPersistsAfterBlur"]:
            if smoke.get(key) != "passed": raise ValueError("Android smoke gate is incomplete: " + key)
    else:
        launches = smoke.get("launches", [])
        if {entry.get("language") for entry in launches} != {"en", "zh-Hans"}:
            raise ValueError("Both iOS language launches are required")
        if any(entry.get("launch") != "passed" or entry.get("visibility") != "passed"
               or entry.get("remainedRunning") is not True or entry.get("consecutiveVisibleFrames", 0) < 2
               for entry in launches):
            raise ValueError("iOS launch/visible-screen smoke is incomplete")
    if smoke.get("remoteAuthenticatedTask") != "passed":
        raise ValueError("The actual native WebView authenticated task has not passed")
    task = smoke.get("nativeTask", {})
    if (task.get("real_service") is not True or task.get("commit") != args.revision
            or task.get("model_fixture") != "mock" or task.get("result") != "600"
            or task.get("request_receipt_verified") is not True
            or task.get("cleanup_confirmed") is not True or task.get("service_exit_code") != 0
            or not re.fullmatch(r"[0-9a-f]{64}", str(task.get("service_sha256", "")))):
        raise ValueError("Native actual service/task/receipt/cleanup evidence is incomplete")
    image_record = smoke.get("taskScreenshot", {})
    image_name = args.platform + "-task.png"
    if image_record.get("file") != image_name:
        raise ValueError("A named original native task screenshot is required")
    task_image = args.smoke_result.parent / image_name
    image_content = task_image.read_bytes()
    image_digest = hashlib.sha256(image_content).hexdigest()
    if (not image_content.startswith(b"\x89PNG\r\n\x1a\n")
            or image_record.get("bytes") != len(image_content)
            or image_record.get("sha256") != image_digest):
        raise ValueError("The original native task screenshot differs from smoke evidence")
    distribution = args.output
    distribution.mkdir(parents=True, exist_ok=False)
    args.output = Path(tempfile.mkdtemp(prefix="ex-agent-mobile-package-"))

    result = {"sourceRevision": args.revision, "version": VERSION, "platform": args.platform,
              "publicStoreRelease": False, "physicalDeviceAcceptance": "NOT_RUN", "files": []}
    if args.platform == "android":
        if args.apk is None or args.runtime_artifacts is None:
            parser.error("Android packaging requires --apk and --runtime-artifacts")
        sdk = Path(os.environ["ANDROID_HOME"])
        analyzer = sdk / "cmdline-tools/latest/bin/apkanalyzer"
        manifest = ET.fromstring(run(str(analyzer), "manifest", "print", str(args.apk)))
        android = "{http://schemas.android.com/apk/res/android}"
        assert manifest.get("package") == APP
        assert manifest.get(android + "versionName") == VERSION
        assert manifest.get(android + "versionCode") == build_number
        assert manifest.find("uses-sdk").get(android + "minSdkVersion") == "26"
        assert manifest.find("uses-sdk").get(android + "targetSdkVersion") == "36"
        assert manifest.find("application").get(android + "debuggable") == "true"
        assert manifest.find("application").get(android + "usesCleartextTraffic") == "false"
        with zipfile.ZipFile(args.apk) as archive:
            dex = [archive.read(name) for name in archive.namelist() if re.fullmatch(r"classes\d*\.dex", name)]
            assert any(args.revision.encode("ascii") in value for value in dex), "Missing embedded build revision"
        signer = sdk / "build-tools/35.0.0/apksigner"
        signature = run(str(signer), "verify", "--verbose", "--print-certs", str(args.apk))
        assert "Signer #1 certificate SHA-256 digest:" in signature
        (args.output / "android-signature.txt").write_text(signature + "\n")
        destination = args.output / f"EX-Agent-Mobile-{VERSION}-android-debug.apk"
        shutil.copyfile(args.apk, destination)
        result["files"].append(checksum(destination))
        result["signing"] = "Android development/debug certificate; not production-store signing"
        result["minimumAndroidAPI"] = 26
        result["dependencyNotices"] = copy_runtime_notices(args.runtime_artifacts, args.output)
        with zipfile.ZipFile(args.apk) as archive:
            for relative in ["ex-pilot/LICENSE", "ex-pilot/NOTICE", "PROVENANCE.md"]:
                expected = (root / "apps/native-licenses" / relative).read_bytes()
                if archive.read("assets/native-legal/licenses/" + relative) != expected:
                    raise ValueError("APK legal provenance differs from its source")
            for path in (args.output / "third-party-notices").rglob("*"):
                if path.is_file() and archive.read("assets/native-legal/" + path.relative_to(args.output).as_posix()) != path.read_bytes():
                    raise ValueError("APK runtime legal files differ from resolved dependency evidence")
        result["embeddedApkLegalFiles"] = "verified"

    else:
        if args.simulator_app is None or args.device_archive is None:
            parser.error("iOS packaging requires --simulator-app and --device-archive")
        app_paths = [("simulator", args.simulator_app), ("device", args.device_archive / "Products/Applications/EXAgentMobile.app")]
        info = {}
        for kind, path in app_paths:
            with (path / "Info.plist").open("rb") as stream:
                data = plistlib.load(stream)
            assert data["CFBundleIdentifier"] == APP
            assert data["CFBundleShortVersionString"] == system_version
            assert data["CFBundleVersion"] == build_number
            assert data["EXReleaseVersion"] == VERSION
            assert data["EXBuildRevision"] == args.revision
            assert tuple(int(part) for part in data["MinimumOSVersion"].split(".")) >= (16, 4)
            assert data["DTPlatformName"] == ("iphonesimulator" if kind == "simulator" else "iphoneos")
            executable = path / data["CFBundleExecutable"]
            if kind == "simulator" and hashlib.sha256(executable.read_bytes()).hexdigest() != task.get("installed_executable_sha256"):
                raise ValueError("The packaged simulator executable differs from the native task-tested app")
            architectures = run("xcrun", "lipo", "-archs", str(executable)).split()
            assert "arm64" in architectures
            info[kind] = {"platform": data["DTPlatformName"], "architectures": architectures, "minimumOS": data["MinimumOSVersion"]}
        destination = args.output / f"EX-Agent-Mobile-{VERSION}-ios-simulator.zip"
        run("ditto", "-c", "-k", "--keepParent", str(args.simulator_app), str(destination))
        result["files"].append(checksum(destination))
        destination = args.output / f"EX-Agent-Mobile-{VERSION}-ios-device-unsigned.xcarchive.zip"
        run("ditto", "-c", "-k", "--keepParent", str(args.device_archive), str(destination))
        result["files"].append(checksum(destination))
        result["builds"] = info
        result["signing"] = "Device archive built with CODE_SIGNING_ALLOWED=NO; not an installable signed IPA or TestFlight upload"
    published_image = f"EX-Agent-{VERSION}-{args.platform}-task.png"
    shutil.copyfile(task_image, args.output / published_image)
    shutil.copyfile(root / "docs/clients-native.md", args.output / "clients-native.md")
    shutil.copytree(root / "apps/native-licenses", args.output / "licenses")
    result.update({"schema":"ex-agent-native/v1","kind":args.platform,"commit":args.revision,"target":args.platform,
                   "verification":{"package":"passed","smoke":"passed",
                     "authenticated_native_task":smoke.get("remoteAuthenticatedTask","NOT_RUN"),
                     "real_service":True,"physical_device":"NOT_RUN","live_provider":"NOT_RUN"}})
    result["assets"] = {path.relative_to(args.output).as_posix():
                       {"bytes":path.stat().st_size,"sha256":hashlib.sha256(path.read_bytes()).hexdigest()}
                       for path in sorted(args.output.rglob("*")) if path.is_file()}
    (args.output / "package-manifest.json").write_text(json.dumps(result, indent=2) + "\n")
    archive_name = f"EX-Agent-{VERSION}-" + ("android.zip" if args.platform == "android" else "ios-development.zip")
    archive_path = distribution / archive_name
    with zipfile.ZipFile(archive_path, "w", zipfile.ZIP_DEFLATED) as archive:
        for path in sorted(args.output.rglob("*")):
            if path.is_file(): archive.write(path, path.relative_to(args.output).as_posix())
    payloads = {archive_name:{"bytes":archive_path.stat().st_size,"sha256":hashlib.sha256(archive_path.read_bytes()).hexdigest()}}
    if args.platform == "android":
        apk_name = f"EX-Agent-Mobile-{VERSION}-android-debug.apk"
        shutil.copyfile(args.output / apk_name, distribution / apk_name)
        payloads[apk_name] = {"bytes":(distribution / apk_name).stat().st_size,
                              "sha256":hashlib.sha256((distribution / apk_name).read_bytes()).hexdigest()}
    shutil.copyfile(task_image, distribution / published_image)
    payloads[published_image] = {"bytes": len(image_content), "sha256": image_digest}
    outer = {"schema":"ex-agent-native/v1","kind":args.platform,"version":VERSION,"commit":args.revision,
             "target":args.platform,"assets":payloads,"package_manifest":"package-manifest.json",
             "verification":result["verification"],"signing":{"description":result["signing"],
               "production":"NOT_CONFIGURED","public_store_release":False}}
    (distribution / "manifest.json").write_text(json.dumps(outer, indent=2) + "\n")
    shutil.rmtree(args.output)
    print(json.dumps(outer, indent=2))


if __name__ == "__main__":
    main()
