import type { CreateWebGame, WebMode } from "./index.js";

/** Bundled into the trusted game, never loaded from the SDK. */
export interface GamePolicy {
  mode: WebMode;
  build: string;
  js: string;
  wasm: string;
}

export async function verified(file: string, expected: string): Promise<ArrayBuffer> {
  if (!globalThis.crypto?.subtle) throw new Error("Gua requires Web Crypto.");
  const url = new URL(file, import.meta.url);
  const response = await fetch(url, { mode: "same-origin", redirect: "error", cache: "no-store" });
  if (!response.ok) throw new Error("Cannot load " + file);
  const bytes = await response.arrayBuffer();
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  const actual = Array.from(new Uint8Array(digest), byte => byte.toString(16).padStart(2, "0")).join("");
  if (actual !== expected) throw new Error("Gua integrity mismatch: " + file);
  return bytes;
}

export async function load(policy: GamePolicy): Promise<CreateWebGame> {
  if (!globalThis.crypto?.subtle) throw new Error("Gua requires Web Crypto.");
  // Bind both assets before executing either one. A later response at the
  // original URL, or a manifest next to the SDK, cannot change these bytes.
  const [js, wasm] = await Promise.all([verified("gua.js", policy.js), verified("gua.wasm", policy.wasm)]);
  const url = URL.createObjectURL(new Blob([js], { type: "text/javascript" }));
  try {
    const sdk = await import(url);
    const game = await sdk.default(new Uint8Array(wasm));
    if (game.mode !== policy.mode || game.build !== policy.build) throw new Error("Wrong Gua build.");
    return game.create;
  } finally { URL.revokeObjectURL(url); }
}
