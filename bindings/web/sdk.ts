import { bindGame, type Connect } from "./local.js";
import type { GameHost, WebMode } from "./index.js";
import type { NativeModule, RemoteGame } from "./native.js";

export function sdk(module: NativeModule, mode: WebMode,
    connect?: (mode: WebMode, native: RemoteGame, host: GameHost) => Connect) {
  return {
    build: module.buildInfo(),
    mode,
    create(host: GameHost) {
      if (typeof host.onAction !== "function") throw new TypeError("Expected a UI handler.");
      const native = new module.Game();
      try {
        if (!native.active(0)) throw new Error("Gua initialization failed.");
        return bindGame(mode, native, host, connect?.(mode, native as RemoteGame, host));
      } catch (error) {
        native.delete();
        throw error;
      }
    },
  };
}
