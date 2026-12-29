import type { StartGame, WebMode } from "../../bindings/web";

declare const GUA_REMOTE_MODE: WebMode; // Replaced by the game build.
const element = (id: string) => document.getElementById(id)!;

const start: StartGame = async create => {
  const beacons = [...document.querySelectorAll<SVGCircleElement>("#beacons circle")];
  const status = element("status");
  let step = 0, thrust = false, lastMove = 0;
  function move(id: string) {
    if (id === "reset") step = 0;
    else if (id === "advance" && step < beacons.length) ++step;
    else return false;
    return true;
  }
  for (const id of ["advance", "reset"]) element(id).onclick = () => move(id);
  const game = create?.({
    onAction: request => request.action === "click" && move(request.nodeId),
    input: GUA_REMOTE_MODE === "off" ? undefined : {
      context: "flight", allowPlayer: true,
      actions: [{ id: "thrust", description: "Advance to the next beacon.", valueType: "button",
        holdable: true, active: true, requiresConfirmation: false, risk: "safe" }],
      apply({ operation, actionId, value }) {
        if (actionId !== "thrust") return false;
        if (operation === "press") return move("advance");
        thrust = operation === "set" && value === true;
        return true;
      },
      releaseAll() { thrust = false; },
    },
  });
  const binding = { lifetime: 1, visible: true, enabled: true } as const;
  function frame(now: number) {
    const point = beacons[step - 1];
    const x = point?.cx.baseVal.value ?? 36, y = point?.cy.baseVal.value ?? 110;
    const progress = step === beacons.length ? "全地点に到達！" : step + " / " + beacons.length + " 点灯";
    element("progress").textContent = progress;
    (element("advance") as HTMLButtonElement).disabled = step === beacons.length;
    element("ship").setAttribute("transform", "translate(" + x + "," + y + ")");
    beacons.forEach((beacon, i) => beacon.setAttribute("fill", i < step ? "#80f6cf" : "#102638"));
    game?.publishUi("flight", [
      { ...binding, id: "advance", label: "次の地点へ", role: "button", enabled: step < beacons.length, actions: ["click"] },
      { ...binding, id: "reset", label: "最初に戻る", role: "button", actions: ["click"], agentExposure: "private" },
      { ...binding, id: "progress", role: "text", label: progress, text: progress },
    ]);
    game?.publishWorld("orbit", [
      { id: "probe", label: "探査艇", kind: "ship", space: "world2d", position: { x, y },
        active: true, visibleToPlayer: true, state: { step, thrust } },
      { id: "route", label: "経路情報", kind: "debug", space: "world2d", position: { x: 0, y: 0 },
        active: true, visibleToPlayer: true, agentExposure: "private" },
    ]);
    if (game) {
      const ship = game.findWorldObjects({ kind: "ship" }).matches[0];
      element("world").textContent = game.getUiTree().nodes.length + " UI · " + ship.id + " (" + x + ", " + y + ")";
      game.pump();
    }
    if (thrust && now - lastMove > 450) { move("advance"); lastMove = now; }
    requestAnimationFrame(frame);
  }
  frame(performance.now());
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
};
export default start;
