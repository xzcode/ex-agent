"""Shared, credential-free release evidence and source identity checks (Python 3.11+)."""
from __future__ import annotations

import hashlib
import io
import json
from pathlib import Path, PurePosixPath
import re
import stat
import subprocess
import tarfile
import tomllib
import zipfile


TARGETS = (
    "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "x86_64-apple-darwin",
    "aarch64-apple-darwin", "x86_64-pc-windows-msvc",
)
BINARIES = ("ex-agent", "ex-agent-service", "ex-agent-worker")
WEB_FILES = (
    "apps/web/index.html", "apps/web/app.js", "apps/web/domain.js",
    "apps/web/markdown.js", "apps/web/i18n.js", "apps/web/styles.css",
    "apps/web/icon.svg",
)
PACKAGE_FILES = (
    "README.md", "README.zh-CN.md", "config.example.toml", "service.example.toml", "worker.example.json",
    "docs/ENGINE_GUIDE.md", "docs/api.md", "docs/workers.md", "docs/scheduler.md",
    "docs/RELEASE.md", "docs/RELEASE-NOTES.md", "docs/CLI-UX-VERIFICATION.md",
    "docs/M26-M30-ACCEPTANCE.md", "docs/M30-RELEASE-NOTES.md", "docs/M30-LIVE-ACCEPTANCE.json",
    "docs/CLIENTS.md", "docs/CLIENT-QUICKSTART.md", "docs/clients-native.md", "docs/M31-M38-PLAN.md", "docs/M31-M38-ACCEPTANCE.md",
    "docs/screenshots/manifest.json", "docs/screenshots/ex-agent-desktop-conversation-zh-dark.png",
    "docs/screenshots/ex-agent-mobile-conversation-zh-light.png", "docs/screenshots/ex-agent-mobile-approval-zh-light.png",
) + WEB_FILES
EVIDENCE_PATH = "docs/LIVE-ACCEPTANCE.json"
CHECKS = ("basic", "coding", "office")
SOURCE_FILES = ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "scripts/live_acceptance.py", "scripts/release_support.py") + WEB_FILES
HEX_SHA = re.compile(r"[0-9a-f]{64}")
COMMIT_SHA = re.compile(r"[0-9a-f]{40}(?:[0-9a-f]{24})?")
NORMALIZED_VERSION = "<workspace-release-version>"


class ReleaseError(ValueError):
    """An incomplete, inconsistent or unverifiable release must stop publication."""


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ReleaseError(message)


def json_loads(data: str | bytes):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            require(key not in result, "duplicate JSON field")
            result[key] = value
        return result
    return json.loads(data, object_pairs_hook=unique)


def canonical_json(value) -> bytes:
    return json.dumps(value, ensure_ascii=True, sort_keys=True, separators=(",", ":")).encode("utf-8")


def sha256_file(path: Path) -> str:
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def version_at(root: Path) -> str:
    version = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    require(isinstance(version, str) and re.fullmatch(r"\d+\.\d+\.\d+(?:-rc\.\d+)?", version) is not None,
            "version must be an explicit stable or release-candidate version")
    return version


def require_release_identity(root: Path, commit: str) -> str:
    """Bind release naming to HEAD separately from version-normalized live evidence."""
    require(COMMIT_SHA.fullmatch(commit) is not None, "release source requires a full commit ID")
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()
    require(head == commit, "checkout HEAD differs from the publication commit")
    committed = subprocess.check_output(["git", "show", commit + ":Cargo.toml"],
                                       cwd=root, text=True, encoding="utf-8")
    version = version_at(root)
    require(tomllib.loads(committed)["workspace"]["package"]["version"] == version,
            "release version differs from the committed version")
    return version


def selected_source(path: str) -> bool:
    relative = PurePosixPath(path)
    return path in SOURCE_FILES or (path.startswith("crates/")
                                   and (relative.suffix == ".rs" or relative.name == "Cargo.toml"))


