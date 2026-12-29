/*! @bjorn3/browser_wasi_shim 0.4.2 (MIT) by bjorn3
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
*/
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
