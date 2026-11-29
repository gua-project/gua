"""Check admission before upgrade and reuse after a pending connection closes."""

import socket
import subprocess
import sys
from contextlib import ExitStack


def upgrade(client):
    client.sendall(
        b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n"
        b"Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n"
        b"Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    )
    headers = b""
    while b"\r\n\r\n" not in headers:
        chunk = client.recv(4096)
        assert chunk, "admitted connection closed before upgrade"
        headers += chunk
    assert headers.startswith(b"HTTP/1.1 101 ")


def run(executable):
    with subprocess.Popen(
        [executable, "--connection-limit-fixture"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    ) as bridge, ExitStack() as sockets:
        try:
            port_line = next(line for line in bridge.stdout if line.startswith("PORT="))
            endpoint = ("127.0.0.1", int(port_line[5:]))

            def connect():
                return sockets.enter_context(socket.create_connection(endpoint, timeout=5))

            # Hold 31 connections before upgrade. The last admitted connection must work.
            pending = [connect() for _ in range(31)]
            upgrade(connect())
            excess = connect()
            try:
                assert excess.recv(1) == b"", "excess connection received data"
            except ConnectionResetError:
                pass

            # EOF from the server synchronizes with closing the old worker socket.
            pending[0].shutdown(socket.SHUT_WR)
            assert pending[0].recv(1) == b""
            upgrade(connect())

            # Stop while both upgraded and incomplete connections are still open.
            bridge.stdin.write("\n")
            bridge.stdin.flush()
            assert bridge.wait(timeout=5) == 0
        finally:
            if bridge.poll() is None:
                bridge.kill()


if __name__ == "__main__":
    run(sys.argv[1])
