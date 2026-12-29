import type { StartGame } from "../../../bindings/web";
import { startSwift } from "../../../bindings/swift/web";
import { showSession } from "../../web-game/session";

const element = (id: string) => document.getElementById(id)!;

const start: StartGame = async (create, bytes) => {
  if (!bytes) throw new Error("Build with --game-wasm Beacon.wasm.");
  const { game, swift } = await startSwift<{ advance(): void; reset(): void }>(bytes, create);
  const advance = element("advance") as HTMLButtonElement;
  advance.onclick = () => swift.advance();
  element("reset").onclick = () => swift.reset();
  function render() {
    const step = swift.gua_frame();
    if (step < 0) {
      game?.dispose();
      throw new Error("Swift frame rejected.");
    }
    advance.disabled = step === 3;
    element("progress").textContent = step + " / 3";
    element("ship").setAttribute("transform", "translate(" + (32 + step * 136) + " 83)");
    document.querySelectorAll("#targets circle").forEach((target, i) => {
      target.setAttribute("fill", i < step ? "#f9bf62" : "#163b49");
    });
    if (game) {
      const ship = game.findWorldObjects({ kind: "ship" }).matches[0];
      element("world").textContent = game.getUiTree().nodes.length + " UI · ship X=" + ship.position.x;
      game.pump();
    }
    requestAnimationFrame(render);
  }
  render();
  showSession(game);
};
export default start;
