"""Run the MCP CLI against an actual native TLS listener with temporary PEM files."""

import json
import os
from pathlib import Path
import secrets
import socket
import ssl
import subprocess
import sys
import tempfile
import time

from authentication import read_message, send_text
from connection_limit import request_upgrade, upgrade


def run(fixture, openssl, bun, cli, directory):
    key = secrets.token_hex(32)
    config = directory / "openssl.cnf"
    config.write_text("[req]\ndistinguished_name=dn\nx509_extensions=ext\nprompt=no\n"
                      "[dn]\nCN=localhost\n[ext]\nsubjectAltName=DNS:localhost\nbasicConstraints=CA:TRUE\n")
    cert, private = directory / "cert.pem", directory / "key.pem"
    subprocess.run([openssl, "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                    "-config", config, "-keyout", private, "-out", cert], check=True, capture_output=True)
    other = directory / "other.key"
    subprocess.run([openssl, "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256",
                    "-out", other], check=True, capture_output=True)
    for chain, pem in [(cert, other), (directory / "missing.pem", private)]:
        failed = subprocess.run([fixture, "--tls-fixture", chain, pem], input=key + "\n", text=True,
                                capture_output=True, timeout=5)
        if failed.returncode != 2 or "PORT=" in failed.stderr:
            raise AssertionError("invalid TLS configuration opened a listener")

    with subprocess.Popen([fixture, "--tls-fixture", cert, private], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as bridge:
        try:
            bridge.stdin.write(key + "\n")
            bridge.stdin.flush()
            port = int(next(line for line in bridge.stderr if line.startswith("PORT="))[5:])

            def call(host, trust, credential):
                env = dict(os.environ, GUA_BRIDGE_URL=f"wss://{host}:{port}", GUA_BRIDGE_KEY=credential)
                env.pop("GUA_BRIDGE_CA_FILE", None)
                if trust:
                    env["GUA_BRIDGE_CA_FILE"] = str(cert)
                request = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "get_logs"}}
                result = subprocess.run([bun, cli, "mcp"], input=json.dumps(request) + "\n", text=True,
                                        capture_output=True, env=env, check=True, timeout=10)
                if credential in result.stdout + result.stderr:
                    raise AssertionError("MCP exposed the credential")
                return json.loads(result.stdout)["result"]

            for host, trust, credential in [("localhost", False, key), ("127.0.0.1", True, key),
                                             ("localhost", True, secrets.token_hex(32))]:
                if not call(host, trust, credential).get("isError"):
                    raise AssertionError("invalid peer or key accepted")
            valid = call("localhost", True, key)
            if valid.get("isError") or json.loads(valid["content"][0]["text"]) != []:
                raise AssertionError("verified MCP command failed")
            with socket.create_connection(("127.0.0.1", port), timeout=7) as plain:
                request_upgrade(plain)
                try:
                    data = plain.recv(128)
                except ConnectionResetError:
                    data = b""
                if data and not data.startswith(b"\x15\x03"):
                    raise AssertionError("expected EOF or a TLS alert on plaintext input")
            with socket.create_connection(("127.0.0.1", port), timeout=7) as idle:
                started = time.monotonic()
                if idle.recv(1) or not 4 <= time.monotonic() - started < 7:
                    raise AssertionError("TLS handshake did not expire at the admission deadline")
            context = ssl.create_default_context(cafile=cert)
            with socket.create_connection(("127.0.0.1", port), timeout=7) as tcp:
                started = time.monotonic()
                time.sleep(2.5)
                with context.wrap_socket(tcp, server_hostname="localhost") as late:
                    late.settimeout(max(0.01, started + 6.75 - time.monotonic()))
                    if late.recv(1) or time.monotonic() - started < 4.5:
                        raise AssertionError("TLS and the HTTP upgrade did not share the admission deadline")
            with socket.create_connection(("127.0.0.1", port), timeout=5) as tcp, \
                    context.wrap_socket(tcp, server_hostname="localhost") as client, client.makefile("rb") as stream:
                upgrade(client)
                send_text(client, key.encode())
                if read_message(stream) != {"type": "authenticated"} or read_message(stream).get("type") != "snapshot":
                    raise AssertionError("expected initial authenticated snapshot")
                bridge.stdin.write("publish\n")
                bridge.stdin.flush()
                if read_message(stream).get("type") != "snapshot":
                    raise AssertionError("snapshot push failed while waiting for a command")
                with socket.create_connection(("127.0.0.1", port), timeout=5):
                    stdout, stderr = bridge.communicate("\n", timeout=5)
            if bridge.returncode or key in stdout + stderr:
                raise AssertionError("unexpected host calls or credential disclosure")
        finally:
            if bridge.poll() is None:
                bridge.kill()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(*sys.argv[1:], Path(directory))
