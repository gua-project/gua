import { expect, test } from "bun:test";
import { Ajv2020 } from "ajv/dist/2020.js";
import { startMcp } from "./mcp-process";
import type { GameTimeStatus } from "../src/game-time-contract";

const idle: GameTimeStatus = {
  schemaVersion: 1, sessionEpoch: 7, gameLogic: true, timers: false, physics: false, tickUs: 20000,
  canPause: true, canResume: true, canStep: true, canScale: true, maxStepTicks: 100, maxLeaseMs: 30000,
  minScale: 0.1, maxScale: 0.9, controlled: false, owned: false, controlId: 41, paused: true, scale: 0.8,
  tick: 12, gameTimeUs: 240000, stepId: 3, stepState: "idle", requestedTicks: 0, advancedTicks: 0,
  publishedFrame: 0, lastEnd: "none", restored: false, cleanup: "none", faulted: false,
};
const grant = { expectedSessionEpoch: 7, leaseMs: 10000 };
const control = { controlId: 42 };
const ten = { ...control, ticks: 10 };
const owned = { ...idle, ...control, controlled: true, owned: true };
const pending = { ...owned, stepState: "pending", stepId: 4, requestedTicks: 10 };
const published = { ...pending, stepState: "completed", advancedTicks: 10, tick: 22, gameTimeUs: 440000, publishedFrame: 55 };
const ended = { ...idle, ...control, lastEnd: "released", restored: true, cleanup: "confirmed" };
const hold = { actionId: "right", value: true, leaseMs: 2500 };

type Hook = (request: any, socket: Bun.ServerWebSocket<unknown>, reply: (value: unknown) => void,
  reject: (error: string) => void) => boolean | void;

// Exercise the actual stdio server and WebSocket framing, with independently
// specified receipts and terminal results. Each hook replaces only one boundary.
function fixture() {
  const requests: any[] = [];
  let connections = 0, closed = 0;
  const state = {
    status: { ...idle } as Record<string, unknown>, held: [] as unknown[],
    capabilities: ["game_time_v1", "guarded_dispatch_v1", "semantic_game_input_v1", "game_input_lease_v1"],
    hook: undefined as Hook | undefined,
  };
  const server = Bun.serve({ hostname: "127.0.0.1", port: 0,
    fetch(req, server) { if (!server.upgrade(req)) return new Response("upgrade", { status: 426 }); },
    websocket: {
      open() { connections++; },
      close() { closed++; },
      message(socket, data) {
        const r = JSON.parse(String(data));
        requests.push(r);
        const send = (m: object) => { socket.send(JSON.stringify({ id: r.id, ...m })); };
        const reply = (result: unknown) => send({ ok: true, result });
        const reject = (error: string) => send({ ok: false, error });
        if (state.hook?.(r, socket, reply, reject)) return;
        switch (r.type) {
          case "get_version": return reply({ capabilities: state.capabilities });
          case "get_game_time": return reply(state.status);
          case "get_game_input_state": return reply({ schemaVersion: 1, held: state.held });
          case "get_game_input_actions": return reply({ sessionEpoch: 7, revision: 9,
            actions: [{ id: "right", requiresConfirmation: false }] });
          case "guarded_set_game_input_action": return reply({ requestId: 37 });
          case "guarded_poll_game_input": return reply({ completed: true, requestId: 37, succeeded: true, errorCode: 0, sessionEpoch: 7 });
          case "get_ui_tree": return reply({ sessionEpoch: 7, nodes: [], frameSequence: state.status.publishedFrame || 50 });
          case "game_time_acquire": return reply(state.status = { ...state.status, ...control, owned: true, controlled: true });
          case "game_time_step": state.status = published; return reply(pending);
          case "game_time_pause": return reply(state.status = { ...state.status, paused: true });
          case "game_time_resume": return reply(state.status = { ...state.status, paused: false });
          case "game_time_release": return reply(state.status = ended);
          default: return reject("Unexpected " + r.type);
        }
      },
    },
  });
  const client = startMcp(`ws://127.0.0.1:${server.port}`);
  return {
    ...client, requests, state, count: (type: string) => requests.filter(r => r.type === type).length,
    connections: () => connections, closed: () => closed,
    async acquire() {
      await client.call("get_game_time");
      expect(await client.call("game_time_acquire", grant)).toMatchObject({ ...control, owned: true });
    },
    stop() { client.kill(); server.stop(true); },
  };
}

