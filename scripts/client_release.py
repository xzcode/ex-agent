"""Verify and stage same-source Web/native clients for a complete EX Agent release."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import re
import shutil
import stat
import zipfile
from pathlib import PurePosixPath

from release_support import ReleaseError, json_loads, require, sha256_file

DESKTOP_TARGETS = (
    "x86_64-unknown-linux-gnu", "x86_64-apple-darwin",
    "aarch64-apple-darwin", "x86_64-pc-windows-msvc",
)
CLIENTS = tuple(("desktop", target, "ex-agent-desktop-" + target)
                for target in DESKTOP_TARGETS) + (
    ("android", "android", "ex-agent-mobile-android"),
    ("ios", "ios", "ex-agent-mobile-ios"),
    ("web", "web", "ex-agent-web-client"),
)
SAFE_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]{0,199}")
SHA256 = re.compile(r"[0-9a-f]{64}")


def clients_required(version: str) -> bool:
    """The independent client product line starts at 1.1.0, including its RCs."""
    return tuple(int(part) for part in version.split("-")[0].split(".")) >= (1, 1, 0)


def _regular(path: Path, message: str) -> None:
    require(path.is_file() and not path.is_symlink(), message)


def verify_mobile_distribution(path: Path, *, version: str, commit: str, kind: str) -> None:
    """Verify payload coverage and exact nested bytes without extracting an archive."""
    with zipfile.ZipFile(path) as archive:
        infos = archive.infolist()
        names = [item.filename for item in infos if not item.is_dir()]
        require(len(names) == len(set(names)), "duplicate mobile distribution member")
        require(sum(item.file_size for item in infos) <= 1_500_000_000, "mobile distribution expands beyond bound")
        require("package-manifest.json" in names, "mobile inner package manifest is missing")
        manifest_info = archive.getinfo("package-manifest.json")
        require(manifest_info.file_size <= 1_048_576, "mobile inner manifest is oversized")
        inside = json_loads(archive.read(manifest_info))
        require(isinstance(inside, dict) and inside.get("schema") == "ex-agent-native/v1"
                and inside.get("version") == version and inside.get("commit") == commit
                and inside.get("kind") == kind and inside.get("target") == kind,
                "mobile inner source/platform identity differs")
        hashes = inside.get("assets")
        require(isinstance(hashes, dict) and hashes, "mobile inner asset list is empty")
        require(set(names) == set(hashes) | {"package-manifest.json"},
                "mobile distribution has missing or undeclared files")
        for item in infos:
            name = item.filename.rstrip("/")
            parsed = PurePosixPath(name)
            require(name and not parsed.is_absolute() and "\\" not in name
                    and all(part not in {"", ".", ".."} for part in name.split("/")),
                    "unsafe mobile distribution member path")
            mode = stat.S_IFMT(item.external_attr >> 16)
            require(item.is_dir() or mode in {0, stat.S_IFREG}, "linked or nonregular mobile member")
            if item.is_dir() or item.filename == "package-manifest.json":
                continue
            identity = hashes[item.filename]
            require(isinstance(identity, dict) and type(identity.get("bytes")) is int
                    and identity["bytes"] == item.file_size
                    and isinstance(identity.get("sha256"), str)
                    and SHA256.fullmatch(identity["sha256"]) is not None,
                    "invalid mobile inner member identity")
            with archive.open(item) as source:
                require(hashlib.file_digest(source, "sha256").hexdigest() == identity["sha256"],
                        "mobile inner member hash differs")
        lower = [name.lower() for name in hashes]
        if kind == "android":
            require(any(name.endswith(".apk") for name in lower), "Android distribution has no APK")
        else:
            require(any("simulator" in name and name.endswith(".zip") for name in lower)
                    and any(("device" in name or "xcarchive" in name) and name.endswith(".zip")
                            for name in lower), "iOS distribution is missing simulator/device archives")
        require(any(PurePosixPath(name).name.upper() == "LICENSE" for name in hashes)
                and any(PurePosixPath(name).name.upper() == "NOTICE" for name in hashes),
                "mobile distribution is missing original license/notice files")


def verify_client(directory: Path, *, version: str, commit: str,
                  kind: str, target: str) -> tuple[dict, list[Path]]:
    _regular(directory / "manifest.json", "missing client manifest: " + target)
    require(not directory.is_symlink(), "client artifact directory is a symlink")
    require((directory / "manifest.json").stat().st_size <= 262144, "client manifest is oversized")
    manifest = json_loads((directory / "manifest.json").read_bytes())
    require(isinstance(manifest, dict), "client manifest must be an object")
    schema = "ex-agent-web/v1" if kind == "web" else "ex-agent-native/v1"
    require(manifest.get("schema") == schema, "unsupported client manifest schema: " + target)
    require(manifest.get("version") == version and manifest.get("commit") == commit,
            "client version/source differs from release: " + target)
    require(manifest.get("kind") == kind and manifest.get("target") == target,
            "client platform differs from required target: " + target)
    checks = manifest.get("verification")
    require(isinstance(checks, dict) and checks.get("package") == "passed"
            and checks.get("smoke") == "passed", "client package or installed smoke gate is incomplete: " + target)
    if kind != "web":
        require(checks.get("authenticated_native_task") == "passed",
                "authenticated native task gate is incomplete: " + target)
    if kind == "desktop":
        require(checks.get("conversation_export") == "passed",
                "native conversation export gate is incomplete: " + target)
    if kind in {"android", "ios", "web"}:
        require(checks.get("real_service") is True,
                "real service acceptance is incomplete: " + target)
    assets = manifest.get("assets")
    require(isinstance(assets, dict) and 1 <= len(assets) <= 16,
            "client installer asset list is empty or invalid")
    actual = []
    for name, identity in sorted(assets.items()):
        require(isinstance(name, str) and SAFE_NAME.fullmatch(name) is not None,
                "client asset name is unsafe")
        require(isinstance(identity, dict) and type(identity.get("bytes")) is int
                and identity["bytes"] > 0 and isinstance(identity.get("sha256"), str)
                and SHA256.fullmatch(identity["sha256"]) is not None, "invalid client asset identity")
        path = directory / name
        _regular(path, "client asset missing or linked: " + name)
        require(path.stat().st_size == identity["bytes"] and sha256_file(path) == identity["sha256"],
                "client asset bytes do not match manifest: " + name)
        actual.append(path)
    suffixes = [path.name.lower() for path in actual]
    required_suffix = ".zip" if kind in {"android", "ios", "web"} else (
        ".exe" if "windows" in target else ".dmg" if "darwin" in target else ".deb")
    require(any(name.endswith(required_suffix) for name in suffixes),
            "required installer/archive is absent: " + target)
    if kind in {"android", "ios"}:
        distributions = [path for path in actual if path.suffix.lower() == ".zip"]
        require(len(distributions) == 1, "mobile distribution archive is ambiguous")
        verify_mobile_distribution(distributions[0], version=version, commit=commit, kind=kind)
    if kind == "android":
        require(isinstance(manifest.get("signing"), dict), "Android signature status is missing")
    if kind in {"desktop", "ios"}:
        require(isinstance(manifest.get("signing"), dict), "native signing status is missing")
    return manifest, actual


def public_manifest(manifest: dict) -> dict:
    """Never republish arbitrary diagnostics or private fields from build metadata."""
    public = {key: manifest[key] for key in ("schema", "kind", "version", "commit", "target")}
    public["assets"] = {name: {key: value[key] for key in ("bytes", "sha256")}
                        for name, value in manifest["assets"].items()}
    statuses = {"passed", "failed", "not_run", "NOT_RUN", "NOT_CONFIGURED", "pending"}
    checks = {}
    for key in ("package", "smoke", "authenticated_native_task", "conversation_export", "physical_device", "live_provider"):
        value = manifest["verification"].get(key)
        if isinstance(value, str) and value in statuses:
            checks[key] = value
    if type(manifest["verification"].get("real_service")) is bool:
        checks["real_service"] = manifest["verification"]["real_service"]
    count = manifest["verification"].get("browser_cases")
    if type(count) is int and 0 <= count <= 1000:
        checks["browser_cases"] = count
    public["verification"] = checks
    if isinstance(manifest.get("signing"), dict):
        signing = {}
        for key in ("production", "notarization", "certificate"):
            value = manifest["signing"].get(key)
            if isinstance(value, str) and value in statuses | {"unsigned", "development", "signed"}:
                signing[key] = value
        for key in ("development", "public_store_release", "signed", "notarized"):
            value = manifest["signing"].get(key)
            if type(value) is bool:
                signing[key] = value
        public["signing"] = signing
    return public


def collect_client_assets(root: Path, *, version: str, commit: str,
                          inputs: Path | None = None) -> list[Path]:
    """Validate every target before copying any release payload; never accept partial coverage."""
    inputs = inputs or root / "downloaded"
    validated = []
    names = set()
    for kind, target, artifact in CLIENTS:
        manifest, assets = verify_client(inputs / artifact, version=version, commit=commit,
                                         kind=kind, target=target)
        for asset in assets:
            require(asset.name not in names, "client installer filename collision")
            names.add(asset.name)
        validated.append((artifact, manifest, assets))
    output = root / "dist"
    output.mkdir(parents=True, exist_ok=True)
    emitted = []
    summaries = []
    for artifact, manifest, assets in validated:
        summaries.append({"artifact": artifact, "manifest": public_manifest(manifest)})
        for source in assets:
            destination = output / source.name
            if destination.exists():
                _regular(destination, "release destination is not a regular file")
                require(sha256_file(destination) == sha256_file(source),
                        "refusing to overwrite a different release asset")
            else:
                shutil.copyfile(source, destination)
            identity = manifest["assets"][source.name]
            require(destination.stat().st_size == identity["bytes"]
                    and sha256_file(destination) == identity["sha256"],
                    "release asset changed after validation: " + source.name)
            checksum = output / (source.name + ".sha256")
            expected = sha256_file(destination) + "  " + source.name + "\n"
            if checksum.exists():
                _regular(checksum, "release checksum is not a regular file")
                require(checksum.read_text(encoding="utf-8") == expected,
                        "refusing to overwrite a different release checksum")
            else:
                checksum.write_text(expected, encoding="utf-8")
            emitted.extend((destination, checksum))
    summary = {"schema": "ex-agent-clients-release/v1", "version": version,
               "commit": commit, "clients": summaries}
    summary_path = output / ("EX-Agent-" + version + "-client-manifests.json")
    expected_summary = json.dumps(summary, ensure_ascii=False, indent=2) + "\n"
    if summary_path.exists():
        _regular(summary_path, "client summary is not a regular file")
        require(summary_path.read_text(encoding="utf-8") == expected_summary,
                "refusing to overwrite a different client summary")
    else:
        summary_path.write_text(expected_summary, encoding="utf-8")
    emitted.append(summary_path)
    return emitted
