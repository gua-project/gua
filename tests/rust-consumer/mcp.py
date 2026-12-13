"""Run the repository MCP CLI against the Rust host on its loopback listener."""
import json
import os
import subprocess
import sys
from game import exercise


def probe(cli, port):
    env = dict(os.environ, GUA_BRIDGE_URL=f"ws://127.0.0.1:{port}")
    for key in ["GUA_BRIDGE_KEY", "GUA_BRIDGE_CA_FILE"]:
        env.pop(key, None)

    def call(name, **args):
        request = {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                   "params": {"name": name, "arguments": args}}
        proc = subprocess.run(["bun", cli, "mcp"], input=json.dumps(request) + "\n",
                              env=env, capture_output=True, text=True, check=True, timeout=5)
        reply = json.loads(proc.stdout)
        assert reply["id"] == 1 and not reply["result"].get("isError"), reply
        return json.loads(reply["result"]["content"][0]["text"])

    assert call("get_ui_tree")["screen"] == "title"
    action = call("click_node", nodeId="start")
    completion = action["completion"]
    assert action["requestId"] == completion["requestId"] == 1
    assert completion["succeeded"] and completion["nodeId"] == "start"
    assert call("get_ui_tree")["screen"] == "game"
    objects = call("get_world_object_tree")["objects"]
    assert len(objects) == 1 and objects[0]["id"] == "hero" and objects[0]["state"]["playing"]
    print("CONFIRMED 1")


if __name__ == "__main__":
    if sys.argv[1] == "--probe":
        probe(sys.argv[2], sys.argv[3])
    else:
        exercise(sys.argv[1], [sys.executable, "-B", __file__, "--probe", sys.argv[2]])