def source_snapshot(root: Path, commit: str | None = None) -> dict[str, bytes]:
    if commit is None:
        paths = [root / name for name in SOURCE_FILES]
        paths.extend(path for path in (root / "crates").rglob("*")
                     if selected_source(path.relative_to(root).as_posix()))
        result = {}
        for path in paths:
            require(path.is_file() and not path.is_symlink(), "source fingerprint requires regular source files")
            result[path.relative_to(root).as_posix()] = path.read_bytes()
    else:
        require(COMMIT_SHA.fullmatch(commit) is not None, "tested commit must be a full hexadecimal commit ID")
        object_type = subprocess.run(["git", "cat-file", "-t", commit], cwd=root, capture_output=True)
        require(object_type.returncode == 0 and object_type.stdout.strip() == b"commit",
                "tested commit is unavailable or is not a Git commit; fetch its Git history")
        process = subprocess.run(
            ["git", "archive", "--format=tar", commit, "--", "crates", *SOURCE_FILES],
            cwd=root, capture_output=True,
        )
        require(process.returncode == 0, "tested commit source is unavailable; fetch its Git history")
        result = {}
        with tarfile.open(fileobj=io.BytesIO(process.stdout), mode="r:") as archive:
            for member in archive:
                if selected_source(member.name):
                    require(member.isfile(), "tested commit contains a non-regular source file")
                    result[member.name] = archive.extractfile(member).read()
    require(all(name in result for name in SOURCE_FILES), "required source is missing from fingerprint")
    require(any(name.endswith(".rs") for name in result), "Rust source is missing from fingerprint")
    return result


def source_fingerprint(root: Path, commit: str | None = None) -> str:
    """Hash execution sources; ignore only this workspace's package release versions.

    A historical commit is read without checkout. Rust/Python text uses UTF-8 and
    LF so native Windows checkout conversion cannot change the identity. Cargo
    TOML uses canonical parsed values; dependency versions remain significant.
    """
    snapshot = source_snapshot(Path(root).resolve(), commit)
    documents = {
        name: tomllib.loads(data.decode("utf-8")) for name, data in snapshot.items()
        if name.endswith("Cargo.toml") or name == "Cargo.lock"
    }
    workspace = documents["Cargo.toml"]["workspace"]
    release_version = workspace["package"]["version"]
    members = workspace["members"]
    excluded = workspace.get("exclude", [])
    own_versions = {}
    for name, document in documents.items():
        if name == "Cargo.lock" or "package" not in document:
            continue
        directory = PurePosixPath(name).parent.as_posix()
        is_member = any(directory == pattern or PurePosixPath(directory).match(pattern) for pattern in members)
        is_member = is_member and not any(PurePosixPath(directory).match(pattern) for pattern in excluded)
        if not is_member:
            continue
        package = document["package"]
        declared_version = package["version"]
        inherited = isinstance(declared_version, dict) and declared_version.get("workspace") is True
        actual_version = release_version if inherited else declared_version
        require(isinstance(actual_version, str), "invalid workspace package version")
        own_versions[package["name"]] = actual_version
        if not inherited:
            package["version"] = NORMALIZED_VERSION
    require(bool(own_versions), "workspace members are missing from source fingerprint")
    workspace["package"]["version"] = NORMALIZED_VERSION
    for package in documents["Cargo.lock"].get("package", []):
        if "source" not in package and package.get("version") == own_versions.get(package.get("name")):
            package["version"] = NORMALIZED_VERSION
        for index, dependency in enumerate(package.get("dependencies", [])):
            parts = dependency.split(" ")
            if len(parts) == 2 and own_versions.get(parts[0]) == parts[1]:
                package["dependencies"][index] = parts[0] + " " + NORMALIZED_VERSION
    digest = hashlib.sha256(b"ex-agent-release-source-v1\0")
    for name in sorted(snapshot):
        data = canonical_json(documents[name]) if name in documents else snapshot[name].decode("utf-8").replace("\r\n", "\n").encode("utf-8")
        digest.update(name.encode("utf-8") + b"\0")
        digest.update(len(data).to_bytes(8, "big"))
        digest.update(data)
    return digest.hexdigest()


