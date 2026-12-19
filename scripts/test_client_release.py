"""Release checks using synthetic package bytes; no native execution is simulated as acceptance."""
from __future__ import annotations
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

from client_release import CLIENTS, clients_required, collect_client_assets
from release_support import ReleaseError

VERSION = "1.1.0-rc.1"
COMMIT = "a" * 40

def identity(data: bytes) -> dict:
    return {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}

class ClientReleaseTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="ex-agent-client-release-test-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.inputs = self.root / "downloaded"
        self.inputs.mkdir()
        for kind, target, artifact in CLIENTS:
            directory = self.inputs / artifact
            directory.mkdir()
            if kind in {"android", "ios"}:
                payload = directory / ("EX-Agent-" + kind + ".zip")
                nested = {"LICENSE": b"synthetic license test fixture\n",
                          "NOTICE": b"synthetic notice test fixture\n"}
                if kind == "android":
                    nested["app-debug.apk"] = b"synthetic APK fixture"
                else:
                    nested["ios-simulator.zip"] = b"synthetic simulator fixture"
                    nested["ios-device-unsigned.xcarchive.zip"] = b"synthetic device fixture"
                inner = {"schema": "ex-agent-native/v1", "kind": kind, "target": target,
                         "version": VERSION, "commit": COMMIT,
                         "assets": {name: identity(data) for name, data in nested.items()}}
                with zipfile.ZipFile(payload, "w", zipfile.ZIP_DEFLATED) as package:
                    for name, data in nested.items():
                        package.writestr(name, data)
                    package.writestr("package-manifest.json", json.dumps(inner))
            else:
                suffix = ".zip" if kind == "web" else (
                    ".exe" if "windows" in target else ".dmg" if "darwin" in target else ".deb")
                payload = directory / ("EX-Agent-" + target + suffix)
                payload.write_bytes(("synthetic installer: " + target).encode())
            manifest = {
                "schema": "ex-agent-web/v1" if kind == "web" else "ex-agent-native/v1",
                "kind": kind, "target": target, "version": VERSION, "commit": COMMIT,
                "assets": {payload.name: identity(payload.read_bytes())},
                "verification": {"package": "passed", "smoke": "passed",
                                 "authenticated_native_task": "passed", "real_service": True,
                                 **({"conversation_export": "passed"} if kind == "desktop" else {})},
                "signing": {"development": True},
            }
            (directory / "manifest.json").write_text(json.dumps(manifest))

    def manifest(self, artifact: str):
        path = self.inputs / artifact / "manifest.json"
        return path, json.loads(path.read_text())

    def collect(self):
        return collect_client_assets(self.root, version=VERSION, commit=COMMIT)

    def test_complete_collection_and_identical_retry(self):
        outputs = self.collect()
        self.assertEqual(len(outputs), 15)
        self.assertEqual({p.name for p in outputs}, {p.name for p in self.collect()})
        self.assertTrue(all(p.is_file() for p in outputs))

    def test_missing_platform_prevents_any_staging(self):
        (self.inputs / "ex-agent-mobile-ios" / "manifest.json").unlink()
        with self.assertRaisesRegex(ReleaseError, "missing client manifest"):
            self.collect()
        self.assertFalse((self.root / "dist").exists())

    def test_wrong_source_rejected(self):
        path, value = self.manifest("ex-agent-web-client")
        value["commit"] = "b" * 40
        path.write_text(json.dumps(value))
        with self.assertRaisesRegex(ReleaseError, "source differs"):
            self.collect()

    def test_unrun_native_smoke_rejected(self):
        path, value = self.manifest("ex-agent-mobile-android")
        value["verification"]["smoke"] = "not_run"
        path.write_text(json.dumps(value))
        with self.assertRaisesRegex(ReleaseError, "smoke gate"):
            self.collect()

    def test_unrun_authenticated_native_task_rejected(self):
        for artifact in ("ex-agent-mobile-android", "ex-agent-mobile-ios",
                         "ex-agent-desktop-x86_64-unknown-linux-gnu"):
            path, value = self.manifest(artifact)
            value["verification"]["authenticated_native_task"] = "NOT_RUN"
            path.write_text(json.dumps(value))
            with self.subTest(artifact=artifact), self.assertRaisesRegex(ReleaseError, "authenticated native task"):
                self.collect()
            value["verification"]["authenticated_native_task"] = "passed"
            path.write_text(json.dumps(value))
        self.assertFalse((self.root / "dist").exists())

    def test_fixture_only_service_status_rejected(self):
        for artifact in ("ex-agent-mobile-android", "ex-agent-mobile-ios", "ex-agent-web-client"):
            path, value = self.manifest(artifact)
            value["verification"]["real_service"] = False
            path.write_text(json.dumps(value))
            with self.subTest(artifact=artifact), self.assertRaisesRegex(ReleaseError, "real service acceptance"):
                self.collect()
            value["verification"]["real_service"] = True
            path.write_text(json.dumps(value))
        self.assertFalse((self.root / "dist").exists())

    def test_incomplete_desktop_export_prevents_any_staging(self):
        for _, target, artifact in (client for client in CLIENTS if client[0] == "desktop"):
            path, value = self.manifest(artifact)
            for status in (None, "failed", "NOT_RUN"):
                value["verification"]["conversation_export"] = status
                path.write_text(json.dumps(value))
                with self.subTest(target=target, status=status), self.assertRaisesRegex(ReleaseError, "conversation export"):
                    self.collect()
            value["verification"]["conversation_export"] = "passed"
            path.write_text(json.dumps(value))
        self.assertFalse((self.root / "dist").exists())

    def test_public_summary_excludes_private_diagnostics(self):
        path, value = self.manifest("ex-agent-mobile-android")
        value["Authorization"] = "private-test-value"
        value["verification"]["debug"] = "private-test-value"
        value["signing"]["description"] = "private-test-value"
        value["assets"][next(iter(value["assets"]))]["diagnostic"] = "private-test-value"
        path.write_text(json.dumps(value))
        outputs = self.collect()
        summary = next(p for p in outputs if p.suffix == ".json").read_text()
        self.assertNotIn("private-test-value", summary)
        self.assertIn('"authenticated_native_task": "passed"', summary)
        self.assertIn('"conversation_export": "passed"', summary)

    def test_corrupt_payload_rejected(self):
        path, value = self.manifest("ex-agent-mobile-ios")
        (path.parent / next(iter(value["assets"]))).write_bytes(b"corrupt")
        with self.assertRaisesRegex(ReleaseError, "bytes do not match"):
            self.collect()

    def test_unsafe_outer_name_rejected(self):
        path, value = self.manifest("ex-agent-web-client")
        value["assets"] = {"../escape.zip": identity(b"bad")}
        path.write_text(json.dumps(value))
        with self.assertRaisesRegex(ReleaseError, "name is unsafe"):
            self.collect()

    def rewrite_mobile(self, artifact, mutate):
        outer_path, outer = self.manifest(artifact)
        payload = outer_path.parent / next(iter(outer["assets"]))
        with zipfile.ZipFile(payload) as archive:
            files = {name: archive.read(name) for name in archive.namelist()}
        inner = json.loads(files.pop("package-manifest.json"))
        mutate(files, inner)
        with zipfile.ZipFile(payload, "w") as archive:
            for name, data in files.items():
                archive.writestr(name, data)
            archive.writestr("package-manifest.json", json.dumps(inner))
        outer["assets"][payload.name] = identity(payload.read_bytes())
        outer_path.write_text(json.dumps(outer))

    def test_zip_traversal_rejected_after_valid_outer_hash(self):
        def change(files, inner):
            files["../escape"] = b"escape"
            inner["assets"]["../escape"] = identity(b"escape")
        self.rewrite_mobile("ex-agent-mobile-android", change)
        with self.assertRaisesRegex(ReleaseError, "unsafe mobile"):
            self.collect()

    def test_missing_ios_device_rejected(self):
        def change(files, inner):
            key = "ios-device-unsigned.xcarchive.zip"
            del files[key]
            del inner["assets"][key]
        self.rewrite_mobile("ex-agent-mobile-ios", change)
        with self.assertRaisesRegex(ReleaseError, "simulator/device"):
            self.collect()

    def test_inner_source_mismatch_rejected(self):
        self.rewrite_mobile("ex-agent-mobile-android",
                            lambda files, inner: inner.update(commit="c" * 40))
        with self.assertRaisesRegex(ReleaseError, "inner source"):
            self.collect()

    def test_colliding_installer_names_rejected(self):
        left_path, left = self.manifest("ex-agent-desktop-x86_64-apple-darwin")
        right_path, right = self.manifest("ex-agent-desktop-aarch64-apple-darwin")
        old = next(iter(right["assets"]))
        name = next(iter(left["assets"]))
        (right_path.parent / old).rename(right_path.parent / name)
        right["assets"][name] = right["assets"].pop(old)
        right_path.write_text(json.dumps(right))
        with self.assertRaisesRegex(ReleaseError, "collision"):
            self.collect()

    def test_client_product_line_boundary(self):
        self.assertFalse(clients_required("1.0.99-rc.2"))
        self.assertTrue(clients_required("1.1.0-rc.1"))
        self.assertTrue(clients_required("1.1.0"))
        self.assertTrue(clients_required("2.0.0"))

if __name__ == "__main__":
    unittest.main(verbosity=2)
