/** Public game-side API. Import types only. The game loader supplies the
 * factory after verifying the two files selected at build time. */
import type {
  GuaBridgeCallOptions, GuaGameInputAction, GuaUiTree, GuaWebAction, GuaWebActionCompletion,
  GuaWebActionRequest, GuaWebMcpRegistration, GuaWorldObject, GuaWorldObjectTree,
  GuaWorldQueryResult, GuaWorldSelector,
} from "../../packages/webmcp/src/index.js";

export type WebMode = "off" | "player" | "testing";
export type UiAction = Exclude<GuaWebAction, "expand" | "collapse">;
export interface UiBinding {
  id: string;
  /** Stable positive generation. Change it when rebinding an ID. */
  lifetime: number;
  role: string;
  label: string;
  parentId?: string;
  text?: string;
  value?: string;
  visible: boolean;
  enabled: boolean;
  bounds?: { x: number; y: number; w: number; h: number };
  focused?: boolean;
  pressed?: boolean;
  checked?: boolean;
  selected?: boolean;
  actions?: readonly UiAction[];
  agentExposure?: "auto" | "private";
  /** A further restriction on actions in Player. An empty list denies all. */
  playerActions?: readonly UiAction[];
}
export type WorldBinding = Omit<GuaWorldObject, "label" | "space" | "position" | "agentExposure" | "state"> &
  Partial<Pick<GuaWorldObject, "agentExposure" | "state">> & { label: string } & (
    { space: "world2d"; position: { x: number; y: number } } |
    { space: "world3d"; position: { x: number; y: number; z: number } }
  );
export type InputBinding = Omit<GuaGameInputAction, "bindings" | "valueSchema" | "examples">;
export interface GameHost {
  /** Apply synchronously through the game's own control path. Only true means applied. */
  onAction(request: GuaWebActionRequest & { requestId: number }): boolean;
  /** Remote semantic input is independently opt-in. No raw device injection. */
  input?: {
    context: string;
    actions: readonly InputBinding[];
    allowPlayer?: boolean;
    apply(request: { requestId: number; operation: "press" | "set" | "release"; actionId: string; value: unknown }): boolean;
    /** Synchronously neutralize all input injected by this owner, even during shutdown. */
    releaseAll(): void;
  };
}

export interface WebGame {
  readonly mode: WebMode;
  publishUi(screen: string, nodes: readonly UiBinding[]): void;
  publishWorld(scene: string, objects: readonly WorldBinding[]): void;
  getUiTree(): GuaUiTree;
  getWorldObjectTree(): GuaWorldObjectTree;
  findWorldObjects(selector: GuaWorldSelector): GuaWorldQueryResult;
  click(nodeId: string, options?: GuaBridgeCallOptions): Promise<GuaWebActionCompletion>;
  /** After publishing, call once per frame, including while game simulation is paused. */
  pump(): void;
  /** Only present in remote builds. Testing requires a live, game-owned signal. */
  registerWebMcp?(options?: { testing?: AbortSignal; defaultTimeoutMs?: number }): Promise<GuaWebMcpRegistration>;
  dispose(): void;
}
export type CreateWebGame = (host: GameHost) => WebGame;
/** Optional game WASM is verified independently of the Gua SDK. */
export type StartGame = (create?: CreateWebGame, gameWasm?: ArrayBuffer) => void | Promise<void>;
