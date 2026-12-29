// Real Chrome, two independently linked WASM modules, no WebMCP polyfill.
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { waitForDefaultExecutionContext } from "../../scripts/godot-web-cdp";
import { clickGrant, evaluate, launch, type Client } from "./chrome";

const root = resolve(process.argv[2]);
const evidence: unknown[] = [];
const cases = ["off", "player", "testing", "unsupported", "swap-js", "swap-core", "swap-game"] as const;
type Scenario = typeof cases[number];
const reads = new Map<string, string[]>();
const server = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch(request) {
  const [, scenario, file] = new URL(request.url).pathname.split("/");
  if (!reads.has(scenario) || !["index.html", "game.js", "game.wasm", "gua.js", "gua.wasm"].includes(file)) {
    return new Response(null, { status: 404 });
  }
  reads.get(scenario)!.push(file);
  let dir = ["off", "testing"].includes(scenario) ? scenario : "player";
  if ((scenario === "swap-core" && file === "gua.wasm") || (scenario === "swap-js" && file === "gua.js")) {
    dir = "testing";
  }
  const path = scenario === "swap-game" && file === "game.wasm" ? "gua.wasm" : file;
  return new Response(Bun.file(join(root, dir, path)), { headers: { "Cache-Control": "no-store" } });
} });

// These functions execute inside the page.
async function observe(mode: Scenario) {
  const model = (document as any).modelContext;
  const text = (id: string) => document.getElementById(id)!.textContent;
  const errors: string[] = (window as any).failures;
  const deadline = performance.now() + 10_000;
  while (performance.now() < deadline) {
    if (mode === "swap-game" ? errors.length : text("mode") &&
        (!["player", "unsupported"].includes(mode) || text("status") !== "ローカル実行中")) break;
    await new Promise(resolve => setTimeout(resolve, 30));
  }
  if (mode === "testing") document.getElementById("grant")!.click();
  const before = text("progress");
  if (mode !== "player" && mode !== "testing") {
    document.getElementById("advance")!.click();
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  }
  const tools = model ? await model.getTools() : [];
  return { before, after: text("progress"), local: text("world"), status: text("status"), mode: text("mode"),
    registry: typeof model?.registerTool, tools: tools.map((t: any) => t.name), errors };
}

async function exercise() {
  const model = (document as any).modelContext;
  const deadline = performance.now() + 5000;
  let tools: { name: string }[];
  do {
    tools = await model.getTools();
    if (tools.length === 12) break;
    await new Promise(resolve => setTimeout(resolve, 30));
  } while (performance.now() < deadline);
  async function call(name: string, args = {}) {
    const tool = tools.find((t: any) => t.name === name);
    if (!tool) throw new Error("Missing tool " + name);
    const result = await model.executeTool(tool, args);
    return typeof result === "string" ? JSON.parse(result) : result;
  }
  const ui = await call("get_ui_tree");
  const world = await call("get_world_object_tree");
  const route = await call("find_world_objects", { id: "route" });
  const reset = await call("click_node", { nodeId: "reset" });
  const click = await call("click_node", { nodeId: "advance" });
  const ship = await call("wait_for_world_object", { id: "ship", stateKey: "step", stateValue: 1, timeoutMs: 2500 });
  const after = await call("get_ui_tree");
  return { tools: tools.map((t: any) => t.name), ui, world, route, reset, click, ship, after,
    screen: document.getElementById("progress")!.textContent };
}

