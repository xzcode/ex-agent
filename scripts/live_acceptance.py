#!/usr/bin/env python3
"""Run explicitly authorized live acceptance through the actual HTTP API v1.

Python 3.11+, Linux and the built ex-agent-service binary are required. Credentials
are read from a private file on the execution host, never from command arguments.
--prepare-only checks host setup/API sessions without making any model request.
Each invocation owns a new private directory; interrupted runs are never replayed.
Only the small sanitized report is printed. Raw service logs/state stay private.
"""
from __future__ import annotations

import argparse
import ast
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shlex
import shutil
import signal
import socket
import stat
import subprocess
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

from release_support import source_fingerprint


PROVIDERS = {"chat_completions", "openai_responses", "anthropic", "gemini"}
ERROR_KINDS = {
    "invalid_request", "unsupported", "authentication", "rate_limit", "transport",
    "protocol", "provider", "cancelled", "timeout",
}
CREDENTIAL_KEYS = {
    "EX_AGENT_PROVIDER", "EX_AGENT_BASE_URL", "EX_AGENT_MODEL", "EX_AGENT_API_KEY",
}
BROKEN_SOURCE = "def add(a, b):\n    return a - b\n"
FIXED_SOURCE = "def add(a, b):\n    return a + b\n"
TEST_SOURCE = (
    "from calc import add\n"
    "assert add(100, 200) == 300\n"
    "assert add(-4, 4) == 0\n"
    "assert add(0, 0) == 0\n"
    "assert add(-4, -6) == -10\n"
    "print('EX_AGENT_TEST_OK')\n"
)
ISOLATION_BACKEND = "linux-namespaces-chroot-seccomp-v1"


class CheckFailed(Exception):
    """A fixed, non-sensitive machine-readable reason; never wrap raw exceptions."""


def require(condition: bool, code: str) -> None:
    if not condition:
        raise CheckFailed(code)


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def private_write(path: Path, content: str) -> None:
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
        handle.write(content)


def read_credentials(path: Path | None, optional: bool) -> tuple[dict[str, str], bool]:
    if path is None:
        require(optional, "credentials_file_required")
        return {}, False
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, "credentials_file_not_regular")
    require(not info.st_mode & 0o077 and info.st_uid == os.getuid(), "credentials_file_not_private")
    require(info.st_size <= 32_768, "credentials_file_too_large")
    values: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("export "):
            line = line[7:].strip()
        require("=" in line, "credentials_syntax")
        key, value = line.split("=", 1)
        key, value = key.strip(), value.strip()
        require(key in CREDENTIAL_KEYS and key not in values, "credentials_fields")
        # Parse quoting only. Never source, expand variables or execute this file.
        if value.startswith(("'", '"')):
            pieces = shlex.split(value, comments=False, posix=True)
            require(len(pieces) == 1, "credentials_quoting")
            value = pieces[0]
        require(not any(ord(c) < 32 or ord(c) == 127 for c in value), "credentials_control_character")
        values[key] = value
    complete = all(values.get(key) for key in CREDENTIAL_KEYS)
    if not complete and optional:
        return {}, False
    require(complete, "credentials_incomplete")
    require(values["EX_AGENT_PROVIDER"] in PROVIDERS, "provider_unsupported")
    require(len(values["EX_AGENT_MODEL"]) <= 256, "model_id_too_long")
    url = urllib.parse.urlsplit(values["EX_AGENT_BASE_URL"])
    require(url.scheme == "https" and bool(url.hostname) and not url.username
            and not url.password and not url.query and not url.fragment, "provider_https_url_required")
    require(len(values["EX_AGENT_API_KEY"]) <= 16_384, "credential_too_long")
    return values, True


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise CheckFailed("api_redirect_refused")


