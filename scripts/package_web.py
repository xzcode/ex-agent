"""Package the standalone Web client only after same-source real browser acceptance."""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import shutil
import struct
from pathlib import Path
import subprocess
import zipfile

from release_support import WEB_FILES, json_loads, require, require_release_identity, sha256_file

REQUIRED_BROWSER_CASES = {
    "login-and-host-boundaries", "create-run-and-transcript", "two-device-session-sync",
    "metadata-and-archive", "exact-action-approval", "lost-response-receipt",
    "mobile-and-keyboard-layout", "pagination-and-stale-modal",
    "draft-first-and-context", "pinned-session-navigation", "current-run-results",
    "environment-group-navigation", "current-run-changes",
    "conversation-reading-and-find", "tool-output-and-prompt-reuse",
    "composer-action-navigation",
    "composer-preferences-and-draft-safety", "settings-and-shortcut-discovery",
    "reading-preferences-and-layout", "parallel-task-center", "model-context-usage", "tool-capability-center", "adaptive-navigation",
}


def package_web(root: Path, evidence: Path, output: Path) -> Path:
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()
    version = require_release_identity(root, commit)
    require(evidence.is_file() and not evidence.is_symlink(), "browser acceptance report is missing")
    report = json_loads(evidence.read_bytes())
    require(report.get("schema") == "ex-agent-web-acceptance/v1"
            and report.get("commit") == commit and report.get("version") == version
            and report.get("result") == "passed"
            and report.get("dirty") is False and report.get("real_service") is True,
            "browser acceptance does not match package source or has not passed")
    cases = report.get("cases")
    require(isinstance(cases, list) and all(isinstance(c, dict) and c.get("result") == "passed" for c in cases),
            "browser acceptance has incomplete cases")
    require(REQUIRED_BROWSER_CASES <= {c.get("name") for c in cases},
            "browser acceptance is missing a required task flow")
    files = list(WEB_FILES) + ["docs/CLIENTS.md", "docs/api.md"]
    git_check = subprocess.run(["git", "diff", "--quiet", "HEAD", "--", "Cargo.toml", *files], cwd=root)
    require(git_check.returncode == 0, "Web package inputs changed after commit")
    for name in files:
        path = root / name
        require(path.is_file() and not path.is_symlink(), "missing or linked Web package input: " + name)
    output.mkdir(parents=True, exist_ok=True)
    archive = output / ("EX-Agent-" + version + "-web.zip")
    internal = {
        "schema": "ex-agent-web-content/v1", "version": version, "commit": commit,
        "files": {name: {"bytes": (root / name).stat().st_size, "sha256": sha256_file(root / name)}
                  for name in files},
    }
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as package:
        for name in files:
            package.write(root / name, name)
        package.writestr("manifest.json", json.dumps(internal, indent=2) + "\n")
    # Check archive contents before emitting a successful artifact manifest.
    with zipfile.ZipFile(archive) as package:
        require(set(package.namelist()) == set(files) | {"manifest.json"}, "Web ZIP contents differ")
        require(package.testzip() is None, "Web ZIP failed its CRC check")
        for name in files:
            require(hashlib.sha256(package.read(name)).hexdigest() == internal["files"][name]["sha256"],
                    "Web ZIP content checksum differs")
    screenshots = report.get("screenshots")
    require(isinstance(screenshots, list) and 1 <= len(screenshots) <= 12,
            "actual browser screenshots are missing or excessive")
    assets = {archive.name: {"bytes": archive.stat().st_size, "sha256": sha256_file(archive)}}
    for capture in screenshots:
        require(isinstance(capture, dict), "invalid browser screenshot metadata")
        relative = capture.get("path")
        require(isinstance(relative, str)
                and re.fullmatch(r"screenshots/[A-Za-z0-9][A-Za-z0-9._-]{0,119}\.png", relative),
                "invalid browser screenshot path")
        source = evidence.parent / relative
        require(source.is_file() and not source.is_symlink()
                and source.parent.resolve() == (evidence.parent / "screenshots").resolve(),
                "browser screenshot is missing or linked")
        size = source.stat().st_size
        require(type(capture.get("bytes")) is int and size == capture["bytes"] and 24 <= size <= 16_777_216
                and sha256_file(source) == capture.get("sha256"),
                "browser screenshot identity differs")
        with source.open("rb") as picture:
            header = picture.read(24)
        require(header[:8] == b"\x89PNG\r\n\x1a\n" and header[12:16] == b"IHDR",
                "browser screenshot is not a PNG")
        width, height = struct.unpack(">II", header[16:24])
        require(width == capture.get("width") and height == capture.get("height")
                and 200 <= width <= 8192 and 200 <= height <= 16384,
                "browser screenshot dimensions differ")
        name = "EX-Agent-" + version + "-web-" + source.name
        require(name not in assets, "duplicate screenshot asset name")
        destination = output / name
        shutil.copyfile(source, destination)
        require(destination.stat().st_size == size and sha256_file(destination) == capture["sha256"],
                "browser screenshot changed during staging")
        assets[name] = {"bytes": size, "sha256": capture["sha256"]}
    manifest = {
        "schema": "ex-agent-web/v1", "kind": "web", "version": version, "commit": commit, "target": "web",
        "assets": assets,
        "verification": {"package": "passed", "smoke": "passed", "browser_cases": len(cases),
                         "real_service": True, "live_provider": report.get("live_provider", "not_run")},
        "deployment": "requires the matching EX Agent service and host configuration",
    }
    (output / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    (output / (archive.name + ".sha256")).write_text(sha256_file(archive) + "  " + archive.name + "\n")
    print(json.dumps({"file": archive.name, "commit": commit, "sha256": sha256_file(archive)}))
    return archive


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--evidence", type=Path, default=Path("target/web-acceptance/report.json"))
    parser.add_argument("--output", type=Path, default=Path("dist/web"))
    args = parser.parse_args()
    package_web(Path(__file__).resolve().parents[1], args.evidence.resolve(), args.output.resolve())
