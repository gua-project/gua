import { expect, test } from "bun:test";
import { DemoRuntime, handleMessage } from "../../bridge-ws/src/index";
import { startMcp } from "./mcp-process";

test("the demo bridge correlates ordinary input and replay cleanup without game time support", async () => {
  const runtime = new DemoRuntime();
  const polled: number[] = [];
  const server = Bun.serve({ hostname: "127.0.0.1", port: 0,
    fetch(req, server) { if (!server.upgrade(req)) return new Response("upgrade", { status: 426 }); },
    websocket: {
      message(socket, message) {
        const command = JSON.parse(String(message));
        const reply = handleMessage(String(message), runtime, socket);
        if (command.type === "poll_game_input") polled.push(command.requestId);
        socket.send(JSON.stringify(reply));
      },
    },
  });
  const client = startMcp(`ws://127.0.0.1:${server.port}`);
  try {
    expect((await client.call("get_game_time", {}, true)).code).toBe("legacy_bridge");
    const hold = await client.call("set_game_input_action", { actionId: "jump", value: true });
    expect(hold).toMatchObject({ ok: true, requestId: 1, completion: { requestId: 1, succeeded: true } });
    expect((await client.call("get_game_input_state")).held).toHaveLength(1);
    expect(await client.call("replay_recording", { recording: { schemaVersion: 1, steps: [] } })).toEqual({ ok: true, steps: [] });
    expect(polled).toEqual([1, 2]);
    expect((await client.call("get_game_input_state")).held).toEqual([]);
  } finally { client.kill(); server.stop(true); }
});

test("another demo connection cannot use or consume a completion and a second poll cannot replay it", () => {
  const runtime = new DemoRuntime();
  const owner = {};
  expect(handleMessage('{"id":11,"type":"release_all_game_inputs"}', runtime, owner))
    .toEqual({ id: 11, ok: true, result: { requestId: 1 } });
  const poll = '{"id":12,"type":"poll_game_input","requestId":1}';
  expect(handleMessage(poll, runtime, {})).toMatchObject({ result: { completed: false } });
  expect(handleMessage(poll, runtime, owner)).toEqual({ id: 12, ok: true,
    result: { completed: true, requestId: 1, succeeded: true, errorCode: 0 } });
  expect(handleMessage(poll, runtime, owner)).toMatchObject({ result: { completed: false } });
});
