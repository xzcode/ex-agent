"""Publish complete exact-commit releases; never overwrite a tag or release asset."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

from release_support import (
    COMMIT_SHA, TARGETS, ReleaseError, archive_name, json_loads, load_acceptance,
    require, require_release_identity, sha256_file, source_fingerprint, verify_archive,
)


def gh(root: Path, *args):
    return subprocess.run(["gh", *args], cwd=root, capture_output=True, text=True, encoding="utf-8")


def api(root: Path, path: str, *, missing_ok: bool = False):
    result = gh(root, "api", path)
    if result.returncode:
        if missing_ok and re.search(r"\(HTTP 404\)", result.stderr):
            return None
        raise ReleaseError("cannot verify GitHub release metadata")
    value = json_loads(result.stdout)
    require(isinstance(value, dict), "invalid GitHub API response")
    return value


def tag_commit(root: Path, repo: str, tag: str, *, missing_ok: bool = False) -> str | None:
    reference = api(root, f"repos/{repo}/git/ref/tags/{tag}", missing_ok=missing_ok)
    if reference is None:
        return None
    tagged = reference.get("object", {})
    for _ in range(8):
        if tagged.get("type") == "commit":
            value = tagged.get("sha")
            require(isinstance(value, str) and COMMIT_SHA.fullmatch(value) is not None, "invalid release tag commit")
            return value
        require(tagged.get("type") == "tag" and isinstance(tagged.get("sha"), str)
                and COMMIT_SHA.fullmatch(tagged["sha"]) is not None, "version tag does not resolve to a commit")
        tagged = api(root, f"repos/{repo}/git/tags/{tagged['sha']}").get("object", {})
    raise ReleaseError("release tag indirection exceeds the verification bound")


def ensure_tag(root: Path, repo: str, tag: str, commit: str) -> None:
    existing = tag_commit(root, repo, tag, missing_ok=True)
    if existing is None:
        # Git refs creation is non-overwriting. Even a failed/uncertain POST is
        # followed by an authoritative read; a competing commit never wins here.
        gh(root, "api", "--method", "POST", f"repos/{repo}/git/refs",
           "--raw-field", "ref=refs/tags/" + tag, "--raw-field", "sha=" + commit)
    require(tag_commit(root, repo, tag) == commit,
            "version tag points to another commit; choose a new version")


def verify_remote_release(root: Path, repo: str, tag: str, commit: str, prerelease: bool,
                          assets: list[Path], release: dict) -> None:
    require(release.get("tag_name") == tag and release.get("draft") is False,
            "existing release is missing or still a draft; publication is incomplete")
    require(release.get("prerelease") is prerelease, "existing release has the wrong stable/prerelease status")
    remote_assets = release.get("assets")
    require(isinstance(remote_assets, list), "remote release assets are missing")
    expected = {path.name: path for path in assets}
    require(len(remote_assets) == len(expected) and all(isinstance(asset, dict) for asset in remote_assets),
            "remote release asset set is incomplete")
    require({asset.get("name") for asset in remote_assets} == set(expected), "remote release asset names do not match")
    for asset in remote_assets:
        require(asset.get("state") == "uploaded" and asset.get("size") == expected[asset["name"]].stat().st_size,
                "remote release asset is incomplete or has different bytes")
    with tempfile.TemporaryDirectory(prefix="ex-agent-verify-release-") as temporary:
        result = gh(root, "release", "download", tag, "--repo", repo, "--dir", temporary, "--pattern", "*")
        require(result.returncode == 0, "cannot download and verify the existing release assets")
        downloaded = Path(temporary)
        require({path.name for path in downloaded.iterdir()} == set(expected), "downloaded release assets are incomplete")
        for name, original in expected.items():
            candidate = downloaded / name
            require(candidate.is_file() and not candidate.is_symlink()
                    and sha256_file(candidate) == sha256_file(original), "remote release asset checksum differs: " + name)
    require(tag_commit(root, repo, tag) == commit, "release tag changed during publication verification")


def publish_release(root: Path, repo: str, commit: str) -> None:
    require(COMMIT_SHA.fullmatch(commit) is not None, "publication requires a full Git commit ID")
    require(re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo) is not None, "invalid GitHub repository")
    version = require_release_identity(root, commit)
    tag = "v" + version
    prerelease = "-rc." in version
    fingerprint = source_fingerprint(root)
    require(fingerprint == source_fingerprint(root, commit), "checkout sources do not match the publication commit")
    evidence = load_acceptance(root, required=not prerelease)
    assets = []
    for target in TARGETS:
        archive = root / "dist" / archive_name(version, target)
        assets.extend(verify_archive(archive, version=version, commit=commit, target=target,
                                     fingerprint=fingerprint, evidence=evidence))
    # Independent clients are mandatory for the 1.1 product line. Validate all
    # targets before creating a tag or making any externally visible change.
    from client_release import clients_required, collect_client_assets
    if clients_required(version):
        assets.extend(collect_client_assets(root, version=version, commit=commit))
    ensure_tag(root, repo, tag, commit)
    release = api(root, f"repos/{repo}/releases/tags/{tag}", missing_ok=True)
    retained = release is not None
    if release is None:
        command = ["release", "create", tag, "--repo", repo, "--verify-tag",
                   "--title", f"EX Agent {version}", "--notes-file", "docs/RELEASE-NOTES.md"]
        if prerelease:
            command.extend(["--prerelease", "--latest=false"])
        command.extend(str(path) for path in assets)
        result = gh(root, *command)
        require(result.returncode == 0, "release creation did not complete; retained any remote draft for inspection")
        release = api(root, f"repos/{repo}/releases/tags/{tag}")
    verify_remote_release(root, repo, tag, commit, prerelease, assets, release)
    print(json.dumps({"tag": tag, "commit": commit, "verified_assets": len(assets),
                      "result": "retained_verified_release" if retained else "published_verified_release"}))


if __name__ == "__main__":
    try:
        publish_release(Path(__file__).resolve().parents[1], os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_SHA"])
    except (ReleaseError, OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from None
