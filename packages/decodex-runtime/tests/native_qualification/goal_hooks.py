"""Check that a native goal tool keeps its exact hook matcher and payload name."""

import json
import os
import shlex
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from native_session import Session


def main():
    objective = "Record the isolated Goal hook receipt"
    requests = []

    class Provider(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_POST(self):
            requests.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            serial = len(requests)
            response = f"goal-hook-{serial}"
            if serial == 1:
                output = {"type": "function_call", "namespace": "goals", "name": "get_goal",
                          "call_id": "read-goal", "arguments": "{}"}
            else:
                output = {"type": "message", "role": "assistant", "id": response,
                          "content": [{"type": "output_text", "text": "Goal read."}]}

            frames = [
                {"type": "response.created", "response": {"id": response}},
                {"type": "response.output_item.done", "item": output},
                {"type": "response.completed", "response": {"id": response, "usage": {
                    "input_tokens": 20, "output_tokens": 3, "total_tokens": 23}}},
            ]
            data = "".join(f"data: {json.dumps(frame)}\n\n" for frame in frames).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    with (
        tempfile.TemporaryDirectory(prefix="dx-goal-hooks-", dir="/tmp") as temporary,
        ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server,
    ):
        home = Path(temporary).resolve()
        log = home / "hook-events.jsonl"
        script = home / "record_hook.py"
        script.write_text(
            "import json, sys\n"
            "from pathlib import Path\n"
            "payload = json.load(sys.stdin)\n"
            f"with Path({str(log)!r}).open('a') as output:\n"
            "    print(json.dumps([payload['hook_event_name'], payload['tool_name']]), file=output)\n"
        )
        command = f"{shlex.quote(sys.executable)} {shlex.quote(str(script))}"
        groups = [{"matcher": f"^{name}$", "hooks": [{"type": "command", "command": command}]}
                  for name in ("get_goal", "goalsget_goal")]
        (home / "hooks.json").write_text(json.dumps({"hooks": {
            event: groups for event in ("PreToolUse", "PostToolUse")}}))
        config = home / "config.toml"
        config.write_text(
            'model="gpt-5.6-sol"\nmodel_provider="fixture"\n'
            'cli_auth_credentials_store="file"\n[analytics]\nenabled=false\n'
            '[features]\ngoals=true\ncodex_hooks=true\ncode_mode=false\n'
            'enable_request_compression=false\n[model_providers.fixture]\nname="fixture"\n'
            f'base_url="http://127.0.0.1:{server.server_port}"\n'
            'wire_api="responses"\nrequires_openai_auth=false\nsupports_websockets=false\n'
        )
        serving = threading.Thread(target=server.serve_forever, daemon=True)
        serving.start()
        try:
            session = Session(str(home))
            try:
                entries = session.call("hooks/list", {"cwds": [str(home)]})["data"]
                hooks = [hook for entry in entries for hook in entry["hooks"]]
                assert len(hooks) == 4, "Discover both exact matchers for each hook event"
                with config.open("a") as output:
                    for hook in hooks:
                        output.write(f'\n[hooks.state.{json.dumps(hook["key"])}]\n'
                                     f'trusted_hash={json.dumps(hook["currentHash"])}\n')
            finally:
                session.close()

            session = Session(str(home))
            try:
                thread = session.call("thread/start", {"cwd": str(home),
                    "approvalPolicy": "never", "sandbox": "read-only"})["thread"]["id"]
                session.call("thread/goal/set", {"threadId": thread, "objective": objective,
                                                "status": "paused"})
                session.call("turn/start", {"threadId": thread, "input": [
                    {"type": "text", "text": "Read the paused Goal."}]})
                assert session.done() == {thread}
            finally:
                session.close()
        finally:
            server.shutdown()
            serving.join(timeout=5)

        assert len(requests) == 2, f"Expected one tool continuation, received {len(requests)}"
        outputs = [item["output"] for item in requests[1]["input"]
                   if item.get("type") == "function_call_output" and item.get("call_id") == "read-goal"]
        assert len(outputs) == 1 and objective in str(outputs[0]), outputs
        observed = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
        expected = [["PreToolUse", "get_goal"], ["PostToolUse", "get_goal"]]
        assert observed == expected, f"Goal tool hook names: expected {expected}, observed {observed}"
        print(json.dumps({"status": "passed", "source_commit": os.environ["QUALIFIED_CODEX_SOURCE_COMMIT"],
                          "model_requests": len(requests), "hooks": observed}))


if __name__ == "__main__":
    main()
