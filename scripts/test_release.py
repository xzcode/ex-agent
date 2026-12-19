"""Release failure-path checks using real Git/archive files and a simulated GitHub CLI."""
from __future__ import annotations

from contextlib import redirect_stdout
import copy
import io
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import package_release
import publish_release
import release_support as support


class FakeGitHub:
    def __init__(self, root: Path, commit: str, assets: list[Path]):
        self.root, self.commit, self.assets = root, commit, assets
        self.tag = None
        self.release = None
        self.calls = []
        self.race_commit = None
        self.corrupt_download = False

    def metadata(self):
        return {"tag_name": "v1.0.0-rc.1", "draft": False, "prerelease": True,
                "assets": [{"name": path.name, "state": "uploaded", "size": path.stat().st_size}
                           for path in self.assets]}

    def __call__(self, root, *args):
        self.calls.append(args)
        value, code, error = {}, 0, ""
        if args[:3] == ("api", "--method", "POST"):
            self.tag = self.race_commit or self.commit
            code = 422 if self.race_commit else 0
        elif args[0] == "api" and "/git/ref/tags/" in args[1]:
            if self.tag is None:
                code, error = 1, "gh: Not Found (HTTP 404)"
            else:
                value = {"object": {"type": "commit", "sha": self.tag}}
        elif args[0] == "api" and "/releases/tags/" in args[1]:
            if self.release is None:
                code, error = 1, "gh: Not Found (HTTP 404)"
            else:
                value = self.release
        elif args[:2] == ("release", "create"):
            self.release = self.metadata()
        elif args[:2] == ("release", "download"):
            destination = Path(args[args.index("--dir") + 1])
            for path in self.assets:
                shutil.copyfile(path, destination / path.name)
            if self.corrupt_download:
                path = destination / self.assets[0].name
                data = bytearray(path.read_bytes())
                data[0] ^= 1
                path.write_bytes(data)
        else:
            raise AssertionError("unexpected GitHub command: " + repr(args))
        return subprocess.CompletedProcess(args, code, json.dumps(value), error)


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="ex-agent-release-tests-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.write("Cargo.toml", '[workspace]\nmembers = ["crates/agent-example"]\n[workspace.package]\nversion = "1.0.0-rc.1"\n')
        self.write("Cargo.lock", 'version = 4\n[[package]]\nname = "agent-example"\nversion = "1.0.0-rc.1"\n[[package]]\nname = "serde"\nversion = "1.0.0"\nsource = "registry+https://example.invalid/index"\n')
        self.write("crates/agent-example/Cargo.toml", '[package]\nname = "agent-example"\nversion.workspace = true\n')
        self.write("crates/agent-example/src/lib.rs", '// 中文 source\npub fn value() -> u8 { 1 }\n')
        self.write("rust-toolchain.toml", '[toolchain]\nchannel = "stable"\n')
        self.write("scripts/live_acceptance.py", '# live acceptance fixture\n')
        self.write("scripts/release_support.py", Path(support.__file__).read_text(encoding="utf-8"))
        for name in support.PACKAGE_FILES:
            self.write(name, "release documentation fixture\n")
        for binary in support.BINARIES:
            self.write("binaries/" + binary, "native binary fixture\n")
            self.write("binaries/" + binary + ".exe", "Windows binary fixture\n")
        self.git("init", "-q")
        self.git("config", "user.name", "Release tests")
        self.git("config", "user.email", "release-tests@example.invalid")
        self.git("add", ".")
        self.git("commit", "-qm", "release fixture")
        self.commit = self.git("rev-parse", "HEAD").strip()
        self.fingerprint = support.source_fingerprint(self.root)

    def write(self, name, value):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(value, encoding="utf-8")

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, text=True, encoding="utf-8", stderr=subprocess.DEVNULL)

    def package_all(self):
        with redirect_stdout(io.StringIO()):
            for target in support.TARGETS:
                package_release.package_release(self.root, target, self.root / "binaries", self.root / "dist")
        return sorted((self.root / "dist").iterdir())

    def evidence(self):
        return {"schema_version": 1, "status": "passed", "provider": "chat_completions", "model": "tested-model",
                "tested_commit": self.commit, "source_fingerprint": self.fingerprint,
                "cleanup_confirmed": True, "credentials_complete": True,
                "checks": {name: {"status": "passed", "model_requests": 2} for name in support.CHECKS}}

    def test_source_identity_only_normalizes_own_versions_and_line_endings(self):
        self.assertEqual(self.fingerprint, support.source_fingerprint(self.root, self.commit))
        for name in ("Cargo.toml", "Cargo.lock"):
            path = self.root / name
            path.write_text(path.read_text(encoding="utf-8").replace("1.0.0-rc.1", "1.0.0"), encoding="utf-8")
        source = self.root / "crates/agent-example/src/lib.rs"
        source.write_bytes(source.read_text(encoding="utf-8").replace("\n", "\r\n").encode("utf-8"))
        self.assertEqual(self.fingerprint, support.source_fingerprint(self.root))
        lock = self.root / "Cargo.lock"
        lock.write_text(lock.read_text(encoding="utf-8").replace('name = "serde"\nversion = "1.0.0"',
                                                               'name = "serde"\nversion = "1.0.1"'), encoding="utf-8")
        self.assertNotEqual(self.fingerprint, support.source_fingerprint(self.root))

    def test_live_gate_rejects_failed_checks_stale_sources_and_sanitizes(self):
        record = self.evidence()
        record["authorization"] = "must-not-be-published"
        self.assertNotIn("authorization", support.validate_acceptance(self.root, record, required=True))
        for change in ("failed_check", "no_calls", "no_commit", "unclean"):
            bad = copy.deepcopy(record)
            if change == "failed_check":
                bad["checks"]["office"]["status"] = "failed"
            elif change == "no_calls":
                bad["checks"]["basic"]["model_requests"] = 0
            elif change == "no_commit":
                del bad["tested_commit"]
            else:
                bad["cleanup_confirmed"] = False
            with self.subTest(change=change), self.assertRaises(support.ReleaseError):
                support.validate_acceptance(self.root, bad, required=True)
        self.write("crates/agent-example/src/lib.rs", "pub fn value() -> u8 { 2 }\n")
        with self.assertRaisesRegex(support.ReleaseError, "sources"):
            support.validate_acceptance(self.root, record, required=True)

    def test_all_five_formats_and_internal_integrity(self):
        self.assertEqual(len(self.package_all()), 10)
        target = support.TARGETS[-1]
        archive = self.root / "dist" / support.archive_name("1.0.0-rc.1", target)
        with zipfile.ZipFile(archive) as package:
            members = {item.filename: package.read(item) for item in package.infolist()}
        binary = next(name for name in members if name.endswith("/ex-agent.exe"))
        members[binary] = b"corrupt executable while retaining old per-file manifest"
        with zipfile.ZipFile(archive, "w") as package:
            for name, data in members.items():
                package.writestr(name, data)
        archive.with_name(archive.name + ".sha256").write_text(support.sha256_file(archive) + "  " + archive.name + "\n", encoding="utf-8")
        with self.assertRaisesRegex(support.ReleaseError, "per-file"):
            support.verify_archive(archive, version="1.0.0-rc.1", commit=self.commit, target=target,
                                   fingerprint=self.fingerprint, evidence=None)

    def test_current_candidate_evidence_cannot_inherit_historical_m30_pass(self):
        historical = self.evidence()
        self.write("docs/M30-LIVE-ACCEPTANCE.json", json.dumps(historical))
        with self.assertRaisesRegex(support.ReleaseError, "requires live-provider acceptance evidence"):
            support.load_acceptance(self.root, required=True)

        pending = {"schema_version": 1, "status": "pending", "checks": {}}
        self.write(support.EVIDENCE_PATH, json.dumps(pending))
        self.assertEqual(len(self.package_all()), 10)
        archive = self.root / "dist" / support.archive_name("1.0.0-rc.1", support.TARGETS[-1])
        with zipfile.ZipFile(archive) as package:
            prefix = "ex-agent-1.0.0-rc.1-" + support.TARGETS[-1] + "/"
            self.assertEqual(json.loads(package.read(prefix + "manifest.json"))["live_provider_acceptance"], "pending")
            self.assertEqual(json.loads(package.read(prefix + support.EVIDENCE_PATH)), pending)
            self.assertEqual(json.loads(package.read(prefix + "docs/M30-LIVE-ACCEPTANCE.json")), historical)

        for name in ("Cargo.toml", "Cargo.lock"):
            path = self.root / name
            self.write(name, path.read_text(encoding="utf-8").replace("1.0.0-rc.1", "1.0.0"))
        self.git("add", "Cargo.toml", "Cargo.lock")
        self.git("commit", "-qm", "explicit stable version fixture")
        with self.assertRaisesRegex(support.ReleaseError, "stable release requires a passed"):
            package_release.package_release(self.root, support.TARGETS[0], self.root / "binaries", self.root / "stable-dist")

        for name in ("Cargo.toml", "Cargo.lock"):
            path = self.root / name
            self.write(name, path.read_text(encoding="utf-8").replace('version = "1.0.0"', 'version = "1.0.0-rc.1"', 1))
        self.write(support.EVIDENCE_PATH, json.dumps(historical))
        self.write("crates/agent-example/src/lib.rs", "pub fn value() -> u8 { 2 }\n")
        self.git("add", "Cargo.toml", "Cargo.lock", "crates/agent-example/src/lib.rs")
        self.git("commit", "-qm", "new candidate implementation")
        with self.assertRaisesRegex(support.ReleaseError, "tested and current sources"):
            package_release.package_release(self.root, support.TARGETS[0], self.root / "binaries", self.root / "stale-rc-dist")

    def test_dirty_release_version_and_nonhead_publication_rejected(self):
        original = (self.root / "Cargo.toml").read_text(encoding="utf-8")
        self.write("Cargo.toml", original.replace("1.0.0-rc.1", "1.0.0-rc.2"))
        with self.assertRaisesRegex(support.ReleaseError, "committed version"):
            package_release.package_release(self.root, support.TARGETS[0],
                                            self.root / "binaries", self.root / "dist")
        with patch.object(publish_release, "gh") as command:
            with self.assertRaisesRegex(support.ReleaseError, "committed version"):
                publish_release.publish_release(self.root, "example/repository", self.commit)
            command.assert_not_called()
        self.write("Cargo.toml", original)
        with patch.object(publish_release, "gh") as command:
            with self.assertRaisesRegex(support.ReleaseError, "checkout HEAD"):
                publish_release.publish_release(self.root, "example/repository", "f" * 40)
            command.assert_not_called()

    def test_missing_and_bad_assets_stop_before_any_github_mutation(self):
        assets = self.package_all()
        checksum = next(path for path in assets if path.name.endswith(".sha256"))
        original = checksum.read_bytes()
        for missing in (True, False):
            if missing:
                checksum.unlink()
            else:
                checksum.write_bytes(b"0" * 64 + original[64:])
            with self.subTest(missing=missing), patch.object(publish_release, "gh") as command:
                with self.assertRaises((OSError, support.ReleaseError)):
                    publish_release.publish_release(self.root, "example/repository", self.commit)
                command.assert_not_called()
            checksum.write_bytes(original)

    def test_new_and_existing_release_verify_all_remote_bytes(self):
        github = FakeGitHub(self.root, self.commit, self.package_all())
        with patch.object(publish_release, "gh", github), redirect_stdout(io.StringIO()):
            publish_release.publish_release(self.root, "example/repository", self.commit)
            publish_release.publish_release(self.root, "example/repository", self.commit)
        creates = [args for args in github.calls if args[:2] == ("release", "create")]
        self.assertEqual(len(creates), 1)
        self.assertIn("--verify-tag", creates[0])
        self.assertEqual(creates[0][creates[0].index("--notes-file") + 1], "docs/RELEASE-NOTES.md")
        self.assertIn("--prerelease", creates[0])
        self.assertIn("--latest=false", creates[0])
        self.assertEqual(sum(args[:2] == ("release", "download") for args in github.calls), 2)
        github.corrupt_download = True
        with patch.object(publish_release, "gh", github), self.assertRaisesRegex(support.ReleaseError, "checksum"):
            publish_release.publish_release(self.root, "example/repository", self.commit)

    def test_draft_missing_remote_assets_and_tag_race_fail_closed(self):
        assets = self.package_all()
        for failure in ("draft", "missing_asset", "wrong_tag", "tag_race"):
            github = FakeGitHub(self.root, self.commit, assets)
            github.tag = self.commit
            github.release = github.metadata()
            if failure == "draft":
                github.release["draft"] = True
            elif failure == "missing_asset":
                github.release["assets"].pop()
            elif failure == "wrong_tag":
                github.tag = "f" * 40
            else:
                github.tag = None
                github.race_commit = "f" * 40
            with self.subTest(failure=failure), patch.object(publish_release, "gh", github):
                with self.assertRaises(support.ReleaseError):
                    publish_release.publish_release(self.root, "example/repository", self.commit)
                self.assertFalse(any(args[:2] == ("release", "create") for args in github.calls))


if __name__ == "__main__":
    unittest.main()
