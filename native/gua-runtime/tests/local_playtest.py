"""Use the exported host ABI and the actual loopback WebSocket listeners."""
import ctypes as c
import json
import os
from pathlib import Path
import secrets
import socket
import sys
import time
from contextlib import ExitStack

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "gua-ws-bridge" / "tests"))
from authentication import expect_close, send_text
from connection_limit import upgrade


class Policy(c.Structure):
    _fields_ = [(name, c.c_uint32) for name in
                ("size", "scopes", "controls", "tick_us", "max_ticks", "lease_ms")] + [
                    ("minimum", c.c_double), ("maximum", c.c_double)]


class Action(c.Structure):
    _fields_ = [
        ("size", c.c_uint32), ("id", c.c_char_p), ("description", c.c_char_p), ("type", c.c_int),
        ("low", c.c_double), ("high", c.c_double), ("has_range", c.c_int), ("holdable", c.c_int),
        ("active", c.c_int), ("bindings", c.c_char_p), ("risk", c.c_char_p), ("confirm", c.c_int),
    ]


class Input(c.Structure):
    _fields_ = [
        ("size", c.c_uint32), ("request_id", c.c_uint64), ("owner_id", c.c_uint64),
        ("kind", c.c_int), ("operation", c.c_int), ("target", c.c_char * 128),
        ("value", c.c_char * 512), ("x", c.c_double), ("y", c.c_double),
        ("lease", c.c_uint32), ("device", c.c_int), ("sensitive", c.c_int),
    ]


class Peer:
    def __init__(self, stack, port, key=None):
        self.client = stack.enter_context(socket.create_connection(("127.0.0.1", port), timeout=3))
        upgrade(self.client)
        self.stream = stack.enter_context(self.client.makefile("rb"))
        self.sequence = 0
        if key:
            send_text(self.client, key)
            assert self.read() == {"type": "authenticated"}

    def read(self):
        header = self.stream.read(2)
        assert len(header) == 2 and header[0] == 0x81 and header[1] <= 127
        size = header[1]
        if size >= 126:
            size = int.from_bytes(self.stream.read(2 if size == 126 else 8), "big")
        assert 0 < size <= 1048576
        return json.loads(self.stream.read(size))

    def call(self, command, expected=True, **params):
        self.sequence += 1
        request = dict(type=command, id=self.sequence, **params)
        send_text(self.client, json.dumps(request).encode())
        result = self.read()
        while result.get("type") == "snapshot":
            result = self.read()
        assert result["id"] == self.sequence and result["ok"] is expected, result
        return result["result" if expected else "error"]


def publish_actions(runtime, host, confirm=False, include_jump=True):
    assert runtime.gua_runtime_begin_game_input_frame(host, b"course")
    actions = [(1, b"right"), (2, b"axis"), (3, b"move"), (4, b"write")]
    if include_jump:
        actions.append((1, b"jump"))
    for kind, name in actions:
        definition = Action(c.sizeof(Action), name, name, kind, -1, 1, int(kind == 2), int(kind == 1),
                            1, b"[]", b"safe", int(confirm and name == b"right"))
        assert runtime.gua_runtime_register_game_input_action_v1(host, c.byref(definition))
    assert runtime.gua_runtime_end_game_input_frame(host)