async function until(predicate: () => boolean) {
  const deadline = performance.now() + 2000;
  while (!predicate()) {
    if (performance.now() >= deadline) throw new Error("Did not reach the expected bridge boundary.");
    await Bun.sleep(5);
  }
}

test("MCP lists exactly eight game time tools with strict arguments, independent from clock_*", async () => {
  const f = fixture();
  try {
    const { tools } = await f.request("tools/list").result;
    const names = tools.map((tool: any) => tool.name);
    expect(names.filter((n: string) => n.includes("game_time")).sort()).toEqual([
      "game_time_acquire", "game_time_normal", "game_time_pause", "game_time_release",
      "game_time_resume", "game_time_slow", "game_time_step", "get_game_time",
    ]);
    expect(names.filter((n: string) => n.startsWith("clock_"))).toHaveLength(4);
    const ajv = new Ajv2020({ strict: false });
    for (const [name, args] of [
      ["get_game_time", null], ["get_game_time", []], ["get_game_time", { profile: "debug" }],
      ["game_time_acquire", { ...grant, ownerId: 3 }], ["game_time_acquire", { ...grant, leaseMs: 60001 }],
      ["game_time_acquire", { ...grant, expectedSessionEpoch: Number.MAX_SAFE_INTEGER + 1 }],
      ["game_time_pause", {}], ["game_time_resume", { controlId: 0 }], ["game_time_normal", { ...control, scale: 1 }],
      ["game_time_slow", { ...control, scale: 1 }], ["game_time_slow", { ...control, scale: "0.5" }],
      ["game_time_release", { ...control, timeoutMs: 0 }], ["game_time_step", { ...ten, timeoutMs: -1 }],
      ...[0, 1.5, 10001, "5"].map(ticks => ["game_time_step", { ...control, ticks }]),
    ] as [string, unknown][]) {
      expect(ajv.validate(tools.find((t: any) => t.name === name).inputSchema, args)).toBeFalse();
      expect((await f.call(name, args, true)).code).toBe("invalid_request");
    }
    expect(f.requests).toEqual([]);
  } finally { f.stop(); }
});

test("missing capability is diagnostic only, even if a read succeeds", async () => {
  const f = fixture();
  try {
    f.state.capabilities = ["virtual_clock_v1"];
    for (const [error, code] of [["Unsupported command: get_game_time", "legacy_bridge"],
      ["permission_denied", "permission_denied"], ["unsupported", "not_registered"], ["", "unsupported"]]) {
      f.state.hook = (r, _, __, reject) => {
        if (r.type === "get_game_time" && error) { reject(error); return true; }
      };
      expect(await f.call("get_game_time", {}, true)).toMatchObject({ code, requestSent: false });
      expect((await f.call("game_time_acquire", grant, true)).code).toBe("stale_session");
    }
    expect(f.requests.map(r => r.type)).toEqual(Array(4).fill(["get_version", "get_game_time"]).flat());
  } finally { f.stop(); }
});

test.each(["deviceId", "instanceId"] as const)("MCP only returns Player data until the connection changes %s", async field => {
  const f = fixture();
  try {
    f.state.capabilities = ["observe_v1", "network_playtest_v1"];
    const metadata = { schemaVersion: 1, sourceId: "fixture", sessionEpoch: 7, profile: "player",
      sequence: 1, revision: 1, uiFrame: 1, uiRevision: 1, worldFrame: 0, worldRevision: 0 };
    const networkPlaytest = { role: "player", deviceId: "abcd0123-1234-5678-9012-1234567890ab", instanceId: "c".repeat(32) };
    const snapshot = { document: { ...metadata, kind: "snapshot", entries: [] }, catalogs: [] };
    const changes = { document: { ...metadata, kind: "changes", status: "ok", events: [] }, catalogs: [] };
    f.state.hook = (r, _, reply) => {
      switch (r.type) {
        case "get_observe_snapshot": reply({ ...snapshot, networkPlaytest }); return true;
        case "subscribe_observations": reply({ subscriptionId: 9, snapshot: { ...snapshot, networkPlaytest } }); return true;
        case "poll_observations": reply({ ...changes, networkPlaytest }); return true;
      }
    };
    expect(await f.call("get_observe_snapshot")).toEqual(snapshot);
    const opened = await f.call("subscribe_observations");
    expect(opened.snapshot).toEqual(snapshot);
    expect(await f.call("poll_observations", { subscriptionId: opened.subscriptionId })).toEqual(changes);
    networkPlaytest[field] = field === "deviceId" ? "bbbb0123-1234-5678-9012-1234567890ab" : "b".repeat(32);
    const failure = await f.call("poll_observations", { subscriptionId: opened.subscriptionId }, true);
    expect(JSON.stringify(failure)).not.toContain(networkPlaytest[field]);
    await until(() => f.closed() === 1);
  } finally { f.stop(); }
});

