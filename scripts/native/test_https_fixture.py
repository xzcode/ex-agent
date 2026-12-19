"""HTTPS proxy fidelity and real EX Agent lifecycle checks.

Run with Python 3.11+ and OpenSSL. The integration test uses the existing debug
binary, or EX_AGENT_FIXTURE_SERVICE; it never compiles or calls a live provider.
"""
from __future__ import annotations

import http.client
import http.server
import json
import os
import queue
import socket
import ssl
import subprocess
import tempfile
import threading
import time
import unittest
from pathlib import Path

from https_fixture import Fixture, MAX_BODY, _HttpsProxy, _make_certificates

ROOT = Path(__file__).resolve().parents[2]
SERVICE = Path(os.environ.get("EX_AGENT_FIXTURE_SERVICE", ROOT / "target/debug/ex-agent-service"))


class _RecordingBackend(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format: str, *arguments: object) -> None:
        pass

    def _respond(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        self.server.requests.put({
            "method": self.command,
            "target": self.path,
            "headers": {key.lower(): value for key, value in self.headers.items()},
            "body": body,
        })
        response = b'{"ok":true}'
        self.send_response_only(201)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(response)))
        self.send_header("Set-Cookie", "session=preserved; Path=/; Secure; HttpOnly; SameSite=Strict")
        self.send_header("Set-Cookie", "secondary=preserved; Path=/; Secure")
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(response)

    do_POST = _respond
    do_GET = _respond


class ProxyTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.private = tempfile.TemporaryDirectory(prefix="ex-agent-proxy-test-")
        cls.ca, certificate, key = _make_certificates(Path(cls.private.name))
        server_context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        server_context.minimum_version = ssl.TLSVersion.TLSv1_2
        server_context.load_cert_chain(certificate, key)
        cls.backend = http.server.ThreadingHTTPServer(("127.0.0.1", 0), _RecordingBackend)
        cls.backend.requests = queue.Queue()
        cls.backend_thread = threading.Thread(
            target=lambda: cls.backend.serve_forever(poll_interval=0.1), daemon=True
        )
        cls.backend_thread.start()
        cls.proxy = _HttpsProxy(server_context, cls.backend.server_address[1])
        cls.proxy_thread = threading.Thread(
            target=lambda: cls.proxy.serve_forever(poll_interval=0.1), daemon=True
        )
        cls.proxy_thread.start()
        cls.port = cls.proxy.server_address[1]
        cls.origin = f"https://127.0.0.1:{cls.port}"
        cls.context = ssl.create_default_context(cafile=str(cls.ca))

    @classmethod
    def tearDownClass(cls):
        cls.proxy.shutdown()
        cls.proxy.server_close()
        cls.proxy_thread.join(timeout=5)
        cls.backend.shutdown()
        cls.backend.server_close()
        cls.backend_thread.join(timeout=5)
        cls.private.cleanup()

    def setUp(self):
        while not self.backend.requests.empty():
            self.backend.requests.get_nowait()

    def test_forwards_request_identity_and_response_cookies_exactly(self):
        body = json.dumps({"prompt": "你好"}, ensure_ascii=False).encode()
        supplied = {
            "Host": f"127.0.0.1:{self.port}",
            "Origin": self.origin,
            "Cookie": "session=client-value",
            "Authorization": "Bearer client-value",
            "X-EX-Agent-CSRF": "client-csrf",
            "Content-Type": "application/json",
        }
        connection = http.client.HTTPSConnection("127.0.0.1", self.port, context=self.context, timeout=5)
        try:
            connection.request("POST", "/api/v1/sessions?after=3", body, supplied)
            response = connection.getresponse()
            self.assertEqual(response.status, 201)
            cookies = [value for key, value in response.getheaders() if key.lower() == "set-cookie"]
            self.assertEqual(cookies, [
                "session=preserved; Path=/; Secure; HttpOnly; SameSite=Strict",
                "secondary=preserved; Path=/; Secure",
            ])
            self.assertEqual(json.loads(response.read()), {"ok": True})
        finally:
            connection.close()
        captured = self.backend.requests.get(timeout=5)
        self.assertEqual(captured["target"], "/api/v1/sessions?after=3")
        self.assertEqual(captured["body"], body)
        for key, value in supplied.items():
            self.assertEqual(captured["headers"][key.lower()], value)

    def test_does_not_inject_authentication_or_rewrite_invalid_origin(self):
        connection = http.client.HTTPSConnection("127.0.0.1", self.port, context=self.context, timeout=5)
        try:
            connection.request("GET", "/api/bootstrap", headers={
                "Host": "invalid.example",
                "Origin": "https://invalid.example",
            })
            response = connection.getresponse()
            self.assertEqual(response.status, 201)
            response.read()
        finally:
            connection.close()
        headers = self.backend.requests.get(timeout=5)["headers"]
        self.assertEqual(headers["host"], "invalid.example")
        self.assertEqual(headers["origin"], "https://invalid.example")
        for name in ("authorization", "cookie", "x-ex-agent-csrf"):
            self.assertNotIn(name, headers)

    def test_certificate_requires_explicit_ca_trust(self):
        connection = http.client.HTTPSConnection("127.0.0.1", self.port, timeout=5)
        try:
            with self.assertRaises(ssl.SSLCertVerificationError):
                connection.request("GET", "/api/bootstrap")
        finally:
            connection.close()
        self.assertTrue(self.backend.requests.empty())

    def _raw_status(self, headers: bytes) -> int:
        with socket.create_connection(("127.0.0.1", self.port), timeout=5) as raw:
            with self.context.wrap_socket(raw, server_hostname="127.0.0.1") as connection:
                connection.sendall(b"POST /api/auth HTTP/1.1\r\n" + headers + b"\r\n")
                response = connection.recv(4096)
        return int(response.split(b" ", 2)[1])

    def test_rejects_ambiguous_or_oversized_requests_before_backend(self):
        for headers, expected in [
            (b"Host: localhost\r\nContent-Length: 1\r\nContent-Length: 2\r\n", 400),
            (b"Host: localhost\r\nTransfer-Encoding: chunked\r\n", 400),
            (f"Host: localhost\r\nContent-Length: {MAX_BODY + 1}\r\n".encode(), 413),
        ]:
            with self.subTest(expected=expected):
                self.assertEqual(self._raw_status(headers), expected)
        self.assertTrue(self.backend.requests.empty())


