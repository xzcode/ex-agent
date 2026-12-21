"""Exercise real PNG staging and reject a falsely labelled screenshot."""
from __future__ import annotations
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from package_web import REQUIRED_BROWSER_CASES, package_web
from release_support import ReleaseError, WEB_FILES


def png(width, height):
    def chunk(kind, payload):
        return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", zlib.crc32(kind + payload))
    rows = (b"\0" + b"\x22\x33\x44" * width) * height
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


class ScreenshotPackageTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        for name in [*WEB_FILES, "docs/CLIENTS.md", "docs/api.md"]:
            file = self.root / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text("fixture input\n")
        (self.root / "Cargo.toml").write_text('[workspace.package]\nversion = "1.1.0-rc.3"\n')
        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.root, stderr=subprocess.DEVNULL, text=True).strip()
        git("init")
        git("add", ".")
        git("-c", "user.name=Package test", "-c", "user.email=package@example.invalid", "commit", "-m", "fixture")
        self.commit = git("rev-parse", "HEAD")
        self.evidence = self.root / "evidence/report.json"
        self.picture = self.root / "evidence/screenshots/workspace.png"
        self.picture.parent.mkdir(parents=True)

    def tearDown(self):
        self.temp.cleanup()

    def report(self, content):
        self.picture.write_bytes(content)
        record = {"schema": "ex-agent-web-acceptance/v1", "commit": self.commit,
                  "version": "1.1.0-rc.3", "result": "passed", "dirty": False, "real_service": True,
                  "cases": [{"name": name, "result": "passed"} for name in REQUIRED_BROWSER_CASES],
                  "screenshots": [{"path": "screenshots/workspace.png", "bytes": len(content),
                                   "sha256": hashlib.sha256(content).hexdigest(), "width": 240, "height": 320}]}
        self.evidence.write_text(json.dumps(record))

    def test_actual_png_is_staged_with_identical_bytes(self):
        content = png(240, 320)
        self.report(content)
        output = self.root / "output"
        package_web(self.root, self.evidence, output)
        self.assertEqual((output / "EX-Agent-1.1.0-rc.3-web-workspace.png").read_bytes(), content)

    def test_literal_escaped_png_header_is_rejected(self):
        self.report(b"\\x89PNG\\r\\n\\x1a\\n" + b"invalid screenshot" * 5)
        with self.assertRaisesRegex(ReleaseError, "not a PNG"):
            package_web(self.root, self.evidence, self.root / "output")


if __name__ == "__main__":
    unittest.main()
