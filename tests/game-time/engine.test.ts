import { expect, test } from "bun:test";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { resolve } from "node:path";
import { startMcp } from "../../packages/mcp/test/mcp-process";

const player = process.env.GUA_GAME_TIME_GODOT_PLAYER;
const executable = player || process.env.GODOT_EXECUTABLE;
const project = resolve(import.meta.dir, "../../examples/godot-gdscript");
const cli = resolve(import.meta.dir, "../../packages/mcp/dist/cli.js");

async function until<T>(read: () => Promise<T>, ready: (value: T) => boolean) {
  const deadline = performance.now() + 8000;
  let last: T;
  do {
    last = await read();
    if (ready(last)) return last;
    await Bun.sleep(25);
  } while (performance.now() < deadline);
  throw new Error("Timed out waiting for Godot: " + JSON.stringify(last));
}

async function withGame(fixture: boolean, profile: string, run: (url: string) => Promise<void>, script?: string) {
  const reservation = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response() });
  const port = String(reservation.port);
  reservation.stop(true);
  const url = "ws://127.0.0.1:" + port;
  const host = spawn(executable!, ["--headless", "--disable-crash-handler", "--max-fps", "60",
    "--quit-after", "2400", ...(player ? [] : ["--path", project]), ...(script ? ["--script", script] : [])], {
    windowsHide: true, env: { ...process.env, GUA_BRIDGE_PORT: port, GUA_OBSERVATION_PROFILE: profile,
      GUA_GAME_TIME_FIXTURE: fixture ? "1" : "0" }, stdio: ["ignore", "pipe", "pipe"],
  });
  const closed = once(host, "close");
  let output = "";
  for (const stream of [host.stdout, host.stderr]) stream.on("data", data => { output += data; });
  try {
    await until(async () => {
      if (host.exitCode !== null) throw new Error(output);
      return output;
    }, text => text.includes("Gua Inspector bridge listening on " + url));
    await run(url);
  } finally { if (host.exitCode === null) host.kill(); await closed; }
}

test.skipIf(!executable)("bundled MCP: Godot distinguishes unbound Debug and Player without enabling time control", async () => {
  for (const profile of ["debug", "player"]) {
    await withGame(false, profile, async url => {
      const client = startMcp(url, cli);
      try {
        const failure = await client.call("get_game_time", {}, true);
        expect(failure.code).toBe(profile === "debug" ? "not_registered" : "permission_denied");
        expect((await client.call("get_ui_tree")).nodes.length).toBeGreaterThan(0);
      } finally { client.kill(); }
    });
  }
}, 30000);

test.skipIf(!executable || !!player)("game takeover keeps the game's settings and releases its former owner's held input", async () => {
  await withGame(true, "debug", async url => {
    const owner = startMcp(url, cli), observer = startMcp(url, cli);
    try {
      const initial = await owner.call("get_game_time");
      const { controlId } = await owner.call("game_time_acquire", { expectedSessionEpoch: initial.sessionEpoch, leaseMs: 10000 });
      await owner.call("set_game_input_action", { actionId: "right", value: true });
      const buttons = (await owner.call("get_ui_tree")).nodes.filter((n: any) => n.text === "Settings");
      expect(buttons).toHaveLength(1);
      await owner.call("click_node", { nodeId: buttons[0].id });
      const end = await until(() => observer.call("get_game_time"), s => s.lastEnd === "takenOver" && s.cleanup === "confirmed");
      expect(end).toMatchObject({ controlId, owned: false, controlled: false, restored: false, paused: true, scale: 0.35 });
      expect(await owner.call("game_time_release", { controlId }, true)).toMatchObject({
        code: "stale_session", requestSent: false, inputCleanup: "confirmed", timeRestoration: "takenOver",
      });
      expect(await observer.call("get_game_time")).toMatchObject({ lastEnd: "takenOver", scale: 0.35, restored: false });
    } finally { owner.kill(); observer.kill(); }
  }, resolve(import.meta.dir, "takeover.gd"));
}, 20000);