class Api:
    def __init__(self, port: int, token: str):
        self.base = f"http://127.0.0.1:{port}/v1"
        self.token = token
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())

    def request(self, method: str, path: str, body: dict | None = None) -> dict:
        data = None if body is None else json.dumps(body, ensure_ascii=True).encode()
        request = urllib.request.Request(
            self.base + path, data=data, method=method,
            headers={"Authorization": "Bearer " + self.token, "Content-Type": "application/json"},
        )
        try:
            with self.opener.open(request, timeout=15) as response:
                raw = response.read(8_388_609)
                require(len(raw) <= 8_388_608, "api_response_too_large")
                require(response.headers.get_content_type() == "application/json", "api_content_type")
                value = json.loads(raw)
                require(isinstance(value, dict), "api_response_shape")
                return value
        except urllib.error.HTTPError as error:
            # Never print the response body, URL, request headers, or raw exception.
            raise CheckFailed(f"api_http_{error.code}") from None
        except (urllib.error.URLError, TimeoutError, OSError):
            # A failed POST is ambiguous. The caller must inspect durable state;
            # this client never automatically repeats a submitted operation.
            raise CheckFailed("api_transport_unknown") from None


class Evidence:
    def __init__(self, session: str):
        self.session = session
        self.events: list[dict] = []
        self.cursor = 0

    def update(self, api: Api) -> None:
        for _ in range(100):
            page = api.request("GET", f"/sessions/{self.session}/events?after={self.cursor}&limit=100")
            events = page.get("events")
            require(isinstance(events, list), "events_shape")
            for event in events:
                require(event.get("version") == 2 and event.get("session_id") == self.session,
                        "event_identity")
                require(event.get("sequence") == self.cursor + 1, "event_sequence_gap")
                require(event.get("run_id") == 1, "event_run_identity")
                self.cursor += 1
                self.events.append(event)
            require(page.get("next_cursor") == self.cursor, "event_cursor_mismatch")
            if not page.get("has_more"):
                return
            require(bool(events), "event_cursor_stalled")
        raise CheckFailed("events_limit")

    def finished(self, name: str | None = None) -> list[tuple[int, dict]]:
        return [
            (event["sequence"], event["event"]["result"])
            for event in self.events
            if event["event"].get("kind") == "tool_finished"
            and (name is None or event["event"]["result"].get("name") == name)
        ]

    def counts(self) -> dict:
        kinds = [event["event"].get("kind") for event in self.events]
        errors = sorted({
            event["event"].get("error", {}).get("kind") for event in self.events
            if event["event"].get("kind") == "model_failed"
        } & ERROR_KINDS)
        return {"model_requests": kinds.count("model_requested"),
                "tool_calls": kinds.count("tool_started"),
                "tool_results": kinds.count("tool_finished"), "provider_error_kinds": errors}

    def call_evidence(self, call_id: str, name: str, result_sequence: int) -> tuple[int, dict]:
        for event in reversed(self.events):
            if event["sequence"] < result_sequence and event["event"].get("kind") == "model_turn_received":
                for call in event["event"]["turn"].get("calls", []):
                    if call.get("id") == call_id and call.get("name") == name:
                        value = json.loads(call["arguments"])
                        require(isinstance(value, dict), "tool_arguments_shape")
                        return event["sequence"], value
        raise CheckFailed("tool_call_evidence_missing")


def process_result(result: dict) -> dict:
    output = result.get("output", {})
    require(isinstance(output, dict) and output.get("executed") is True,
            "isolated_process_did_not_execute")
    require(output.get("isolation_backend") == ISOLATION_BACKEND, "isolation_backend_mismatch")
    require(not any(output.get(key) is not False for key in
                    ("timed_out", "cancelled", "output_truncated", "pty")), "process_incomplete")
    require(type(output.get("exit_code")) is int, "process_exit_unknown")
    return output


