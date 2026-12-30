import { spawn } from "node:child_process";
import { once } from "node:events";
import { resolve } from "node:path";
import { createInterface } from "node:readline";

// Keep one real stdio client alive across calls, including cancellation and EOF.
export function startMcp(url: string, cli = resolve(import.meta.dir, "../src/cli.ts")) {
  const child = spawn(process.execPath, [cli, "mcp"], {
    env: { ...process.env, GUA_BRIDGE_URL: url, GUA_BRIDGE_KEY: undefined, GUA_BRIDGE_CA_FILE: undefined },
    windowsHide: true, stdio: ["pipe", "pipe", "pipe"],
  });
  let log = "", nextId = 0;
  child.stderr.on("data", data => { log += data; });
  const lines = createInterface({ input: child.stdout });
  const pending = new Map<number, (result: any) => void>();
  lines.on("line", line => {
    const message = JSON.parse(line);
    pending.get(message.id)?.(message);
  });
  const closed = once(child, "close");
  function request(method: string, params: unknown = {}) {
    const id = ++nextId;
    const result = new Promise<any>((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`No response for ${method} #${id}. ${log}`));
      }, 8000);
      pending.set(id, message => {
        clearTimeout(timer);
        pending.delete(id);
        if (message.error) reject(new Error(JSON.stringify(message.error)));
        else resolve(message.result);
      });
      child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
    });
    return { id, result };
  }
  function call(name: string, args: unknown = {}, expectError = false) {
    const { result } = request("tools/call", { name, arguments: args });
    return result.then(reply => {
      const body = JSON.parse(reply.content[0].text);
      if (reply.isError !== expectError) throw new Error(`${name} unexpected result: ${JSON.stringify(body)}`);
      return body;
    });
  }
  return {
    request, call, child,
    cancel(id: number) {
      child.stdin.write(JSON.stringify({ jsonrpc: "2.0", method: "notifications/cancelled", params: { requestId: id } }) + "\n");
    },
    async end() {
      child.stdin.end();
      const [code] = await closed;
      if (code !== 0) throw new Error(`MCP exit ${code}. ${log}`);
      return log;
    },
    kill() { if (child.exitCode === null) child.kill(); },
  };
}
