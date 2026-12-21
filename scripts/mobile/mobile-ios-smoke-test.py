#!/usr/bin/env python3
"""Regression coverage for native simulator selection, visibility deadlines, and evidence."""
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch
from types import SimpleNamespace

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


class NativeVisibilityDeadlineTests(unittest.TestCase):
    check_names = ("brandTitle", "pageTitle", "localizedCTA", "systemBannerClear")

    def observe(self, frames):
        clock = [0.0]
        pending = iter(frames)
        calls = []
        originals = {}

        def execute(*arguments, timeout=120):
            if arguments[0] == "ps":
                return "/Applications/EXAgentMobile.app/EXAgentMobile"
            self.assertEqual(Path(arguments[0]).name, "checker")
            self.assertEqual(arguments[-1], "zh-Hans")
            checks, duration = next(pending)
            calls.append({"started": clock[0], "timeout": timeout})
            if duration > timeout:
                clock[0] += timeout
                raise RuntimeError("OCR exceeded its remaining shared deadline")
            clock[0] += duration
            # A claimed valid flag cannot replace any of the four actual checks.
            return json.dumps({"language": "zh-Hans", "valid": True, "checks": checks})

        def capture(*arguments, timeout=120):
            self.assertEqual(arguments[:3], ("io", "owned-device", "screenshot"))
            path = Path(arguments[-1])
            content = b"\x89PNG\r\n\x1a\noriginal-frame-" + str(len(originals) + 1).encode()
            path.write_bytes(content)
            originals[path.name] = content
            return ""

        def advance(seconds):
            clock[0] += seconds

        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary)
            result = None
            error = None
            with patch.object(smoke, "command", side_effect=execute), \
                 patch.object(smoke, "simctl", side_effect=capture), \
                 patch.object(smoke.time, "monotonic", side_effect=lambda: clock[0]), \
                 patch.object(smoke.time, "sleep", side_effect=advance):
                try:
                    result = smoke.visible_screenshot("owned-device", "zh-Hans", "123", Path("checker"), output)
                except RuntimeError as failure:
                    error = failure
            summary = json.loads((output / "visibility-zh-Hans.json").read_text())
            retained = {path.name: path.read_bytes() for path in (output / "frames-zh-Hans").glob("*.png")}
            accepted = (output / "ios-connections-zh-Hans.png").exists()
        self.assertEqual(retained, originals)
        return {"result": result, "error": error, "summary": summary, "calls": calls,
                "elapsed": clock[0], "captured": len(originals), "accepted": accepted}

    def test_cold_ocr_over_thirty_seconds_uses_one_shared_deadline(self):
        checks = dict.fromkeys(self.check_names, True)
        observed = self.observe([(checks, 45), (checks, 20)])
        self.assertIsNone(observed["error"])
        self.assertEqual(observed["result"]["consecutiveVisibleFrames"], 2)
        self.assertEqual(observed["captured"], 2)
        self.assertTrue(observed["accepted"])
        self.assertGreater(observed["calls"][0]["timeout"], 30)
        for call in observed["calls"]:
            self.assertEqual(call["started"] + call["timeout"], 120)

    def test_each_failed_check_resets_the_two_consecutive_frame_requirement(self):
        checks = dict.fromkeys(self.check_names, True)
        for name in self.check_names:
            with self.subTest(check=name):
                observed = self.observe([(checks, 0), ({**checks, name: False}, 0),
                                         (checks, 0), (checks, 0)])
                self.assertIsNone(observed["error"])
                self.assertEqual(observed["captured"], 4)
                self.assertEqual([attempt["valid"] for attempt in observed["summary"]["attempts"]],
                                 [True, False, True, True])
                self.assertEqual(observed["result"]["consecutiveVisibleFrames"], 2)

    def test_one_valid_frame_cannot_extend_the_deadline_or_pass(self):
        checks = dict.fromkeys(self.check_names, True)
        observed = self.observe([(checks, 90), (checks, 90)])
        self.assertIsInstance(observed["error"], RuntimeError)
        self.assertEqual(observed["elapsed"], 120)
        self.assertEqual(observed["summary"]["status"], "failed")
        self.assertEqual(len(observed["summary"]["attempts"]), 1)
        self.assertEqual(observed["captured"], 2)
        self.assertFalse(observed["accepted"])
        for call in observed["calls"]:
            self.assertEqual(call["started"] + call["timeout"], 120)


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



