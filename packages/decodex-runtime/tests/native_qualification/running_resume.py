"""Rejoin a running paginated turn while the provider holds its final answer."""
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
PARTIAL = "Still working"
FINAL = "Still working on the fixture."


def observe(session, home, release):
    thread = session.call("thread/start", {
        "cwd": home, "historyMode": "paginated", "approvalPolicy": "never", "sandbox": "read-only",
    })["thread"]["id"]
    turn = session.call("turn/start", {
        "threadId": thread, "input": [{"type": "text", "text": "Reply once."}],
    })["turn"]["id"]
    starts, completions = [], []
    deadline = time.monotonic() + 30
    while (remaining := deadline - time.monotonic()) > 0:
        event = session.events.pop(0) if session.events else session.q.get(timeout=remaining)
        assert isinstance(event, dict), "App-server closed before turn completion."
        method, params = event.get("method"), event.get("params", {})
        assert method != "error", event
        if method == "turn/completed":
            assert params["threadId"] == thread and params["turn"]["id"] == turn, event
            assert params["turn"]["status"] == "completed" and completions == [FINAL], event
            return starts[1:]
        if method == "item/agentMessage/delta":
            assert params["threadId"] == thread and params["turnId"] == turn, event
            assert params["itemId"] == "answer" and params["delta"] == PARTIAL, event
            assert len(starts) == 1 and not release.is_set()
            resumed = session.call("thread/resume", {"threadId": thread, "excludeTurns": True})["thread"]
            assert resumed["id"] == thread and resumed["status"]["type"] == "active", resumed
            assert not resumed["turns"]
            assert not any(e.get("method") == "item/started" for e in session.events)
            # New live events must follow the replay, even if completion is now ready.
            release.set()
        elif method in ("item/started", "item/completed") and params["item"]["type"] == "agentMessage":
            assert params["threadId"] == thread and params["turnId"] == turn, event
            assert params["item"]["id"] == "answer" and not completions, event
            (starts if method == "item/started" else completions).append(params["item"]["text"])
    raise TimeoutError("Running thread did not complete.")


def qualify():
    release = threading.Event()
    requests = []

    class Provider(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            self.rfile.read(int(self.headers["Content-Length"]))
            requests.append(self.path)
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()

            def emit(kind, **fields):
                data = json.dumps({"type": kind, **fields})
                self.wfile.write(f"event: {kind}\ndata: {data}\n\n".encode())
                self.wfile.flush()

            item = {"id": "answer", "type": "message", "role": "assistant", "content": []}
            emit("response.created", response={"id": "fixture"})
            emit("response.output_item.added", output_index=0, item=item)
            emit("response.output_text.delta", output_index=0, content_index=0, delta=PARTIAL)
            assert release.wait(35), "No resume after the first delta."
            item["content"] = [{"type": "output_text", "text": FINAL}]
            emit("response.output_item.done", output_index=0, item=item)
            emit("response.completed", response={"id": "fixture"})

    with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as provider:
        threading.Thread(target=provider.serve_forever, daemon=True).start()
        try:
            with tempfile.TemporaryDirectory(prefix="dx-running-resume-", dir="/tmp") as home:
                Path(home, "config.toml").write_text(
                    'model="gpt-5.6-sol"\nmodel_provider="fixture"\ncli_auth_credentials_store="file"\n'
                    '[analytics]\nenabled=false\n[features]\nenable_request_compression=false\ncode_mode=false\n'
                    '[model_providers.fixture]\nname="Fixture"\n'
                    f'base_url="http://127.0.0.1:{provider.server_port}/v1"\n'
                    'wire_api="responses"\nrequires_openai_auth=false\nsupports_websockets=false\n'
                    'stream_max_retries=0\nrequest_max_retries=0\n'
                )
                session = Session(home)
                try:
                    replay = observe(session, home, release)
                finally:
                    release.set()
                    session.stderr.seek(0)
                    (OUTPUT / "running-resume-app-server.stderr").write_text(session.stderr.read())
                    session.close()
        finally:
            provider.shutdown()
    assert requests == ["/v1/responses"], requests
    return replay, len(requests)


def digest(path):
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


if __name__ == "__main__":
    binary = Path(os.environ["QUALIFIED_CODEX_BINARY"]).resolve(strict=True)
    replay, request_count = qualify()
    result = {
        "entrypoint": "packages/decodex-runtime/tests/native_qualification/native_session.py::Session",
        "source_commit": os.environ["QUALIFIED_CODEX_SOURCE_COMMIT"],
        "launcher_sha256": digest(binary),
        "cli_sha256": digest(binary.parent.parent / "CodexCLI.app/Contents/MacOS/codex"),
        "scenario": "running-thread-resume-replays-unfinished-answer",
        "matched_thread_and_turn": True, "requests": request_count,
        "replay_count": len(replay), "replayed_text": replay, "passed": replay == [PARTIAL],
    }
    (OUTPUT / "running-resume.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))
    assert result["passed"], "Resume must replay the unfinished answer once before completion."
