"""A small local TLS peer. Check identity, first-message auth and cancellation."""
import base64
import hashlib
import json
import os
from pathlib import Path
import secrets
import socket
import ssl
import subprocess
import sys


def read_text(stream):
    header, size = stream.read(2)
    assert header == 0x81 and 128 < size < 254
    mask = stream.read(4)
    data = stream.read(size - 128)
    return bytes(b ^ mask[i % 4] for i, b in enumerate(data))


def peer(tls, mode, secret):
    stream = tls.makefile("rb")
    with stream:
        lines = []
        while True:
            line = stream.readline(1024)
            if line == b"\r\n":
                break
            if not line or secret.encode() in line or len(lines) > 16:
                raise AssertionError("invalid upgrade or exposed key")
            lines.append(line)
        assert lines[0] == b"GET / HTTP/1.1\r\n"
        key = next(line.split(b":", 1)[1].strip() for line in lines if line.startswith(b"Sec-WebSocket-Key:"))
        accept = base64.b64encode(hashlib.sha1(key + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest())
        tls.sendall(b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\n"
                    b"Upgrade: websocket\r\nSec-WebSocket-Accept: " + accept + b"\r\n\r\n")
        if read_text(stream) != secret.encode():
            raise AssertionError("key not sent as first frame")
        ack = {"tls-ok": b'{"type":"authenticated"}',
               "tls-bad-ack": b'{"type":"authenticated","other":true}',
               "tls-duplicate": b'{"type":"authenticated","type":"authenticated"}'}.get(mode)
        if ack:
            tls.sendall(bytes([129, len(ack)]) + ack)
        if mode == "tls-ok":
            assert json.loads(read_text(stream)) == {"id": 1, "type": "get_logs"}
            reply = b'{"id":1,"ok":true,"result":[]}'
            tls.sendall(bytes([129, len(reply)]) + reply)
        else:
            try:
                if stream.read(1):
                    raise AssertionError("command before valid ack")
            except (ConnectionResetError, ConnectionAbortedError, ssl.SSLEOFError):
                pass


def run(client, directory, native_tls):
    key = secrets.token_hex(32)
    listener = subprocess.run([client, "--tls-listener", directory, native_tls],
                              env=dict(os.environ, GUA_SAMPLE_NETWORK_KEY=key),
                              capture_output=True, timeout=15)
    if key.encode() in listener.stdout + listener.stderr:
        raise AssertionError("listener exposed a key")
    if listener.returncode:
        raise RuntimeError(f"native TLS: {listener.stderr!r}")
    print(listener.stdout.decode().strip())
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(directory / "localhost.pem", directory / "localhost.key")
    for mode in ("tls-untrusted", "tls-wrong-name", "tls-bad-ack", "tls-duplicate", "tls-cancel", "tls-ok"):
        key = secrets.token_hex(32)
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            listener.settimeout(8)
            args = [client, str(listener.getsockname()[1]), mode, directory / "ca.pem"]
            with subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                  env=dict(os.environ, GUA_SAMPLE_NETWORK_KEY=key)) as process:
                try:
                    with listener.accept()[0] as sock:
                        sock.settimeout(5)
                        try:
                            tls = ctx.wrap_socket(sock, server_side=True)
                        except (ssl.SSLError, ConnectionResetError, ConnectionAbortedError):
                            if mode not in ("tls-wrong-name", "tls-untrusted"):
                                raise
                        else:
                            with tls:
                                assert mode not in ("tls-wrong-name", "tls-untrusted")
                                peer(tls, mode, key)
                    out, err = process.communicate(timeout=5)
                    if key.encode() in out + err:
                        raise AssertionError("network key exposed")
                    if process.returncode:
                        raise RuntimeError(f"{mode}: {err!r}")
                finally:
                    if process.poll() is None:
                        process.kill()
        print(f"{mode} verified")


if __name__ == "__main__":
    run(sys.argv[1], Path(sys.argv[2]), sys.argv[3])