class RealServiceTests(unittest.TestCase):
    def setUp(self):
        if not SERVICE.is_file():
            if "EX_AGENT_FIXTURE_SERVICE" in os.environ:
                self.fail("The explicitly configured EX Agent fixture binary is missing.")
            self.skipTest("Build EX Agent or set EX_AGENT_FIXTURE_SERVICE for the integration gate.")

    def test_trusted_https_login_csrf_task_events_and_graceful_cleanup(self):
        with tempfile.TemporaryDirectory(prefix="ex-agent-service-test-") as directory:
            fixture = Fixture(SERVICE, ROOT / "apps/web", Path(directory))
            with fixture:
                private = fixture.ca_certificate.parent
                metadata = json.dumps(fixture.public_metadata())
                self.assertTrue(fixture.token not in metadata)
                self.assertTrue(str(private) not in metadata)
                self.assertEqual(private.stat().st_mode & 0o777, 0o700)
                for path in private.iterdir():
                    if path.is_file():
                        self.assertEqual(path.stat().st_mode & 0o777, 0o600)
                context = ssl.create_default_context(cafile=str(fixture.ca_certificate))

                def request(method, path, data=None, headers=None):
                    connection = http.client.HTTPSConnection(
                        "127.0.0.1", fixture.port, context=context, timeout=10
                    )
                    try:
                        request_headers = dict(headers or {})
                        body = None
                        if data is not None:
                            body = json.dumps(data).encode()
                            request_headers["Content-Type"] = "application/json"
                        connection.request(method, path, body, request_headers)
                        response = connection.getresponse()
                        result = response.read(1_048_577)
                        self.assertLessEqual(len(result), 1_048_576)
                        return response.status, response.getheaders(), json.loads(result)
                    finally:
                        connection.close()

                status, _, anonymous = request("GET", "/api/bootstrap")
                self.assertEqual(status, 200)
                self.assertFalse(anonymous["authenticated"])
                self.assertIsNone(anonymous["csrf_token"])
                status, _, _ = request("GET", "/api/v1/catalog")
                self.assertEqual(status, 401)
                status, response_headers, _ = request(
                    "POST", "/api/auth", {"token": fixture.token},
                    {"Origin": fixture.origin},
                )
                self.assertEqual(status, 200)
                cookies = [
                    value for key, value in response_headers if key.lower() == "set-cookie"
                ]
                self.assertEqual(len(cookies), 1)
                self.assertTrue("Secure" in cookies[0])
                self.assertTrue("HttpOnly" in cookies[0])
                self.assertTrue("SameSite=Strict" in cookies[0])
                cookie = cookies[0].split(";", 1)[0]
                status, _, bootstrap = request(
                    "GET", "/api/bootstrap", headers={"Cookie": cookie}
                )
                self.assertEqual(status, 200)
                self.assertEqual(bootstrap["product"], "EX Agent")
                self.assertTrue(bootstrap["authenticated"])
                headers = {
                    "Cookie": cookie,
                    "Origin": fixture.origin,
                    "X-EX-Agent-CSRF": bootstrap["csrf_token"],
                }
                session = {
                    "id": "native-fixture-smoke", "workspace": None,
                    "profile": "basic", "connection": "mock", "worker": None,
                }
                wrong_origin = dict(headers, Origin="https://invalid.example")
                status, _, _ = request("POST", "/api/v1/sessions", session, wrong_origin)
                self.assertEqual(status, 403)
                missing_csrf = {key: value for key, value in headers.items() if key != "X-EX-Agent-CSRF"}
                status, _, _ = request("POST", "/api/v1/sessions", session, missing_csrf)
                self.assertEqual(status, 403)
                status, _, _ = request("POST", "/api/v1/sessions", session, headers)
                self.assertIn(status, (200, 201))
                base = "/api/v1/sessions/native-fixture-smoke"
                status, _, run = request("POST", base + "/runs", {
                    "request_id": "run-1", "prompt": "/chain",
                }, headers)
                self.assertIn(status, (200, 202))
                self.assertEqual(run["request_id"], "run-1")
                deadline = time.monotonic() + 20
                completed = None
                while time.monotonic() < deadline:
                    status, _, state = request("GET", base, headers={"Cookie": cookie})
                    self.assertEqual(status, 200)
                    if state["state"] == "completed" and state.get("cleanup_confirmed") is True:
                        completed = state
                        break
                    time.sleep(0.1)
                self.assertIsNotNone(completed, "The real EX Agent mock chain did not complete cleanly.")
                self.assertEqual(completed["request_id"], "run-1")
                self.assertIn("600", str(completed["report"]["final_answer"]))
                events, cursor = [], 0
                for _ in range(20):
                    status, _, page = request(
                        "GET", f"{base}/events?after={cursor}&limit=100",
                        headers={"Cookie": cookie},
                    )
                    self.assertEqual(status, 200)
                    events.extend(page["events"])
                    cursor = page["next_cursor"]
                    if not page["has_more"]:
                        break
                else:
                    self.fail("Event pagination did not terminate.")
                self.assertTrue(events)
                sequences = [item["sequence"] for item in events]
                self.assertEqual(sequences, list(range(sequences[0], sequences[0] + len(sequences))))
                self.assertTrue(all(item["session_id"] == session["id"] for item in events))
                self.assertTrue(any(
                    item["event"].get("kind") == "user_message"
                    and item["event"].get("text") == "/chain" for item in events
                ))
                revision = subprocess.check_output(["git", "-C", str(ROOT), "rev-parse", "HEAD"], text=True).strip()
                durable = fixture.verify_native_chain(ROOT, revision)
                self.assertTrue(durable["real_service"])
                self.assertTrue(durable["request_receipt_verified"])
                self.assertTrue(durable["cleanup_confirmed"])
                self.assertEqual(durable["result"], "600")
                process = fixture._process
            self.assertEqual(process.returncode, 0)
            self.assertEqual(durable["service_exit_code"], 0)
            self.assertFalse(private.exists())
            self.assertEqual(fixture.token, "")


if __name__ == "__main__":
    unittest.main(verbosity=2)
