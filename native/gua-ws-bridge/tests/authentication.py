"""Drive the development bridge through its public WebSocket authentication path."""

import json
import secrets
import socket
import subprocess
import sys
import time
from contextlib import ExitStack

from connection_limit import upgrade


def send_text(client, payload):
    mask = secrets.token_bytes(4)
    client.sendall(bytes([0x81, 0x80 | len(payload)]) + mask
                   + bytes(value ^ mask[i % 4] for i, value in enumerate(payload)))


def read_message(stream):
    header = stream.read(2)
    if len(header) != 2 or header[0] != 0x81 or header[1] > 125:
        raise AssertionError("expected a short server text frame")
    return json.loads(stream.read(header[1]))


def expect_close(client):
    try:
        if client.recv(1):
            raise AssertionError("unauthenticated client received application data")
    except ConnectionResetError:
        pass


def run(executable):
    key = secrets.token_hex(32)
    wrong = secrets.token_hex(32)
    with subprocess.Popen([executable, "--authentication-fixture"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as bridge, ExitStack() as stack:
        try:
            bridge.stdin.write(key + "\n")
            bridge.stdin.flush()
            port = int(next(line for line in bridge.stderr if line.startswith("PORT="))[5:])
            address = "127.0.0.2" if sys.platform in ("win32", "linux") else "127.0.0.1"
            if address != "127.0.0.1":
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=4):
                        raise AssertionError("bridge listened on an unselected address")
                except ConnectionRefusedError:
                    pass

            def connect():
                client = stack.enter_context(socket.create_connection((address, port), timeout=7))
                upgrade(client)
                return client

            pending = connect()
            started = time.monotonic()
            command = b'{"id":1,"type":"get_version"}'
            for first in [wrong.encode(), command]:
                rejected = connect()
                send_text(rejected, first)
                expect_close(rejected)

            accepted = connect()
            send_text(accepted, key.encode())
            stream = stack.enter_context(accepted.makefile("rb"))
            if read_message(stream) != {"type": "authenticated"}:
                raise AssertionError("authentication acknowledgement missing")
            if read_message(stream) != {"type": "snapshot", "snapshot": {}}:
                raise AssertionError("authenticated snapshot missing")
            send_text(accepted, command)
            reply = read_message(stream)
            if reply.get("id") != 1 or reply.get("result") != 42:
                raise AssertionError("authenticated command result missing")
            expect_close(pending)
            if not 4.5 <= time.monotonic() - started < 7:
                raise AssertionError("unexpected authentication deadline")
            stdout, stderr = bridge.communicate("\n", timeout=5)
            if any(secret in stdout + stderr for secret in (key, wrong)):
                raise AssertionError("authentication material appeared in fixture output")
            if bridge.returncode:
                raise AssertionError("unexpected number of owner, snapshot or command callbacks")
        finally:
            if bridge.poll() is None:
                bridge.kill()


if __name__ == "__main__":
    run(sys.argv[1])
