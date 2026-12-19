"""Package native binaries with exact source identity and verified SHA-256 metadata."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import zipfile

from release_support import (
    BINARIES, EVIDENCE_PATH, PACKAGE_FILES, TARGETS, ReleaseError, archive_name,
    load_acceptance, require, require_release_identity, sha256_file, source_fingerprint, verify_archive,
)


def package_release(root: Path, target: str, binary_dir: Path, output: Path) -> Path:
    require(target in TARGETS, "unsupported package target")
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True, encoding="utf-8").strip()
    version = require_release_identity(root, commit)
    fingerprint = source_fingerprint(root)
    require(fingerprint == source_fingerprint(root, commit), "package sources differ from the committed sources")
    evidence = load_acceptance(root, required="-rc." not in version)
    output.mkdir(parents=True, exist_ok=True)
    name = f"ex-agent-{version}-{target}"
    suffix = ".exe" if "windows" in target else ""
    with tempfile.TemporaryDirectory(prefix="ex-agent-package-") as temporary:
        staging = Path(temporary) / name
        staging.mkdir()
        for binary in BINARIES:
            source = binary_dir / f"{binary}{suffix}"
            require(source.is_file() and not source.is_symlink() and source.stat().st_size > 0,
                    "missing or invalid built binary: " + source.name)
            shutil.copy2(source, staging / source.name)
        for relative in PACKAGE_FILES:
            destination = staging / relative
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(root / relative, destination)
        if evidence is not None:
            (staging / EVIDENCE_PATH).write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")
        files = {
            path.relative_to(staging).as_posix(): sha256_file(path)
            for path in sorted(staging.rglob("*")) if path.is_file()
        }
        manifest = {
            "version": version, "commit": commit, "target": target, "source_fingerprint": fingerprint,
            "api_version": 1, "worker_protocol": "ex-agent-worker/v1",
            "local_execution": "linux namespaces, openat2 and seccomp required" if "linux" in target else "unavailable; use a configured Linux remote worker",
            "live_provider_acceptance": evidence["status"] if evidence else "pending", "sha256": files,
        }
        (staging / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        archive = output / archive_name(version, target)
        if suffix:
            with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as package:
                for path in sorted(staging.rglob("*")):
                    if path.is_file():
                        package.write(path, path.relative_to(staging.parent).as_posix())
        else:
            with tarfile.open(archive, "w:gz") as package:
                package.add(staging, arcname=name)
        checksum = sha256_file(archive)
        (output / f"{archive.name}.sha256").write_text(f"{checksum}  {archive.name}\n", encoding="utf-8")
        verify_archive(archive, version=version, commit=commit, target=target, fingerprint=fingerprint, evidence=evidence)
        print(json.dumps({"file": archive.name, "bytes": archive.stat().st_size, "sha256": checksum, "commit": commit}))
        return archive


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=TARGETS)
    parser.add_argument("--binary-dir", default="target/release", type=Path)
    parser.add_argument("--output", default="dist", type=Path)
    args = parser.parse_args()
    package_release(Path(__file__).resolve().parents[1], args.target, args.binary_dir.resolve(), args.output.resolve())


if __name__ == "__main__":
    try:
        main()
    except (ReleaseError, OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from None
