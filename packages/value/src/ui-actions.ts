/** Numeric C ABI values and in-page action names describe the same event. */
export const uiActionCodes = {
  click: 1, focus: 2, set_value: 3, set_checked: 4, select: 5, scroll: 6, press_key: 7, expand: 8, collapse: 9,
} as const;

export function matchesUiCompletion(
  request: { action: keyof typeof uiActionCodes; nodeId?: string },
  event: { action?: unknown; nodeId?: unknown; succeeded?: unknown; error?: unknown },
  strict = true,
): boolean {
  const actionMatches = event.action === request.action || event.action === uiActionCodes[request.action];
  const nodeMatches = (event.nodeId ?? "") === (request.nodeId ?? "");
  return typeof event.succeeded === "boolean" && (!event.succeeded || !event.error) &&
    (actionMatches || (!strict && event.action === undefined)) &&
    (nodeMatches || (!strict && event.nodeId === undefined));
}