test.each(["get_observe_snapshot", "subscribe_observations", "poll_observations"])(
  "network Playtest %s refuses missing identity and a Debug response", async operation => {
  const f = fixture();
  try {
    f.state.capabilities = ["observe_v1", "network_playtest_v1"];
    const metadata = { schemaVersion: 1, sourceId: "fixture", sessionEpoch: 7, profile: "debug",
      sequence: 1, revision: 1, uiFrame: 1, uiRevision: 1, worldFrame: 0, worldRevision: 0 };
    const snapshot = { document: { ...metadata, kind: "snapshot", entries: [] }, catalogs: [] };
    f.state.hook = (r, _, reply) => {
      if (r.type === operation) {
        reply(operation === "subscribe_observations" ? { subscriptionId: 9, snapshot } :
          operation === "poll_observations" ? { document: { ...metadata, kind: "changes", status: "ok", events: [] }, catalogs: [] } : snapshot);
        return true;
      }
      if (r.type === "subscribe_observations") {
        reply({ subscriptionId: 9, snapshot: { ...snapshot, document: { ...snapshot.document, profile: "player" },
          networkPlaytest: { role: "player", deviceId: "abcd0123-1234-5678-9012-1234567890ab", instanceId: "c".repeat(32) } } });
        return true;
      }
    };
    const args = operation === "poll_observations" ? { subscriptionId: (await f.call("subscribe_observations")).subscriptionId } : {};
    const failure = await f.call(operation, args, true);
    expect(JSON.stringify(failure)).not.toContain("debug");
    await until(() => f.closed() === 1);
  } finally { f.stop(); }
});

test("an advertised capability cannot override Player or a mismatched observation epoch", async () => {
  const f = fixture();
  try {
    f.state.capabilities.push("observe_v1");
    const snapshot = { kind: "snapshot", schemaVersion: 1, sourceId: "fixture", sessionEpoch: 7, profile: "player",
      sequence: 1, revision: 1, uiFrame: 1, uiRevision: 1, worldFrame: 0, worldRevision: 0, entries: [] };
    f.state.hook = (r, _, reply) => {
      if (r.type !== "get_observe_snapshot") return;
      reply({ document: snapshot, catalogs: [] });
      return true;
    };
    expect((await f.call("get_game_time", {}, true)).code).toBe("permission_denied");
    expect(f.count("get_game_time")).toBe(0);
    snapshot.profile = "debug";
    snapshot.sessionEpoch = 8;
    expect((await f.call("get_game_time", {}, true)).code).toBe("stale_session");
    snapshot.sessionEpoch = 7;
    await f.call("get_game_time");
    snapshot.profile = "player";
    expect(await f.call("game_time_acquire", grant, true)).toMatchObject({ code: "permission_denied", requestSent: false });
    expect(f.requests.every(r => ["get_version", "get_observe_snapshot", "get_game_time"].includes(r.type))).toBeTrue();
  } finally { f.stop(); }
});

