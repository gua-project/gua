// Chrome's own document.modelContext only. Never install a mock or polyfill here.
import assert from "node:assert/strict";
import { copyFile, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { join, resolve, sep } from "node:path";
import { createHash } from "node:crypto";
import { createCdpClient, waitForDefaultExecutionContext } from "../../scripts/godot-web-cdp";
import { buildGame } from "../../scripts/build-web-game";
import type { WebMode } from "../../bindings/web";

const root = resolve(process.argv[2]);
const executable = Bun.env.CHROME_EXECUTABLE ?? Bun.which("google-chrome") ?? Bun.which("chromium")
  ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const evidence: unknown[] = [];
const attacks = ["wasm", "player-wasm", "js", "manifest", "unavailable", "blocked", "blob", "stale"] as const;
type Scenario = WebMode | "none" | "unsupported" | typeof attacks[number];

const sdkReads = new Map<string, { js: number; wasm: number; manifest: number }>();
const testing = async (file: string) => Bun.file(join(root, "testing", file)).bytes();
// Try a real downgrade with an unexpected leftover. The previous Testing
// bootstrap must stay disabled even if someone serves the failed export.
const stale = await mkdtemp(join(root, "stale-testing-"));
for (const file of await readdir(join(root, "testing"))) await copyFile(join(root, "testing", file), join(stale, file));
await copyFile(join(stale, "gua.wasm"), join(stale, "stale-testing.wasm"));
await assert.rejects(buildGame(stale, resolve("examples/web-game/game.ts")), /Unexpected files/);
assert.doesNotMatch(await readFile(join(stale, "index.html"), "utf8"), /<script/);
assert.doesNotMatch(await readFile(join(stale, "game.js"), "utf8"), /registerWebMcp|import/);
assert.deepEqual((await readdir(stale)).sort(), ["game.js", "index.html", "stale-testing.wasm"]);
assert.deepEqual(await Bun.file(join(stale, "stale-testing.wasm")).bytes(), await testing("gua.wasm"));
const hash = (bytes: Uint8Array) => createHash("sha256").update(bytes).digest("hex");
const manifest = {
  mode: "testing", files: await Promise.all(["gua.wasm", "gua.js"].map(async path =>
    ({ path, sha256: hash(await testing(path)) }))),
};
const server = Bun.serve({ hostname: "127.0.0.1", port: 0, async fetch(request) {
  const [, scenario, file] = new URL(request.url).pathname.split("/");
  const reads = sdkReads.get(scenario);
  if (!reads || !["index.html", "game.js", "gua.js", "gua.wasm", "stale-testing.wasm", "gua-build-manifest.json"].includes(file)) {
    return new Response(null, { status: 404 });
  }
  const headers = new Headers({ "Cache-Control": "no-store" });
  if (scenario === "blocked") headers.set("Content-Security-Policy", "script-src 'none'");
  if (scenario === "blob") headers.set("Content-Security-Policy", "script-src 'self' 'wasm-unsafe-eval'");
  let dir = scenario === "wasm" ? "off" :
    ["player-wasm", "js", "manifest", "unavailable", "blocked", "blob", "unsupported"].includes(scenario) ? "player" : scenario;
  if (file === "gua-build-manifest.json") {
    reads.manifest++;
    return Response.json(manifest);
  }
  if (file === "gua.wasm" || file === "gua.js") {
    const kind = file === "gua.js" ? "js" : "wasm";
    // A second read would get different bytes even in the positive cases.
    if (++reads[kind] > 1 || scenario === kind || scenario === "player-" + kind || scenario === "manifest") dir = "testing";
    headers.set("Content-Type", kind === "js" ? "text/javascript" : "application/wasm");
  }
  const body = Bun.file(join(scenario === "stale" ? stale : join(root, dir), file));
  return await body.exists() ? new Response(body, { headers }) : new Response(null, { status: 404 });
} });

type Client = ReturnType<typeof createCdpClient>;
async function launch(enabled: boolean, run: (client: Client) => Promise<void>) {
  const profile = await mkdtemp(join(root, "chrome-"));
  const feature = enabled ? "--enable" : "--disable";
  const browser = Bun.spawn([executable, "--headless=new", "--no-first-run", "--disable-background-networking",
    "--disable-component-update", "--disable-dev-shm-usage", "--remote-debugging-address=127.0.0.1",
    "--remote-debugging-port=0", "--user-data-dir=" + profile, feature + "-features=WebMCPTesting",
    feature + "-blink-features=WebMCP,WebMCPTesting", "about:blank"], { stdout: "ignore", stderr: "ignore" });
  let client: Client | undefined;
  try {
    const deadline = performance.now() + 20_000;
    while (!client && performance.now() < deadline && browser.exitCode === null) {
      try {
        const port = Number((await Bun.file(join(profile, "DevToolsActivePort")).text()).split("\n")[0]);
        const targets = await (await fetch("http://127.0.0.1:" + port + "/json/list",
          { signal: AbortSignal.timeout(2000) })).json() as { type: string; url: string; webSocketDebuggerUrl: string }[];
        const tab = targets.find(t => t.type === "page" && t.url === "about:blank");
        if (tab) client = createCdpClient(tab.webSocketDebuggerUrl);
      } catch { /* DevToolsActivePort can precede the tab. */ }
      if (!client) await Bun.sleep(50);
    }
    assert(client, "Chrome did not start in the isolated profile.");
    await client.open();
    await client.send("Page.enable");
    await client.send("Runtime.enable");
    const { product } = await client.send("Browser.getVersion") as { product: string };
    evidence.push({ product, enabled });
    await run(client);
  } finally {
    try { await client?.send("Browser.close", {}, 2000); } catch {}
    client?.close();
    await Promise.race([browser.exited, Bun.sleep(3000)]);
    if (browser.exitCode === null) browser.kill();
    await browser.exited;
    assert(profile.startsWith(root + sep));
    await rm(profile, { recursive: true, force: true, maxRetries: 3 });
  }
}

async function evaluate(client: Client, expression: string) {
  const reply = await client.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }, 15000) as any;
  if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
  return reply.result.value;
}

