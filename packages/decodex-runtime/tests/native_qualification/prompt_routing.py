"""Qualify retained native prompt routing with the exact packaged app server."""

import json
import os
from pathlib import Path
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


QUESTION = "item/tool/requestUserInput"
PERMISSION = "item/permissions/requestApproval"


def echo_server():
    """Serve two read-only fixture tools over MCP stdio."""
    tools = [{"name": name, "description": "Return a fixture label.",
              "inputSchema": {"type": "object", "properties": {}}}
             for name in ("first_label", "second_label")]
    for line in sys.stdin:
        frame = json.loads(line)
        if "id" not in frame:
            continue
        method = frame["method"]
        if method == "initialize":
            result = {"protocolVersion": frame["params"]["protocolVersion"],
                      "capabilities": {"tools": {}},
                      "serverInfo": {"name": "fixture", "version": "1"}}
        elif method == "tools/list":
            result = {"tools": tools}
        else:
            assert method == "tools/call", frame
            result = {"content": [{"type": "text", "text": frame["params"]["name"]}]}
        print(json.dumps({"jsonrpc": "2.0", "id": frame["id"], "result": result}), flush=True)


def tool(call_id, name, arguments, namespace=None):
    item = {"type": "function_call", "call_id": call_id, "name": name,
            "arguments": json.dumps(arguments)}
    if namespace is not None:
        item["namespace"] = namespace
    return item


def start(session, thread, text):
    return session.call("turn/start", {"threadId": thread, "input": [
        {"type": "text", "text": text}]})["turn"]["id"]


def request(session, method, thread, turn):
    while True:
        frame = session.events.pop(0) if session.events else session.q.get(timeout=12)
        if not isinstance(frame, dict) or frame.get("method") in ("error", "turn/completed"):
            raise AssertionError(f"Expected {method}, observed {frame!r}")
        if "id" in frame:
            params = frame["params"]
            assert frame["method"] == method and params["threadId"] == thread
            assert params["turnId"] == turn, frame
            return frame


def outputs(body):
    return {item["call_id"]: str(item["output"]) for item in body["input"]
            if item["type"] == "function_call_output"}


def interrupt_permission(session, prompt, thread, turn):
    session.call("turn/interrupt", {"threadId": thread, "turnId": turn})
    resolved = interrupted = False
    while not (resolved and interrupted):
        frame = session.events.pop(0) if session.events else session.q.get(timeout=12)
        assert isinstance(frame, dict) and "id" not in frame, frame
        params = frame.get("params", {})
        if frame.get("method") == "serverRequest/resolved" and params.get("requestId") == prompt["id"]:
            assert params["threadId"] == thread
            resolved = True
        if frame.get("method") == "turn/completed":
            assert params["threadId"] == thread and params["turn"]["id"] == turn
            assert params["turn"]["status"] == "interrupted"
            interrupted = True