class ApprovalGate:
    """Host authority: exact prepared action plus narrow, independent test checks."""
    def __init__(self, profile: str, workspace: Path | None, python: str):
        self.profile, self.workspace = profile, workspace
        self.shell = {"program": python, "args": ["-B", "test_calc.py"], "cwd": ".",
                      "env": {}, "stdin": None, "timeout_ms": 10_000,
                      "max_output_bytes": 65_536, "pty": False}
        self.environment: str | None = None
        self.approved: set[str] = set()

    def check_coding_files(self) -> None:
        require(self.workspace is not None, "coding_workspace_missing")
        require(sorted(p.name for p in self.workspace.iterdir()) == ["calc.py", "test_calc.py"],
                "coding_unexpected_artifact")
        test = self.workspace / "test_calc.py"
        require(test.is_file() and not test.is_symlink() and test.stat().st_nlink == 1
                and sha(test.read_bytes()) == sha(TEST_SOURCE.encode()), "test_file_changed")
        source = self.workspace / "calc.py"
        require(source.is_file() and not source.is_symlink() and source.stat().st_nlink == 1,
                "source_file_changed_identity")

    @staticmethod
    def safe_fixed_source(source: str) -> bool:
        if not isinstance(source, str) or len(source) > 4096:
            return False
        try:
            # Python executes the UTF-8 bytes written by file_write, including
            # its coding-cookie decoding. Parsing a Unicode string would skip
            # that decoding and could hide executable lines in an encoded comment.
            return ast.dump(ast.parse(source.encode("utf-8")), include_attributes=False) == ast.dump(
                ast.parse(FIXED_SOURCE.encode("utf-8")), include_attributes=False)
        except (SyntaxError, ValueError, RecursionError):
            return False

    def allow(self, pending: dict, evidence: Evidence) -> None:
        require(self.workspace is not None and pending.get("workspace") == str(self.workspace),
                "approval_workspace_mismatch")
        fingerprint = pending.get("fingerprint", "")
        require(isinstance(fingerprint, str) and re.fullmatch(r"[0-9a-f]{64}", fingerprint) is not None,
                "approval_fingerprint_invalid")
        environment = pending.get("environment_id")
        require(isinstance(environment, str) and bool(environment), "approval_environment_missing")
        if self.environment is None:
            self.environment = environment
        require(environment == self.environment, "approval_environment_changed")
        name, arguments = pending.get("tool_name"), pending.get("arguments")
        require(isinstance(arguments, dict), "approval_arguments_invalid")
        if self.profile == "coding":
            self.check_coding_files()
            source = (self.workspace / "calc.py").read_text(encoding="utf-8")
            if name == "shell_run":
                # Missing optional fields have the documented Rust ProcessSpec defaults.
                normalized = {"cwd": ".", "env": {}, "stdin": None, "timeout_ms": 30_000,
                              "max_output_bytes": 1_048_576, "pty": False, **arguments}
                require(normalized == self.shell, "shell_outside_fixed_command")
                require(source == BROKEN_SOURCE or self.safe_fixed_source(source), "source_not_safe_to_execute")
                return
            require(name == "file_write", "coding_action_not_allowed")
            require(set(arguments) == {"path", "content", "expected_sha256"}
                    and arguments["path"] == "calc.py"
                    and arguments["expected_sha256"] == sha(BROKEN_SOURCE.encode())
                    and source == BROKEN_SOURCE and self.safe_fixed_source(arguments["content"]),
                    "coding_write_outside_expected_change")
            failures = [result for _, result in evidence.finished("shell_run")
                        if process_result(result)["exit_code"] == 1
                        and "AssertionError" in result["output"].get("stderr", "")]
            require(bool(failures), "test_failure_required_before_fix")
            return
        require(self.profile == "office", "profile_action_not_allowed")
        require(arguments.get("expected_sha256") is None, "office_overwrite_not_allowed")
        if name == "office_write_csv":
            require(set(arguments) <= {"path", "columns", "rows", "expected_sha256"}
                    and arguments.get("path") == "sales.csv"
                    and arguments.get("columns") == ["item", "amount"]
                    and arguments.get("rows") == [["first", 100], ["second", 200]],
                    "csv_outside_fixed_dataset")
        elif name == "office_write_report":
            require(set(arguments) <= {"path", "title", "sections", "expected_sha256"}
                    and arguments.get("path") == "report.md"
                    and arguments.get("title") == "Sales report"
                    and arguments.get("sections") == [
                        {"heading": "Results", "body": "Two items: 100 and 200. Total: 300."}],
                    "report_outside_fixed_content")
        else:
            raise CheckFailed("office_action_not_allowed")
        require(not (self.workspace / arguments["path"]).exists(), "office_existing_artifact")