test("capabilities, observed epoch, pre-existing holds and operation limits gate mutations", async () => {
  const f = fixture();
  try {
    f.state.status = { ...idle, canResume: false, canScale: false, minScale: 0, maxScale: 0 };
    await f.call("get_game_time");
    expect((await f.call("game_time_acquire", { ...grant, expectedSessionEpoch: 8 }, true)).code).toBe("stale_session");
    expect((await f.call("game_time_acquire", { ...grant, leaseMs: 30001 }, true)).code).toBe("invalid_request");
    f.state.held = [{ target: "existing" }];
    expect((await f.call("game_time_acquire", grant, true)).code).toBe("busy");
    f.state.held = [];
    f.state.status.sessionEpoch = 8;
    expect((await f.call("game_time_acquire", grant, true)).code).toBe("stale_session");
    expect(f.count("game_time_acquire")).toBe(0);
    f.state.status.sessionEpoch = 7;
    await f.acquire();
    expect((await f.call("game_time_acquire", grant, true)).code).toBe("busy");
    expect((await f.call("game_time_step", { ...control, ticks: 101 }, true)).code).toBe("invalid_request");
    expect((await f.call("game_time_pause", { controlId: 41 }, true)).code).toBe("stale_session");
    expect((await f.call("game_time_resume", control, true)).code).toBe("unsupported");
    expect((await f.call("game_time_slow", { ...control, scale: 0.5 }, true)).code).toBe("unsupported");
    expect(f.requests.filter(r => r.type.startsWith("game_time_")).map(({ id, ...r }) => r)).toEqual([{ type: "game_time_acquire", ...grant }]);
  } finally { f.stop(); }
});

test("reject invalid scopes, state and duplicate or rounded wire fields", async () => {
  const f = fixture();
  try {
    for (const change of [{ gameLogic: false }, { canStep: false }, { minScale: 0.95 }, { tick: 11 },
      { owned: true }, { sessionEpoch: 0 }, { extra: 2 }, { scale: undefined }]) {
      f.state.status = { ...idle, ...change };
      expect((await f.call("get_game_time", {}, true)).code).toBe("invalid_response");
    }
    for (const bad of ['"tick":11,"tick":12', '"tick":12.0000000000000001']) {
      f.state.hook = (r, socket) => {
        if (r.type !== "get_game_time") return;
        socket.send(JSON.stringify({ id: r.id, ok: true, result: idle }).replace('"tick":12', bad));
        return true;
      };
      expect((await f.call("get_game_time", {}, true)).code).toBe("invalid_response");
    }
    expect(f.count("game_time_acquire")).toBe(0);
  } finally { f.stop(); }
});

test("wait through publishing, verify the frame and never send MCP timeout fields to the bridge", async () => {
  const f = fixture();
  try {
    await f.acquire();
    let polls = 0;
    f.state.hook = (r, _, reply) => {
      if (r.type === "get_game_time" && f.count("game_time_step") === 1) {
        const states = [{ ...pending, advancedTicks: 1, tick: 13, gameTimeUs: 260000 },
          { ...published, stepState: "publishing", publishedFrame: 0 }, published];
        reply(states[polls++] ?? published);
        return true;
      }
    };
    expect(await f.call("game_time_step", { ...ten, timeoutMs: 2000 })).toEqual(published);
    expect(polls).toBe(4);
    expect(f.requests.filter(r => r.type === "game_time_step").map(({ id, ...r }) => r)).toEqual([{ type: "game_time_step", ...ten }]);
    expect(f.count("get_ui_tree")).toBe(2);
    expect(f.connections()).toBe(1);
  } finally { f.stop(); }
});

test("a takeover between step completion and observation invalidates the result", async () => {
  const f = fixture();
  try {
    await f.acquire();
    f.state.hook = r => {
      if (r.type === "get_ui_tree" && f.count("game_time_step")) {
        f.state.status = { ...published, owned: false, controlled: false, lastEnd: "takenOver", cleanup: "confirmed" };
      }
    };
    expect(await f.call("game_time_step", ten, true)).toMatchObject({
      code: "stale_session", stage: "awaiting_observation", outcome: "completion_unconfirmed",
      stepId: pending.stepId, timeRestoration: "takenOver", inputCleanup: "confirmed",
    });
    expect(f.count("game_time_step")).toBe(1);
    expect(f.count("game_time_release")).toBe(0);
  } finally { f.stop(); }
});