test.skipIf(!executable)("a fresh observation permits acquisition after input expiry before or during control", async () => {
  await withGame(true, "debug", async url => {
    const client = startMcp(url, cli), observer = startMcp(url, cli);
    try {
      const { call } = client;
      const hold = { actionId: "right", value: true, leaseMs: 400 };
      const acquire = async (expectError = false) => {
        const state = await call("get_game_time");
        return call("game_time_acquire", { expectedSessionEpoch: state.sessionEpoch, leaseMs: 10000 }, expectError);
      };
      await call("set_game_input_action", hold);
      await until(() => call("get_game_input_state"), s => s.held.length === 0);
      expect(await acquire(true)).toMatchObject({ code: "invalid_state", outcome: "rejected" });
      const first = await acquire();
      expect(first.owned).toBeTrue();
      await call("set_game_input_action", hold);
      await until(() => observer.call("get_game_time"), s => s.lastEnd === "inputExpired" && s.cleanup === "confirmed");
      const next = await acquire();
      expect(next.owned).toBeTrue();
      expect(next.controlId).toBeGreaterThan(first.controlId);
      expect(await call("game_time_release", { controlId: next.controlId })).toMatchObject({ cleanup: "confirmed", restored: true });
    } finally { client.kill(); observer.kill(); }
  });
}, 25000);