class Acceptance:
    def __init__(self, args, credentials: dict[str, str], complete: bool):
        root = args.root.resolve()
        root.mkdir(parents=True, exist_ok=True, mode=0o700)
        require(not root.stat().st_mode & 0o077, "task_root_not_private")
        self.directory = Path(tempfile.mkdtemp(prefix="run-", dir=root))
        self.args, self.credentials, self.complete = args, credentials, complete
        self.process: subprocess.Popen | None = None
        self.api: Api | None = None
        self.active: tuple[str, str] | None = None
        self.evidence: Evidence | None = None
        self.cleanup = True
        self.results: dict[str, dict] = {}
        self.workspaces = {profile: self.directory / profile for profile in ("coding", "office")}
        for workspace in self.workspaces.values():
            workspace.mkdir(mode=0o700)
        private_write(self.workspaces["coding"] / "calc.py", BROKEN_SOURCE)
        private_write(self.workspaces["coding"] / "test_calc.py", TEST_SOURCE)
        (self.workspaces["coding"] / "test_calc.py").chmod(0o400)
        python = shutil.which("python3")
        require(python is not None, "python3_missing")
        self.python = str(Path(python).resolve())
        self.binary = args.service_binary.resolve(strict=True)

    def start(self) -> None:
        value = lambda text: json.dumps(str(text), ensure_ascii=True)
        live = self.complete
        config = [
            'default_connection = "live"',
            'instructions = "Follow the requested task and use actual tools. Do not claim success without tool evidence. Host approval is required for every side effect. Never change tests."',
            "[runtime]", "max_attempts = 12", "max_retries = 1", "max_tool_calls = 20",
            "max_output_tokens = 4096", "parallel_tool_calls = false",
            "model_timeout_ms = 120000", "run_timeout_ms = 600000", "tool_timeout_ms = 30000",
            "[connections.live]",
            "provider = " + value(self.credentials["EX_AGENT_PROVIDER"] if live else "mock"),
            "model = " + value(self.credentials["EX_AGENT_MODEL"] if live else "preflight-only"),
        ]
        if live:
            config += ["[connections.live.http]", "base_url = " + value(self.credentials["EX_AGENT_BASE_URL"]),
                       'api_key_env = "EX_AGENT_API_KEY"']
            if self.credentials["EX_AGENT_PROVIDER"] == "chat_completions":
                config += ["[connections.live.chat]", "include_usage = true", "send_store = false",
                           "send_parallel_tool_calls = false", "parallel_tool_calls = false",
                           "strict_tools = false", 'max_tokens_field = "max_tokens"']
        config += ["[profile]", 'kind = "coding"', "project_instructions = false",
                   'active_tools = ["file_read", "file_write", "shell_run"]']
        model_config = self.directory / "model.toml"
        private_write(model_config, "\n".join(config) + "\n")
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            port = listener.getsockname()[1]
        service_config = self.directory / "service.toml"
        private_write(service_config, "\n".join([
            f'listen = "127.0.0.1:{port}"', 'bearer_token_env = "EX_AGENT_SERVICE_TOKEN"',
            "[engine]", "state_dir = " + value(self.directory / "state"),
            "engine_config = " + value(model_config),
            'allowed_profiles = ["basic", "coding", "office"]', 'allowed_connections = ["live"]',
            "allowed_workspaces = " + json.dumps([str(path) for path in self.workspaces.values()]),
            "max_concurrent_runs = 1", "max_loaded_sessions = 8", "max_prompt_bytes = 16384", "",
        ]))
        token = secrets.token_urlsafe(48)
        environment = {key: value for key, value in os.environ.items()
                       if key in {"PATH", "LANG", "LC_ALL", "SSL_CERT_FILE", "SSL_CERT_DIR"}}
        environment["EX_AGENT_SERVICE_TOKEN"] = token
        if live:
            environment["EX_AGENT_API_KEY"] = self.credentials["EX_AGENT_API_KEY"]
        log_path = self.directory / "service.log"
        descriptor = os.open(log_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(descriptor, "wb") as log:
            self.process = subprocess.Popen([str(self.binary), "--config", str(service_config)],
                                            stdin=subprocess.DEVNULL, stdout=log, stderr=log,
                                            env=environment, cwd=self.directory)
        self.api = Api(port, token)
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            require(self.process.poll() is None, "service_start_failed")
            try:
                require(self.api.request("GET", "/health").get("api_version") == 1, "api_version_mismatch")
                return
            except CheckFailed as error:
                if str(error) != "api_transport_unknown":
                    raise
            time.sleep(0.1)
        raise CheckFailed("service_start_timeout")

    def create(self, profile: str) -> tuple[str, Path | None]:
        session = "live-" + profile + "-" + uuid.uuid4().hex
        workspace = self.workspaces.get(profile)
        view = self.api.request("POST", "/sessions", {
            "id": session, "profile": profile, "connection": "live",
            "workspace": str(workspace) if workspace else None,
        })
        require(view.get("id") == session and view.get("state") == "idle", "create_identity")
        return session, workspace

    def run(self, profile: str, prompt: str) -> None:
        record = {"status": "failed"}
        self.results[profile] = record
        session, workspace = self.create(profile)
        request = uuid.uuid4().hex
        self.active = session, request
        self.cleanup = False
        self.evidence = Evidence(session)
        gate = ApprovalGate(profile, workspace, self.python)
        try:
            receipt = self.api.request("POST", f"/sessions/{session}/runs",
                                       {"request_id": request, "prompt": prompt})
            require(receipt.get("session_id") == session and receipt.get("request_id") == request,
                    "run_receipt_identity")
            deadline = time.monotonic() + self.args.run_timeout
            while time.monotonic() < deadline:
                view = self.api.request("GET", f"/sessions/{session}")
                require(view.get("id") == session and view.get("request_id") == request,
                        "run_state_identity")
                self.evidence.update(self.api)
                state = view.get("state")
                require(state in {"running", "waiting_approval", "completed", "failed", "cancelled", "unknown"},
                        "run_state_unsupported")
                require(state != "unknown", "run_outcome_unknown")
                if state == "waiting_approval":
                    pending = view.get("pending")
                    require(isinstance(pending, dict), "pending_missing")
                    if pending.get("fingerprint") not in gate.approved:
                        decision = {"request_id": request, "fingerprint": pending.get("fingerprint")}
                        try:
                            gate.allow(pending, self.evidence)
                        except CheckFailed:
                            self.api.request("POST", f"/sessions/{session}/deny", decision)
                            raise
                        self.api.request("POST", f"/sessions/{session}/approve", decision)
                        gate.approved.add(pending["fingerprint"])
                elif state in {"completed", "failed", "cancelled"}:
                    require(view.get("cleanup_confirmed") is True, "terminal_cleanup_unconfirmed")
                    self.cleanup = True
                    self.active = None
                    require(state == "completed", "run_" + state)
                    report = view.get("report") or {}
                    require(report.get("session_id") == session and report.get("run_id") == 1
                            and report.get("status") == "completed", "terminal_report_identity")
                    self.evidence.update(self.api)
                    self.verify(profile, gate, record)
                    record["status"] = "passed"
                    return
                time.sleep(0.1)
            raise CheckFailed("acceptance_timeout")
        except CheckFailed as error:
            record["reason_code"] = str(error)
            raise
        finally:
            record.update(self.evidence.counts())

    def verify(self, profile: str, gate: ApprovalGate, record: dict) -> None:
        require(self.evidence.counts()["model_requests"] > 0, "model_request_evidence_missing")
        require(not any(e["event"].get("kind") == "tool_unknown" for e in self.evidence.events),
                "tool_outcome_unknown")
        if profile == "basic":
            results = self.evidence.finished()
            require(len(results) == 2, "arithmetic_tool_count")
            calls = []
            for (result_sequence, result), name, arguments, answer in zip(
                results, ["add", "multiply"], [{"a": 100, "b": 200}, {"a": 300, "b": 2}], [300, 600],
            ):
                require(result.get("name") == name and result.get("is_error") is False
                        and result.get("output") == {"value": answer}, "arithmetic_result")
                sequence, actual = self.evidence.call_evidence(result["call_id"], name, result_sequence)
                require(actual == arguments, "arithmetic_arguments")
                calls.append(sequence)
            require(calls[1] > results[0][0] and self.evidence.counts()["model_requests"] >= 3,
                    "arithmetic_model_feedback_missing")
            record["model_read_tool_feedback"] = True
            return
        workspace = self.workspaces[profile]
        if profile == "coding":
            gate.check_coding_files()
            require(gate.safe_fixed_source((workspace / "calc.py").read_text()), "source_fix_missing")
            writes = self.evidence.finished("file_write")
            shells = self.evidence.finished("shell_run")
            require(len(writes) == 1 and writes[0][1].get("is_error") is False, "coding_write_evidence")
            require(len(shells) == 2 and shells[0][0] < writes[0][0] < shells[1][0], "test_sequence")
            before, after = [process_result(result) for _, result in shells]
            require(before["exit_code"] == 1 and "AssertionError" in before.get("stderr", "")
                    and shells[0][1].get("is_error") is True,
                    "initial_test_did_not_fail")
            require(after["exit_code"] == 0 and shells[1][1].get("is_error") is False
                    and after.get("stdout", "").strip() == "EX_AGENT_TEST_OK", "fixed_test_did_not_pass")
            record["test_failed_before_fix"] = True
            record["test_passed_after_fix"] = True
            record["test_file_unchanged"] = True
            record["isolation_backend"] = ISOLATION_BACKEND
            names = ["calc.py", "test_calc.py"]
        else:
            require(sorted(p.name for p in workspace.iterdir()) == ["report.md", "sales.csv"],
                    "office_unexpected_artifact")
            for name in ("office_write_report", "office_write_csv"):
                results = self.evidence.finished(name)
                require(len(results) == 1 and results[0][1].get("is_error") is False, "office_tool_evidence")
            with (workspace / "sales.csv").open(newline="", encoding="utf-8") as handle:
                rows = list(csv.reader(handle))
            require(rows == [["item", "amount"], ["first", "100"], ["second", "200"]]
                    and sum(int(row[1]) for row in rows[1:]) == 300, "csv_readback_mismatch")
            require((workspace / "report.md").read_text(encoding="utf-8")
                    == "# Sales report\n\n## Results\n\nTwo items: 100 and 200. Total: 300.\n",
                    "markdown_readback_mismatch")
            record["independent_total"] = 300
            names = ["report.md", "sales.csv"]
        record["artifacts"] = {name: {"sha256": sha((workspace / name).read_bytes()),
                                      "bytes": (workspace / name).stat().st_size} for name in names}

    def stop(self) -> None:
        if self.active and self.api:
            session, request = self.active
            try:
                view = self.api.request("GET", f"/sessions/{session}")
                if view.get("state") in {"running", "waiting_approval"}:
                    self.api.request("POST", f"/sessions/{session}/cancel", {"request_id": request})
                deadline = time.monotonic() + 35
                while time.monotonic() < deadline:
                    view = self.api.request("GET", f"/sessions/{session}")
                    if view.get("state") == "unknown":
                        break
                    if view.get("state") in {"completed", "failed", "cancelled"}:
                        self.cleanup = view.get("cleanup_confirmed") is True
                        break
                    time.sleep(0.2)
            except (CheckFailed, ValueError, OSError):
                self.cleanup = False
        if self.process:
            if self.process.poll() is None:
                self.process.send_signal(signal.SIGINT)
            try:
                if self.process.wait(timeout=40) != 0:
                    self.cleanup = False
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=5)
                self.cleanup = False


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--service-binary", type=Path, required=True)
    parser.add_argument("--credentials-file", type=Path)
    parser.add_argument("--root", type=Path, required=True, help="private 0700 parent for new runs")
    parser.add_argument("--report", type=Path, help="new private JSON report; never replaces an old report")
    parser.add_argument("--prepare-only", action="store_true", help="no model calls; start API and create host sessions")
    parser.add_argument("--run-timeout", type=int, default=600, choices=range(30, 1801), metavar="SECONDS")
    args = parser.parse_args()
    os.umask(0o077)
    report: dict = {"schema_version": 1, "status": "failed", "checks": {}, "cleanup_confirmed": True}
    acceptance = None
    try:
        credentials, complete = read_credentials(args.credentials_file, args.prepare_only)
        report["credentials_complete"] = complete
        if complete:
            report.update(provider=credentials["EX_AGENT_PROVIDER"], model=credentials["EX_AGENT_MODEL"])
        repository = Path(__file__).resolve().parents[1]
        commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=repository, check=True,
                                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
                                timeout=10).stdout.strip()
        require(re.fullmatch(r"[0-9a-f]{40}", commit) is not None, "source_commit_invalid")
        fingerprint = source_fingerprint(repository)
        report.update(tested_commit=commit, source_fingerprint=fingerprint)
        if not args.prepare_only:
            require(source_fingerprint(repository, commit) == fingerprint, "source_differs_from_tested_commit")
        acceptance = Acceptance(args, credentials, complete)
        report["service_binary_sha256"] = sha(acceptance.binary.read_bytes())
        acceptance.start()
        if args.prepare_only:
            for profile in ("basic", "coding", "office"):
                acceptance.create(profile)
            report.update(status="prepared", model_requests=0, host_sessions_ready=True)
        else:
            acceptance.run("basic", "Use the add tool with a=100, b=200. After seeing its result, "
                           "use multiply with a=300, b=2. Then report the result. Exactly these two tool calls are needed.")
            command = json.dumps(ApprovalGate("coding", acceptance.workspaces["coding"], acceptance.python).shell)
            acceptance.run("coding", "Fix the existing add function in calc.py. Required order: "
                           "first run the existing test_calc.py and observe its failure; read calc.py to obtain its SHA-256; "
                           "replace only calc.py using file_write with that expected_sha256 so add returns a + b; "
                           "run the same test again and report success only after it passes. "
                           "Do not create, edit, delete or execute any other file. Never change test_calc.py. "
                           "The only permitted shell_run arguments are exactly: " + command + ". "
                           "Make exactly two shell_run calls, one before and one after the single source write. "
                           "Keep calc.py limited to def add(a, b): followed by return a + b, with no other executable code.")
            acceptance.run("office", "Create two new real files with the office tools. "
                           "Use office_write_csv with path sales.csv, columns [\"item\",\"amount\"], "
                           "rows [[\"first\",100],[\"second\",200]]. "
                           "Use office_write_report with path report.md, title Sales report, "
                           "sections [{\"heading\":\"Results\",\"body\":\"Two items: 100 and 200. Total: 300.\"}]. "
                           "Do not change these names, values or texts, and do not create any other file. "
                           "Read both files back and check that the amounts sum to 300 before your final answer.")
            require(source_fingerprint(repository) == fingerprint, "source_changed_during_acceptance")
            report["status"] = "passed"
    except CheckFailed as error:
        report["reason_code"] = str(error)
        if str(error).startswith("credentials_"):
            report["status"] = "blocked"
    except (KeyboardInterrupt, Exception):
        # Raw exceptions can include credentials, provider bodies or model content.
        report["reason_code"] = "host_exception_inspect_private_state"
    finally:
        if acceptance:
            try:
                acceptance.stop()
            except Exception:
                acceptance.cleanup = False
            report["checks"] = acceptance.results
            report["cleanup_confirmed"] = acceptance.cleanup
            if not acceptance.cleanup:
                report["status"] = "failed"
                report["cleanup_reason"] = "unknown_or_unconfirmed_preserve_private_state"
        rendered = json.dumps(report, indent=2, ensure_ascii=True) + "\n"
        try:
            destination = args.report or (acceptance.directory / "report.json" if acceptance else None)
            if destination:
                private_write(destination, rendered)
        except Exception:
            report["status"] = "failed"
            report["report_write_failed"] = True
            rendered = json.dumps(report, indent=2, ensure_ascii=True) + "\n"
        print(rendered, end="")
    return 0 if report["status"] in {"passed", "prepared"} else 1


if __name__ == "__main__":
    raise SystemExit(main())