def check_buttons(runtime, host, player, clock, epoch, owner):
    actions = player.call("get_game_input_actions")
    assert len(actions["actions"]) == 5 and actions == clock.call("get_game_input_actions")
    guard = dict(expectedSessionEpoch=epoch, expectedRevision=actions["revision"], expectedProfile=1)
    request = Input(c.sizeof(Input))

    def apply(operation, action, **params):
        receipt = clock.call(f"guarded_{operation}_game_input_action", **guard, actionId=action, **params)
        assert receipt["requestId"] > 0
        assert runtime.gua_runtime_consume_game_input_request(host, c.byref(request))
        assert request.request_id == receipt["requestId"] and request.owner_id == owner
        assert request.target == action.encode() and request.operation == (2 if operation == "set" else 3)
        assert runtime.gua_runtime_complete_game_input_request(host, c.c_uint64(request.request_id), 1, 0)
        reply = clock.call("guarded_poll_game_input", requestId=request.request_id, **guard)
        assert reply["requestId"] == request.request_id and reply["sessionEpoch"] == epoch
        assert reply["completed"] and reply["succeeded"] and reply["errorCode"] == 0

    def reject(operation, action, error, **params):
        result = clock.call(f"guarded_{operation}_game_input_action", False, **guard, actionId=action, **params)
        assert result == f"Gua game input rejected: {error}", (action, operation, result)
        assert not runtime.gua_runtime_consume_game_input_request(host, c.byref(request))

    def held():
        return sorted(row["target"] for row in clock.call("get_game_input_state")["held"] if row["kind"] == 1)

    hold = dict(leaseMs=5000, confirmed=False, sensitive=False)
    for action, value in [("axis", .5), ("move", {"x": 0, "y": 1}), ("write", "ordinary")]:
        reject("set", action, "unsupported", value=value, **hold)
        reject("release", action, "unsupported")
    apply("set", "right", value=True, **hold)
    apply("set", "jump", value=True, **hold)
    assert held() == ["jump", "right"]
    publish_actions(runtime, host, confirm=True)
    reject("release", "right", "invalid_argument")
    guard["expectedRevision"] = player.call("get_game_input_actions")["revision"]
    reject("press", "right", "confirmation_required", confirmed=False)
    reject("set", "right", "confirmation_required", value=True, **hold)
    apply("release", "right")
    assert held() == ["jump"]
    publish_actions(runtime, host, confirm=True, include_jump=False)
    reject("release", "jump", "invalid_argument")
    guard["expectedRevision"] = player.call("get_game_input_actions")["revision"]
    apply("release", "jump")
    assert held() == []
    reject("release", "jump", "action_not_found")