test.skipIf(!executable)("bundled MCP: fixed ticks drive the Godot object, input and clock have separate lifetimes", async () => {
  await withGame(true, "debug", async url => {
    const owner = startMcp(url, cli), observer = startMcp(url, cli);
    const call = owner.call;
    try {
      const initial = await call("get_game_time");
      expect(initial).toMatchObject({ gameLogic: true, timers: false, physics: false, paused: true, scale: 0.8,
        tick: 0, tickUs: 20000, gameTimeUs: 0, controlled: false, owned: false });
      const expectedSessionEpoch = initial.sessionEpoch;
      const acquire = async (leaseMs = 15000) => {
        await call("get_game_time");
        const status = await call("game_time_acquire", { expectedSessionEpoch, leaseMs });
        expect(status).toMatchObject({ controlled: true, owned: true, sessionEpoch: expectedSessionEpoch });
        return { controlId: status.controlId };
      };
      const position = async (x: number, frame: number) => {
        const tree = await call("get_ui_tree");
        expect(tree.sessionEpoch).toBe(expectedSessionEpoch);
        expect(tree.frameSequence).toBeGreaterThanOrEqual(frame);
        expect(tree.nodes.filter((n: any) => n.text?.startsWith("Position ")).map((n: any) => n.text)).toEqual(["Position " + x]);
        return tree.frameSequence;
      };
      const hold = { actionId: "right", value: true, leaseMs: 10000 };
      const control = await acquire();
      expect((await call("game_time_pause", control)).paused).toBeTrue();
      expect(await observer.call("get_game_time")).toMatchObject({ controlled: true, owned: false });
      expect((await observer.call("game_time_acquire", { expectedSessionEpoch, leaseMs: 5000 }, true)).code).toBe("busy");
      const frame = await position(0, 1);
      const applied = await call("set_game_input_action", hold);
      expect(applied.requestId).toBeGreaterThan(0);
      expect(applied.completion).toMatchObject({ requestId: applied.requestId, succeeded: true, errorCode: 0 });
      expect((await call("get_game_input_state")).held.map((h: any) => h.target)).toEqual(["right"]);
      expect((await observer.call("get_game_input_state")).held).toEqual([]);
      await Bun.sleep(180);
      await position(0, frame + 1);
      const moved = await call("game_time_step", { ...control, ticks: 10, timeoutMs: 3000 });
      expect(moved).toMatchObject({ ...control, stepState: "completed", requestedTicks: 10, advancedTicks: 10,
        paused: true, tick: 10, gameTimeUs: 200000 });
      expect(moved.stepId).toBeGreaterThan(0);
      expect(moved.publishedFrame).toBeGreaterThan(frame);
      const after = await position(10, moved.publishedFrame);
      await Bun.sleep(180);
      await position(10, after + 1);
      const released = await call("release_game_input_action", { actionId: "right" });
      expect(released.requestId).toBeGreaterThan(applied.requestId);
      expect(released.completion).toMatchObject({ requestId: released.requestId, succeeded: true, errorCode: 0 });
      expect((await call("get_game_input_state")).held).toEqual([]);
      const stationary = await call("game_time_step", { ...control, ticks: 2 });
      expect(stationary).toMatchObject({ tick: 12, advancedTicks: 2, gameTimeUs: 240000 });
      expect(stationary.stepId).toBeGreaterThan(moved.stepId);
      await position(10, stationary.publishedFrame);

      await call("clock_install", { initialTimeMs: 10, stepMs: 5 });
      const virtual = await call("clock_pause");
      await call("clock_run_for", { durationMs: 100, stepMs: 5 });
      expect((await call("get_clock")).nowMs).toBeCloseTo(virtual.nowMs + 100);
      expect((await call("get_game_time")).tick).toBe(12);
      expect((await call("clock_resume")).state).toBe("running");

      expect((await call("game_time_resume", control)).paused).toBeFalse();
      const slow = await call("game_time_slow", { ...control, scale: 0.5 });
      const started = performance.now();
      await Bun.sleep(1200);
      const normal = await call("game_time_normal", control);
      const rate = (normal.gameTimeUs - slow.gameTimeUs) / ((performance.now() - started) * 1000);
      expect(Math.abs(rate - 0.5)).toBeLessThan(0.1);
      expect(normal).toMatchObject({ scale: 1, paused: false });
      expect(await call("game_time_release", control)).toMatchObject({ restored: true, cleanup: "confirmed",
        paused: true, scale: 0.8, lastEnd: "released" });
      console.log(`Godot step ${moved.stepId}, 10 ticks, Position 10, ${moved.gameTimeUs} us, frame ${moved.publishedFrame}, rate ${rate.toFixed(3)}`);

      const recovered = async (lastEnd: string) => {
        const state = await until(() => observer.call("get_game_time"), s => s.lastEnd === lastEnd && s.cleanup === "confirmed");
        expect(state).toMatchObject({ controlled: false, restored: true, paused: true, scale: 0.8 });
      };
      const exclusive = await acquire();
      await observer.call("set_game_input_action", hold);
      await call("set_game_input_action", hold);
      expect(await call("game_time_release", exclusive)).toMatchObject({ restored: true, cleanup: "confirmed" });
      expect((await call("get_game_input_state")).held).toEqual([]);
      expect((await observer.call("get_game_input_state")).held.map((h: any) => h.target)).toEqual(["right"]);
      await observer.call("release_game_input_action", { actionId: "right" });

      const leased = await acquire();
      await call("set_game_input_action", { ...hold, leaseMs: 500 });
      await recovered("inputExpired");
      expect(await call("game_time_resume", leased, true)).toMatchObject({
        code: "stale_session", requestSent: false, inputCleanup: "confirmed", timeRestoration: "confirmed",
      });
      const short = await acquire(1000);
      await call("set_game_input_action", hold);
      await recovered("expired");
      expect((await call("game_time_step", { ...short, ticks: 1 }, true)).code).toBe("stale_session");
      await acquire();
      await call("set_game_input_action", hold);
      owner.child.kill("SIGKILL");
      await recovered("disconnected");

      const next = await observer.call("game_time_acquire", { expectedSessionEpoch, leaseMs: 10000 });
      const still = await observer.call("game_time_step", { controlId: next.controlId, ticks: 2 });
      const tree = await observer.call("get_ui_tree");
      expect(tree.frameSequence).toBeGreaterThanOrEqual(still.publishedFrame);
      expect(tree.nodes.filter((n: any) => n.text === "Position 10")).toHaveLength(1);
      await observer.call("set_game_input_action", hold);
      expect(await observer.end()).toContain("cleanup=confirmed, restored=true");
      const verifier = startMcp(url, cli);
      try {
        expect(await verifier.call("get_game_time")).toMatchObject({ lastEnd: "released", cleanup: "confirmed",
          restored: true, controlled: false, paused: true, scale: 0.8 });
      } finally { verifier.kill(); }
    } finally { owner.kill(); observer.kill(); }
  });
}, 35000);
