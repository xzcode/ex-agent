"""Private HTTPS transport for native acceptance against the real EX Agent service.

Native tests enroll ca_certificate in their disposable emulator/simulator's
normal trust store. Production app trust is never changed. The proxy preserves
Host, Origin, Cookie, Authorization and Set-Cookie; it never signs in for a client.
The basic/mock engine executes real task lifecycle code without provider keys.
"""
from __future__ import annotations

import hashlib
import http.client
import http.server
import json
import os
import queue
import re
import secrets
import shutil
import signal
import ssl
import subprocess
import tempfile
import threading
import time
from pathlib import Path

MAX_BODY = 1_048_576
MAX_RESPONSE = 8_388_608
_HOP_HEADERS = {
    "connection", "proxy-connection", "keep-alive", "transfer-encoding",
    "upgrade", "te", "trailer",
}
_READY = re.compile(
    rb"EX Agent API v1 listening on 127\.0\.0\.1:([0-9]{1,5})\r?\n?"
)


class FixtureError(RuntimeError):
    """A bounded diagnostic that never contains credentials or headers."""


def _private_file(path: Path, content: str) -> None:
    with path.open("x", encoding="utf-8") as handle:
        path.chmod(0o600)
        handle.write(content)


def _openssl(arguments: list[str]) -> None:
    try:
        subprocess.run(
            ["openssl", *arguments], check=True, timeout=45,
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    except (OSError, subprocess.SubprocessError):
        raise FixtureError("Could not create the private native fixture certificates.") from None


def _make_certificates(directory: Path) -> tuple[Path, Path, Path]:
    """Create a CA and separate IP-SAN server certificate, all mode 0600."""
    ca_config = directory / "ca.cnf"
    leaf_config = directory / "leaf.cnf"
    leaf_extensions = directory / "leaf.ext"
    _private_file(ca_config, """[req]
prompt = no
distinguished_name = subject
x509_extensions = ca
[subject]
CN = EX Agent Native Acceptance CA
[ca]
basicConstraints = critical,CA:TRUE
keyUsage = critical,keyCertSign,cRLSign
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid:always
""")
    _private_file(leaf_config, """[req]
prompt = no
distinguished_name = subject
[subject]
CN = 127.0.0.1
""")
    _private_file(leaf_extensions, """basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature,keyEncipherment
extendedKeyUsage = serverAuth
subjectAltName = IP:127.0.0.1
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid,issuer
""")
    ca, ca_key = directory / "ca.pem", directory / "ca.key"
    certificate, key, request = (
        directory / "server.pem", directory / "server.key", directory / "server.csr"
    )
    _openssl([
        "req", "-new", "-x509", "-newkey", "rsa:2048", "-nodes", "-sha256",
        "-days", "2", "-config", str(ca_config),
        "-keyout", str(ca_key), "-out", str(ca),
    ])
    _openssl([
        "req", "-new", "-newkey", "rsa:2048", "-nodes", "-sha256",
        "-config", str(leaf_config), "-keyout", str(key), "-out", str(request),
    ])
    _openssl([
        "x509", "-req", "-in", str(request), "-CA", str(ca),
        "-CAkey", str(ca_key), "-CAcreateserial", "-out", str(certificate),
        "-days", "1", "-sha256", "-extfile", str(leaf_extensions),
    ])
    for path in directory.iterdir():
        if path.is_file():
            path.chmod(0o600)
    return ca, certificate, key


class _ProxyHandler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format: str, *arguments: object) -> None:
        pass

    def log_error(self, format: str, *arguments: object) -> None:
        pass

    def _reject(self, status: int) -> None:
        body = b'{"error":"native_fixture_request_rejected"}'
        self.close_connection = True
        try:
            self.send_response_only(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Connection", "close")
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(body)
        except OSError:
            pass

    def _forward(self) -> None:
        self.close_connection = True
        names = [name.lower() for name in self.headers.keys()]
        if (
            len(names) != len(set(names))
            or "transfer-encoding" in names
            or "expect" in names
            or "host" not in names
            or not self.path.startswith("/")
            or self.path.startswith("//")
            or len(self.path) > 8192
        ):
            self._reject(400)
            return
        content_length = self.headers.get("Content-Length", "0")
        if re.fullmatch(r"[0-9]{1,10}", content_length) is None:
            self._reject(400)
            return
        size = int(content_length)
        if size > MAX_BODY:
            self._reject(413)
            return
        upstream = None
        try:
            body = self.rfile.read(size)
            if len(body) != size:
                self._reject(400)
                return
            if not self.server.backend_port:
                self._reject(503)
                return
            upstream = http.client.HTTPConnection(
                "127.0.0.1", self.server.backend_port, timeout=20
            )
            upstream.putrequest(
                self.command, self.path, skip_host=True, skip_accept_encoding=True
            )
            for name, value in self.headers.items():
                if name.lower() not in _HOP_HEADERS:
                    upstream.putheader(name, value)
            upstream.putheader("Connection", "close")
            upstream.endheaders(body if body else None)
            response = upstream.getresponse()
            response_body = response.read(MAX_RESPONSE + 1)
            if len(response_body) > MAX_RESPONSE:
                self._reject(502)
                return
            self.send_response_only(response.status)
            for name, value in response.getheaders():
                if name.lower() not in _HOP_HEADERS | {"content-length"}:
                    self.send_header(name, value)
            self.send_header("Content-Length", str(len(response_body)))
            self.send_header("Connection", "close")
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(response_body)
            # Retain only public method/path/status, never headers, cookies or bodies.
            if len(self.server.requests) < 4096:
                self.server.requests.append((self.command, self.path, response.status))
        except (OSError, ssl.SSLError, http.client.HTTPException, ValueError):
            self._reject(502)
        finally:
            if upstream is not None:
                upstream.close()

    do_GET = _forward
    do_HEAD = _forward
    do_POST = _forward
    do_OPTIONS = _forward
    do_PUT = _forward
    do_DELETE = _forward


class _HttpsProxy(http.server.ThreadingHTTPServer):
    daemon_threads = True
    block_on_close = False
    allow_reuse_address = False

    def __init__(self, context: ssl.SSLContext, backend_port: int = 0):
        self.context = context
        self.backend_port = backend_port
        self.requests = []
        self._slots = threading.BoundedSemaphore(32)
        super().__init__(("127.0.0.1", 0), _ProxyHandler)

    def get_request(self):
        connection, address = super().get_request()
        connection.settimeout(20)
        try:
            return self.context.wrap_socket(connection, server_side=True), address
        except BaseException:
            connection.close()
            raise

    def process_request(self, request, client_address) -> None:
        if not self._slots.acquire(blocking=False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, client_address)
        except BaseException:
            self._slots.release()
            raise

    def process_request_thread(self, request, client_address) -> None:
        try:
            super().process_request_thread(request, client_address)
        finally:
            self._slots.release()

    def handle_error(self, request, client_address) -> None:
        # Request headers and bodies must never reach CI diagnostics.
        pass


class Fixture:
    """Run an isolated real service behind HTTPS; confirm graceful cleanup.

    directory is a scratch parent. Only the newly created private child is owned
    and removed. Keep this context open while installing CA trust and driving UI.
    Do not serialize token or private paths into evidence.
    """

    def __init__(self, service: Path, assets: Path, directory: Path):
        try:
            self.service = Path(service).resolve(strict=True)
            self.assets = Path(assets).resolve(strict=True)
        except OSError:
            raise FixtureError("The native fixture requires an existing service and assets.") from None
        if not self.service.is_file() or not self.assets.is_dir():
            raise FixtureError("The native fixture requires an existing service and assets.")
        self.directory = Path(directory)
        self.port = 0
        self.origin = ""
        self.token = ""
        self.ca_certificate = Path()
        self._private = None
        self._process = None
        self._proxy = None
        self._proxy_thread = None
        self._stdout_thread = None
        self._ca_sha256 = ""
        self._entered = False
        self._closed = False
        self._native_task = None

    def __enter__(self):
        if self._entered:
            raise FixtureError("A native fixture instance cannot be reused.")
        self._entered = True
        try:
            if self.directory.is_symlink():
                raise FixtureError("The native fixture scratch directory cannot be a symlink.")
            self.directory.mkdir(parents=True, exist_ok=True, mode=0o700)
            self._private = Path(tempfile.mkdtemp(prefix="ex-agent-https-", dir=self.directory))
            self._private.chmod(0o700)
            self.ca_certificate, certificate, key = _make_certificates(self._private)
            self._ca_sha256 = hashlib.sha256(self.ca_certificate.read_bytes()).hexdigest()
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            context.minimum_version = ssl.TLSVersion.TLSv1_2
            context.load_cert_chain(certificate, key)
            self._proxy = _HttpsProxy(context)
            self.port = int(self._proxy.server_address[1])
            self.origin = f"https://127.0.0.1:{self.port}"
            self.token = secrets.token_urlsafe(48)
            config = self._private / "service.toml"
            _private_file(config, "\n".join([
                'listen = "127.0.0.1:0"',
                'bearer_token_env = "EX_AGENT_TEST_SERVICE_TOKEN"',
                "",
                "[engine]",
                f"state_dir = {json.dumps(str(self._private / 'state'))}",
                'allowed_profiles = ["basic"]',
                'allowed_connections = ["mock"]',
                "allowed_workspaces = []",
                "allowed_workers = []",
                "",
                "[browser]",
                f"origin = {json.dumps(self.origin)}",
                f"assets = {json.dumps(str(self.assets))}",
                "",
            ]))
            environment = os.environ.copy()
            environment["EX_AGENT_TEST_SERVICE_TOKEN"] = self.token
            self._process = subprocess.Popen(
                [str(self.service), "--config", str(config)],
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                env=environment, close_fds=True,
            )
            ready = queue.Queue(maxsize=1)

            def drain_stdout() -> None:
                announced = False
                try:
                    for line in iter(lambda: self._process.stdout.readline(8193), b""):
                        match = _READY.fullmatch(line)
                        if match and not announced:
                            ready.put(int(match[1]))
                            announced = True
                except (OSError, ValueError):
                    pass
                finally:
                    if not announced:
                        ready.put(None)

            self._stdout_thread = threading.Thread(
                target=drain_stdout, name="ex-agent-fixture-output", daemon=True
            )
            self._stdout_thread.start()
            try:
                backend_port = ready.get(timeout=30)
            except queue.Empty:
                raise FixtureError("EX Agent did not announce native fixture readiness.") from None
            if (
                backend_port is None or not 0 < backend_port < 65536
                or self._process.poll() is not None
            ):
                raise FixtureError("EX Agent exited before native fixture readiness.")
            self._proxy.backend_port = backend_port
            self._proxy_thread = threading.Thread(
                target=lambda: self._proxy.serve_forever(poll_interval=0.1),
                name="ex-agent-fixture-https", daemon=True,
            )
            self._proxy_thread.start()
            self._verify_health()
            return self
        except BaseException as original:
            try:
                self.close()
            except FixtureError:
                if hasattr(original, "add_note"):
                    original.add_note("Native fixture startup cleanup was not confirmed.")
            raise

    def _verify_health(self) -> None:
        context = ssl.create_default_context(cafile=str(self.ca_certificate))
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if self._process.poll() is not None:
                raise FixtureError("EX Agent exited during native fixture health verification.")
            connection = http.client.HTTPSConnection(
                "127.0.0.1", self.port, context=context, timeout=5
            )
            try:
                # Readiness authenticates itself; forwarded native requests
                # receive no headers or credentials from this proxy.
                connection.request(
                    "GET", "/v1/health",
                    headers={"Authorization": f"Bearer {self.token}"},
                )
                response = connection.getresponse()
                body = response.read(4097)
                if (
                    response.status == 200 and len(body) <= 4096
                    and json.loads(body).get("api_version") == 1
                ):
                    return
            except (OSError, http.client.HTTPException, ValueError):
                pass
            finally:
                connection.close()
            time.sleep(0.1)
        raise FixtureError("The trusted native fixture health check did not pass.")

    def _read_api(self, path: str) -> dict:
        connection = http.client.HTTPConnection("127.0.0.1", self._proxy.backend_port, timeout=10)
        try:
            connection.request("GET", path, headers={"Authorization": "Bearer " + self.token})
            response = connection.getresponse()
            content = response.read(MAX_RESPONSE + 1)
            if response.status != 200 or len(content) > MAX_RESPONSE:
                raise FixtureError("The read-only native durable state check failed.")
            return json.loads(content)
        finally:
            connection.close()

    def verify_native_chain(self, root: Path, revision: str) -> dict:
        """Observe the UI-created task only; this method never creates or runs one."""
        head = subprocess.run(["git", "-C", str(root), "rev-parse", "HEAD"],
                              check=True, text=True, capture_output=True, timeout=20).stdout.strip()
        if re.fullmatch(r"[0-9a-f]{40}", revision) is None or head != revision:
            raise FixtureError("The native task source differs from the checked-out commit.")
        sessions = self._read_api("/v1/sessions")
        if sessions.get("has_more") or len(sessions.get("sessions", [])) != 1:
            raise FixtureError("Expected one conversation created by the actual native application.")
        identifier = sessions["sessions"][0]["config"]["id"]
        if re.fullmatch(r"[A-Za-z0-9_-]+", identifier) is None:
            raise FixtureError("Invalid native conversation identity.")
        view = self._read_api("/v1/sessions/" + identifier)
        report = view.get("report") or {}
        if (view.get("id") != identifier or view.get("state") != "completed"
                or view.get("cleanup_confirmed") is not True
                or report.get("status") != "completed" or report.get("final_answer") != "结果：600"):
            raise FixtureError("The native task did not finish with its actual tool result and confirmed cleanup.")
        request_id = view.get("request_id")
        if not isinstance(request_id, str) or re.fullmatch(r"[A-Za-z0-9_-]+", request_id) is None:
            raise FixtureError("Invalid native request identity.")
        receipt = self._read_api(f"/v1/sessions/{identifier}/requests/{request_id}")
        if (receipt.get("prompt") != "/chain" or receipt.get("admitted") is not True
                or receipt.get("session_id") != identifier or receipt.get("request_id") != request_id):
            raise FixtureError("The native task receipt differs from the actual submission.")
        cursor = 0
        events = []
        while True:
            page = self._read_api(f"/v1/sessions/{identifier}/events?after={cursor}&limit=100")
            if not isinstance(page.get("events"), list):
                raise FixtureError("The native event page is invalid.")
            for event in page["events"]:
                if (event.get("version") != 2 or event.get("session_id") != identifier
                        or event.get("sequence") != cursor + 1):
                    raise FixtureError("The native event cursor or source identity is inconsistent.")
                cursor = event["sequence"]
                events.append(event)
            if page.get("next_cursor") != cursor or len(events) > 2000:
                raise FixtureError("The native event history exceeds its expected bounds.")
            if not page.get("has_more"):
                break
            if not page["events"]:
                raise FixtureError("The native event cursor did not advance.")
        if not events or self._read_api(f"/v1/sessions/{identifier}/events?after={cursor}&limit=100").get("events") != []:
            raise FixtureError("The native event cursor did not resume at the actual task boundary.")
        prompts = [item["event"].get("text") for item in events if item["event"].get("kind") == "user_message"]
        tools = [item["event"]["result"] for item in events if item["event"].get("kind") == "tool_finished"]
        if prompts != ["/chain"] or [(value.get("name"), value.get("output", {}).get("value")) for value in tools] != [("add", 300), ("multiply", 600)]:
            raise FixtureError("The durable native task is missing the original input or tool results.")
        for method, path in [("POST", "/api/auth"), ("POST", "/api/v1/sessions"),
                             ("POST", f"/api/v1/sessions/{identifier}/runs")]:
            if not any(m == method and p == path and status == 200 for m, p, status in self._proxy.requests):
                raise FixtureError("The actual native HTTPS controls did not complete a required operation.")
        self._native_task = {"real_service": True, "model_fixture": "mock", "result": "600",
                             "session_id": identifier, "event_cursor": cursor,
                             "request_receipt_verified": True, "cleanup_confirmed": True,
                             "service_sha256": hashlib.sha256(self.service.read_bytes()).hexdigest(),
                             "commit": revision}
        return self._native_task

    def public_metadata(self) -> dict:
        return {
            "fixture": "ex-agent-native-https",
            "origin": self.origin,
            "tls": "normal platform trust with a disposable fixture CA",
            "ca_sha256": self._ca_sha256,
            "execution": "real EX Agent service; basic/mock",
            "live_provider": "NOT_RUN",
        }

    def close(self) -> None:
        if self._closed:
            return
        errors = []
        if self._proxy is not None:
            if self._proxy_thread is not None and self._proxy_thread.is_alive():
                self._proxy.shutdown()
                self._proxy_thread.join(timeout=25)
                if self._proxy_thread.is_alive():
                    errors.append("The native HTTPS proxy did not stop.")
            self._proxy.server_close()
        if self._process is not None:
            if self._process.poll() is None:
                try:
                    self._process.send_signal(signal.SIGINT)
                    self._process.wait(timeout=35)
                except (OSError, subprocess.TimeoutExpired):
                    errors.append("EX Agent graceful fixture cleanup was not confirmed.")
                    # Contain failure without counting forced cleanup as success.
                    try:
                        self._process.terminate()
                        self._process.wait(timeout=5)
                    except (OSError, subprocess.TimeoutExpired):
                        try:
                            self._process.kill()
                            self._process.wait(timeout=5)
                        except (OSError, subprocess.TimeoutExpired):
                            errors.append("The failed fixture process did not stop.")
            if self._process.poll() is not None:
                if self._process.returncode != 0:
                    errors.append("EX Agent fixture exited with a nonzero status.")
                if self._stdout_thread is not None:
                    self._stdout_thread.join(timeout=2)
                if self._process.stdout is not None:
                    self._process.stdout.close()
        if errors:
            raise FixtureError(" ".join(errors))
        if self._private is not None:
            try:
                shutil.rmtree(self._private)
            except OSError:
                raise FixtureError("The private native fixture files could not be removed.") from None
        self.token = ""
        if self._native_task is not None:
            self._native_task["service_exit_code"] = self._process.returncode
        self._closed = True

    def __exit__(self, exception_type, exception, traceback) -> bool:
        try:
            self.close()
        except FixtureError:
            if exception is None:
                raise
            if hasattr(exception, "add_note"):
                exception.add_note("Native fixture cleanup did not confirm a graceful exit.")
        return False
