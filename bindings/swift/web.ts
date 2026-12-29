import { WASI } from "@bjorn3/browser_wasi_shim";
import type { CreateWebGame, UiBinding, WebGame, WorldBinding } from "../web";

interface Frame {
  screen: string;
  scene: string;
  nodes: UiBinding[];
  objects: WorldBinding[];
}

interface Reactor {
  memory: WebAssembly.Memory;
  _initialize(): void;
  gua_frame(): number;
  gua_click(requestId: bigint): number;
}

/** Supply the verified game bytes from StartGame. A missing Core SDK still
 * permits ordinary Swift gameplay. No filesystem, environment or network. */
export async function startSwift<T extends object>(bytes: ArrayBuffer, create?: CreateWebGame) {
  const wasi = new WASI([], [], []);
  const decode = new TextDecoder("utf-8", { fatal: true });
  const encode = new TextEncoder();
  let game: WebGame | undefined;
  let clickTarget: string | undefined;
  const { instance } = await WebAssembly.instantiate(bytes, {
    wasi_snapshot_preview1: wasi.wasiImport,
    gua: {
      publish(pointer: number, length: number) {
        if (!game) return 1;
        let frame: Frame;
        try {
          const buffer = new Uint8Array(swift.memory.buffer, pointer, length);
          frame = JSON.parse(decode.decode(buffer));
          game.publishUi(frame.screen, frame.nodes);
        } catch { return -1; }
        try { game.publishWorld(frame.scene, frame.objects); }
        catch { return -2; }
        return 1;
      },
      clickTarget(pointer: number, capacity: number) {
        if (!clickTarget) return 0;
        const buffer = new Uint8Array(swift.memory.buffer, pointer, capacity);
        const { read, written } = encode.encodeInto(clickTarget, buffer);
        return read === clickTarget.length ? written : 0;
      },
    },
  });
  const swift = instance.exports as unknown as Reactor & T;
  if (!(swift.memory instanceof WebAssembly.Memory) || typeof swift._initialize !== "function" ||
      typeof swift.gua_frame !== "function" || typeof swift.gua_click !== "function") {
    throw new Error("Expected a Gua Swift WASI reactor.");
  }
  wasi.initialize({ exports: swift });
  game = create?.({
    onAction(request) {
      if (request.action !== "click" || !Number.isSafeInteger(request.requestId) || clickTarget) return false;
      clickTarget = request.nodeId;
      try { return swift.gua_click(BigInt(request.requestId)) === 1; }
      finally { clickTarget = undefined; }
    },
  });
  return { swift, game };
}
