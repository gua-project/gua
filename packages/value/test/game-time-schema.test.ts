import { expect, test } from "bun:test";
import Ajv from "ajv/dist/2020.js";
import commands from "../../../protocol/schema/commands.schema.json";
import guarded from "../../../protocol/schema/guarded-dispatch-v1.schema.json";
import spatial from "../../../protocol/schema/spatial-host-r1.schema.json";
import status from "../../../protocol/schema/game-time-v1.schema.json";

const ajv = new Ajv({ strict: false });
ajv.addSchema(guarded).addSchema(spatial);
const command = ajv.compile(commands);
const valid = ajv.compile(status);

test("game time commands keep authority, tick counts and rate changes separate", () => {
  const read = { type: "get_game_time" };
  const acquire = { type: "game_time_acquire", expectedSessionEpoch: 1, leaseMs: 10000 };
  const step = { type: "game_time_step", controlId: 3, ticks: 10 };
  const slow = { type: "game_time_slow", controlId: 3, scale: 0.5 };
  for (const request of [read, acquire, step, slow, ...["pause", "resume", "normal", "release"]
    .map(verb => ({ type: "game_time_" + verb, controlId: 3 }))]) {
    expect(command(request)).toBe(true);
    expect(command({ ...request, ownerId: 2 })).toBe(false);
    expect(command({ ...request, profile: "debug" })).toBe(false);
  }
  for (const request of [
    { ...read, controlId: 3 }, { ...acquire, leaseMs: 60001 }, { ...acquire, expectedSessionEpoch: 0 },
    { type: step.type, ticks: 1 }, { ...step, controlId: 0 }, { ...step, scale: 0.5 }, { ...slow, ticks: 1 },
    ...[0, -1, 0.5, 10001, "10"].map(ticks => ({ ...step, ticks })),
    ...[0, -0.1, 1, 2, "0.5"].map(scale => ({ ...slow, scale })),
  ]) expect(command(request)).toBe(false);
});

test("completed steps require a published frame, count, identity and matching capabilities", () => {
  const completed = {
    schemaVersion: 1, sessionEpoch: 1, gameLogic: true, physics: false, timers: false, tickUs: 20000,
    canPause: true, canResume: true, canStep: true, canScale: true, minScale: 0.1, maxScale: 0.9,
    maxStepTicks: 100, maxLeaseMs: 30000, controlled: true, owned: true, controlId: 3,
    paused: true, scale: 0.5, tick: 10, gameTimeUs: 200000, stepId: 4, stepState: "completed",
    requestedTicks: 10, advancedTicks: 10, publishedFrame: 32, lastEnd: "none", restored: false,
    cleanup: "none", faulted: false,
  };
  expect(valid(completed)).toBe(true);
  expect(valid({ ...completed, canScale: false, minScale: 0, maxScale: 0, owned: false })).toBe(true);
  for (const conflict of [
    { gameLogic: false }, { tickUs: 0 }, { canScale: false }, { maxScale: 1 }, { canStep: false },
    { controlled: false }, { controlId: 0 }, { stepId: 0 }, { publishedFrame: 0 }, { advancedTicks: 0 },
    { stepState: "pending" }, { stepState: "publishing", publishedFrame: 0, paused: false },
    { restored: true }, { ownerId: 2 },
  ]) expect(valid({ ...completed, ...conflict })).toBe(false);
});