async function verify(client: Client, scenario: Scenario) {
  const files: string[] = [];
  reads.set(scenario, files);
  const url = "http://127.0.0.1:" + server.port + "/" + scenario + "/index.html?mode=testing&profile=debug";
  await client.send("Page.navigate", { url });
  await waitForDefaultExecutionContext(client, 10000, url);
  const start = await evaluate(client, "(" + observe.toString() + ")('" + scenario + "')");
  console.log("Swift browser", scenario, start);
  assert.equal(start.registry, scenario === "unsupported" ? "undefined" : "function");
  const expected = ["index.html", "game.js", "game.wasm"];
  if (scenario !== "swap-game") expected.push("gua.js", "gua.wasm");
  assert.deepEqual([...files].sort(), expected.sort());
  if (scenario !== "player") assert.deepEqual(start.tools, []);
  if (scenario.startsWith("swap-")) {
    const asset = scenario === "swap-game" ? "game.wasm" : scenario === "swap-core" ? "gua.wasm" : "gua.js";
    assert.deepEqual(start.errors, ["Gua integrity mismatch: " + asset]);
    assert.equal(start.mode, scenario === "swap-game" ? "" : "GAME ONLY");
    assert.equal(start.after, scenario === "swap-game" ? "" : "1 / 3");
    assert.equal(start.local, "");
  } else {
    assert.deepEqual(start.errors, []);
    assert.equal(start.before, "0 / 3");
    assert.equal(start.mode, scenario === "unsupported" ? "PLAYER" : scenario.toUpperCase());
    if (scenario === "off" || scenario === "unsupported") {
      assert.equal(start.after, "1 / 3");
      assert.equal(start.local, (scenario === "off" ? 3 : 2) + " UI · ship X=40");
      if (scenario === "unsupported") assert.equal(start.status, "WebMCP 未対応");
    } else {
      const testing = scenario === "testing";
      if (testing) await clickGrant(client);
      const result = await evaluate(client, "(" + exercise.toString() + ")()");
      assert.equal(result.tools.length, 12);
      assert(!result.tools.some((name: string) => /input|clock|screenshot|spatial/.test(name)));
      assert.deepEqual(result.ui.nodes.map((n: any) => n.id),
        testing ? ["advance", "reset", "progress"] : ["advance", "progress"]);
      assert.deepEqual(result.world.objects.map((o: any) => o.id), testing ? ["ship", "route"] : ["ship"]);
      assert.equal(result.world.objects[0].position.x, 0);
      assert(result.route.valid && result.route.matches.length === Number(testing));
      if (testing) assert(result.reset.requestId === 1 && result.reset.succeeded && result.reset.nodeId === "reset");
      else assert.equal(JSON.parse(result.reset.content[0].text).error.code, "node_not_found");
      assert(result.click.requestId === (testing ? 2 : 1) && result.click.succeeded && result.click.nodeId === "advance");
      assert(result.ship.id === "ship" && result.ship.position.x === 40 && result.ship.state.step === 1);
      assert(result.after.frameSequence > result.click.frameSequence && result.after.revision > result.ui.revision);
      assert.equal(result.after.nodes.at(-1).text, "1 / 3");
      assert.equal(result.screen, "1 / 3");
      if (testing) await clickGrant(client);
      else await evaluate(client, "dispatchEvent(new PageTransitionEvent('pagehide', {persisted: true}))");
      assert.deepEqual(await evaluate(client, "document.modelContext.getTools()"), []);
      evidence.push({ scenario, result });
    }
  }
  evidence.push({ scenario, start, files });
}

try {
  for (const name of ["game.js", "gua.js"]) {
    assert.doesNotMatch(await readFile(join(root, "off", name), "utf8"), /registerWebMcp|modelContext/);
  }
  for (const enabled of [true, false]) {
    await launch(root, evidence, enabled, async client => {
      await client.send("Page.addScriptToEvaluateOnNewDocument", { source: `
        window.failures = [];
        addEventListener("error", e => failures.push(e.error?.message || e.message));
        addEventListener("unhandledrejection", e => failures.push(e.reason.message));
        const log = console.error;
        console.error = (...args) => { failures.push(args[1]?.message || args[0]); log(...args); };
      ` });
      for (const scenario of cases) if (enabled !== (scenario === "unsupported")) await verify(client, scenario);
    });
  }
  await writeFile(join(root, "swift-browser-results.json"), JSON.stringify(evidence, null, 2));
} finally { server.stop(true); }