async function clickGrant(client: Client) {
  const position = await evaluate(client, `(async () => {
    const button = document.getElementById("grant");
    button.scrollIntoView({ block: "center" });
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const r = button.getBoundingClientRect();
    const x = r.x + r.width / 2, y = r.y + r.height / 2;
    if (button.disabled || document.elementFromPoint(x, y) !== button) throw Error("Grant is not clickable.");
    return { x, y };
  })()`);
  for (const type of ["mousePressed", "mouseReleased"]) {
    await client.send("Input.dispatchMouseEvent", { type, ...position, button: "left", clickCount: 1 });
  }
}

// Functions in this section run in the page, without closures.
async function observe(scenario: Scenario) {
  const doc = document as any;
  const text = (id: string) => document.getElementById(id)!.textContent;
  if (scenario === "stale") {
    if (document.readyState !== "complete") await new Promise(resolve => addEventListener("load", resolve, { once: true }));
    return { mode: "", disabled: document.body.innerText.trim(), registry: typeof doc.modelContext?.registerTool,
      tools: await doc.modelContext.getTools(), sdkImports: (globalThis as any).sdkImports };
  }
  if (scenario !== "blocked") {
    const deadline = performance.now() + 6000;
    while ((!text("mode") || (scenario === "player" && text("status") === "ローカル実行中")) && performance.now() < deadline) {
      await new Promise(resolve => setTimeout(resolve, 20));
    }
  }
  const model = doc.modelContext;
  if (scenario === "testing") {
    // Calling the page button programmatically must not grant a session.
    document.getElementById("grant")!.click();
    await new Promise(resolve => requestAnimationFrame(resolve));
  }
  const tools = model ? await model.getTools() : [];
  const before = text("progress");
  if (!["player", "testing", "blocked"].includes(scenario)) {
    document.getElementById("advance")!.click();
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  }
  return { mode: text("mode"), status: text("status"), before, after: text("progress"), local: text("world"),
    registry: typeof model?.registerTool, tools: tools.map((tool: any) => tool.name),
    sdkImports: (globalThis as any).sdkImports, mismatch: (globalThis as any).mismatch };
}

