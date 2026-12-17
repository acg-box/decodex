"""Return the local result supplied by the direct MCP output test."""

import json
import sys
from pathlib import Path


result = json.loads(Path(sys.argv[1]).read_text())
for line in sys.stdin:
    request = json.loads(line)
    if "id" not in request:
        continue
    response = {"jsonrpc": "2.0", "id": request["id"]}
    method = request.get("method")
    if method == "initialize":
        response["result"] = {
            "protocolVersion": request["params"]["protocolVersion"],
            "serverInfo": {"name": "output-fixture", "version": "1"},
            "capabilities": {"tools": {}},
        }
    elif method == "tools/list":
        response["result"] = {"tools": [{
            "name": "read_result", "inputSchema": {"type": "object"},
            "annotations": {"readOnlyHint": True},
        }]}
    elif method == "tools/call" and request["params"]["name"] == "read_result":
        response["result"] = result
    else:
        response["error"] = {"code": -32601, "message": "Method not found"}
    print(json.dumps(response), flush=True)
