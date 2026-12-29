import { uiActionCodes } from "../../packages/value/src/ui-actions.js";
import { worldQueryCommand } from "../../packages/webmcp/src/world-query.js";
import type {
  GuaBridgeCallOptions, GuaWebActionCompletion, GuaWebActionRequest,
} from "../../packages/webmcp/src/index.js";
import type { GameHost, UiAction, WebGame, WebMode } from "./index.js";
import type { NativeGame } from "./native.js";
import { failure, Requests } from "./requests.js";

declare const GUA_REMOTE_MODE: WebMode;

function mask(actions: readonly UiAction[]) {
  let result = 0;
  for (const name of actions) {
    const code = uiActionCodes[name];
    if (!Number.isInteger(code) || code > uiActionCodes.press_key || (result & (1 << code))) {
      throw new TypeError("Invalid or duplicate UI action.");
    }
    result |= 1 << code;
  }
  return result;
}

export function name(value: string) {
  if (typeof value !== "string" || !value || value.includes("\0")) throw new TypeError("Invalid Gua name.");
  return value;
}

export function read<T>(json: string): T {
  if (!json) throw failure("invalid_request", "Native request rejected.");
  return JSON.parse(json);
}

type Dispatch = (token: number, request: GuaWebActionRequest, options?: GuaBridgeCallOptions) => Promise<GuaWebActionCompletion>;
export type Connect = (action: Dispatch, useNative: (work: () => void) => void) => {
  pump(): void;
  register: NonNullable<WebGame["registerWebMcp"]>;
  dispose(): void;
};

export function bindGame(mode: WebMode, native: NativeGame, host: GameHost, connect?: Connect): WebGame {
  let disposed = false;
  let depth = 0;
  // Host callbacks (including cleanup outside a pump) can synchronously
  // revoke a grant or dispose the game. Finish the native dispatch first.
  function useNative(work: () => void) {
    ++depth;
    try { work(); }
    finally { if (--depth === 0 && disposed) native.delete(); }
  }
  const check = () => {
    if (disposed) throw failure("aborted", "This game has been disposed.");
  };
  const queue = new Requests<GuaWebActionCompletion>(id => {
    native.cancel(id);
    native.poll(id); // Drain a rejection already produced by native revalidation.
  });
  const action: Dispatch = (token, request, options) => queue.send(() => {
    check();
    return native.enqueue(token, uiActionCodes[request.action], request);
  }, options);
  const remote = GUA_REMOTE_MODE !== "off" ? connect?.(action, useNative) : undefined;

  return {
    mode,
    publishUi(screen, nodes) {
      check();
      const bindings = nodes.map(node => {
        if (!Number.isSafeInteger(node.lifetime) || node.lifetime < 1) throw new TypeError("Invalid UI lifetime.");
        const actionMask = mask(node.actions ?? []);
        const playerMask = node.playerActions === undefined ? undefined : mask(node.playerActions);
        return { ...node, actionMask, playerMask };
      });
      if (!native.publishUi(name(screen), bindings)) throw new TypeError("Rejected UI frame.");
    },
    publishWorld(scene, objects) {
      check();
      const bindings = objects.map(object => {
        const entries = Object.entries(object.state ?? {});
        if (entries.some(([, v]) => Number.isInteger(v) && !Number.isSafeInteger(v))) {
          throw new TypeError("Unsafe World state integer.");
        }
        return { ...object, entries };
      });
      if (!native.publishWorld(name(scene), bindings)) throw new TypeError("Rejected World frame.");
    },
    getUiTree() { check(); return read(native.ui(0)); },
    getWorldObjectTree() { check(); return read(native.world(0)); },
    findWorldObjects(selector) {
      check();
      if ((selector.limit !== undefined && (!selector.near || !Number.isInteger(selector.limit) ||
          selector.limit < 1 || selector.limit > 0xffffffff)) ||
          (selector.directChild && !selector.parentId) ||
          (Number.isInteger(selector.state?.value) && !Number.isSafeInteger(selector.state?.value))) {
        throw new TypeError("Invalid World selector.");
      }
      return read(native.find(0, worldQueryCommand(selector)));
    },
    click(nodeId, options) { return action(0, { action: "click", nodeId }, options); },
    ...(GUA_REMOTE_MODE !== "off" && remote ? { registerWebMcp: remote.register } : {}),
    pump() {
      check();
      if (depth) throw new Error("Cannot nest a Gua frame pump.");
      useNative(() => {
        queue.expire();
        // Dispatch at most one UI operation against this publication. A callback
        // can change the screen or focus before the next publication.
        const request = native.consume();
        if (request) {
          const action = (Object.keys(uiActionCodes) as UiAction[]).find(key => uiActionCodes[key] === request.action);
          let applied = false;
          try {
            applied = !!action && host.onAction({ ...request, action } as Parameters<GameHost["onAction"]>[0]) === true;
          } catch { /* Host exceptions (including sensitive values) stay local. */ }
          if (!native.complete(applied)) throw new Error("Could not complete UI request.");
          if (!queue.has(request.requestId)) native.poll(request.requestId);
        }
        queue.collect(id => native.poll(id));
        if (!disposed) remote?.pump();
      });
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      useNative(() => {
        queue.abortAll();
        remote?.dispose();
      });
    },
  };
}
