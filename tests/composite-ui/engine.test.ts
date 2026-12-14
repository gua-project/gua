import { expect, test } from "bun:test";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { resolve } from "node:path";
import { WebSocketInspectorClient } from "../../packages/inspector/src/core";
import { GuaBridgeClient, replayRecording } from "../../packages/mcp/src/index";
import type { RecordingStep } from "../../packages/mcp/src/automation";

const player = process.env.GUA_COMPOSITE_GODOT_PLAYER;
const executable = player || process.env.GODOT_EXECUTABLE;
const project = resolve(import.meta.dir, "../../examples/godot-gdscript");

// An action receipt can precede the next published frame. Poll only the
// observation, never retry a command that the host may already have applied.
async function waitForSnapshot<T>(read: () => Promise<T>, matches: (tree: T) => boolean, description: string) {
  const start = performance.now();
  do {
    const tree = await read();
    if (matches(tree)) return tree;
    await Bun.sleep(20);
  } while (performance.now() - start < 3000);
  throw new Error("Timed out waiting for " + description);
}

test.skipIf(!executable)("Inspector and MCP replay use the same Godot model and host completions", async () => {
  const reservation = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response() });
  const port = String(reservation.port);
  reservation.stop(true);
  const url = "ws://127.0.0.1:" + port;
  const source = player ? [] : ["--path", project, "res://CompositeUi.tscn"];
  // Exercise commands arriving between host frames, also on a fast CI machine.
  const host = spawn(executable!, ["--headless", "--disable-crash-handler", "--max-fps", "10", "--quit-after", "2200", ...source], {
    windowsHide: true, env: { ...process.env, GUA_BRIDGE_PORT: port }, stdio: ["ignore", "pipe", "pipe"],
  });
  let output = "";
  for (const stream of [host.stdout, host.stderr]) stream.on("data", data => { output += data; });
  const inspector = new WebSocketInspectorClient(url, 3000);
  const mcp = new GuaBridgeClient(url, 3000);
  const receipts = new Set<number>();
  const confirmed = (id?: number) => {
    expect(id).toBeGreaterThan(0);
    expect(receipts.has(id!)).toBe(false);
    receipts.add(id!);
  };
  try {
    const started = performance.now();
    while (!output.includes("Gua Inspector bridge listening on " + url)) {
      if (host.exitCode !== null || performance.now() - started > 8000) throw new Error(output);
      await Bun.sleep(25);
    }
    expect((await inspector.getUiTree()).schemaVersion).toBe(2);
    const snapshot = await inspector.readCurrentUiTree();
    expect(snapshot.schemaVersion).toBe(3);
    const rows = snapshot.nodes.filter(n => n.role === "treeitem" && n.label === "Folder");
    expect(rows).toHaveLength(1);
    const row = rows[0]!;
    expect(row.state?.expanded).toBe(false);
    // Bypass the typed clients. A default-valued extra field is still an
    // invalid branch request and must not run a listener or allocate a receipt.
    const raw = new WebSocket(url);
    try {
      await once(raw, "open");
      const invalid = [
        { type: "expand", nodeId: row.id, checked: false },
        { type: "select", nodeId: row.id },
        { type: "select", nodeId: row.id, value: null },
        { type: "select", nodeId: row.id, value: false },
        { type: "select", nodeId: row.id, value: "" },
        { type: "select", nodeId: row.id, value: row.id + "\0suffix" },
        { type: "select", nodeId: row.id + "\0suffix", value: row.id },
        { type: "guarded_select", nodeId: row.id, value: row.id + "\0suffix", expectedProfile: 0,
          expectedRevision: snapshot.revision, expectedSessionEpoch: snapshot.sessionEpoch },
      ];
      for (const [i, command] of invalid.entries()) {
        const id = 31 + i;
        const reply = await new Promise<unknown>((resolve, reject) => {
          raw.onerror = () => reject(new Error("Raw bridge connection failed"));
          raw.onmessage = event => {
            const response = JSON.parse(String(event.data));
            if (response.id === id) resolve(response);
          };
          raw.send(JSON.stringify({ id, ...command }));
        });
        expect(reply).toEqual({ id, ok: false, error: "invalid_request" });
      }
      // The first snapshot can be published by _ready before the game writes
      // its counters. Allow a dispatch frame and its observable effects, then
      // assert the values independently of the condition we waited for.
      const afterRequests = await inspector.getUiTreeV3();
      const unchanged = await waitForSnapshot(() => inspector.getUiTreeV3(),
        tree => tree.frameSequence >= afterRequests.frameSequence + 2, "post-request frames");
      expect(unchanged.nodes.find(n => n.id === row.id)?.state).toMatchObject({ expanded: false, selected: false });
      expect(unchanged.nodes.some(n => n.text?.includes("fold=0 select=0"))).toBe(true);
    } finally {
      raw.close();
    }
    confirmed((await inspector.performAction({ action: "expand", nodeId: row.id })).requestId);
    const opened = await waitForSnapshot(() => mcp.getUiTreeV3(),
      tree => tree.nodes.some(n => n.id === row.id && n.state?.expanded), "expanded folder");
    const match = opened.nodes.filter(n => n.parentId === row.id && n.label === "Save 7");
    expect(match).toHaveLength(1);
    const slot = match[0]!.id;
    const menuVisible = (label: string) => {
      const items = opened.nodes.filter(n => n.role === "menuitem" && n.label === label);
      expect(items).toHaveLength(1);
      return "visible:" + encodeURIComponent(items[0]!.id);
    };
    const replay = async (...commands: Pick<RecordingStep, "action" | "target" | "value" | "waitCondition">[]) => {
      const steps = commands.map((command, index) => ({ ...command, relativeMilliseconds: 0,
        preRevision: 0, postRevision: 0, requestId: 101 + index, sensitive: false }));
      const result = await replayRecording({ schemaVersion: 1, steps }, mcp, {}, "prefer_conditions", 3000);
      expect(result.ok).toBe(true);
      expect(result.steps).toHaveLength(steps.length);
      result.steps.forEach((step, i) => {
        expect(step.index).toBe(i);
        expect(step.action).toBe(steps[i]!.action);
        confirmed(step.requestId);
      });
    };
    const folder = { role: "treeitem", name: "Folder" };
    const visibleSlot = "visible:" + encodeURIComponent(slot);
    await replay(
      { action: "collapse", target: folder, waitCondition: visibleSlot },
      { action: "expand", target: folder, waitCondition: "hidden:" + encodeURIComponent(slot) },
      { action: "select", target: { role: "treeitem", name: "Save 7", scope: row.id }, value: slot, waitCondition: visibleSlot },
      { action: "click", target: { role: "button", name: "Actions" } },
      { action: "click", target: { role: "menuitem", name: "More" }, waitCondition: menuVisible("More") },
      { action: "click", target: { role: "menuitem", name: "Delete" }, waitCondition: menuVisible("Delete") });
    const overlay = await waitForSnapshot(() => inspector.getUiTreeV3(),
      tree => tree.nodes.some(n => n.role === "dialog" && n.visible), "confirmation dialog");
    const dialogs = overlay.nodes.filter(n => n.role === "dialog" && n.visible);
    expect(dialogs).toHaveLength(1);
    expect(dialogs[0]!.state?.modal).toBe(true);
    // The hidden nested dialog has a second Cancel. A descendant query
    // must reject ambiguity rather than guessing which callback to run.
    const owner = dialogs[0]!.id;
    await expect(replay({ action: "click", target: { role: "button", name: "Cancel", scope: owner } }))
      .rejects.toThrow("matched 2 nodes");
    const cancel = overlay.nodes.filter(n => n.parentId === owner && n.label === "Cancel" && n.visible);
    expect(cancel).toHaveLength(1);
    await replay({ action: "click", target: { id: cancel[0]!.id } });
    expect(receipts.size).toBe(8);
    const result = await waitForSnapshot(() => mcp.getUiTreeV3(),
      tree => tree.nodes.some(n => n.text?.includes("cancel=1")) &&
        !tree.nodes.some(n => n.role === "dialog" && n.visible), "cancelled deletion");
    expect(result.nodes.filter(n => n.id === slot && n.state?.selected)).toHaveLength(1);
    expect(result.nodes.some(n => n.text === "fold=3 select=1 pin=0 delete=1 cancel=1 ok=0 top=0 disabled=0 saves=2")).toBe(true);
    expect(result.nodes.some(n => n.role === "dialog" && n.visible)).toBe(false);
    expect(output).not.toContain("SCRIPT ERROR");
  } finally {
    inspector.close();
    mcp.close();
    if (host.exitCode === null && host.signalCode === null) {
      const exit = once(host, "exit");
      host.kill();
      await exit;
    }
  }
}, 25000);
