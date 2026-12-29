import type { GuaWorldSelector } from "../../packages/world-tools/src/index.js";
import { selectorFromArguments } from "../../packages/world-tools/src/selector.js";
import type { WorldBinding } from "./index.js";

// Read each JS descriptor before starting a native publication. In particular,
// do not let Embind coerce missing coordinates, arbitrary objects or tag lists.
export function worldBinding(source: WorldBinding) {
  const object = { ...source };
  const { state = {}, tags, space } = object;
  const position = { ...object.position };
  if ((space !== "world2d" && space !== "world3d") ||
      !Number.isFinite(position.x) || !Number.isFinite(position.y) ||
      (space === "world3d" ? !("z" in position && Number.isFinite(position.z)) : "z" in position) ||
      typeof object.active !== "boolean" || typeof object.visibleToPlayer !== "boolean" ||
      (object.agentExposure !== undefined && !["auto", "private"].includes(object.agentExposure)) ||
      (tags !== undefined && !Array.isArray(tags)) ||
      !state || typeof state !== "object" || Array.isArray(state)) {
    throw new TypeError("Invalid World descriptor.");
  }
  object.position = position;
  if (tags) object.tags = [...tags];
  const entries = Object.entries(state);
  if (entries.some(([, v]) => Number.isInteger(v) && !Number.isSafeInteger(v))) {
    throw new TypeError("Unsafe World state integer.");
  }
  return { ...object, entries };
}

const fields = new Set(["id", "kind", "label", "tag", "parentId", "directChild", "visibleToPlayer", "active", "limit"]);

// Use the same validation as WebMCP. Keep both keys of a supplied criterion
// even when an untyped JS caller omitted one, so it fails before flattening.
export function worldSelector(selector: GuaWorldSelector) {
  if (!selector || typeof selector !== "object" || Array.isArray(selector)) throw new TypeError("Invalid World selector.");
  const { state, near, ...rest } = selector;
  if (Object.keys(rest).some(key => !fields.has(key))) throw new TypeError("Invalid World selector field.");
  return selectorFromArguments({
    ...Object.fromEntries(Object.entries(rest).filter(([, value]) => value !== undefined)),
    ...(state === undefined ? {} : { stateKey: state?.key, stateValue: state?.value }),
    ...(near === undefined ? {} : { relativeToObjectId: near?.relativeToObjectId, maxDistance: near?.maxDistance }),
  });
}
