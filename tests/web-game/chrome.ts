import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { join, sep } from "node:path";
import { createCdpClient } from "../../scripts/godot-web-cdp";

const executable = Bun.env.CHROME_EXECUTABLE ?? Bun.which("google-chrome") ?? Bun.which("chromium")
  ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";

export type Client = ReturnType<typeof createCdpClient>;
export async function launch(root: string, evidence: unknown[], enabled: boolean, run: (client: Client) => Promise<void>) {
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
    // On Windows a Chrome child can still hold the profile after the main
    // process exits. Bun can surface EBUSY despite fs.rm's maxRetries option.
    for (let attempt = 0; ; attempt++) {
      try {
        await rm(profile, { recursive: true, force: true, maxRetries: 3 });
        break;
      } catch (error) {
        const code = (error as NodeJS.ErrnoException).code;
        if (process.platform !== "win32" || attempt === 5 ||
            (code !== "EBUSY" && code !== "ENOTEMPTY" && code !== "EPERM")) throw error;
        await Bun.sleep(100 * 2 ** attempt);
      }
    }
  }
}

export async function evaluate(client: Client, expression: string) {
  const reply = await client.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }, 15000) as any;
  if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
  return reply.result.value;
}

export async function clickGrant(client: Client) {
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