def sanitize_acceptance(record: dict) -> dict:
    """Only fixed, non-secret evidence fields may enter public release archives."""
    require(isinstance(record, dict) and record.get("schema_version") == 1, "unsupported live evidence schema")
    status = record.get("status")
    require(status in {"passed", "failed", "blocked", "prepared", "pending"}, "invalid live evidence status")
    result = {"schema_version": 1, "status": status, "checks": {}}
    for key, pattern in (("tested_commit", COMMIT_SHA), ("source_fingerprint", HEX_SHA),
                         ("service_binary_sha256", HEX_SHA)):
        if key in record:
            require(isinstance(record[key], str) and pattern.fullmatch(record[key]) is not None,
                    "invalid live evidence identity")
            result[key] = record[key]
    if "provider" in record:
        require(record["provider"] in {"chat_completions", "openai_responses", "anthropic", "gemini"},
                "invalid live evidence provider")
        result["provider"] = record["provider"]
    if "model" in record:
        model = record["model"]
        require(isinstance(model, str) and 0 < len(model) <= 256 and all(32 <= ord(c) < 127 for c in model),
                "invalid live evidence model ID")
        result["model"] = model
    for key in ("cleanup_confirmed", "credentials_complete"):
        if key in record:
            require(type(record[key]) is bool, "invalid live evidence confirmation")
            result[key] = record[key]
    checks = record.get("checks", {})
    require(isinstance(checks, dict) and set(checks) <= set(CHECKS), "invalid live evidence checks")
    for name, check in checks.items():
        require(isinstance(check, dict) and check.get("status") in {"passed", "failed"}, "invalid live check status")
        clean = {"status": check["status"]}
        for key in ("model_requests", "tool_calls", "tool_results", "approvals", "independent_total"):
            if key in check:
                require(type(check[key]) is int and check[key] >= 0, "invalid live evidence count")
                clean[key] = check[key]
        for key in ("model_read_tool_feedback", "test_failed_before_fix", "test_passed_after_fix", "test_file_unchanged"):
            if key in check:
                require(type(check[key]) is bool, "invalid live test result")
                clean[key] = check[key]
        if "isolation_backend" in check:
            require(check["isolation_backend"] == "linux-namespaces-chroot-seccomp-v1", "invalid live isolation backend")
            clean["isolation_backend"] = check["isolation_backend"]
        if "artifacts" in check:
            artifacts = check["artifacts"]
            require(isinstance(artifacts, dict) and set(artifacts) <= {"calc.py", "test_calc.py", "report.md", "sales.csv"},
                    "invalid live evidence artifact names")
            clean["artifacts"] = {}
            for artifact, value in artifacts.items():
                require(isinstance(value, dict) and isinstance(value.get("sha256"), str)
                        and HEX_SHA.fullmatch(value["sha256"]) is not None
                        and type(value.get("bytes")) is int and value["bytes"] >= 0,
                        "invalid live evidence artifact")
                clean["artifacts"][artifact] = {"sha256": value["sha256"], "bytes": value["bytes"]}
        result["checks"][name] = clean
    return result


def validate_acceptance(root: Path, record: dict, *, required: bool) -> dict:
    clean = sanitize_acceptance(record)
    if required or clean["status"] == "passed":
        require(clean["status"] == "passed" and bool(clean.get("provider")) and bool(clean.get("model")),
                "stable release requires a passed live provider/model acceptance")
        require(clean.get("cleanup_confirmed") is True and clean.get("credentials_complete") is True,
                "live acceptance requires credentials and confirmed cleanup")
        require(set(clean["checks"]) == set(CHECKS) and all(
            clean["checks"][name]["status"] == "passed" and clean["checks"][name].get("model_requests", 0) > 0
            for name in CHECKS), "live acceptance requires passed basic, coding and office checks")
        require("tested_commit" in clean and "source_fingerprint" in clean,
                "live acceptance must identify the tested commit and source fingerprint")
        require(source_fingerprint(root, clean["tested_commit"]) == clean["source_fingerprint"]
                == source_fingerprint(root), "live acceptance does not match the tested and current sources")
    return clean


