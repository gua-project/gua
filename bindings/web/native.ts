import type { GameHost, InputBinding, UiBinding, WorldBinding } from "./index.js";
import type {
  GuaGameInputActionSelector, GuaGameInputRequest, GuaInPageCommand,
  GuaWebActionCompletion, GuaWebActionRequest,
} from "../../packages/webmcp/src/index.js";

export interface NativeGame {
  active(token: number): boolean;
  publishUi(screen: string, nodes: (UiBinding & { actionMask: number; playerMask?: number })[]): boolean;
  publishWorld(scene: string, objects: (WorldBinding & { entries: [string, unknown][] })[]): boolean;
  abortWorld(): void;
  ui(token: number): string;
  world(token: number): string;
  find(token: number, query: GuaInPageCommand): string;
  enqueue(token: number, action: number, request: GuaWebActionRequest): number;
  consume(): { action: number; requestId: number; nodeId?: string; sensitive?: boolean } | null;
  complete(applied: boolean): boolean;
  poll(id: number): GuaWebActionCompletion | null;
  cancel(id: number): void;
  delete(): void;
}

export interface RemoteGame extends NativeGame {
  configureInput(context: string, actions: readonly InputBinding[], allowPlayer: boolean): boolean;
  open(testing: boolean): number;
  close(token: number): void;
  resetInput(token: number): boolean;
  hasInput(token: number): boolean;
  inputs(token: number, query: GuaGameInputActionSelector | null): string;
  inputState(token: number): string;
  enqueueInput(token: number, request: GuaGameInputRequest, value: string): number;
  tick(elapsedMs: number): void;
  consumeInput(): (Omit<Parameters<NonNullable<GameHost["input"]>["apply"]>[0], "value" | "operation"> &
    { operation: "press" | "set" | "release" | "releaseAll"; valueJson: string }) | null;
  completeInput(id: number, applied: boolean): boolean;
  pollInput(token: number, id: number): string;
}

export interface NativeModule {
  buildInfo(): string;
  Game: new () => NativeGame;
}