test("a bad receipt or a mismatched step cannot be successful or replayed on a fresh owner", async () => {
  for (const [stage, change] of [
    ["awaiting_receipt", { stepId: idle.stepId }], ["awaiting_receipt", { stepState: "completed" }],
    ["awaiting_receipt", { advancedTicks: 1 }], ["awaiting_completion", { stepId: 9 }],
    ["awaiting_completion", { requestedTicks: 9, advancedTicks: 9 }],
    ["awaiting_completion", { tick: 23, gameTimeUs: 460000 }],
    ["awaiting_completion", { tickUs: 10000, gameTimeUs: 220000 }],
    ["awaiting_completion", { sessionEpoch: 9 }], ["awaiting_completion", { controlId: 43 }],
    ["awaiting_completion", { paused: false }], ["awaiting_completion", { publishedFrame: 0 }],
    ["awaiting_completion", { stepState: "aborted", publishedFrame: 0 }],
    ["awaiting_observation", { publishedFrame: 50 }], ["awaiting_observation", { publishedFrame: 56 }],
  ] as const) {
    const f = fixture();
    try {
      await f.acquire();
      f.state.hook = (r, _, reply) => {
        if (r.type === "game_time_step") {
          f.state.status = stage === "awaiting_receipt" ? published : { ...published, ...change };
          reply(stage === "awaiting_receipt" ? { ...pending, ...change } : pending);
          return true;
        }
        if (r.type === "get_ui_tree" && f.count("game_time_step")) {
          reply({ sessionEpoch: 7, frameSequence: 55, nodes: [] });
          return true;
        }
      };
      const failure = await f.call("game_time_step", ten, true);
      expect(failure).toMatchObject({ stage, requestSent: true, outcome: "completion_unconfirmed" });
      expect(failure.stepId).toBe(stage === "awaiting_receipt" ? undefined : pending.stepId);
      expect((await f.call("game_time_step", ten, true)).code).toBe("stale_session");
      expect((await f.call("set_game_input_action", hold, true)).code).toBe("stale_session");
      await until(() => f.closed() === 1);
      expect(f.connections()).toBe(1);
      expect(f.count("game_time_step")).toBe(1);
      expect(f.count("game_time_release")).toBe(0);
    } finally { f.stop(); }
  }
}, 30000);

test.each(["local_playtest_v1", "network_playtest_v1"])("%s ports never confer game time authority on the ordinary MCP client", async (pair) => {
  for (const controlPort of [false, true]) {
    const f = fixture();
    try {
      f.state.capabilities = [pair, "observe_v1", "guarded_dispatch_v1"];
      if (controlPort) f.state.capabilities.push("game_time_v1");
      f.state.hook = (r, _, reply, reject) => {
        if (!controlPort && r.type === "get_game_time") { reject("permission_denied"); return true; }
        if (r.type === "get_observe_snapshot") {
          reply({ document: { kind: "snapshot", schemaVersion: 1, sourceId: "fixture", sessionEpoch: 7,
            profile: controlPort ? "debug" : "player", sequence: 1, revision: 1, uiFrame: 1,
            uiRevision: 1, worldFrame: 0, worldRevision: 0, entries: [] }, catalogs: [] });
          return true;
        }
      };
      const failure = await f.call("get_game_time", {}, true);
      expect(failure).toMatchObject({ code: controlPort ? "unsupported" : "permission_denied", requestSent: false });
      expect((await f.call("game_time_acquire", grant, true)).code).toBe("stale_session");
      expect(f.requests.map(r => r.type)).toEqual(controlPort ? ["get_version"] : ["get_version", "get_game_time"]);
      expect(f.connections()).toBe(1);
    } finally { f.stop(); }
  }
});

test("loss of the advertised time capability retires a previously valid control even if a read still works", async () => {
  const f = fixture();
  try {
    await f.acquire();
    f.state.capabilities = ["virtual_clock_v1"];
    expect((await f.call("get_game_time", {}, true)).code).toBe("unsupported");
    expect((await f.call("game_time_resume", control, true)).code).toBe("stale_session");
    expect(f.count("game_time_resume")).toBe(0);
    await until(() => f.closed() === 1);
  } finally { f.stop(); }
});

