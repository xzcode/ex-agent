"""Check the real service HTTPS test harness; this is not native UI acceptance."""
from __future__ import annotations
import argparse
import http.cookiejar
import json
from pathlib import Path
import ssl
import time
import urllib.request

from native_service_fixture import NativeServiceFixture


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--service-binary", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    with NativeServiceFixture(root, args.service_binary, args.revision) as fixture:
        cookies = http.cookiejar.CookieJar()
        client = urllib.request.build_opener(
            urllib.request.ProxyHandler({}), urllib.request.HTTPCookieProcessor(cookies),
            urllib.request.HTTPSHandler(context=ssl.create_default_context(cafile=str(fixture.ca))))
        def call(path, body=None, csrf=None):
            headers = {"Origin": fixture.origin}
            if body is not None:
                headers["Content-Type"] = "application/json"
            if csrf:
                headers["X-EX-Agent-CSRF"] = csrf
            request = urllib.request.Request(fixture.origin + path,
                data=None if body is None else json.dumps(body).encode(), headers=headers)
            with client.open(request, timeout=20) as response:
                return json.load(response)
        assert call("/api/bootstrap")["authenticated"] is False
        auth = call("/api/auth", {"token": fixture.token})
        assert auth["authenticated"] is True
        csrf = auth["csrf_token"]
        call("/api/v1/sessions", {"id": "native-fixture-check", "profile": "basic",
                                  "connection": "mock", "workspace": None, "worker": None}, csrf)
        call("/api/v1/sessions/native-fixture-check/runs", {"request_id": "native-fixture-run", "prompt": "/chain"}, csrf)
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            view = call("/api/v1/sessions/native-fixture-check")
            if view.get("state") == "completed":
                break
            time.sleep(0.1)
        evidence = fixture.verify_chain()
    print(json.dumps({"check": "fixture_transport_only", "native_ui": "NOT_RUN", **evidence}))


if __name__ == "__main__":
    main()
