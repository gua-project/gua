import {
  createGuaInPageBridge, GuaWebError, registerGuaWebMcp,
  type GuaGameInputCompletion, type GuaInPagePort,
} from "../../packages/webmcp/src/index.js";
import type { GameHost, WebMode } from "./index.js";
import type { RemoteGame } from "./native.js";
import { name, read, type Connect } from "./local.js";
import { Requests } from "./requests.js";

// This module and gua-webmcp are excluded from the local-only entry point.
export function connectGame(mode: WebMode, native: RemoteGame, host: GameHost): Connect {
  const input = host.input;
  if (input && (typeof input.apply !== "function" || typeof input.releaseAll !== "function" ||
      !Array.isArray(input.actions) || input.actions.some(a => typeof a.requiresConfirmation !== "boolean") ||
      !native.configureInput(name(input.context), input.actions, input.allowPlayer === true))) {
    throw new TypeError("Invalid semantic input host or action map.");
  }

  return (dispatch, useNative) => {
    let disposed = false;
    let session: { close(): void; pump(): void } | undefined;
    let consuming = false;

    return {
      pump() { session?.pump(); },
      dispose() {
        disposed = true;
        session?.close();
      },
      async register({ testing, defaultTimeoutMs } = {}) {
        if (disposed || session || consuming) throw new GuaWebError("aborted", "Game closed or already registered.");
        if (mode === "testing" ? !(testing instanceof AbortSignal) || testing.aborted : testing !== undefined) {
          throw new GuaWebError("engine_unsupported", "No game grant for this build.");
        }
        const token = native.open(mode === "testing");
        if (!token) throw new GuaWebError("engine_unsupported", "Native build denied the session.");
        const lifetime = new AbortController();
        const live = () => !lifetime.signal.aborted && !disposed && !testing?.aborted && native.active(token);
        const enabled = native.hasInput(token);
        let last = performance.now();

        // Run cleanup immediately, even when the last frame has already run.
        // Reentrant revocation lets the current callback finish, then drains
        // the release scheduled by Core for that same owner.
        function drain() {
          if (consuming || !input) return;
          consuming = true;
          try {
            useNative(() => {
              let needRelease = false;
              for (let request; (request = native.consumeInput());) {
                const { requestId, operation, actionId, valueJson } = request;
                let applied = false;
                try {
                  if (operation === "releaseAll") {
                    input.releaseAll();
                    needRelease = false;
                    applied = true;
                  } else {
                    applied = input.apply({ requestId, operation, actionId, value: JSON.parse(valueJson) }) === true;
                  }
                } catch { /* Do not return host exception text to the agent. */ }
                if (!native.completeInput(requestId, applied)) throw new Error("Could not complete game input.");
                // Do not give another request to the host if the preceding
                // synchronous callback ran past its deadline.
                pending.expire();
                if (!applied && operation === "release" && !pending.has(requestId)) {
                  // An expired lease is already absent from Core. If the
                  // host rejected its key-up, neutralize the entire owner.
                  needRelease = true;
                  resetInputs();
                }
              }
              if (needRelease) input.releaseAll();
            });
          } finally { consuming = false; }
        }

        function resetInputs() {
          if (!live() || !enabled) return;
          pending.abortAll(false);
          if (!native.resetInput(token)) { close(); return; }
          drain();
        }
        const pending = new Requests<GuaGameInputCompletion>(resetInputs);
        function close() {
          if (lifetime.signal.aborted) return;
          testing?.removeEventListener("abort", close);
          globalThis.removeEventListener("pagehide", close);
          native.close(token);
          lifetime.abort();
          pending.abortAll(false);
          session = undefined;
          if (enabled) drain();
        }
        function pump() {
          if (!live()) { close(); return; }
          if (!enabled) return;
          pending.expire();
          const now = performance.now();
          native.tick(now - last);
          last = now;
          drain();
          pending.collect(id => {
            const result = read<GuaGameInputCompletion | { completed: false }>(native.pollInput(token, id));
            return result.completed ? result : null;
          });
        }
        session = { pump, close };
        testing?.addEventListener("abort", close, { once: true });
        globalThis.addEventListener("pagehide", close, { once: true });

        // No global port, grant, native handle or per-request profile selector.
        const port: GuaInPagePort = {
          async invoke(command, options) {
            if (!live()) throw new GuaWebError("aborted", "This game session ended.");
            switch (command.type) {
              case "get_ui_tree": return native.ui(token);
              case "get_world_object_tree": return native.world(token);
              case "query_world_objects": return native.find(token, command);
              case "perform_action": return dispatch(token, command.request, options);
              case "get_game_input_capabilities":
                return enabled ? ["semantic_game_input_v1", "semantic_game_input_search_v1", "game_input_lease_v1"] : [];
              case "get_game_input_actions": return native.inputs(token, null);
              case "find_game_input_actions": return native.inputs(token, command);
              case "get_game_input_state": return native.inputState(token);
              case "perform_game_input": {
                const request = command.request;
                const value = request.type === "set_game_input_action" ? JSON.stringify(request.value) : "null";
                return pending.send(() => native.enqueueInput(token, request, value), options);
              }
              default: throw new GuaWebError("engine_unsupported", "Unsupported game operation.");
            }
          },
        };
        try {
          const bridge = createGuaInPageBridge(port, { world: true, gameInput: enabled });
          bridge.cancelGameInputs = resetInputs;
          const registration = await registerGuaWebMcp(bridge, { signal: lifetime.signal, defaultTimeoutMs });
          if (!live()) throw new GuaWebError("aborted", "Grant revoked during registration.");
          if (!registration.supported) close();
          return { ...registration, unregister: close };
        } catch (error) {
          close();
          throw error;
        }
      },
    };
  };
}
