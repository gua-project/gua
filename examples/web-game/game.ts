import type { StartGame, WebMode } from "../../bindings/web";
import { showSession } from "./session";

declare const GUA_REMOTE_MODE: WebMode; // Replaced by the game build.
const element = (id: string) => document.getElementById(id)!;

const start: StartGame = async create => {
  const beacons = [...document.querySelectorAll<SVGCircleElement>("#beacons circle")];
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
  showSession(game);
};
export default start;
