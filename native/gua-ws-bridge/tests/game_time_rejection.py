"""A bridge with no game-time provider must still correlate a refusal."""

import json
import sys

from authentication import read_message, send_text
from connection_limit import run, upgrade


def check_rejections(connect):
    client = connect()
    upgrade(client)
    expected = "permission_denied" if sys.argv[2] == "ai-player" else "unsupported"
    with client.makefile("rb") as stream:
        for request in [
            {"id": 42, "type": "get_game_time"},
            {"id": 9007199254740991, "type": "game_time_acquire", "expectedSessionEpoch": 1, "leaseMs": 1000},
        ]:
            send_text(client, json.dumps(request).encode())
            reply = read_message(stream)
            if reply.get("type") == "snapshot":
                reply = read_message(stream)
            if reply != {"id": request["id"], "ok": False, "error": expected}:
                raise AssertionError((request, reply))


if __name__ == "__main__":
    run(sys.argv[1], check_rejections)
