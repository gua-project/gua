# Semantic UI Tree v3 and composite controls

This is the opt-in extension to the [UI protocol](protocol.md#ui-tree).
See the [v3 schema](../schema/ui-tree-v3.schema.json) and the
[paired snapshot and receipt fixture](../fixtures/composite-ui-v1.json).
It applies to runtime UI. World Objects, game input, screenshots and OS input
retain their own authorization boundaries.

## Negotiation and projection

A host advertises its implemented features in `get_version.capabilities`.

| Feature | Meaning | C runtime flag |
| --- | --- | --- |
| `semantic_ui_tree_v3` | Explicit `get_ui_tree_v3` snapshot, schemaVersion 3 | `GUA_UI_FEATURE_TREE_V3` |
| `ui_tree_items_v1` | Tree model, item selection, branch expansion | `GUA_UI_FEATURE_TREE_ITEMS` |
| `ui_popup_menu_v1` | Runtime menus and clickable menu items | `GUA_UI_FEATURE_POPUP_MENU` |
| `ui_dialog_v1` | Dialog contents, button scopes and known modality | `GUA_UI_FEATURE_DIALOG` |

Adapters call `gua_runtime_enable_composite_ui_v1` before serving connections,
with the union of the supported flags. Each control feature implies the v3
snapshot. Enabling a feature never grants any node permissions. Raw core
contexts can read v3 directly. Network clients check the capabilities of
their current connection. Missing extensions yield unsupported for operations
that require them. Continue to use ordinary actions on older controls.

`get_ui_tree`, existing snapshot copy calls and v2 notifications keep the
[v2 shape](../schema/ui-tree.schema.json). A v2 view represents `tree` and
`treeitem` as inert `panel` nodes, retaining their IDs and hierarchy. It omits
`expanded`, `modal` and the two new actions. The v2 roles `menu`, `menuitem`,
`dialog` and `button` remain valid. A v3 consumer must read the extended
snapshot to recover the full action set. V2 and v3 refer to the same
publication, profile, epoch and revision. Binding replacement and a change
visible only in v3 can advance the shared revision. A private change does
not advance the Player revision.

## Roles, action presets and arguments

Role describes meaning for selectors. Each adapter supplies a subset of the
following operations for a particular binding. Support is independent of
current visibility, enabled state, panel hit testing and profile permissions.
A role alone is insufficient to authorize a request.

| Role | Maximum operations | Relevant observed state or content |
| --- | --- | --- |
| `button` | click, focus | label, focused |
| `checkbox`, `radio` | click, focus, set_checked | checked, focused |
| `textbox` | focus, set_value, press_key | value, caret and selection, focused |
| `slider` | focus, set_value | rangeValue, rangeMin, rangeMax |
| `combobox` | focus, select | value, selectedIndex |
| `list` | focus, select, scroll | selectedIndex, scroll offsets and limits |
| `listitem` | select | selected |
| `tablist` | select | selectedIndex |
| `tab` | click, focus, select | selected, focused |
| `scrollarea`, `tree` | scroll | scroll offsets and limits when available |
| `treeitem` | select, plus expand and collapse on branches | selected, expanded on branches |
| `menuitem` | click | checked only for checkable items |
| `dialog` | none | title as label, modal when known |
| `screen`, `panel`, `text`, `image`, `menu` | none | label or text when available |

The [command schema](../schema/commands.schema.json) defines wire arguments.
Click and focus retain `click_node` and `focus_node` on the bridge.
`set_value` accepts the control's value, `set_checked` a boolean, `scroll`
finite deltas and a supported unit, and `press_key` a key and optional
modifiers. Existing selection values retain their meanings. Single-row
`select` targets a tree item and carries **that same node ID** as its value.
A self-select overload supplies it after resolution. The local core normalizes
an empty selection on a tree item to that ID. A different row ID is invalid.
Wire clients must send a nonempty value. For compatibility with older
clients the runtime accepts an omitted or null value only on an unguarded
selection of a projected `tab` or `listitem`. The runtime verifies the
role and enqueues the request under the same lock. This exception never
applies to a tree item or to a parent control.

`expand` and `collapse` take only `nodeId` apart from the transport envelope
and optional [guard](guarded-dispatch-v1.md). They request a final state.
An already satisfied operation completes successfully without a second
transition callback. Neither operation selects a row. A leaf omits
`state.expanded` and both operations. Omitted booleans are unknown,
including when Player field rules suppress them. A known `false` is distinct.

## Ownership and lifetime

* Each node has one ID per snapshot. A `treeitem` belongs to a `tree` or
  another `treeitem`. A `menuitem` belongs to a `menu`, and a submenu belongs
  to the item that opens it. A dialog contains text and ordinary buttons.
  Use direct-child scope to exclude buttons inside nested dialogs.
* Use the owning control's ID and a model key unique within its owner.
  Escape `~` as `~0` and `/` as `~1` in key segments. Treat returned IDs
  as opaque, including shortened IDs. Renaming, translating, sorting or
  recycling a visual row must preserve the model identity. A key with no
  persistent model identity is valid for its current instance only.
* Keep a nonzero, host-local binding generation stable across unchanged
  frames. Replace it on destruction, rebinding or a new popup session, even
  if a replacement has the same public key. Generations stay out of JSON.
  An adapter that rebuilds a logical command in place must change its
  instance token. The adapter owns its signal subscriptions and releases
  them on retirement.
* Collapsed descendants, closed menus and hidden dialogs cannot receive
  actions. Debug can retain hidden nodes with `visible=false`. A destroyed
  node is absent from the next publication. A model row with no layout
  has `bounds: {}`. Scroll into view before operating on it. Player still
  requires every ancestor to be visible and public, even when a scrolled-out
  branch has a child on screen. Never reparent it to bypass that check.
* Menu separators have no target. Clicking an enabled submenu opener shows
  its menu. The host applies check state, close behavior and normal command
  callbacks. Dialog buttons similarly follow the game's confirmation and
  cancellation logic. A front modal blocks background targets, including
  same-name buttons. The host determines whether confirmation closes it.

## Native binding and completion

Existing C enum values, descriptor sizes and v2 entry points are unchanged.
`GUA_ACTION_EXPAND` and `GUA_ACTION_COLLAPSE` are 8 and 9.
`gua_node_descriptor_v5_t` wraps a v4 descriptor and adds `action_mask`,
`lifetime`, `expanded`, `modal` and `bounds_unknown`. Initialize all nested
`struct_size` fields. The state bits are `GUA_NODE_KNOWN_EXPANDED` and
`GUA_NODE_KNOWN_MODAL`. Use `gua_ui_action_preset_v1` for a role default
or `gua_compose_ui_actions_v1` with explicit action values. The bit of
action `n` is `1ULL << n`. Zero explicitly declares no operations.
Duplicates, unknown actions and operations outside the preset fail
composition. V5 rejects invalid bindings, including zero lifetime,
out-of-role state and IDs exceeding 127 UTF-8 bytes. Publish atomically
with `gua_end_frame_checked_v1`. Failed validation leaves the last
completed snapshot intact.

The adapter checks the target on enqueue and again at consumption.
`gua_consume_next_action_request_v1` drains the accepted queue in order.
Pass the authoritative profile for guarded requests. A standalone local
consumer can pass `-1` for ordinary requests without claiming a connection
profile. An unscoped consumer cannot execute guarded requests.
Do not run a second per-control dispatch loop. Live host identity, policy,
visibility, enabled state, occlusion and support must still match before
invoking a handler. Recheck after earlier callbacks in the same frame.
A stale binding never redirects to another item. Private or missing targets
yield node-not-found. Hidden and disabled targets are distinguished where
observable. Missing support and disallowed actions yield unsupported.
Invalid arguments and stale guards preserve their existing errors.

An enqueue rejection has no accepted request. For each accepted request
consume exactly one success or failure with the original `requestId`, action
and node. Core-invalidated requests complete without a host callback.
Do not retry an unconfirmed action, switch sockets to finish it, or infer
completion from a later UI change. Wait separately for the expected UI or
business effect. [Recording](../schema/recording.schema.json) retains the
semantic action and selector. Replay resolves the target again and waits
for a fresh receipt on each step.
