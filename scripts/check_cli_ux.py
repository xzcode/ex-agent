"""Exercise the actual CLI in a Unix PTY; models are mock or a loopback fixture.

Build first: cargo build --locked -p agent-cli
Run: python3 scripts/check_cli_ux.py [--binary target/debug/ex-agent]
"""
import argparse
import errno
import json
import os
from pathlib import Path
import pty
import re
import select
import subprocess
import tempfile
import termios
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


ROOT = Path(__file__).resolve().parents[1]


def environment():
    env = os.environ.copy()
    for key in ("OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "COMPATIBLE_API_KEY"):
        env.pop(key, None)
    env["EX_AGENT_CLI_UX_FIXTURE_KEY"] = "offline-loopback-fixture-only"
    return env


class Terminal:
    def __init__(self, binary, *arguments):
        self.master, slave = pty.openpty()
        attributes = termios.tcgetattr(slave)
        attributes[3] &= ~(termios.ECHO | termios.ECHONL)
        termios.tcsetattr(slave, termios.TCSANOW, attributes)
        self.child = subprocess.Popen(
            [str(binary), *map(str, arguments)], stdin=slave, stdout=slave, stderr=slave,
            env=environment(), cwd=ROOT,
        )
        os.close(slave)
        try:
            self.welcome = self.until_prompt()
        except BaseException:
            self.close()
            raise

    def until_prompt(self):
        result = bytearray()
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            readable, _, _ = select.select([self.master], [], [], 0.1)
            if readable:
                try:
                    chunk = os.read(self.master, 65536)
                except OSError as error:
                    if error.errno != errno.EIO:
                        raise
                    break
                if not chunk:
                    break
                result.extend(chunk)
                if result.endswith(b"You> "):
                    return result.decode().replace("\r\n", "\n")
        raise AssertionError(f"CLI did not return to its prompt: {result.decode(errors='replace')}")

    def command(self, text):
        os.write(self.master, (text + "\n").encode())
        return self.until_prompt()

    def finish(self, expected=0):
        os.write(self.master, b"/exit\n")
        assert self.child.wait(timeout=5) == expected

    def close(self):
        if self.child.poll() is None:
            self.child.kill()
            self.child.wait(timeout=5)
        os.close(self.master)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def records(output, prefix):
    return [json.loads(line.split(prefix, 1)[1]) for line in output.splitlines() if prefix in line]


def check_terminal_and_script_modes(binary):
    with Terminal(binary, "--demo") as cli:
        assert "Session\n  ID" in cli.welcome and "Offline demo" in cli.welcome
        assert "Memory only" in cli.welcome
        help_text = cli.command("/help")
        assert all(title in help_text for title in (
            "Conversation", "Connection and status", "Tools and review", "Audit and help",
        ))
        assert "/retry-exhausted" in help_text and "/missing-usage" in help_text
        assert "Unknown command" in cli.command("/sttaus")
        assert "Usage: /status" in cli.command("/status extra")
        assert "Usage: /approve FINGERPRINT" in cli.command("/approve")
        assert "Usage: /say TEXT" in cli.command("/say")
        assert "Model requests  0" in cli.command("/stats")
        assert "Ready for a new prompt" in cli.command("/status")
        assert "* mock" in cli.command("/connections")
        result = cli.command("/chain")
        assert "结果：600" in result and "Run #1 · completed" in result
        assert "Run report: " not in result and "Tool calls      2" in result
        cli.command("/say\t/status")
        assert '"text": "/status"' in cli.command("/history")
        cli.finish()

    with Terminal(binary, "--demo") as cli:
        assert "· stopped" in cli.command("/truncated")
        cli.finish(expected=2)

    with Terminal(binary, "--demo", "--events") as cli:
        assert "Session: " in cli.welcome and "Offline demo" not in cli.welcome
        result = cli.command("/chain")
        report = records(result, "Run report: ")[0]
        events = records(result, "Event: ")
        assert report["final_answer"] == "结果：600"
        assert [event["sequence"] for event in events] == list(range(1, len(events) + 1))
        assert events[-1]["event"]["kind"] == "run_finished"
        cli.finish()

    piped = subprocess.run(
        [str(binary), "--demo"], input="/sttaus\n/stats\n/exit\n", text=True,
        capture_output=True, timeout=15, env=environment(), cwd=ROOT, check=True,
    )
    assert len(records(piped.stdout, "Run report: ")) == 1
    assert records(piped.stdout, "Session stats: ")[0]["attempts"] == 1
    assert "Unknown command" not in piped.stdout
    prompted = subprocess.run(
        [str(binary), "--demo", "--prompt", "/sttaus"], text=True,
        capture_output=True, timeout=15, env=environment(), cwd=ROOT, check=True,
    )
    assert records(prompted.stdout, "Run report: ")[0]["stats"]["attempts"] == 1
    print("PASS: human help/status, local typo handling, literal slash input, mock scenarios, exit code, pipe/event compatibility")


def stream(delta, reason):
    chunks = [
        {"id": "cli-ux", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": delta, "finish_reason": None}]},
        {"id": "cli-ux", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {}, "finish_reason": reason}]},
        {"id": "cli-ux", "object": "chat.completion.chunk", "choices": [], "usage": {"prompt_tokens": 20, "completion_tokens": 10, "total_tokens": 30}},
    ]
    return ("".join(f"data: {json.dumps(chunk)}\n\n" for chunk in chunks) + "data: [DONE]\n\n").encode()