def check(runtime, host):
    policy = Policy(c.sizeof(Policy), 1, 15, 20000, 100, 10000, .1, .9)
    key = secrets.token_hex(32).encode()
    with socket.socket() as public, socket.socket() as control:
        public.bind(("127.0.0.1", 0))
        public.listen()
        control.bind(("127.0.0.1", 0))
        first, second = public.getsockname()[1], control.getsockname()[1]
        control.close()

        def start():
            return runtime.gua_runtime_start_local_playtest_v1(
                host, first, second, key, c.byref(policy), 0, c.c_double(.8))

        # The second bind succeeds but the first one fails. No registration or
        # orphaned control listener may prevent the next legitimate attempt.
        assert not start()
        assert not runtime.gua_runtime_inspector_bridge_running(host)
    semantic_and_keyboard = 1 | (1 << 1)
    runtime.gua_runtime_set_game_input_capabilities(host, semantic_and_keyboard)
    runtime.gua_runtime_set_player_game_input_capabilities(host, semantic_and_keyboard)
    publish_actions(runtime, host)
    runtime.gua_runtime_begin_frame(host, b"test")
    assert runtime.gua_runtime_end_frame_checked_v1(host)
    assert start()
    with ExitStack() as stack:
        player = Peer(stack, first)
        public_caps = player.call("get_version")["capabilities"]
        assert "local_playtest_v1" in public_caps and "game_time_v1" not in public_caps
        identity = player.call("get_observe_snapshot")["document"]
        assert identity["profile"] == "player" and identity["sourceId"] and identity["sessionEpoch"] > 0
        assert player.call("get_game_time", False) == "permission_denied"
        guard = dict(expectedSessionEpoch=identity["sessionEpoch"], leaseMs=9000)
        assert player.call("game_time_acquire", False, **guard) == "permission_denied"

        for invalid in [b'{"type":"get_version","id":1}', secrets.token_hex(32).encode()]:
            client = stack.enter_context(socket.create_connection(("127.0.0.1", second), timeout=3))
            upgrade(client)
            send_text(client, invalid)
            expect_close(client)

        observer = Peer(stack, second, key)
        with ExitStack() as owner:
            clock = Peer(owner, second, key)
            caps = clock.call("get_version")["capabilities"]
            assert {"local_playtest_v1", "game_time_v1", "guarded_dispatch_v1", "observe_v1"} <= set(caps)
            other = clock.call("get_observe_snapshot")["document"]
            assert other["profile"] == "debug" and all(other[k] == identity[k] for k in ("sourceId", "sessionEpoch"))
            lease = clock.call("game_time_acquire", **guard)
            assert lease["owned"] and not lease["paused"] and lease["scale"] == .8
            assert not observer.call("get_game_time")["owned"]
            assert observer.call("game_time_pause", False, controlId=lease["controlId"]) == "permission_denied"
            assert clock.call("game_time_pause", controlId=lease["controlId"])["paused"]
            # The controller has Debug Observe, but the input queue must still
            # enforce the Player ceiling and the active time owner.
            assert "raw_keyboard_input_v1" in caps
            dispatch = dict(expectedSessionEpoch=identity["sessionEpoch"], expectedRevision=0, expectedProfile=1)
            press = dict(code="KeyA", leaseMs=5000)
            command = "guarded_press_physical_key"
            assert observer.call(command, False, **dispatch, **press) == "Gua game input rejected: invalid_lease"
            assert clock.call(command, False, **dict(dispatch, expectedProfile=0), **press) == "Gua game input rejected: unsupported"
            assert clock.call("press_physical_key", False, **press) == "Gua game input rejected: unsupported"
            request = Input(c.sizeof(Input))
            assert not runtime.gua_runtime_consume_game_input_request(host, c.byref(request))
            receipt = clock.call(command, **dispatch, **press)
            assert receipt["requestId"] > 0
            assert runtime.gua_runtime_consume_game_input_request(host, c.byref(request))
            assert request.target == b"KeyA" and request.owner_id and request.request_id == receipt["requestId"]
            assert runtime.gua_runtime_complete_game_input_request(host, c.c_uint64(request.request_id), 1, 0)
            reply = clock.call("guarded_poll_game_input", requestId=request.request_id, **dispatch)
            assert reply["requestId"] == request.request_id and reply["sessionEpoch"] == identity["sessionEpoch"]
            assert reply["completed"] and reply["succeeded"] and reply["errorCode"] == 0
            check_buttons(runtime, host, player, clock, identity["sessionEpoch"], request.owner_id)
            runtime.gua_runtime_set_player_game_input_capabilities(host, 0)
            assert "raw_keyboard_input_v1" not in clock.call("get_version")["capabilities"]
            assert clock.call(command, False, **dispatch, **press) == "Gua game input rejected: unsupported"
            assert player.call("get_observe_snapshot")["document"]["profile"] == "player"
        deadline = time.monotonic() + 3
        while True:
            state = observer.call("get_game_time")
            if not state["controlled"] or time.monotonic() >= deadline:
                break
            time.sleep(.01)
        assert state["controlId"] == lease["controlId"] and not state["controlled"]
        assert state["restored"] and not state["paused"] and state["scale"] == .8
        assert state["lastEnd"] == "disconnected" and state["cleanup"] == "confirmed"
        assert player.call("get_observe_snapshot")["document"]["sessionEpoch"] == identity["sessionEpoch"]


if __name__ == "__main__":
    os.environ["GUA_OBSERVATION_PROFILE"] = "player"
    lib = c.CDLL(sys.argv[1])
    lib.gua_runtime_create.restype = c.c_void_p
    instance = c.c_void_p(lib.gua_runtime_create())
    assert instance
    try:
        check(lib, instance)
    finally:
        lib.gua_runtime_destroy(instance)
