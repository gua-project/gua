"""Check native bridge admission, upgrade deadlines and connection slot reuse."""

import socket
import subprocess
import sys
import time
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


def check_capacity(connect):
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


def check_deadline(connect):
    # Fill the admission slots. Only the upgraded session should outlive the deadline.
    idle = [connect() for _ in range(30)]
    partial = connect()
    started = time.monotonic()
    established = connect()
    upgrade(established)
    time.sleep(2.5)
    partial.sendall(b"GET / HTTP/1.1\r\n")

    for client in [partial, *idle]:
        # An inactivity timer renewed by the partial header would expire at ~7.5 s.
        client.settimeout(max(0.01, started + 6.75 - time.monotonic()))
        if client.recv(1):
            raise AssertionError("incomplete upgrade received unexpected data")
        if time.monotonic() - started < 4.5:
            raise AssertionError("incomplete upgrade closed before the header deadline")

    # Consume any pending snapshot data and confirm the upgraded socket is still open.
    established.settimeout(0.25)
    try:
        while established.recv(4096):
            pass
    except TimeoutError:
        pass
    else:
        raise AssertionError("header timeout closed an upgraded connection")
    upgrade(connect())


def run(executable, scenario):
    with subprocess.Popen(
        [executable, "--connection-limit-fixture"],
        stdin=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
    ) as bridge, ExitStack() as sockets:
        try:
            port_line = next(line for line in bridge.stderr if line.startswith("PORT="))
            endpoint = ("127.0.0.1", int(port_line[5:]))

            def connect():
                return sockets.enter_context(socket.create_connection(endpoint, timeout=5))

            scenario(connect)

            # Stop while both upgraded and incomplete connections are still open.
            bridge.stdin.write("\n")
            bridge.stdin.flush()
            if bridge.wait(timeout=5) != 0:
                raise AssertionError("bridge exited unsuccessfully")
        finally:
            if bridge.poll() is None:
                bridge.kill()


if __name__ == "__main__":
    run(sys.argv[1], check_deadline if sys.argv[2:] == ["deadline"] else check_capacity)