def check_exact_approval(binary):
    content = "CLI terminal approval fixture.\n"
    requests = []

    class Fixture(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            assert self.path == "/v1/chat/completions"
            requests.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            if len(requests) == 1:
                response = stream({"role": "assistant", "tool_calls": [{
                    "index": 0, "id": "write-ux-result", "type": "function",
                    "function": {"name": "file_write", "arguments": json.dumps({"path": "result.txt", "content": content})},
                }]}, "tool_calls")
            else:
                response = stream({"role": "assistant", "content": "The fixture file was written."}, "stop")
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(response)))
            self.end_headers()
            self.wfile.write(response)

    server = ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        with tempfile.TemporaryDirectory(prefix="ex-agent-cli-ux-") as directory:
            root = Path(directory)
            workspace = root / "work"
            workspace.mkdir()
            config = root / "fixture.toml"
            config.write_text(
                'default_connection="fixture"\n[connections.fixture]\n'
                'provider="chat_completions"\nmodel="offline-fixture"\n'
                '[connections.fixture.http]\n'
                f'base_url="http://127.0.0.1:{server.server_port}/v1/"\n'
                'allow_insecure_localhost=true\napi_key_env="EX_AGENT_CLI_UX_FIXTURE_KEY"\n'
            )
            with Terminal(binary, "--config", config, "--profile", "coding", "--workspace", workspace) as cli:
                assert "Unknown command" in cli.command("/chain")
                assert "Unknown command" in cli.command("/sttaus")
                assert not requests, "command mistakes must not contact a configured model"
                output = cli.command("Write the fixture file.")
                pending = json.JSONDecoder().raw_decode(output.split("Pending approval:\n", 1)[1])[0]
                fingerprint = re.search(r"Approval fingerprint: ([0-9a-f]{64})", output).group(1)
                assert pending["authorization"]["action_fingerprint"] == fingerprint
                assert str(workspace) in json.dumps(pending) and "result.txt" in json.dumps(pending)
                assert not (workspace / "result.txt").exists()
                assert "Approval failed:" in cli.command("/approve wrong-fingerprint")
                assert len(requests) == 1 and not (workspace / "result.txt").exists()
                inspected = cli.command("/pending")
                assert json.JSONDecoder().raw_decode(inspected.split("Pending approval:\n", 1)[1])[0] == pending
                assert "· completed" in cli.command(f"/approve {fingerprint}")
                assert (workspace / "result.txt").read_text() == content
                assert len(requests) == 2
                assert any(message.get("role") == "tool" for message in requests[1]["messages"])
                cli.finish()
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
    print("PASS: real PTY approval, complete action/fingerprint, rejected wrong approval, actual file write and loopback tool feedback")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/debug/ex-agent")
    args = parser.parse_args()
    binary = args.binary.resolve()
    if not binary.is_file():
        parser.error("build agent-cli first, or select a built --binary")
    check_terminal_and_script_modes(binary)
    if os.uname().sysname != "Linux":
        raise SystemExit("Linux file-execution acceptance was not run; use a Linux host for the complete check.")
    check_exact_approval(binary)


if __name__ == "__main__":
    main()
