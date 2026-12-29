import type { WebGame, WebMode } from "../../bindings/web";

declare const GUA_REMOTE_MODE: WebMode;
const element = (id: string) => document.getElementById(id)!;

// Shared by the JS and Swift samples. A Testing grant comes only from
// the page's own button, never from a published Gua control.
export function showSession(game?: WebGame) {
  const status = element("status");
  element("mode").textContent = game?.mode.toUpperCase() ?? "GAME ONLY";
  status.textContent = game ? "ローカル実行中" : "ゲーム単体で実行中";
  if (GUA_REMOTE_MODE !== "off" && game?.registerWebMcp) {
    const grant = element("grant") as HTMLButtonElement;
    let session: AbortController | undefined;
    const register = async (testing?: AbortSignal) => {
      try {
        const registration = await game.registerWebMcp!({ testing });
        status.textContent = registration.supported ? "WebMCP 接続中" : "WebMCP 未対応";
        return registration.supported;
      } catch {
        if (!testing?.aborted) status.textContent = "WebMCP 登録失敗";
        return false;
      }
    };
    if (GUA_REMOTE_MODE === "player") {
      addEventListener("pageshow", event => { if (event.persisted) void register(); });
      void register();
    } else {
      const stop = () => {
        session?.abort();
        session = undefined;
        grant.textContent = "テストを許可";
        status.textContent = "ローカル実行中";
      };
      addEventListener("pagehide", stop);
      grant.hidden = false;
      grant.onclick = async event => {
        if (!event.isTrusted) return;
        if (session) return stop();
        grant.disabled = true;
        try {
          session = new AbortController();
          if (await register(session.signal)) grant.textContent = "テストを終了";
          else session = undefined;
        } finally { grant.disabled = false; }
      };
    }
  }
  addEventListener("pagehide", event => { if (!event.persisted) game?.dispose(); });
}
