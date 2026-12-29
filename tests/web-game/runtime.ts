// Real linked WASM and packaged JS. Only the browser tool registry is fake here.
// Run after scripts/build-web-game.ts for each mode. See bindings/web/README.md.
import assert from "node:assert/strict";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { readFile, readdir, mkdtemp, copyFile } from "node:fs/promises";
import { buildGame } from "../../scripts/build-web-game";
import type { CreateWebGame, GameHost, UiBinding, WebMode, WorldBinding } from "../../bindings/web";

const root = resolve(process.argv[2]);
const button: UiBinding = {
  lifetime: 1, id: "go", label: "進む", role: "button", actions: ["click"], visible: true, enabled: true,
};
const ship: WorldBinding = {
  id: "probe", label: "探査艇", kind: "ship", space: "world3d", position: { x: 1, y: 2, z: 3 },
  active: true, visibleToPlayer: true, state: { level: 2, awake: false, count: 0, name: "星", note: null }, tags: ["ship"],
};
const nodes: UiBinding[] = [
  button, { ...button, id: "test", agentExposure: "private" }, { ...button, id: "locked", playerActions: [] },
];
const input = { id: "thrust", description: "Thrust", valueType: "button", holdable: true, active: true,
  risk: "safe", requiresConfirmation: false, tags: ["movement"] } as const;

type Tool = { name: string; execute(args: Record<string, unknown>, options?: { signal: AbortSignal }): Promise<any> };
const tools = new Map<string, Tool>();
const document = { modelContext: { registerTool(tool: Tool, { signal }: { signal: AbortSignal }) {
  assert(!signal.aborted && !tools.has(tool.name));
  tools.set(tool.name, tool);
  signal.addEventListener("abort", () => tools.delete(tool.name), { once: true });
} } };
Object.defineProperty(globalThis, "document", { value: document });

function fail(result: any, code: string) {
  assert.equal(result.isError, true);
  assert.equal(result.content.length, 1);
  const error = JSON.parse(result.content[0].text).error;
  assert.equal(error.code, code);
  return error;
}
const call = (tool: string, args = {}, signal?: AbortSignal) => tools.get(tool)!.execute(args, signal ? { signal } : undefined);
const flush = () => Bun.sleep(0);
const hold = () => call("set_game_input_action", { actionId: "thrust", value: true, leaseMs: 1000 });

