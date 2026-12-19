#!/usr/bin/env python3
"""Regression coverage for the simulator device-family mismatch seen in native CI."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("mobile_ios_smoke", Path(__file__).with_name("mobile-ios-smoke.py"))
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)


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


if __name__ == "__main__":
    unittest.main()