def load_acceptance(root: Path, *, required: bool) -> dict | None:
    path = root / EVIDENCE_PATH
    if not path.is_file():
        require(not required, "stable release requires live-provider acceptance evidence")
        return None
    require(not path.is_symlink() and path.stat().st_size <= 65_536, "invalid live acceptance evidence file")
    return validate_acceptance(root, json_loads(path.read_text(encoding="utf-8")), required=required)


def archive_name(version: str, target: str) -> str:
    return f"ex-agent-{version}-{target}" + (".zip" if "windows" in target else ".tar.gz")


def verify_archive(archive: Path, *, version: str, commit: str, target: str,
                   fingerprint: str, evidence: dict | None) -> tuple[Path, Path]:
    """Verify the full archive without extracting untrusted member paths."""
    require(target in TARGETS and archive.name == archive_name(version, target), "unexpected archive name")
    checksum_file = archive.with_name(archive.name + ".sha256")
    expected_checksum = checksum_file.read_text(encoding="utf-8")
    require(re.fullmatch(r"[0-9a-f]{64}  " + re.escape(archive.name) + r"\n?", expected_checksum) is not None,
            "invalid checksum file")
    require(sha256_file(archive) == expected_checksum[:64], "archive checksum mismatch: " + archive.name)
    prefix = f"ex-agent-{version}-{target}/"
    hashes = {}
    metadata = {}
    seen = set()

    def member(name: str, directory: bool, size: int, open_member):
        require(name not in seen, "duplicate archive member")
        seen.add(name)
        if directory and name.rstrip("/") == prefix[:-1]:
            return
        require(name.startswith(prefix), "archive member escapes its package directory")
        relative = name[len(prefix):].rstrip("/")
        require(relative and "\\" not in relative and not PurePosixPath(relative).is_absolute()
                and all(part not in {"", ".", ".."} for part in relative.split("/")), "invalid archive member path")
        if directory:
            return
        with open_member() as handle:
            if relative in {"manifest.json", EVIDENCE_PATH}:
                require(size <= 65_536, "archive metadata is too large")
                data = handle.read()
                metadata[relative] = json_loads(data)
                hashes[relative] = hashlib.sha256(data).hexdigest()
            else:
                hashes[relative] = hashlib.file_digest(handle, "sha256").hexdigest()

    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as package:
            for item in package.infolist():
                mode = stat.S_IFMT(item.external_attr >> 16)
                require(item.is_dir() or mode in {0, stat.S_IFREG}, "archive contains a non-regular file")
                member(item.filename, item.is_dir(), item.file_size, lambda item=item: package.open(item))
    else:
        with tarfile.open(archive, "r:gz") as package:
            for item in package:
                require(item.isdir() or item.isfile(), "archive contains a non-regular file")
                member(item.name, item.isdir(), item.size, lambda item=item: package.extractfile(item))
    manifest = metadata.get("manifest.json")
    require(isinstance(manifest, dict), "archive manifest is missing")
    require((manifest.get("version"), manifest.get("commit"), manifest.get("target"), manifest.get("source_fingerprint"))
            == (version, commit, target, fingerprint), "archive version, commit, target or source does not match")
    suffix = ".exe" if "windows" in target else ""
    required_files = set(PACKAGE_FILES) | {binary + suffix for binary in BINARIES}
    if evidence is not None:
        required_files.add(EVIDENCE_PATH)
        require(metadata.get(EVIDENCE_PATH) == evidence, "archive live acceptance evidence does not match")
    require(set(hashes) == required_files | {"manifest.json"}, "archive required files are missing or unexpected")
    hashes.pop("manifest.json")
    require(manifest.get("sha256") == hashes, "archive per-file checksum mismatch")
    require(manifest.get("api_version") == 1 and manifest.get("worker_protocol") == "ex-agent-worker/v1",
            "archive protocol metadata is invalid")
    require(manifest.get("live_provider_acceptance") == (evidence["status"] if evidence else "pending"),
            "archive live acceptance status is invalid")
    return archive, checksum_file
