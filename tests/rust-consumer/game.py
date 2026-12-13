"""A fresh Rust game for each external client. No in-process shortcuts."""
import argparse
import os
import secrets
import socket
import subprocess
import threading


def exercise(game, command, mode=None):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = str(s.getsockname()[1])
    inputs = ["--input"] if mode in ("rust-game", "network") and len(command) == 1 else []
    env = os.environ.copy()
    if mode == "network":
        env["GUA_SAMPLE_NETWORK_KEY"] = secrets.token_hex(32)
        inputs.append("--network")
    with subprocess.Popen([game, port, "--stdin-stop", *inputs], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env) as host:
        watchdog = threading.Timer(30, host.kill)
        watchdog.start()
        try:
            first = host.stdout.readline().strip()
            if first == f"Gua WebSocket bridge listening on ws://127.0.0.1:{port}":
                first = host.stdout.readline().strip()
            if first != "READY":
                raise RuntimeError(f"Rust host startup failed: {first!r} {host.communicate(timeout=3)}")
            client = subprocess.run([*command, port, *([mode] if mode else [])],
                                    capture_output=True, text=True, timeout=20, env=env)
            output, errors = host.communicate("\n", timeout=5)
            if mode == "network" and env["GUA_SAMPLE_NETWORK_KEY"] in output + errors + client.stdout + client.stderr:
                raise AssertionError("Network key appeared in output")
            completions = [line for line in output.splitlines() if line.startswith("COMPLETED")]
            if (client.returncode or host.returncode or completions != ["COMPLETED 1"] or
                    client.stdout.strip() != "CONFIRMED 1"):
                raise RuntimeError(f"host {host.returncode} {output!r} {errors!r}, "
                                   f"client {client.returncode} {client.stdout!r} {client.stderr!r}")
            print(f"{mode or 'Rust sample'}: host {completions[0]}, client {client.stdout.strip()}")
        finally:
            watchdog.cancel()
            if host.poll() is None:
                host.kill()


if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("--game", required=True)
    args.add_argument("--tester", required=True)
    args.add_argument("--consumer")
    args.add_argument("--managed")
    options = args.parse_args()
    exercise(options.game, [options.tester])
    if options.consumer:
        exercise(options.game, [options.consumer], "rust-game")
        exercise(options.game, [options.consumer], "network")
    if options.managed:
        exercise(options.game, ["dotnet", options.managed], "rust-game")
