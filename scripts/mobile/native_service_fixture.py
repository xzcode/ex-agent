"""Owned HTTPS endpoint around the actual EX Agent service for native UI acceptance.

Only model decisions are mocked. The shipped server handles authentication, CSRF,
sessions, requests, event cursors and tools. Test credentials and CA private keys
stay in a private temporary directory and never enter an application package.
"""
from __future__ import annotations

import hashlib
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import signal
import socket
import ssl
import subprocess
import tempfile
import threading
import time


def run(*arguments: str) -> str:
    result = subprocess.run(arguments, check=True, capture_output=True, text=True, timeout=60)
    return result.stdout.strip()


def sha256(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


class NativeServiceFixture:
    def __init__(self, root: Path, binary: Path, revision: str):
        self.root = root.resolve()
        self.binary = binary.resolve()
        self.revision = revision
        self.process = None
        self.server = None
        self.thread = None
        self.private = None
        self.log = None
        self.task = None
        self.requests = []
        self.token = secrets.token_hex(32)

    def __enter__(self):
        if not self.binary.is_file() or self.binary.is_symlink():
            raise ValueError("The actual EX Agent service binary is required")
        head = run("git", "-C", str(self.root), "rev-parse", "HEAD")
        if not re.fullmatch(r"[0-9a-f]{40}", self.revision) or head != self.revision:
            raise ValueError("Native fixture revision differs from the checked-out source")
        self.private = tempfile.TemporaryDirectory(prefix="ex-agent-native-fixture-")
        self.directory = Path(self.private.name)
        self.directory.chmod(0o700)
        try:
            self._start()
            return self
        except BaseException:
            self._stop(require_clean=False)
            raise

    def _start(self):
        self.ca = self.directory / "ca.pem"
        ca_key = self.directory / "ca-key.pem"
        leaf = self.directory / "server.pem"
        leaf_key = self.directory / "server-key.pem"
        request = self.directory / "server.csr"
        ca_config = self.directory / "ca.cnf"
        ca_config.write_text("[req]\ndistinguished_name=dn\nx509_extensions=ca\nprompt=no\n"
                             "[dn]\nCN=EX Agent owned native acceptance CA\n"
                             "[ca]\nbasicConstraints=critical,CA:TRUE\n"
                             "keyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n")
        leaf_config = self.directory / "server.cnf"
        leaf_config.write_text("[req]\ndistinguished_name=dn\nprompt=no\n"
                               "[dn]\nCN=127.0.0.1\n[server]\n"
                               "basicConstraints=critical,CA:FALSE\n"
                               "keyUsage=critical,digitalSignature,keyEncipherment\n"
                               "extendedKeyUsage=serverAuth\n"
                               "subjectAltName=IP:127.0.0.1,DNS:localhost\n")
        run("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-sha256",
            "-days", "2", "-config", str(ca_config), "-keyout", str(ca_key), "-out", str(self.ca))
        run("openssl", "req", "-new", "-newkey", "rsa:2048", "-nodes", "-sha256",
            "-config", str(leaf_config), "-keyout", str(leaf_key), "-out", str(request))
        run("openssl", "x509", "-req", "-in", str(request), "-CA", str(self.ca),
            "-CAkey", str(ca_key), "-CAcreateserial", "-days", "2", "-sha256",
            "-extfile", str(leaf_config), "-extensions", "server", "-out", str(leaf))
        ca_key.chmod(0o600)
        leaf_key.chmod(0o600)
        with socket.socket() as port:
            port.bind(("127.0.0.1", 0))
            self.upstream_port = port.getsockname()[1]
        owner = self

        class Proxy(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *_args):
                pass

            def do_GET(self):
                self.forward()

            def do_POST(self):
                self.forward()

            def forward(self):
                length = int(self.headers.get("Content-Length", "0"))
                if length > 4_194_304:
                    self.send_error(413)
                    return
                payload = self.rfile.read(length) if length else None
                headers = {k: v for k, v in self.headers.items()
                           if k.lower() not in {"connection", "transfer-encoding", "accept-encoding"}}
                headers["Connection"] = "close"
                upstream = http.client.HTTPConnection("127.0.0.1", owner.upstream_port, timeout=20)
                try:
                    upstream.request(self.command, self.path, body=payload, headers=headers)
                    response = upstream.getresponse()
                    data = response.read(4_194_305)
                    if len(data) > 4_194_304:
                        raise ValueError("Native acceptance response exceeds bound")
                    self.send_response(response.status)
                    for key, value in response.getheaders():
                        if key.lower() not in {"connection", "transfer-encoding", "content-length"}:
                            self.send_header(key, value)
                    self.send_header("Content-Length", str(len(data)))
                    self.send_header("Connection", "close")
                    self.end_headers()
                    self.wfile.write(data)
                    # Never retain cookies, CSRF, credentials or request bodies.
                    owner.requests.append((self.command, self.path, response.status))
                finally:
                    upstream.close()
                    self.close_connection = True

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Proxy)
        self.port = self.server.server_address[1]
        self.origin = "https://127.0.0.1:" + str(self.port)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = ssl.TLSVersion.TLSv1_2
        context.load_cert_chain(str(leaf), str(leaf_key))
        self.server.socket = context.wrap_socket(self.server.socket, server_side=True)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        models = self.directory / "models.toml"
        models.write_text('default_connection = "mock"\n[connections.mock]\nprovider = "mock"\nmodel = "deterministic"\n')
        config = self.directory / "service.toml"
        quoted = lambda value: json.dumps(str(value).replace("\\", "/"))
        config.write_text(f'listen = "127.0.0.1:{self.upstream_port}"\n'
                          'bearer_token_env = "EX_AGENT_NATIVE_FIXTURE_TOKEN"\n[engine]\n'
                          f'state_dir = {quoted(self.directory / "state")}\n'
                          f'engine_config = {quoted(models)}\n'
                          'allowed_profiles = ["basic"]\nallowed_connections = ["mock"]\n'
                          '[browser]\n' + f'origin = "{self.origin}"\nassets = {quoted(self.root / "apps/web")}\n')
        models.chmod(0o600)
        config.chmod(0o600)
        self.log = (self.directory / "service.log").open("wb")
        self.process = subprocess.Popen([str(self.binary), "--config", str(config)], cwd=self.root,
                                        env={**os.environ, "EX_AGENT_NATIVE_FIXTURE_TOKEN": self.token},
                                        stdin=subprocess.DEVNULL, stdout=self.log, stderr=subprocess.STDOUT)
        deadline = time.monotonic() + 40
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise RuntimeError("The actual service exited before native acceptance: " + self._log())
            try:
                if self.api("/v1/health").get("api_version") == 1:
                    return
            except (OSError, http.client.HTTPException):
                pass
            time.sleep(0.1)
        raise RuntimeError("The actual EX Agent service did not become ready")

    def _log(self):
        return (self.directory / "service.log").read_text(errors="replace").replace(self.token, "[test credential]")[-4000:]

    def api(self, path: str):
        connection = http.client.HTTPConnection("127.0.0.1", self.upstream_port, timeout=10)
        try:
            connection.request("GET", path, headers={"Authorization": "Bearer " + self.token})
            response = connection.getresponse()
            data = response.read(4_194_305)
            if response.status != 200 or len(data) > 4_194_304:
                raise RuntimeError("Native acceptance read-only API check failed: " + str(response.status))
            return json.loads(data)
        finally:
            connection.close()

    def verify_chain(self):
        """Observe only: the task must have been created by the actual native UI."""
        sessions = self.api("/v1/sessions")
        if sessions.get("has_more") or len(sessions.get("sessions", [])) != 1:
            raise RuntimeError("Expected exactly one session created by the native application")
        entry = sessions["sessions"][0]
        identifier = entry["config"]["id"]
        view = self.api("/v1/sessions/" + identifier)
        report = view.get("report") or {}
        if view.get("state") != "completed" or view.get("cleanup_confirmed") is not True:
            raise RuntimeError("Native task did not complete with confirmed cleanup")
        if report.get("status") != "completed" or report.get("final_answer") != "结果：600":
            raise RuntimeError("Native application did not execute the actual mock tool chain")
        request_id = view["request_id"]
        receipt = self.api(f"/v1/sessions/{identifier}/requests/{request_id}")
        if receipt.get("prompt") != "/chain" or receipt.get("admitted") is not True:
            raise RuntimeError("Native task receipt does not retain the submitted prompt")
        events = self.api(f"/v1/sessions/{identifier}/events?after=0&limit=500")
        if events.get("has_more") or not events.get("events") or not events.get("next_cursor"):
            raise RuntimeError("Native task has no complete durable event history")
        cursor = events["next_cursor"]
        if self.api(f"/v1/sessions/{identifier}/events?after={cursor}&limit=500").get("events") != []:
            raise RuntimeError("Native event cursor does not resume after the accepted task")
        completed_tools = [event["event"]["result"] for event in events["events"]
                           if event.get("event", {}).get("kind") == "tool_finished"]
        if [(result.get("name"), result.get("output", {}).get("value")) for result in completed_tools] != [
                ("add", 300), ("multiply", 600)]:
            raise RuntimeError("Native task durable events do not contain both actual tool results")
        for method, path in [("POST", "/api/auth"), ("POST", "/api/v1/sessions"),
                             ("POST", f"/api/v1/sessions/{identifier}/runs")]:
            if not any(m == method and p == path and status == 200 for m, p, status in self.requests):
                raise RuntimeError("The native HTTPS application did not complete " + path)
        self.task = {"real_service": True, "model_fixture": "mock", "result": "600",
                     "session_id": identifier, "event_cursor": cursor,
                     "request_receipt_verified": True, "cleanup_confirmed": True,
                     "service_sha256": sha256(self.binary), "commit": self.revision}
        return self.task

    def _stop(self, require_clean: bool):
        error = None
        if self.process is not None:
            if self.process.poll() is None:
                self.process.send_signal(signal.SIGINT)
                try:
                    self.process.wait(timeout=40)
                except subprocess.TimeoutExpired:
                    self.process.kill()
                    self.process.wait(timeout=10)
                    error = RuntimeError("Native fixture service did not confirm orderly shutdown")
            if self.process.returncode != 0:
                error = RuntimeError("Native fixture service shutdown failed: " + self._log())
            if self.task is not None and error is None:
                self.task["service_exit_code"] = self.process.returncode
        if self.server is not None:
            if self.thread is not None and self.thread.is_alive():
                self.server.shutdown()
                self.thread.join(timeout=5)
            self.server.server_close()
        if self.log is not None:
            self.log.close()
        if self.private is not None:
            self.private.cleanup()
        if error is not None and require_clean:
            raise error

    def __exit__(self, error_type, error, traceback):
        self._stop(require_clean=error_type is None)