for (const mode of ["off", "player", "testing"] as WebMode[]) {
  const dir = join(root, mode), player = mode === "player", testing = mode === "testing";
  assert.deepEqual((await readdir(dir)).sort(), ["game.js", "gua.js", "gua.wasm", "index.html"]);
  const wasm = await Bun.file(join(dir, "gua.wasm")).bytes();
  const sdk = await (await import(pathToFileURL(join(dir, "gua.js")).href)).default(wasm);
  assert.equal(sdk.mode, mode);
  const create: CreateWebGame = sdk.create;
  const received: number[] = [];
  let held = false, releases = 0, inputCalls = 0, rejectLeaseRelease = false, sensitiveApplied = false;
  const host: GameHost = {
    onAction(request) {
      received.push(request.requestId);
      if (request.action === "set_value") {
        return sensitiveApplied = request.sensitive === true && request.value === "test-marker";
      }
      return request.nodeId === "go";
    },
    input: {
      context: "level", allowPlayer: true,
      actions: [{ ...input, tags: ["movement"] }, { ...input, tags: [], id: "warp", agentExposure: "private" },
        { ...input, id: "jump", tags: [], requiresConfirmation: true }],
      apply(request) {
        ++inputCalls;
        if (request.operation === "release" && rejectLeaseRelease) return false;
        if (request.actionId === "jump") return true;
        held = request.operation === "set" && request.value === true;
        return request.operation !== "press";
      },
      releaseAll() { ++releases; held = false; },
    },
  };
  const game = create(host);
  game.publishUi("level", nodes);
  game.publishWorld("level", [ship, { ...ship, id: "station", position: { x: 1, y: 2, z: 7 } },
    { ...ship, id: "secret", agentExposure: "private" }]);
  const ui = game.getUiTree(), world = game.getWorldObjectTree();
  assert.equal(ui.frameSequence, 1);
  assert.deepEqual(ui.nodes.map(n => n.id), player ? ["go", "locked"] : ["go", "test", "locked"]);
  assert.deepEqual(ui.nodes.at(-1)!.actions, player ? [] : ["click"]);
  assert.equal(world.objects.length, player ? 2 : 3);
  assert.equal(game.findWorldObjects({ id: "secret" }).matches.length, player ? 0 : 1);
  const near = game.findWorldObjects({ near: { relativeToObjectId: "probe", maxDistance: 4 },
    tag: "ship", state: { key: "awake", value: false }, id: "station", limit: 1 });
  assert.equal(near.valid, true);
  assert.deepEqual(near.matches.map(m => m.id), ["station"]);
  assert.deepEqual(near.spatial?.distances, [{ objectId: "station", distance: 4 }]);
  assert.throws(() => game.publishWorld("bad", [ship, ship]), /Rejected World frame/);
  for (const invalid of [{ position: null }, { state: [1, 2] }, { tags: "abc" }, { position: { x: 1, y: 2 } }]) {
    assert.throws(() => game.publishWorld("bad", [{ ...ship, ...invalid } as unknown as WorldBinding]), TypeError);
    assert.deepEqual(game.getWorldObjectTree(), world);
  }
  for (const bad of [{ state: { key: "awake" } }, { state: { value: true } }, { near: { maxDistance: 2 } },
    { near: { relativeToObjectId: "probe" } }, { state: { key: "level", value: 2 ** 53 } },
    { directChild: true }, { active: 1 }, { limit: 1 }]) {
    assert.throws(() => game.findWorldObjects(bad as Parameters<typeof game.findWorldObjects>[0]), TypeError);
  }
  for (const [key, value] of [["awake", false], ["count", 0], ["note", null]] as const) {
    const result = game.findWorldObjects({ id: "probe", state: { key, value } });
    assert(result.valid && result.matches.length === 1 && result.matches[0]!.id === "probe");
  }
  assert.throws(() => game.publishUi("bad", [button, button]), /Rejected UI frame/);
  assert.throws(() => game.publishUi("bad", [{ ...button, id: "go\0hidden" }]), /Rejected UI frame/);
  assert.deepEqual(game.getUiTree(), ui);
  assert.deepEqual(game.getWorldObjectTree(), world);
  game.publishWorld("recovered", [ship]);
  const recovered = game.getWorldObjectTree();
  assert.equal(recovered.scene, "recovered");
  assert.equal(recovered.frameSequence, world.frameSequence + 1);
  assert.deepEqual(recovered.objects.map(object => object.id), ["probe"]);
  const queued = game.click("go");
  assert.deepEqual(received, []);
  game.pump();
  assert.equal(received.length, 1);
  const first = await queued;
  assert(first.succeeded && first.requestId > 0 && first.requestId === received[0] && first.frameSequence === 1);
  const stale = game.click("go");
  game.publishUi("level", [{ ...button, lifetime: 2 }]);
  game.pump();
  const denied = await stale;
  assert(!denied.succeeded && denied.error === -2 && denied.requestId > first.requestId);
  assert.equal(received.length, 1);
  const abort = new AbortController();
  const cancelled = game.click("go", { signal: abort.signal });
  abort.abort();
  await assert.rejects(cancelled, { code: "aborted" });
  await assert.rejects(game.click("go", { timeoutMs: 0 }), { code: "timeout" });
  game.pump();
  assert.equal(received.length, 1);
  if (player) {
    game.publishUi("level", nodes);
    await assert.rejects(game.click("test"), /rejected request \(-2\)/);
    await assert.rejects(game.click("locked"), /rejected request \(-5\)/);
    const revoke = game.click("go");
    game.publishUi("level", [{ ...button, playerActions: [] }]);
    game.pump();
    const result = await revoke;
    assert(!result.succeeded && result.error === -5);
    assert.equal(received.length, 1);
  }
  game.publishUi("level", nodes);

  // Exercise the native boundary independently of registration and JS validation.
  const glue = resolve("build/web-game", mode, "bindings/web/gua-web-game.mjs");
  const nativeModule = await (await import(pathToFileURL(glue).href)).default({ wasmBinary: wasm });
  assert.equal(nativeModule.buildInfo(), sdk.build);
  const raw = new nativeModule.Game();
  if (mode === "off") {
    assert.equal("registerWebMcp" in game, false);
    assert.equal(typeof raw.open, "undefined");
    assert.doesNotMatch(await readFile(join(dir, "gua.js"), "utf8"), /registerTool|registerWebMcp|modelContext|find_world_objects/);
    assert.doesNotMatch(await readFile(join(dir, "game.js"), "utf8"), /registerWebMcp|modelContext/);
  } else {
    assert.equal(raw.open(!testing), 0);
    const generation = raw.open(testing);
    assert(generation > 0);
    assert.equal(raw.hasInput(generation), false);
    assert.equal(raw.enqueueInput(generation, { type: "press_game_input_action", actionId: "thrust" }, "null"), -4);
    raw.close(generation);
    const next = raw.open(testing);
    assert(next > generation);
    assert.equal(raw.ui(generation), "");
    assert.equal(raw.enqueue(generation, 1, { nodeId: "go" }), -8);
    raw.close(next);

    if (player) {
      const denied = create({ ...host, input: { ...host.input!, allowPlayer: undefined } });
      const uiOnly = await denied.registerWebMcp!();
      assert(uiOnly.supported && uiOnly.registeredTools.includes("get_ui_tree"));
      assert(!uiOnly.registeredTools.some(tool => tool.includes("game_input")));
      denied.dispose();
      assert.equal(tools.size, 0);
    }
    const grant = new AbortController();
    const options = testing ? { testing: grant.signal } : {};
    await assert.rejects(game.registerWebMcp!(testing ? {} : { testing: grant.signal }), { code: "engine_unsupported" });
    assert.equal(tools.size, 0);
    const reg = await game.registerWebMcp!({ ...options, defaultTimeoutMs: 300 });
    assert.equal(reg.supported, true);
    assert.equal(reg.registeredTools.length, 19);
    assert.deepEqual([...tools.keys()], reg.registeredTools);
    fail(await call("get_ui_tree", { profile: "debug" }), "invalid_request");
    const query = await call("find_game_input_actions", { tags: ["movement"] });
    assert.equal(query.count, 1);
    assert.deepEqual(query.actions.map((a: any) => a.id), ["thrust"]);
    const map = await call("get_game_input_actions");
    assert.deepEqual(map.actions.map((a: any) => a.id), player ? ["thrust", "jump"] : ["thrust", "warp", "jump"]);
    if (player) {
      fail(await call("click_node", { nodeId: "test" }), "node_not_found");
      fail(await call("press_game_input_action", { actionId: "warp" }), "invalid_request");
    } else {
      const failure = call("click_node", { nodeId: "test" });
      await flush();
      game.pump();
      const error = fail(await failure, "action_failed");
      assert.equal(received.length, 2);
      assert.equal(error.details.requestId, received[1]);
    }

    const pin: UiBinding = { ...button, id: "pin", role: "textbox", actions: ["set_value"] };
    game.publishUi("level", [...nodes, pin]);
    const secret = call("set_value", { nodeId: "pin", value: "test-marker", sensitive: true });
    await flush();
    game.pump();
    const completion = await secret;
    assert(sensitiveApplied && completion.succeeded && completion.requestId === received.at(-1));
    assert.doesNotMatch(JSON.stringify(completion), /test-marker/);
    const echoed = { ...pin, label: "PIN test-marker", text: "test-marker", value: "test-marker" };
    game.publishUi("level", [...nodes, echoed]);
    function assertRedacted(tree: ReturnType<typeof game.getUiTree>) {
      const match = tree.nodes.filter(n => n.id === "pin");
      assert.equal(match.length, 1);
      assert(!("text" in match[0]!) && !("value" in match[0]!));
      assert.doesNotMatch(JSON.stringify(tree), /test-marker/);
    }
    assertRedacted(game.getUiTree());
    assertRedacted(await call("get_ui_tree"));
    game.publishUi("level", nodes);
    fail(await call("press_game_input_action", { actionId: "jump" }), "invalid_request");
    assert.equal(inputCalls, 0);
    const rejected = call("press_game_input_action", { actionId: "thrust" });
    await flush();
    game.pump();
    const error = fail(await rejected, "action_failed");
    assert(error.details.requestId > 0);
    assert.equal(inputCalls, 1);
    async function applyHold() {
      const pending = hold();
      await flush();
      game.pump();
      const result = await pending;
      assert(result.completed && result.succeeded && result.requestId > error.details.requestId);
      assert.equal(held, true);
      const state = await call("get_game_input_state");
      assert.equal(state.held.length, 1);
      assert.equal(state.held[0].target, "thrust");
    }
    await applyHold();
    const cancelledCall = new AbortController();
    const pending = call("set_game_input_action", { actionId: "thrust", value: true }, cancelledCall.signal);
    await flush();
    cancelledCall.abort();
    fail(await pending, "aborted");
    assert(!held && releases === 1);
    game.pump();
    assert.equal(inputCalls, 2);
    assert.deepEqual((await call("get_game_input_state")).held, []);
    const confirmed = call("press_game_input_action", { actionId: "jump", confirmed: true });
    await flush();
    game.pump();
    assert((await confirmed).succeeded && Number(inputCalls) === 3);
    await applyHold();
    fail(await call("wait_for_node", { nodeId: "missing", timeoutMs: 5 }), "timeout");
    assert(!held && Number(releases) === 2);
    await applyHold();
    const oldTool = tools.get("get_ui_tree")!;
    const count = received.length;
    const action = call("click_node", { nodeId: "go" });
    await flush();
    if (testing) grant.abort(); else reg.unregister();
    fail(await action, "aborted");
    assert.equal(tools.size, 0);
    assert(!held && Number(releases) === 3);
    game.pump();
    assert.equal(received.length, count);
    const renewed = await game.registerWebMcp!(testing ? { testing: new AbortController().signal } : {});
    assert(renewed.supported);
    fail(await oldTool.execute({}), "aborted");
    reg.unregister();
    game.publishUi("level", [echoed]);
    assertRedacted(await call("get_ui_tree"));
    game.publishUi("level", [{ ...pin, lifetime: 2, text: "new", value: "new" }]);
    const replacement = await call("get_ui_tree");
    assert.equal(replacement.nodes.length, 1);
    assert.equal(replacement.nodes[0].text, "new");
    assert.equal(replacement.nodes[0].value, "new");
    for (rejectLeaseRelease of [false, true]) {
      const expired = call("set_game_input_action", { actionId: "thrust", value: true, leaseMs: 5 });
      await flush();
      game.pump();
      assert((await expired).succeeded && held);
      await Bun.sleep(10);
      game.pump();
      assert(!held);
      assert.deepEqual((await call("get_game_input_state")).held, []);
      assert.equal(Number(releases), rejectLeaseRelease ? 4 : 3);
    }
    await applyHold();
    game.dispose();
    assert(!held && Number(releases) === 5);
    assert.equal(tools.size, 0);

    // A cleanup callback may synchronously destroy the host outside pump().
    const final = create({ ...host, input: { ...host.input!, releaseAll() {
      held = false;
      final.dispose();
    } } });
    const last = await final.registerWebMcp!(testing ? { testing: new AbortController().signal } : {});
    assert(last.supported);
    const heldAtClose = hold();
    await flush();
    final.pump();
    assert((await heldAtClose).succeeded && held);
    last.unregister();
    assert(!held && tools.size === 0);
    assert.throws(() => final.pump(), { code: "aborted" });

    // Simulate a synchronous host that crosses the deadline without yielding
    // to a timer. A second queued command must never reach that host.
    const clock = Object.getOwnPropertyDescriptor(performance, "now");
    let now = 0, clicks = 0, applications = 0, cleanups = 0;
    Object.defineProperty(performance, "now", { configurable: true, value: () => now });
    try {
      const slow = create({
        onAction() { ++clicks; now += 1000; return true; },
        input: { ...host.input!,
          apply(request) { ++applications; held = request.operation === "set"; now += 1000; return true; },
          releaseAll() { ++cleanups; held = false; },
        },
      });
      slow.publishUi("level", [button]);
      const result = await slow.registerWebMcp!({ testing: testing ? new AbortController().signal : undefined,
        defaultTimeoutMs: 500 });
      assert(result.supported);
      const late = call("click_node", { nodeId: "go" });
      await flush();
      slow.pump();
      fail(await late, "timeout");
      assert.equal(clicks, 1);
      const first = hold();
      const second = call("press_game_input_action", { actionId: "thrust" });
      await flush();
      slow.pump();
      fail(await first, "timeout");
      fail(await second, "timeout");
      slow.pump();
      assert.equal(applications, 1);
      assert.equal(cleanups, 1);
      assert.equal(held, false);
      assert.deepEqual((await call("get_game_input_state")).held, []);
      slow.dispose();
      assert.equal(tools.size, 0);
    } finally {
      if (clock) Object.defineProperty(performance, "now", clock);
      else Reflect.deleteProperty(performance, "now");
    }
  }
  raw.delete();
  game.dispose();
  assert.throws(() => game.getUiTree(), { code: "aborted" });
  console.log(mode, "linked WASM + local API + simulated registry passed", { received, inputCalls, releases });
}