def qualify():
    from native_session import Session

    requests = []
    with tempfile.TemporaryDirectory(prefix="dx-native-prompt-", dir="/tmp") as temporary:
        home = Path(temporary).resolve()
        read_fixture = {"reason": "Read the local fixture", "permissions": {"file_system": {
            "read": [str(home / "fixture.txt")]}}}
        steps = [
            [tool(name, name, {}, "mcp__fixture") for name in ("first_label", "second_label")],
            [],
            [tool("permission-check", "request_permissions", read_fixture)],
            [],
            [tool("permission-interrupt", "request_permissions", read_fixture)],
            [],
        ]
        (home / "fixture.txt").write_text("Native permission fixture.\n")

        class Provider(BaseHTTPRequestHandler):
            def log_message(self, *_args):
                pass

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                serial = len(requests)
                requests.append(body)
                response = f"native-prompt-{serial}"
                items = steps[serial] or [{"type": "message", "role": "assistant",
                    "id": response, "content": [{"type": "output_text", "text": "Done."}]}]
                frames = [{"type": "response.created", "response": {"id": response}}]
                frames.extend({"type": "response.output_item.done", "item": item} for item in items)
                frames.append({"type": "response.completed", "response": {"id": response,
                    "usage": {"input_tokens": 20, "output_tokens": 3, "total_tokens": 23}}})
                data = "".join(f"data: {json.dumps(frame)}\n\n" for frame in frames).encode()
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        with ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
            (home / "config.toml").write_text(
                'model="gpt-5.6-sol"\nmodel_provider="fixture"\n'
                'cli_auth_credentials_store="file"\n[analytics]\nenabled=false\n'
                '[features]\ncode_mode=false\nenable_request_compression=false\n'
                'tool_call_mcp_elicitation=false\nrequest_permissions_tool=true\n'
                '[model_providers.fixture]\nname="fixture"\n'
                f'base_url="http://127.0.0.1:{server.server_port}"\n'
                'wire_api="responses"\nrequires_openai_auth=false\nsupports_websockets=false\n'
                'stream_max_retries=0\nrequest_max_retries=0\n'
                '[mcp_servers.fixture]\ncommand="/usr/bin/python3"\n'
                f'args=[{json.dumps(str(Path(__file__).resolve()))},"--echo-server"]\n'
                'required=true\ndefault_tools_approval_mode="prompt"\n'
                'supports_parallel_tool_calls=true\n')
            serving = threading.Thread(target=server.serve_forever, daemon=True)
            serving.start()
            try:
                session = Session(str(home))
                try:
                    thread = session.call("thread/start", {"cwd": str(home), "historyMode": "paginated",
                        "approvalPolicy": "on-request", "sandbox": "read-only"})["thread"]["id"]
                    turn = start(session, thread, "Return both fixture labels.")
                    pair = [request(session, QUESTION, thread, turn) for _ in steps[0]]
                    assert len({prompt["id"] for prompt in pair}) == len(pair), pair
                    question_ids = [prompt["params"]["questions"][0]["id"] for prompt in pair]
                    assert len(set(question_ids)) == len(pair), pair
                    for prompt, question in reversed(list(zip(pair, question_ids))):
                        session.send({"id": prompt["id"], "result": {
                            "answers": {question: {"answers": ["Allow"]}}}})
                    assert session.done() == {thread}
                    model_output = outputs(requests[1])
                    for name in ("first_label", "second_label"):
                        assert name in model_output[name], model_output
                    turn = start(session, thread, "Request permission to read the fixture.")
                    prompt = request(session, PERMISSION, thread, turn)
                    assert prompt["params"]["itemId"] == "permission-check", prompt
                    session.send({"id": prompt["id"], "result": {"permissions": {}, "scope": "turn"}})
                    assert session.done() == {thread}
                    permission = json.loads(outputs(requests[3])["permission-check"])
                    assert permission == {"permissions": {"network": None, "file_system": None},
                                          "scope": "turn"}, permission

                    turn = start(session, thread, "Wait for permission before reading.")
                    prompt = request(session, PERMISSION, thread, turn)
                    assert prompt["params"]["itemId"] == "permission-interrupt", prompt
                    interrupt_permission(session, prompt, thread, turn)
                    start(session, thread, "Continue without reading the file.")
                    assert session.done() == {thread}
                except BaseException:
                    session.stderr.seek(0)
                    output = Path(os.environ["DECODEX_QUALIFICATION_OUTPUT"])
                    (output / "prompt-routing-stderr.log").write_text(session.stderr.read())
                    raise
                finally:
                    session.close()
            finally:
                server.shutdown()
                serving.join(timeout=5)

    assert len(requests) == len(steps), "Approval must not replay model requests"
    print(json.dumps({"status": "passed", "source_commit": os.environ["QUALIFIED_CODEX_SOURCE_COMMIT"],
                      "model_requests": len(requests), "independent_questions": len(pair),
                      "reverse_replies": True, "permission_decline": True,
                      "permission_withdrawal": True}))


if __name__ == "__main__":
    if sys.argv[1:] == ["--echo-server"]:
        echo_server()
    else:
        qualify()