test("release uses the latest guarded revision even when the held action has disappeared", async () => {
  const f = fixture();
  try {
    await f.acquire();
    expect((await f.call("set_game_input_action", hold)).completion.requestId).toBe(37);
    f.state.hook = (r, _, reply) => {
      if (r.type === "get_game_input_actions") reply({ sessionEpoch: 7, revision: 10, actions: [] });
      else if (r.type === "guarded_release_game_input_action") reply({ requestId: 38 });
      else if (r.type === "guarded_poll_game_input")
        reply({ sessionEpoch: 7, completed: true, requestId: 38, succeeded: true, errorCode: 0 });
      else return;
      return true;
    };
    expect((await f.call("set_game_input_action", hold, true)).code).toBe("unsupported");
    expect(await f.call("release_game_input_action", { actionId: "right" })).toMatchObject({
      ok: true, requestId: 38, completion: { requestId: 38, succeeded: true },
    });
    const guard = { expectedSessionEpoch: 7, expectedProfile: 0, expectedRevision: 10 };
    expect(f.requests.filter(r => r.type.startsWith("guarded_")).slice(2).map(({ id, ...r }) => r)).toEqual([
      { type: "guarded_release_game_input_action", actionId: "right", ...guard },
      { type: "guarded_poll_game_input", requestId: 38, ...guard },
    ]);
  } finally { f.stop(); }
});

test("game time grants no input capability or confirmation and replay cannot interfere", async () => {
  const f = fixture();
  try {
    await f.acquire();
    f.state.hook = (r, _, reply) => {
      if (r.type !== "get_game_input_actions") return;
      reply({ sessionEpoch: 7, revision: 9, actions: [{ id: "right", requiresConfirmation: true }] });
      return true;
    };
    expect((await f.call("key_down", { code: "KeyD" }, true)).code).toBe("unsupported");
    expect((await f.call("set_game_input_action", hold, true)).code).toBe("confirmation_required");
    expect((await f.call("replay_recording", { recording: { schemaVersion: 1, steps: [] } }, true)).code).toBe("busy");
    expect(f.requests.filter(r => !r.type.startsWith("get_")).map(r => r.type)).toEqual(["game_time_acquire"]);
    expect(await f.call("set_game_input_action", { ...hold, confirmed: true })).toMatchObject({
      requestId: 37, completion: { requestId: 37, succeeded: true },
    });
    expect(f.count("guarded_set_game_input_action")).toBe(1);
  } finally { f.stop(); }
});

test("guarded input and completion share the epoch and socket; wrong completion retires the owner", async () => {
  const f = fixture();
  try {
    await f.acquire();
    f.state.hook = (r, _, reply) => {
      if (r.type === "guarded_poll_game_input") {
        reply({ requestId: 38, sessionEpoch: 7, completed: true, succeeded: true, errorCode: 0 }); return true;
      }
    };
    expect(await f.call("set_game_input_action", hold, true)).toMatchObject({
      code: "invalid_response", stage: "awaiting_completion", requestId: 37, outcome: "completion_unconfirmed",
    });
    const guard = { expectedSessionEpoch: 7, expectedProfile: 0, expectedRevision: 9 };
    expect(f.requests.filter(r => r.type.startsWith("guarded_")).map(({ id, ...r }) => r)).toEqual([
      { type: "guarded_set_game_input_action", ...hold, ...guard, confirmed: false, sensitive: false },
      { type: "guarded_poll_game_input", requestId: 37, ...guard },
    ]);
    expect((await f.call("game_time_step", ten, true)).code).toBe("stale_session");
    expect(f.count("game_time_step")).toBe(0);
    expect(f.connections()).toBe(1);
  } finally { f.stop(); }
});

