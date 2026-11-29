"""Check admission before upgrade and reuse after a pending connection closes."""

import socket
import subprocess
import sys
from contextlib import ExitStack


def request_upgrade(client):
    client.sendall(
        b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n"
        b"Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n"
        b"Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    )


def upgrade(client):
    request_upgrade(client)
    headers = b""
    while b"\r\n\r\n" not in headers:
        chunk = client.recv(4096)
        if not chunk:
            raise AssertionError("admitted connection closed before upgrade")
        headers += chunk
    if not headers.startswith(b"HTTP/1.1 101 "):
        raise AssertionError("admitted connection did not receive HTTP 101")


def run(executable):
    with subprocess.Popen(
        [executable, "--connection-limit-fixture"],
        stdin=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
    ) as bridge, ExitStack() as sockets:
        try:
            port_line = next(line for line in bridge.stderr if line.startswith("PORT="))
            endpoint = ("127.0.0.1", int(port_line[5:]))

            def connect():
                return sockets.enter_context(socket.create_connection(endpoint, timeout=5))

            # Hold 31 connections before upgrade. The last admitted connection must work.
            pending = [connect() for _ in range(31)]
            upgrade(connect())
            excess = connect()
            try:
                request_upgrade(excess)
                if excess.recv(1):
                    raise AssertionError("excess connection received data")
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                pass

            # EOF from the server synchronizes with closing the old worker socket.
            pending[0].shutdown(socket.SHUT_WR)
            if pending[0].recv(1):
                raise AssertionError("incomplete upgrade received unexpected data")
            upgrade(connect())

            # Stop while both upgraded and incomplete connections are still open.
            bridge.stdin.write("\n")
            bridge.stdin.flush()
            if bridge.wait(timeout=5) != 0:
                raise AssertionError("bridge exited unsuccessfully")
        finally:
            if bridge.poll() is None:
                bridge.kill()


if __name__ == "__main__":
    run(sys.argv[1])
