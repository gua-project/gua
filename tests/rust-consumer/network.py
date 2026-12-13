"""A small local TLS peer. Check identity, first-message auth and cancellation."""
import base64
import hashlib
import json
import os
from pathlib import Path
import secrets
import socket
import ssl
import struct
import subprocess
import sys


def read_text(stream):
    header, size = stream.read(2)
    assert header == 0x81 and 128 < size < 254
    mask = stream.read(4)
    data = stream.read(size - 128)
    return bytes(b ^ mask[i % 4] for i, b in enumerate(data))


def exercise_replies(tls, stream, mode):
    def exchange(request, result, *, rejected=False):
        command = json.loads(read_text(stream))
        assert command["type"] == request
        if request in ("poll_observations", "unsubscribe_observations"):
            assert command["subscriptionId"] == 17
        body = {"id": command["id"], "ok": not rejected, "error" if rejected else "result": result}
        data = json.dumps(body).encode()
        length = bytes([len(data)]) if len(data) < 126 else b"\x7e" + struct.pack(">H", len(data))
        tls.sendall(b"\x81" + length + data)

    if mode == "tls-input-epoch":
        exchange("get_context_status", {"sessionEpoch": 1})
        exchange("key_down", {"requestId": 1})
        exchange("get_context_status", {"sessionEpoch": 1})
        exchange("poll_game_input", {"requestId": 1, "completed": True, "sessionEpoch": 2,
                                     "succeeded": True, "errorCode": 0})
        # An implementation that trusts the next status instead of checking
        # the receipt would see the original epoch again.
        try:
            if stream.peek(1):
                exchange("get_context_status", {"sessionEpoch": 1})
        except (ConnectionResetError, ConnectionAbortedError, ssl.SSLEOFError):
            pass
        return

    exchange("get_version", {"abiVersion": 1, "protocolSchemaVersion": "2", "capabilities": ["observe_v1"]})
    meta = {"schemaVersion": 1, "sourceId": "host", "sessionEpoch": 1, "profile": "debug",
            "sequence": 1, "revision": 1, "uiFrame": 1, "uiRevision": 1, "worldFrame": 0, "worldRevision": 0}
    snapshot = {"document": dict(meta, kind="snapshot", entries=[]), "catalogs": []}
    response = {"subscriptionId": 17, "snapshot": snapshot}
    if mode == "tls-subscribe-id":
        response["subscriptionId"] = 2**53
    if mode == "tls-subscribe-empty":
        response["snapshot"] = {}
    if mode == "tls-subscribe-name":
        snapshot["document"]["entries"].append({"ownerId": 1, "registrationId": 1, "source": "world",
                                                "runtimeId": "", "name": "", "status": "unavailable", "error": 1})
        snapshot["catalogs"].append({})
    exchange("subscribe_observations", response)
    if mode.startswith("tls-poll"):
        delta = {"document": dict(meta, kind="changes", status="ok", events=[]), "catalogs": []}
        if mode == "tls-poll-reject":
            exchange("poll_observations", "rejected", rejected=True)
            exchange("poll_observations", delta)
            exchange("unsubscribe_observations", None)
        else:
            if mode == "tls-poll-count":
                delta["catalogs"].append({})
            if mode == "tls-poll-host":
                delta["document"]["sourceId"] = "other"
            if mode == "tls-poll-skip":
                delta["document"]["sequence"] = 4
            if mode == "tls-poll-sticky":
                exchange("poll_observations", {"document": dict(delta["document"], status="gap"), "catalogs": []})
            exchange("poll_observations", None if mode == "tls-poll-null" else delta)
    try:
        assert not stream.read(1), "unexpected retry on a lost cursor"
    except (ConnectionResetError, ConnectionAbortedError, ssl.SSLEOFError):
        pass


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
        if mode.startswith(("tls-subscribe", "tls-poll", "tls-input")):
            ack = b'{"type":"authenticated"}'
            tls.sendall(bytes([129, len(ack)]) + ack)
            return exercise_replies(tls, stream, mode)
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
    for mode in ("tls-untrusted", "tls-wrong-name", "tls-bad-ack", "tls-duplicate", "tls-cancel", "tls-ok",
                 "tls-subscribe-empty", "tls-subscribe-id", "tls-poll-null", "tls-poll-count", "tls-poll-host",
                 "tls-poll-reject", "tls-subscribe-name", "tls-poll-skip", "tls-poll-sticky", "tls-input-epoch"):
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
