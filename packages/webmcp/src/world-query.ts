import type { GuaWorldSelector } from "gua-world-tools";
import type { GuaInPageCommand } from "./ports.js";

export function worldQueryCommand(selector: GuaWorldSelector): GuaInPageCommand {
  const state = selector.state;
  return compact({
    type: "query_world_objects" as const,
    worldId: selector.id,
    kind: selector.kind,
    label: selector.label,
    tag: selector.tag,
    parentId: selector.parentId,
    directChild: selector.directChild ? 1 as const : undefined,
    visibleToPlayer: filter(selector.visibleToPlayer),
    active: filter(selector.active),
    stateKey: state?.key,
    stateType: state === undefined ? undefined : state.value === null ? 0 as const
      : typeof state.value === "string" ? 1 as const : typeof state.value === "number" ? 2 as const : 3 as const,
    stateString: typeof state?.value === "string" ? state.value : undefined,
    stateNumber: typeof state?.value === "number" ? state.value : undefined,
    stateBool: typeof state?.value === "boolean" ? state.value : undefined,
    relativeToObjectId: selector.near?.relativeToObjectId,
    maxDistance: selector.near?.maxDistance,
    limit: selector.limit,
  }) as GuaInPageCommand;
}

function filter(value: boolean | undefined): 0 | 1 | 2 | undefined {
  return value === undefined ? undefined : value ? 2 : 1;
}

function compact<T extends Record<string, unknown>>(value: T): T {
  return Object.fromEntries(Object.entries(value).filter(([, item]) => item !== undefined)) as T;
}