async function exercise(mode: "testing" | "player", phase: "run" | "revoked" | "renewed") {
  const model = (document as any).modelContext;
  const deadline = performance.now() + 5000;
  let tools;
  do {
    tools = await model.getTools();
    if (tools.length === (phase === "revoked" ? 0 : 19)) break;
    await new Promise(resolve => setTimeout(resolve, 25));
  } while (performance.now() < deadline);
  if (phase === "revoked") return { count: tools.length };
  const call = async (name: string, args = {}) => {
    const tool = tools.find((item: any) => item.name === name);
    if (!tool) throw new Error("Missing WebMCP tool: " + name + " " + document.getElementById("status")!.textContent);
    const result = await model.executeTool(tool, args);
    return typeof result === "string" ? JSON.parse(result) : result;
  };
  if (phase === "renewed") {
    const state = await call("get_game_input_state");
    const ship = await call("wait_for_world_object", { id: "probe", stateKey: "thrust", stateValue: false, timeoutMs: 1500 });
    return { count: tools.length, state, ship };
  }
  const ui = await call("get_ui_tree");
  const world = await call("get_world_object_tree");
  const secret = await call("find_world_objects", { id: "route" });
  let override;
  try { override = await call("get_ui_tree", { profile: "debug" }); }
  catch (error) { override = { rejected: String(error) }; }
  const reset = await call("click_node", { nodeId: "reset" });
  const step = await call("click_node", { nodeId: "advance" });
  const moved = await call("wait_for_world_object", { id: "probe", stateKey: "step", stateValue: 1, timeoutMs: 2000 });
  const after = await call("get_ui_tree");
  const input = await call("set_game_input_action", { actionId: "thrust", value: true });
  const held = await call("get_game_input_state");
  if (mode === "player") await call("release_all_game_inputs");
  return { names: tools.map((tool: any) => tool.name), ui, world, secret, override, reset, step, moved, after, input, held };
}

