import { Ajv2020 } from "ajv/dist/2020.js";
import statusSchema from "../../../protocol/schema/game-time-v1.schema.json" with { type: "json" };

const id = { type: "integer", minimum: 1, maximum: Number.MAX_SAFE_INTEGER };
const controlId = { ...id, description: "The controlId acquired by this MCP connection." };
const timeoutMs = { type: "integer", minimum: 1, maximum: 60000, default: 5000,
  description: "Real-time limit for the entire operation, including host confirmation." };

function tool<const T extends string>(name: T, description: string, properties: Record<string, unknown>) {
  return { name, description, inputSchema: { type: "object", properties, additionalProperties: false,
    required: Object.keys(properties).filter(key => key !== "timeoutMs") } };
}

export const gameTimeTools = [
  tool("get_game_time", "Inspect Debug game_time_v1 scope, controls, epoch, progress and recovery. Read before acquire. Independent of GuaClock.", {}),
  tool("game_time_acquire", "Acquire exclusive control of the registered simulation on this connection. Use its controlId for subsequent commands.", {
    expectedSessionEpoch: { ...id, description: "sessionEpoch from get_game_time on this connection." },
    leaseMs: { type: "integer", minimum: 1, maximum: 60000, description: "Real-time lease, at most maxLeaseMs. Input leases are independent." },
  }),
  tool("game_time_pause", "Pause registered simulation ticks while UI and input processing continue.", { controlId }),
  tool("game_time_resume", "Resume registered simulation ticks at the current scale.", { controlId }),
  tool("game_time_step", "Advance a paused simulation after input completion. Wait for the matching step and published UI frame. Never retry an uncertain step.", {
    controlId, ticks: { type: "integer", minimum: 1, maximum: 10000, description: "Fixed ticks, at most maxStepTicks." }, timeoutMs,
  }),
  tool("game_time_slow", "Set a running simulation to a scale within the advertised minScale and maxScale.", {
    controlId, scale: { type: "number", exclusiveMinimum: 0, exclusiveMaximum: 1 },
  }),
  tool("game_time_normal", "Set a running simulation to normal speed (1x).", { controlId }),
  tool("game_time_release", "Release this control and verify owner input cleanup and restoration of the original pause and scale.", { controlId, timeoutMs }),
] as const;

export type GameTimeTool = typeof gameTimeTools[number]["name"];
export type GameTimeCommand =
  | { type: "get_game_time" }
  | { type: "game_time_acquire"; expectedSessionEpoch: number; leaseMs: number }
  | { type: "game_time_step"; controlId: number; ticks: number }
  | { type: "game_time_slow"; controlId: number; scale: number }
  | { type: "game_time_pause" | "game_time_resume" | "game_time_normal" | "game_time_release"; controlId: number };

export interface GameTimeStatus {
  schemaVersion: 1;
  sessionEpoch: number;
  gameLogic: boolean; physics: boolean; timers: boolean; tickUs: number;
  canPause: boolean; canResume: boolean; canStep: boolean; canScale: boolean;
  maxStepTicks: number; maxLeaseMs: number; minScale: number; maxScale: number;
  controlled: boolean; owned: boolean; controlId: number;
  paused: boolean; scale: number; tick: number; gameTimeUs: number;
  stepId: number; stepState: "idle" | "pending" | "publishing" | "completed" | "aborted";
  requestedTicks: number; advancedTicks: number; publishedFrame: number;
  lastEnd: "none" | "released" | "disconnected" | "expired" | "reset" | "takenOver" | "revoked" | "tickFailed" | "inputExpired";
  restored: boolean; cleanup: "none" | "pending" | "confirmed" | "failed"; faulted: boolean;
}

const ajv = new Ajv2020({ strict: false, strictNumbers: true, ownProperties: true });
const statusValid = ajv.compile<GameTimeStatus>(statusSchema);
const argumentsValid = new Map(gameTimeTools.map(t => [t.name, ajv.compile(t.inputSchema)]));

export function isGameTimeTool(name: string): name is GameTimeTool {
  return argumentsValid.has(name as GameTimeTool);
}

export function gameTimeRequest(name: GameTimeTool, args: unknown) {
  if (!argumentsValid.get(name)!(args)) throw new GameTimeError("invalid_request", "Check the game time tool arguments and bounds.");
  const { timeoutMs = 5000, ...fields } = args as Record<string, number>;
  return { command: { type: name, ...fields } as GameTimeCommand, timeoutMs };
}

export class GameTimeError extends Error {
  constructor(readonly code: string, message: string, readonly status?: GameTimeStatus) {
    super(message);
  }
}

export function parseStatus(value: unknown): GameTimeStatus {
  if (!statusValid(value) || value.minScale > value.maxScale ||
      !Number.isSafeInteger(value.gameTimeUs) || value.tick * value.tickUs !== value.gameTimeUs ||
      ![value.sessionEpoch, value.controlId, value.stepId, value.publishedFrame].every(Number.isSafeInteger) ||
      value.requestedTicks > value.maxStepTicks || value.advancedTicks > value.requestedTicks ||
      (value.stepState === "pending" && value.advancedTicks >= value.requestedTicks) ||
      (["publishing", "completed"].includes(value.stepState) && value.advancedTicks !== value.requestedTicks) ||
      (value.controlled && value.faulted) || (value.lastEnd === "none" && (value.restored || value.cleanup !== "none")) ||
      (value.lastEnd !== "none" && (value.cleanup === "none" || value.restored === (value.lastEnd === "takenOver"))))
    throw new GameTimeError("invalid_response", "Invalid or inconsistent game_time_v1 status.");
  return value;
}

const policyFields = ["sessionEpoch", "gameLogic", "timers", "physics", "tickUs", "canPause", "canResume",
  "canStep", "canScale", "maxStepTicks", "maxLeaseMs", "minScale", "maxScale"] as const;

export function samePolicy(a: GameTimeStatus, b: GameTimeStatus): boolean {
  return policyFields.every(key => a[key] === b[key]);
}
