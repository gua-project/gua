"""Exercise a built pre-extension Testing client or host over real loopback WS.

Run once with --client OLD --godot CURRENT and once with --client CURRENT
--legacy-host OLD. Supply matching native dependencies alongside each DLL
or via PATH. Each process loads exactly one Testing ABI.
"""
import argparse
import ctypes as c
import json
import os
from pathlib import Path
import socket
import subprocess
import threading


def exercise(client_path, port, legacy_host):
    sdk = c.CDLL(str(client_path.resolve()))

    def bind(name, result, *args):
        f = getattr(sdk, "gua_testing_" + name)
        f.argtypes, f.restype = args, result
        return f

    ptr = c.c_void_p
    execute = bind("execute_v1", ptr, ptr, c.c_char_p, ptr)
    status = bind("result_status", c.c_int32, ptr)
    payload = bind("result_json", c.c_char_p, ptr)
    release = bind("result_destroy", None, ptr)
    close = bind("client_destroy", None, ptr)
    client = bind("loopback_v1", ptr, c.c_uint16)(port)
    assert client

    def run(op, expected=0, **fields):
        command = {"op": op, "timeoutMs": 4000, **fields}
        result = execute(client, json.dumps(command).encode(), None)
        assert result
        try:
            value = json.loads(payload(result))
            assert status(result) == expected, (command, status(result), value)
            return value
        finally:
            release(result)

    try:
        tree = run("tree")
        assert tree["schemaVersion"] == 2 and tree["nodes"]
        target = "start" if legacy_host else "Reorder"
        selector = {"id": {"value": target}}
        if legacy_host:
            for op, fields in [("tree_v3", {}), ("act", {"action": "expand", "selector": selector})]:
                rejected = run(op, -2, **fields)
                assert rejected["error"] == "ui_tree_v3_unavailable", rejected
                assert rejected["requestId"] == 0 and not rejected["sideEffectsUnknown"], rejected
        else:
            by_id = {node["id"]: node for node in tree["nodes"]}
            assert len(by_id) == len(tree["nodes"])
            for key in ("saves", "saves/item/folder~1a~0", "saves/item/slot-7"):
                assert by_id[key]["role"] == "panel" and not by_id[key]["actions"]
                assert not by_id[key].get("state")
            for node in tree["nodes"]:
                assert not {"expanded", "modal"}.intersection(node.get("state", {}))
                assert not {"expand", "collapse"}.intersection(node["actions"])
        matches = run("resolve", selector=selector)["nodes"]
        assert len(matches) == 1 and matches[0]["id"] == target
        done = run("act", selector=selector, action="click")
        assert done["requestId"] > 0 and done["hostConfirmed"] and done["succeeded"], done
        assert done["nodeId"] == target and done["action"] == 1 and done["hostError"] == 0, done
        print("v2 click confirmed", target, done["requestId"])
    finally:
        close(client)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--client", required=True, type=Path)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--legacy-host", type=Path)
    mode.add_argument("--godot", type=Path)
    args = parser.parse_args()
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port = reservation.getsockname()[1]
    if args.legacy_host:
        command = [args.legacy_host, str(port), "success"]
        marker = "READY"
    else:
        project = Path(__file__).resolve().parents[2] / "examples" / "godot-gdscript"
        command = [args.godot, "--headless", "--path", project, "--quit-after", "1800", "res://CompositeUi.tscn"]
        marker = f"Gua Inspector bridge listening on ws://127.0.0.1:{port}"
    lines = []
    ready = threading.Event()
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True, errors="replace",
                          env={**os.environ, "GUA_BRIDGE_PORT": str(port)}) as host:
        def collect():
            for line in host.stdout:
                lines.append(line.strip())
                if marker in line:
                    ready.set()

        reader = threading.Thread(target=collect)
        reader.start()
        try:
            assert ready.wait(12), lines
            exercise(args.client, port, args.legacy_host)
        finally:
            if args.legacy_host and host.poll() is None:
                host.stdin.close()
            elif host.poll() is None:
                host.terminate()
            try:
                host.wait(8)
            except subprocess.TimeoutExpired:
                host.kill()
                host.wait()
                raise
            reader.join()
        if args.legacy_host:
            assert host.returncode == 0 and "result 1 1 1 0 1" in lines, lines
        assert not any("SCRIPT ERROR" in line for line in lines), lines


if __name__ == "__main__":
    main()
