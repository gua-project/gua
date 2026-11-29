import { expect, test } from "bun:test";
import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

test("MCP CLI verifies the WSS endpoint before authenticating or sending a command", async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "gua-mcp-tls-"));
  try {
    const git = Bun.which("git");
    const bundled = git && path.resolve(path.dirname(git), "../usr/bin/openssl.exe");
    const openssl = Bun.which("openssl") ?? (bundled && existsSync(bundled) ? bundled : undefined);
    if (!openssl) throw new Error("The TLS integration test requires the OpenSSL CLI.");
    const config = path.join(dir, "openssl.cnf");
    function certificate(name: string, san: string) {
      const pem = path.join(dir, name + ".pem");
      const privateKey = path.join(dir, name + ".key");
      writeFileSync(config, `[req]\ndistinguished_name=dn\nx509_extensions=ext\nprompt=no\n[dn]\nCN=fixture\n[ext]\nsubjectAltName=${san}\nbasicConstraints=critical,CA:TRUE\n`);
      execFileSync(openssl!, ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
        "-config", config, "-keyout", privateKey, "-out", pem], { cwd: dir, stdio: "pipe" });
      return { pem, tls: { cert: readFileSync(pem), key: readFileSync(privateKey) } };
    }
    const dnsCert = certificate("dns", "DNS:localhost");
    const ipCert = certificate("ip", "IP:127.0.0.1");
    const key = randomBytes(32).toString("hex");
    const events: string[] = [];
    let acknowledge = true;
    let redirect = false;
    let plainRequests = 0;
    const plain = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch() {
      plainRequests++;
      return new Response(null, { status: 403 });
    } });
    const serve = (tls: typeof dnsCert.tls) => Bun.serve({ hostname: "127.0.0.1", port: 0, tls,
      fetch(req, server) {
        events.push("upgrade");
        if (redirect) return Response.redirect(`http://127.0.0.1:${plain.port}/`, 302);
        if (!server.upgrade(req)) return new Response(null, { status: 400 });
      },
      websocket: { message(ws, data) {
        if (String(data) === key) {
          events.push("key");
          ws.send(JSON.stringify({ type: acknowledge ? "authenticated" : "snapshot" }));
          return;
        }
        const command = JSON.parse(String(data));
        events.push(command.type);
        ws.send(JSON.stringify({ id: command.id, ok: true, result: [] }));
      } },
    });
    const server = serve(dnsCert.tls);
    const ipServer = serve(ipCert.tls);
    try {
      async function call(host: string, trusted: boolean, ipCertificate = false) {
        events.length = 0;
        const env = { ...process.env, GUA_BRIDGE_URL: `wss://${host}:${ipCertificate ? ipServer.port : server.port}`, GUA_BRIDGE_KEY: key,
          GUA_BRIDGE_CA_FILE: trusted ? (ipCertificate ? ipCert.pem : dnsCert.pem) : undefined, NODE_TLS_REJECT_UNAUTHORIZED: undefined };
        const proc = Bun.spawn([process.execPath, path.resolve(import.meta.dir, "../src/cli.ts"), "mcp"],
          { env, stdin: "pipe", stdout: "pipe", stderr: "pipe" });
        proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "get_logs" } }) + "\n");
        proc.stdin.end();
        const [out, err, status] = await Promise.all([proc.stdout.text(), proc.stderr.text(), proc.exited]);
        expect(status).toBe(0);
        expect((out + err).includes(key)).toBe(false);
        return JSON.parse(out).result;
      }
      const success = await call("localhost", true);
      expect(success.isError).not.toBe(true);
      expect(JSON.parse(success.content[0].text)).toEqual([]);
      expect(events).toEqual(["upgrade", "key", "get_logs"]);
      expect((await call("localhost", false)).isError).toBe(true);
      expect(events).toEqual([]);
      expect((await call("127.0.0.1", true)).isError).toBe(true);
      expect(events).toEqual([]);
      expect((await call("localhost", true, true)).isError).toBe(true);
      expect(events).toEqual([]);
      const ip = await call("127.0.0.1", true, true);
      if (Bun.semver.satisfies(Bun.version, ">=1.4.0")) {
        expect(ip.isError).not.toBe(true);
        expect(events).toEqual(["upgrade", "key", "get_logs"]);
      } else {
        expect(ip.isError).toBe(true);
        expect(events).toEqual([]);
      }
      acknowledge = false;
      expect((await call("localhost", true)).isError).toBe(true);
      expect(events).toEqual(["upgrade", "key"]);
      redirect = true;
      expect((await call("localhost", true)).isError).toBe(true);
      expect(events).toEqual(["upgrade"]);
      expect(plainRequests).toBe(0);
    } finally { server.stop(true); ipServer.stop(true); plain.stop(true); }
  } finally { rmSync(dir, { recursive: true, force: true }); }
}, 30_000);
