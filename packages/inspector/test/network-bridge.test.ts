import { expect, test } from "bun:test";
import { randomBytes } from "node:crypto";
import { WebSocketInspectorClient } from "../src/core";

test("Network authenticates each socket before reads, actions and snapshots", async () => {
  const key = randomBytes(32).toString("hex");
  const events: string[] = [];
  let connections = 0;
  let reply = "accept";
  const server = Bun.serve<{ verified: boolean }>({
    hostname: "127.0.0.1", port: 0,
    fetch(req, server) {
      return server.upgrade(req, { data: { verified: false } }) ? undefined : new Response(null, { status: 400 });
    },
    websocket: {
      open() { connections++; },
      message(ws, data) {
        if (!ws.data.verified) {
          if (String(data) !== key) { events.push("reject"); ws.close(); return; }
          events.push("key");
          if (reply === "silent") return;
          if (reply === "snapshot") { ws.send('{"type":"snapshot","snapshot":{}}'); return; }
          ws.data.verified = true;
          ws.send('{"type":"authenticated"}');
          return;
        }
        const { id, type } = JSON.parse(String(data));
        events.push(type);
        if (reply === "disconnect") { ws.close(); return; }
        const result = type === "get_logs" ? [] : type === "poll_events" ? { requestId: 7, action: 1, nodeId: "play", succeeded: true, error: 0 } : { requestId: 7 };
        ws.send(JSON.stringify({ id, ok: true, result }));
      },
    },
  });
  const url = `ws://127.0.0.1:${server.port}`;
  const client = new WebSocketInspectorClient(url, 2000, key);
  const wrong = new WebSocketInspectorClient(url, 2000, randomBytes(32).toString("hex"));
  try {
    expect(JSON.stringify(client)).not.toContain(key);
    expect(() => new WebSocketInspectorClient(url + "?key=" + key, 100, key)).toThrow("without credentials");
    expect(() => new WebSocketInspectorClient(url, 100, "invalid")).toThrow("64 lowercase");
    await expect(wrong.getLogs()).rejects.toThrow();
    await Promise.all([client.getLogs(), client.clickNode("play")]);
    expect(events).toEqual(["reject", "key", "get_logs", "click_node", "poll_events"]);
    // Wait until the active request observes the disconnect before reconnecting.
    reply = "disconnect";
    await expect(client.getLogs()).rejects.toThrow();
    reply = "silent";
    const timeout = new WebSocketInspectorClient(url, 100, key);
    try {
      const failure = await timeout.getLogs().then(() => null, error => error);
      expect(failure?.message).toBe("Gua Inspector connection or authentication failed.");
    } finally { timeout.close(); }
    reply = "accept";
    expect(await client.getLogs()).toEqual([]);
    expect(events.slice(-3)).toEqual(["key", "key", "get_logs"]);
    expect(connections).toBe(4);
    reply = "snapshot";
    const unexpected = new WebSocketInspectorClient(url, 2000, key);
    let snapshots = 0;
    try {
      unexpected.subscribeSnapshots(() => { snapshots++; });
      await expect(unexpected.getLogs()).rejects.toThrow();
      expect(snapshots).toBe(0);
      expect(events.at(-1)).toBe("key");
    } finally { unexpected.close(); }
  } finally { wrong.close(); client.close(); server.stop(true); }
});
