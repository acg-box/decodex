"""Observe explicit safety buffering release on the exact native app-server."""
import hashlib
import json
import os
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from native_session import Session

OUTPUT = Path(os.environ["DECODEX_QUALIFICATION_OUTPUT"])
UPDATE = "model/safetyBuffering/updated"
COMPLETE = "turn/completed"


def digest(path):
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def qualify():
    requests = []
    frames = [
        {"type": "response.created", "response": {"id": "fixture-response"}},
        {"type": "response.metadata", "sequence_number": 1, "response_id": "fixture-response",
         "metadata": {"type": "safety_buffering", "use_cases": ["test"], "reasons": ["policy-check"]}},
        {"type": "response.metadata", "sequence_number": 2, "response_id": "fixture-response",
         "metadata": {"type": "safety_buffering_released"}},
        {"type": "response.completed", "response": {"id": "fixture-response"}},
    ]

    class Provider(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            self.rfile.read(int(self.headers["Content-Length"]))
            requests.append(self.path)
            body = "".join(
                f"event: {frame['type']}\ndata: {json.dumps(frame)}\n\n" for frame in frames
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("x-codex-safety-buffering-enabled", "true")
            self.send_header("x-codex-safety-buffering-faster-model", "fixture-faster")
            self.end_headers()
            self.wfile.write(body)

    with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as provider:
        threading.Thread(target=provider.serve_forever, daemon=True).start()
        try:
            with tempfile.TemporaryDirectory(prefix="dx-safety-release-", dir="/tmp") as home:
                Path(home, "config.toml").write_text(
                    'model = "gpt-5.6-sol"\nmodel_provider = "fixture"\n'
                    'cli_auth_credentials_store = "file"\n'
                    '[analytics]\nenabled = false\n'
                    '[features]\nenable_request_compression = false\ncode_mode = false\n'
                    '[model_providers.fixture]\nname = "Fixture"\n'
                    f'base_url = "http://127.0.0.1:{provider.server_port}/v1"\n'
                    'wire_api = "responses"\nrequires_openai_auth = false\n'
                    'supports_websockets = false\nstream_max_retries = 0\nrequest_max_retries = 0\n'
                )
                session = Session(home)
                try:
                    thread = session.call("thread/start", {
                        "cwd": home, "historyMode": "paginated",
                        "approvalPolicy": "never", "sandbox": "read-only",
                    })["thread"]["id"]
                    turn = session.call("turn/start", {
                        "threadId": thread,
                        "input": [{"type": "text", "text": "Reply to this synthetic fixture."}],
                    })["turn"]["id"]
                    lifecycle = observe_turn(session, thread, turn)
                finally:
                    session.stderr.seek(0)
                    (OUTPUT / "safety-release-app-server.stderr").write_text(session.stderr.read())
                    session.close()
            assert requests == ["/v1/responses"], requests
            return lifecycle, len(requests)
        finally:
            provider.shutdown()


def observe_turn(session, thread, turn):
    lifecycle = []
    deadline = time.monotonic() + 30
    while (remaining := deadline - time.monotonic()) > 0:
        event = session.events.pop(0) if session.events else session.q.get(timeout=remaining)
        assert isinstance(event, dict), "App-server closed before completing the fixture turn."
        method = event.get("method")
        params = event.get("params", {})
        assert method != "error", event
        if method == UPDATE:
            assert params["threadId"] == thread and params["turnId"] == turn, event
            lifecycle.append({
                "method": method, "show_buffering_ui": params["showBufferingUi"],
                "use_cases": params["useCases"], "reasons": params["reasons"],
                "faster_model": params.get("fasterModel"),
            })
        if method == COMPLETE:
            assert params["threadId"] == thread and params["turn"]["id"] == turn, event
            lifecycle.append({"method": method, "status": params["turn"]["status"]})
            return lifecycle
    raise TimeoutError("Native safety buffering fixture did not complete its turn.")


if __name__ == "__main__":
    binary = Path(os.environ["QUALIFIED_CODEX_BINARY"]).resolve(strict=True)
    lifecycle, request_count = qualify()
    expected = [
        {"method": UPDATE, "show_buffering_ui": True, "use_cases": ["test"],
         "reasons": ["policy-check"], "faster_model": "fixture-faster"},
        {"method": UPDATE, "show_buffering_ui": False, "use_cases": [],
         "reasons": [], "faster_model": None},
        {"method": COMPLETE, "status": "completed"},
    ]
    result = {
        "entrypoint": "packages/decodex-runtime/tests/native_qualification/native_session.py::Session",
        "source_commit": os.environ["QUALIFIED_CODEX_SOURCE_COMMIT"],
        "launcher_sha256": digest(binary),
        "cli_sha256": digest(binary.parent.parent / "CodexCLI.app/Contents/MacOS/codex"),
        "scenario": "safety-buffering-release-before-turn-completion",
        "matched_thread_and_turn": True, "requests": request_count,
        "lifecycle": lifecycle, "passed": lifecycle == expected,
    }
    (OUTPUT / "safety-release.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))
    assert result["passed"], "Explicit native release must precede successful turn completion."
