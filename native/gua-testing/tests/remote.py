"""Run each client and the native host as separate processes, including faults."""
import argparse
import copy
import json
import tempfile
from pathlib import Path
import socket
import subprocess
import threading


def run(host, client, mode, cwd, recording):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = str(s.getsockname()[1])
    with subprocess.Popen([host, port, mode], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, cwd=cwd) as process:
        watchdog = threading.Timer(25, process.kill)
        watchdog.start()
        try:
            ready = process.stderr.readline().strip()
            if ready != "READY":
                raise RuntimeError(f"host did not start: {ready!r}")
            extra = [str(recording)] if mode == "replay" or mode.startswith("input-") else []
            result = subprocess.run([*client, port, mode, *extra], cwd=cwd, timeout=15,
                                    capture_output=True, text=True)
            log, output = process.communicate("\n", timeout=5)
            lines = [line for line in output.strip().splitlines()
                     if not line.startswith("Gua bridge client error: ")]
            count = 2 if mode == "replay" else 1
            complete = count if mode in ("success", "failure", "late", "replay") else 0
            ready = int(mode in ("success", "late", "replay"))
            epoch = 2 if mode == "reset" else 1
            expected = [f"consume {i + 1}" for i in range(count)]
            expected.append(f"result {count} {complete} {ready} 0 {epoch}")
            if mode.startswith("input-"):
                click = int(mode in ("input-success", "input-failure"))
                released = 2 if mode == "input-disconnect" else 1
                expected = ["hold 1"] + ["consume 1"] * click + ["cleanup 2"]
                if released == 2:
                    expected.append("cleanup 3")
                expected += [f"released {released} 0", f"result {click} {click} {int(mode == 'input-success')} 0 1"]
            if mode in ("wrong", "duplicate", "input-duplicate"):
                # A reused receipt must never trigger a second poll for the old result.
                expected = [f"{mode} {1 if mode == 'wrong' else 2} 1"]
            if mode in ("tree-version", "tree-nodes"):
                # Exactly one v3 read, no action sent to a malformed host.
                expected = [f"{mode} 0 1"]
            if mode == "legacy-duplicate":
                expected = ["legacy-duplicate 2 0"]
            if mode == "input-mcp":
                expected = ["chat 1", "text 2", "text 3", "cleanup 4", "released 1 0", "result 0 0 0 0 1"]
            if (result.returncode or process.returncode or lines != expected or
                    "resolved-secret" in (log + output + result.stdout + result.stderr)):
                raise RuntimeError((f"{mode}: client {result.returncode} host {process.returncode} "
                                   f"expected {expected}, got {lines}; "
                                   f"{result.stdout} {result.stderr}").replace("resolved-secret", "[redacted]"))
            print(mode, lines, result.stdout.strip(), flush=True)
        finally:
            watchdog.cancel()
            if process.poll() is None:
                process.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--host", required=True)
    parser.add_argument("--legacy-click", action="store_true")
    parser.add_argument("--composite-ui", action="store_true")
    parser.add_argument("--cwd", type=Path)
    parser.add_argument("--saved-v2", type=Path, help="Replay saved mixed and MCP v2 files through another SDK")
    parser.add_argument("--fixture", type=Path, default=Path(__file__).resolve().parents[3] / "protocol/fixtures/testing-v1.json")
    parser.add_argument("client", nargs="+")
    args = parser.parse_args()
    if args.saved_v2 is not None:
        for mode, name in [("input-success", "mixed"), ("input-mcp", "mcpRecording")]:
            run(args.host, args.client, mode, args.cwd, args.saved_v2 / f"{name}.json")
        print("Verified mixed and MCP v2 files with an independent replay client")
        raise SystemExit(0)
    modes = ["success", "failure", "missing", "wrong", "duplicate", "late", "cancel", "disconnect", "reset"]
    if args.legacy_click:
        modes.append("legacy-duplicate")
    if args.composite_ui:
        modes.extend(["tree-version", "tree-nodes"])
    with tempfile.TemporaryDirectory(prefix="gua-testing-") as temp:
        recording = Path(temp) / "recording.json"
        fixture = json.loads(args.fixture.read_text(encoding="utf-8"))
        recording.write_text(json.dumps(fixture["recording"]), encoding="utf-8")
        for scenario in [*modes, "replay"]:
            run(args.host, args.client, scenario, args.cwd, recording)
        recording.write_text(json.dumps(fixture["mcpRecording"]), encoding="utf-8")
        run(args.host, args.client, "input-mcp", args.cwd, recording)
        for scenario in ["input-success", "input-failure", "input-disconnect", "input-duplicate", "input-poll-cancel", "input-cancel"]:
            mixed = copy.deepcopy(fixture["mixed"])
            if scenario == "input-duplicate":
                mixed = {**mixed, "steps": mixed["steps"][:1]}
            if scenario == "input-poll-cancel":
                mixed["steps"][1]["waitCondition"] = "visible:absent"
            if scenario == "input-cancel":
                # Cancel between commands, when the connection is idle.
                mixed["steps"][1].pop("waitCondition")
                mixed["steps"][1]["relativeMilliseconds"] = 3000
            recording.write_text(json.dumps(mixed), encoding="utf-8")
            run(args.host, args.client, scenario, args.cwd, recording)