const old = await mkdtemp(join(root, "prior-testing-"));
for (const file of await readdir(join(root, "testing"))) await copyFile(join(root, "testing", file), join(old, file));
const entry = resolve("examples/web-game/game.ts");
const wasm = join(root, "testing", "gua.wasm");
await buildGame(old, entry, "off", true);
assert.deepEqual((await readdir(old)).sort(), ["game.js", "index.html"]);
assert.doesNotMatch(await readFile(join(old, "game.js"), "utf8"), /registerWebMcp|gua\.wasm|modelContext/);
await buildGame(old, entry, "off", true, false, wasm);
assert.deepEqual((await readdir(old)).sort(), ["game.js", "game.wasm", "index.html"]);
assert.deepEqual(await readFile(join(old, "game.wasm")), await readFile(wasm));
await buildGame(old, entry, "off", true);
assert.deepEqual((await readdir(old)).sort(), ["game.js", "index.html"]);
// A file added by the user after a JS-only export must never be deleted.
await copyFile(wasm, join(old, "game.wasm"));
await assert.rejects(buildGame(old, entry, "off", true), /Previous bootstrap disabled/);
assert.deepEqual(await readFile(join(old, "game.wasm")), await readFile(wasm));
assert.match(await readFile(join(old, "index.html"), "utf8"), /Build incomplete/);
const bad = await mkdtemp(join(root, "bad-mode-"));
await assert.rejects(buildGame(bad, entry, "off", true, false, entry), /Expected a valid game WASM/);
await assert.rejects(buildGame(bad, "", "debug"), /Choose off/);
await assert.rejects(buildGame(bad, "", "testing", true), /Only off/);
await assert.rejects(buildGame(resolve("build/web-game/player"), "", "off", true), /separate/);
assert.deepEqual(await readdir(bad), []);
console.log("SDK omission over prior Testing and invalid mode/cache rejection passed.");
