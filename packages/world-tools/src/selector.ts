import type { GuaWorldSelector, WorldPrimitive } from "./index.js";

export function selectorFromArguments(args: Record<string, unknown>): GuaWorldSelector {
  const knownKeys = new Set(["id", "kind", "label", "tag", "parentId", "directChild", "visibleToPlayer", "active", "stateKey", "stateValue", "relativeToObjectId", "maxDistance", "limit", "timeoutMs"]);
  for (const key of Object.keys(args)) if (!knownKeys.has(key)) throw new TypeError(`Unknown world selector argument: ${key}.`);
  const result: Record<string, unknown> = {};
  for (const key of ["id", "kind", "label", "tag", "parentId"] as const) {
    if (!Object.prototype.hasOwnProperty.call(args, key)) continue;
    if (typeof args[key] !== "string" || args[key].length === 0) throw new TypeError(`${key} must be a non-empty string.`);
    result[key] = args[key];
  }
  for (const key of ["directChild", "visibleToPlayer", "active"] as const) {
    if (!Object.prototype.hasOwnProperty.call(args, key)) continue;
    if (typeof args[key] !== "boolean") throw new TypeError(`${key} must be a boolean.`);
    result[key] = args[key];
  }
  if (result.directChild === true && result.parentId === undefined) throw new TypeError("parentId is required when directChild is true.");
  const hasStateKey = Object.prototype.hasOwnProperty.call(args, "stateKey");
  const hasStateValue = Object.prototype.hasOwnProperty.call(args, "stateValue");
  if (hasStateKey !== hasStateValue) throw new TypeError("stateKey and stateValue must be supplied together.");
  if (hasStateKey) {
    if (typeof args.stateKey !== "string" || args.stateKey.length === 0) throw new TypeError("stateKey must be a non-empty string.");
    const value = args.stateValue;
    if (value !== null && typeof value !== "string" && typeof value !== "boolean" &&
        (typeof value !== "number" || !Number.isFinite(value)))
      throw new TypeError("stateValue must be a primitive JSON value.");
    if (typeof value === "number" && Number.isInteger(value) && !Number.isSafeInteger(value))
      throw new TypeError("Integer stateValue must be a safely distinguishable JSON number.");
    result.state = { key: args.stateKey, value: value as WorldPrimitive };
  }
  const hasRelative = Object.prototype.hasOwnProperty.call(args, "relativeToObjectId");
  const hasMaxDistance = Object.prototype.hasOwnProperty.call(args, "maxDistance");
  if (hasRelative !== hasMaxDistance) throw new TypeError("relativeToObjectId and maxDistance must be supplied together.");
  if (hasRelative) {
    if (typeof args.relativeToObjectId !== "string" || args.relativeToObjectId.length === 0)
      throw new TypeError("relativeToObjectId must be a non-empty string.");
    if (typeof args.maxDistance !== "number" || !Number.isFinite(args.maxDistance) || args.maxDistance < 0)
      throw new TypeError("maxDistance must be a finite non-negative number.");
    result.near = { relativeToObjectId: args.relativeToObjectId, maxDistance: args.maxDistance };
  }
  if (Object.prototype.hasOwnProperty.call(args, "limit")) {
    if (!hasRelative) throw new TypeError("relativeToObjectId and maxDistance are required when limit is supplied.");
    if (typeof args.limit !== "number" || !Number.isInteger(args.limit) || args.limit < 1 || args.limit > 4294967295)
      throw new TypeError("limit must be an integer from 1 through 4294967295.");
    result.limit = args.limit;
  }
  return result as GuaWorldSelector;
}