class NativeFailureObservationTests(unittest.TestCase):
    def test_failure_reads_only_session_counts_and_allowed_states(self):
        fixture = SimpleNamespace(token="private-fixture-test-token", _read_api=Mock(return_value={
            "sessions": [
                {"config": {"id": "private-session-id"}, "last_prompt": "private user content",
                 "view": {"state": "idle", "report": "private model response"}},
                {"view": {"state": "running"}},
            ],
            "has_more": False, "private": "do not publish",
        }))
        problem = RuntimeError("native control assertion failed")
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary)
            with patch.object(auth_smoke, "test_command", side_effect=problem):
                with self.assertRaises(RuntimeError) as raised:
                    auth_smoke.run_native_test(["xcodebuild"], fixture, output)
            self.assertIs(raised.exception, problem)
            fixture._read_api.assert_called_once_with("/v1/sessions")
            text = (output / "auth-session-state.json").read_text()
            snapshot = json.loads(text)
            self.assertEqual(snapshot["observed_sessions"], 2)
            self.assertEqual(snapshot["states"], {"idle": 1, "running": 1})
            self.assertNotIn("private", text)
            self.assertNotIn("do not publish", text)

    def test_unavailable_observation_keeps_the_native_failure_and_no_error_body(self):
        fixture = SimpleNamespace(token="private-fixture-test-token",
                                  _read_api=Mock(side_effect=RuntimeError("private response or token")))
        problem = RuntimeError("original native failure")
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary)
            with patch.object(auth_smoke, "test_command", side_effect=problem):
                with self.assertRaises(RuntimeError) as raised:
                    auth_smoke.run_native_test(["xcodebuild"], fixture, output)
            self.assertIs(raised.exception, problem)
            snapshot = (output / "auth-session-state.json").read_text()
            self.assertEqual(json.loads(snapshot)["status"], "unavailable")
            self.assertNotIn("private", snapshot)
            fixture._read_api.assert_called_once_with("/v1/sessions")

    def test_stage_copy_preserves_png_bytes_and_rejects_non_geometry_metadata(self):
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            documents = folder / "Documents"; documents.mkdir()
            output = folder / "evidence"; output.mkdir()
            image = b"\x89PNG\r\n\x1a\noriginal-native-test-bytes"
            metadata = {
                "schema": "ex-agent-ios-step/v1", "phase": "before-create",
                "webviews": 3, "matchingButtons": 1,
                "frame": [200, 600, 120, 44], "webFrame": [0, 100, 400, 700],
                "applicationFrame": [0, 0, 400, 900],
                "enabled": True, "hittable": True, "center": [260, 622],
            }
            (documents / "native-before-create.png").write_bytes(image)
            (documents / "native-before-create.json").write_text(json.dumps(metadata))
            bad = {**metadata, "phase": "after-login", "fieldValue": "private credential"}
            (documents / "native-after-login.png").write_bytes(image)
            (documents / "native-after-login.json").write_text(json.dumps(bad))
            auth_smoke.copy_stage_evidence(documents, output)
            self.assertEqual((output / "ios-before-create.png").read_bytes(), image)
            self.assertEqual(json.loads((output / "ios-before-create.json").read_text()), metadata)
            self.assertFalse((output / "ios-after-login.png").exists())
            self.assertFalse((output / "ios-after-login.json").exists())


if __name__ == "__main__":
    unittest.main()