async function verify(client: Client, scenario: Scenario) {
  const reads = { js: 0, wasm: 0, manifest: 0 };
  sdkReads.set(scenario, reads);
  const url = "http://127.0.0.1:" + server.port + "/" + scenario + "/index.html?mode=testing&profile=debug&testing=true";
  const attack = (attacks as readonly string[]).includes(scenario);
  let probe: { identifier: string } | undefined;
  if (attack) {
    // Record the failing stage without replacing the browser WebMCP implementation.
    probe = await client.send("Page.addScriptToEvaluateOnNewDocument", { source: `
      globalThis.sdkImports = 0;
      const create = URL.createObjectURL;
      URL.createObjectURL = function(blob) { ++globalThis.sdkImports; return create.call(URL, blob); };
      const report = console.error;
      console.error = (...args) => { globalThis.mismatch = args[1]?.message; report(...args); };
      ${scenario === "unavailable" ? 'Object.defineProperty(globalThis,"crypto",{value:undefined});' : ""}
    ` }) as { identifier: string };
  }
  await client.send("Page.navigate", { url });
  await waitForDefaultExecutionContext(client, 10000, url);
  if (probe) await client.send("Page.removeScriptToEvaluateOnNewDocument", probe);
  const start = await evaluate(client, "(" + observe.toString() + ")(" + JSON.stringify(scenario) + ")");
  const hasSdk = !["none", "unavailable", "blocked", "stale"].includes(scenario);
  assert.deepEqual(reads, { js: Number(hasSdk), wasm: Number(hasSdk), manifest: 0 });
  assert.equal(start.registry, scenario === "unsupported" ? "undefined" : "function");
  if (scenario !== "player") assert.deepEqual(start.tools, []);
  if (attack) {
    assert.equal(start.sdkImports, scenario === "blob" ? 1 : 0);
    if (["wasm", "player-wasm", "js", "manifest"].includes(scenario)) {
      assert.match(start.mismatch, /^Gua integrity mismatch: gua\.(js|wasm)$/);
      if (scenario !== "manifest") assert.equal(start.mismatch, "Gua integrity mismatch: gua." + scenario.replace("player-", ""));
    }
    if (scenario === "unavailable") assert.equal(start.mismatch, "Gua requires Web Crypto.");
  }
  if (scenario === "stale") assert.equal(start.disabled, "Build incomplete.");
  else if (scenario === "blocked") assert.equal(start.mode, "");
  else if (scenario === "player" || scenario === "testing") {
    assert.equal(start.mode, scenario.toUpperCase());
    if (scenario === "testing") await clickGrant(client);
    const run = (phase: string) => evaluate(client, "(" + exercise.toString() + ")('" + scenario + "','" + phase + "')");
    const result = await run("run");
    const testing = scenario === "testing";
    assert.equal(result.names.length, 19);
    assert(!result.names.some((n: string) => /clock|raw|screenshot|spatial|game_time/.test(n)));
    assert.deepEqual(result.ui.nodes.map((n: any) => n.id), testing ? ["advance", "reset", "progress"] : ["advance", "progress"]);
    assert.deepEqual(result.world.objects.map((o: any) => o.id), testing ? ["probe", "route"] : ["probe"]);
    assert(result.secret.valid && result.secret.matches.length === Number(testing));
    if (result.override.rejected) assert.match(result.override.rejected, /schema|invalid|argument/i);
    else assert.equal(JSON.parse(result.override.content[0].text).error.code, "invalid_request");
    if (testing) assert(result.reset.succeeded && result.reset.requestId === 1);
    else assert.equal(JSON.parse(result.reset.content[0].text).error.code, "node_not_found");
    assert(result.step.succeeded && result.step.requestId === (testing ? 2 : 1) && result.step.nodeId === "advance");
    assert(result.after.frameSequence > result.step.frameSequence && result.after.revision > result.ui.revision);
    assert.equal(result.after.nodes.at(-1).text, "1 / 5 点灯");
    assert(result.moved.id === "probe" && result.moved.state.step === 1 && result.moved.position.x === 130);
    assert(result.input.completed && result.input.succeeded && result.input.requestId === 1);
    assert.equal(result.held.held.length, 1);
    assert.equal(result.held.held[0].target, "thrust");
    if (testing) {
      await clickGrant(client);
      assert.equal((await run("revoked")).count, 0);
      await clickGrant(client);
      const renewed = await run("renewed");
      assert.equal(renewed.count, 19);
      assert.deepEqual(renewed.state.held, []);
      assert.equal(renewed.ship.state.thrust, false);
      await evaluate(client, 'dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true }))');
      assert.equal((await run("revoked")).count, 0);
      await evaluate(client, 'dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true }))');
      assert.equal((await run("revoked")).count, 0);
      assert.equal(await evaluate(client, 'document.getElementById("grant").textContent'), "テストを許可");
    }
    evidence.push({ scenario, result });
  } else {
    assert.equal(start.mode, scenario === "off" ? "OFF" : scenario === "unsupported" ? "PLAYER" : "GAME ONLY");
    if (scenario === "unsupported") assert.equal(start.status, "WebMCP 未対応");
    if (scenario === "off") assert.match(start.local, /^3 UI · probe/);
    assert.equal(start.before, "0 / 5 点灯");
    assert.equal(start.after, "1 / 5 点灯");
  }
  evidence.push({ scenario, start, reads });
  console.log("Browser passed", scenario, start.mode, reads);
}

try {
  await launch(true, async client => {
    for (const scenario of ["off", "testing", "player", "none", ...attacks] as const) await verify(client, scenario);
  });
  await launch(false, client => verify(client, "unsupported"));
  await writeFile(join(root, "browser-results.json"), JSON.stringify(evidence, null, 2));
} finally { server.stop(true); }