test("timeout bounds receipt and polling, cancellation cannot repeat an accepted step", async () => {
  for (const scenario of ["receipt", "progress", "cancel", "disconnect"]) {
    const f = fixture();
    try {
      await f.acquire();
      f.state.hook = (r, socket) => {
        if (scenario === "receipt" && r.type === "game_time_step") return true;
        if (r.type === "get_game_time" && f.count("game_time_step")) {
          if (scenario === "disconnect") socket.terminate();
          return true;
        }
      };
      const start = performance.now();
      const result = f.request("tools/call", { name: "game_time_step", arguments: { ...ten,
        timeoutMs: scenario === "cancel" ? 10000 : 180 } });
      if (scenario === "cancel") {
        await until(() => f.count("game_time_step") === 1 && f.requests.at(-1)?.type === "get_game_time");
        expect((await f.call("set_game_input_action", hold, true)).code).toBe("busy");
        expect((await f.call("game_time_step", ten, true)).code).toBe("busy");
        f.cancel(result.id);
      }
      const reply = await result.result;
      expect(performance.now() - start).toBeLessThan(1500);
      expect(reply.isError).toBeTrue();
      expect(JSON.parse(reply.content[0].text)).toMatchObject({
        code: scenario === "cancel" ? "cancelled" : scenario === "disconnect" ? "transport_error" : "timeout",
        stage: scenario === "receipt" ? "awaiting_receipt" : "awaiting_completion",
        requestSent: true, outcome: "completion_unconfirmed", inputCleanup: "unconfirmed", timeRestoration: "unconfirmed",
      });
      await until(() => f.closed() === 1);
      expect(f.count("game_time_step")).toBe(1);
      expect(f.connections()).toBe(1);
      expect(f.count("guarded_set_game_input_action")).toBe(0);
    } finally { f.stop(); }
  }
}, 15000);

test("release waits for owner cleanup and checks the original pause and scale independently", async () => {
  for (const outcome of ["confirmed", "failed", "missing", "wrong_scale", "held"]) {
    const f = fixture();
    try {
      await f.acquire();
      await f.call("game_time_resume", control);
      f.state.hook = (r, _, reply) => {
        if (r.type === "game_time_release") {
          if (outcome === "held") f.state.held = [{ target: "right" }];
          f.state.status = { ...ended, cleanup: outcome === "failed" ? "failed" : "confirmed",
            scale: outcome === "wrong_scale" ? 1 : 0.8 };
          reply({ ...ended, cleanup: "pending" }); return true;
        }
        if (r.type === "get_game_time" && outcome === "missing" && f.count("game_time_release")) return true;
      };
      const response = await f.call("game_time_release", { ...control, timeoutMs: 250 }, outcome !== "confirmed");
      if (outcome === "confirmed") expect(response).toEqual(ended);
      else expect(response).toMatchObject({ stage: "cleanup",
        inputCleanup: ({ missing: "pending", wrong_scale: "confirmed", held: "unconfirmed", failed: "failed" } as Record<string, string>)[outcome],
        timeRestoration: outcome === "wrong_scale" ? "failed" : "confirmed" });
      if (outcome === "held") {
        expect(response).toMatchObject({ code: "invalid_response", outcome: "completion_unconfirmed", requestSent: true });
        await until(() => f.closed() === 1);
        expect(await f.end()).toContain("input cleanup=unconfirmed, time restoration=confirmed");
      }
      expect(f.count("game_time_release")).toBe(1);
      expect(f.count("release_all_game_inputs")).toBe(0);
    } finally { f.stop(); }
  }
}, 15000);

test("discovery, acquisition and callbacks cannot transfer across a reconnect with identical native IDs", async () => {
  const f = fixture();
  try {
    await f.acquire();
    f.state.hook = (r, socket) => {
      if (r.type === "get_game_input_actions") { socket.terminate(); return true; }
    };
    expect(await f.call("set_game_input_action", hold, true)).toMatchObject({ stage: "before_send", requestSent: false });
    expect(f.connections()).toBe(1);
    expect(f.count("guarded_set_game_input_action")).toBe(0);
    f.state.status = { ...idle };
    f.state.hook = undefined;
    await f.call("get_game_time");
    expect((await f.call("game_time_step", ten, true)).code).toBe("stale_session");
    expect((await f.call("key_down", { code: "KeyD" }, true)).code).toBe("stale_session");
    const fresh = await f.call("game_time_acquire", grant);
    expect(f.connections()).toBe(2);
    expect(fresh.controlId).not.toBe(control.controlId);
    expect((await f.call("game_time_release", control, true)).code).toBe("stale_session");
    expect(f.count("game_time_release")).toBe(0);
    expect((await f.call("get_game_time")).controlId).toBe(fresh.controlId);
    expect((await f.call("game_time_release", { controlId: fresh.controlId })).controlId).toBe(fresh.controlId);
    expect(f.requests.find(r => r.type === "game_time_release").controlId).toBe(42);
    expect(f.count("game_time_step")).toBe(0);
    expect(f.count("key_down") + f.count("guarded_key_down")).toBe(0);
  } finally { f.stop(); }
});

