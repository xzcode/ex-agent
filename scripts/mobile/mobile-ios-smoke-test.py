#!/usr/bin/env python3
"""Regression coverage for the simulator device-family mismatch seen in native CI."""
import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("mobile_ios_smoke", Path(__file__).with_name("mobile-ios-smoke.py"))
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)

auth_spec = importlib.util.spec_from_file_location("mobile_ios_auth_smoke", Path(__file__).with_name("mobile-ios-auth-smoke.py"))
auth_smoke = importlib.util.module_from_spec(auth_spec)
auth_spec.loader.exec_module(auth_smoke)


class SimulatorSelectionTests(unittest.TestCase):
    def setUp(self):
        self.phone = {"identifier": "phone", "name": "iPhone 17 Pro", "productFamily": "iPhone"}
        self.old = {"identifier": "old", "name": "iPhone SE", "productFamily": "iPhone"}
        self.ipod = {"identifier": "ipod", "name": "iPod touch (7th generation)", "productFamily": "iPhone"}
        self.runtime = {"identifier": "com.apple.CoreSimulator.SimRuntime.iOS-26-5", "version": "26.5",
                        "isAvailable": True, "supportedDeviceTypes": [{"identifier": "phone"}, {"identifier": "ipod"}]}

    def test_ipod_family_and_inventory_order_do_not_choose_an_ipod(self):
        _, selected = smoke.select_phone([self.runtime], [self.phone, self.old, self.ipod], {})
        self.assertEqual(selected["identifier"], "phone")

    def test_unsupported_phone_is_not_selected(self):
        newer = {"identifier": "future", "name": "iPhone 99 Pro", "productFamily": "iPhone"}
        _, selected = smoke.select_phone([self.runtime], [newer, self.phone, self.ipod], {})
        self.assertEqual(selected["identifier"], "phone")

    def test_older_simctl_uses_available_devices_as_compatibility_evidence(self):
        runtime = {key: value for key, value in self.runtime.items() if key != "supportedDeviceTypes"}
        devices = {runtime["identifier"]: [{"isAvailable": True, "deviceTypeIdentifier": "phone"},
                                           {"isAvailable": False, "deviceTypeIdentifier": "old"}]}
        _, selected = smoke.select_phone([runtime], [self.phone, self.old, self.ipod], devices)
        self.assertEqual(selected["identifier"], "phone")

    def test_no_compatible_iphone_is_an_explicit_failure(self):
        with self.assertRaisesRegex(RuntimeError, "compatible iPhone"):
            smoke.select_phone([self.runtime], [self.ipod], {})


class NativeLogRedactionTests(unittest.TestCase):
    token = "fixture-credential-for-redaction-regression-only-0123456789"

    def test_complete_and_abbreviated_secure_typing_values_are_redacted(self):
        output = (f"Type '{self.token[:18]}...' into \"Access token\" SecureTextField\n"
                  f"Type '{self.token}' into SecureTextField\n"
                  "Type '/chain' into TextView\n")
        sanitized = auth_smoke.sanitized_test_output(output, self.token)
        self.assertNotIn(self.token[:18], sanitized)
        self.assertEqual(sanitized.count("[redacted]"), 2)
        self.assertIn("Type '/chain' into TextView", sanitized)

    def test_timeout_bytes_are_redacted_before_becoming_public_logs(self):
        output = f"Type '{self.token[:18]}...' into \"Access token\" SecureTextField\n".encode()
        error = subprocess.TimeoutExpired(["xcodebuild"], 900, output=output, stderr=self.token.encode())
        with tempfile.TemporaryDirectory() as temporary:
            log = Path(temporary) / "authenticated-task.log"
            with patch.object(auth_smoke.subprocess, "run", side_effect=error):
                with self.assertRaisesRegex(RuntimeError, "exceeded 900 seconds"):
                    auth_smoke.test_command(["xcodebuild"], self.token, log)
            self.assertNotIn(self.token[:18], log.read_text())
            self.assertEqual(log.read_text().count("[redacted]"), 2)


if __name__ == "__main__":
    unittest.main()