test("host rejection, an invalid acquisition and an expired delayed grant have distinct outcomes", async () => {
  const f = fixture();
  try {
    await f.call("get_game_time");
    f.state.hook = (r, _, __, reject) => {
      if (r.type === "game_time_acquire") { reject("busy"); return true; }
    };
    expect(await f.call("game_time_acquire", grant, true)).toMatchObject({ code: "busy", outcome: "rejected", requestSent: true });
    f.state.hook = (r, _, reply) => {
      if (r.type === "game_time_acquire") { reply({ ...owned, owned: false }); return true; }
    };
    expect(await f.call("game_time_acquire", grant, true)).toMatchObject({ code: "invalid_response", outcome: "completion_unconfirmed" });
    await until(() => f.closed() === 1);
    f.state.hook = (r, _, reply) => {
      if (r.type === "game_time_acquire") { setTimeout(() => reply(owned), 300); return true; }
    };
    await f.call("get_game_time");
    expect(await f.call("game_time_acquire", { ...grant, leaseMs: 100 }, true)).toMatchObject({
      code: "expired", outcome: "completion_unconfirmed", requestSent: true,
    });
    await until(() => f.closed() === 2);
    expect(f.count("game_time_acquire")).toBe(3);
    expect(f.count("game_time_release")).toBe(0);
  } finally { f.stop(); }
});

test("an expired ordinary input owner is retired without replaying a rejected acquisition", async () => {
  const f = fixture();
  try {
    await f.call("get_game_time");
    f.state.hook = (r, _, __, reject) => {
      if (r.type === "game_time_acquire") { reject("invalid_state"); return true; }
    };
    const refusal = await f.call("game_time_acquire", grant, true);
    expect(refusal).toMatchObject({ code: "invalid_state", outcome: "rejected", requestSent: true });
    expect(refusal.error).toContain("input lease");
    await until(() => f.closed() === 1);
    expect((await f.call("game_time_acquire", grant, true)).code).toBe("stale_session");
    expect(f.connections()).toBe(1);
    expect(f.count("game_time_acquire")).toBe(1);
    f.state.hook = undefined;
    await f.acquire();
    expect(f.connections()).toBe(2);
    expect(f.count("game_time_acquire")).toBe(2);
  } finally { f.stop(); }
});

test("a competing host change or expiry is never mistaken for a successful client release", async () => {
  for (const lastEnd of ["takenOver", "expired", "inputExpired", "reset"]) {
    const f = fixture();
    try {
      await f.acquire();
      f.state.status = { ...ended, lastEnd, restored: lastEnd !== "takenOver", sessionEpoch: lastEnd === "reset" ? 8 : 7 };
      expect(await f.call("game_time_release", control, true)).toMatchObject({
        code: "stale_session", outcome: "not_sent", status: { lastEnd },
        timeRestoration: lastEnd === "takenOver" ? "takenOver" : lastEnd === "reset" ? "unconfirmed" : "confirmed",
        inputCleanup: lastEnd === "reset" ? "unconfirmed" : "confirmed",
      });
      expect(f.count("game_time_release")).toBe(0);
      expect(f.count("release_all_game_inputs")).toBe(0);
    } finally { f.stop(); }
  }
}, 10000);

test("EOF during an unacknowledged step abandons the owner within a bounded time", async () => {
  const f = fixture();
  try {
    await f.acquire();
    f.state.hook = r => r.type === "game_time_step";
    const pending = f.call("game_time_step", { ...ten, timeoutMs: 60000 }, true);
    await until(() => f.count("game_time_step") === 1);
    const started = performance.now();
    const shutdown = f.end();
    expect(await pending).toMatchObject({ code: "cancelled", stage: "awaiting_receipt", requestSent: true });
    expect(await shutdown).toContain("input cleanup=unconfirmed, time restoration=unconfirmed");
    expect(performance.now() - started).toBeLessThan(3000);
    expect(f.count("game_time_step")).toBe(1);
    expect(f.count("game_time_release")).toBe(0);
  } finally { f.stop(); }
});
