extends RefCounted

# Host-side semantic bindings. The adapter still owns the frame, authorization
# and exactly one completion per request. No callback crosses the native ABI.
var front: Node
var _root: Control
var _providers: Dictionary = {}
var _windows: Dictionary = {}
var _seen_windows: Dictionary = {}
var _previous: Dictionary = {}
var _current: Dictionary = {}
var _generation := 0
var _modal_roots: Array[Control] = []
const SENSITIVE_ITEMS := &"_gua_sensitive_items"


static func escape_key(key: Variant) -> String:
	return str(key).replace("~", "~0").replace("/", "~1")


# Fit before storing a binding, deriving children or connecting signals.
# The C request/result buffers have room for 127 UTF-8 bytes plus NUL.
static func fit_id(id: String) -> String:
	return id if id.to_utf8_buffer().size() < 128 else "id/" + id.sha256_text()


static func item_id(owner: String, key: Variant) -> String:
	return fit_id(owner + "/item/" + escape_key(key))


static func window_id(root: Control, window: Window) -> String:
	return fit_id(str(window.get_meta(&"gua_id", root.get_path_to(window))))


static func visible(host: Node) -> bool:
	if not is_instance_valid(host) or not host.is_inside_tree() or host.is_queued_for_deletion():
		return false
	if host is Control and not host.is_visible_in_tree():
		return false
	var ancestor := host
	while ancestor != null:
		if ancestor.is_queued_for_deletion() or (ancestor is Window and not ancestor.visible):
			return false
		ancestor = ancestor.get_parent()
	return true


static func _viewport_transform(control: Control) -> Transform2D:
	var window := control.get_window()
	if window != null and window.is_embedded():
		return control.get_tree().root.get_screen_transform().affine_inverse() * control.get_screen_transform()
	return control.get_global_transform_with_canvas()


static func control_bounds(control: Control) -> Rect2:
	return _viewport_transform(control) * Rect2(Vector2.ZERO, control.size)


func _next() -> int:
	_generation += 1
	return _generation


func begin(root: Control) -> void:
	_root = root
	_previous = _current
	_current = {}
	_seen_windows.clear()
	_modal_roots.clear()
	for key in _providers.keys():
		var entry: Dictionary = _providers[key]
		var host: Control = entry.host.get_ref()
		if host == null or not entry.describe.is_valid() or host.is_queued_for_deletion():
			_providers.erase(key)
			continue
		if host != root and not root.is_ancestor_of(host):
			continue
		entry.model = entry.describe.call()
		if _is_modal(entry.model):
			_modal_roots.append(host)
	front = _front_window()


func finish() -> void:
	for key in _windows.keys():
		if not _seen_windows.has(key):
			_forget_window(key)
	_previous.clear()


func dispose() -> void:
	for key in _windows.keys():
		_forget_window(key)
	_providers.clear()
	_current.clear()
	_previous.clear()
	_modal_roots.clear()
	_root = null
	front = null


func _front_window() -> Node:
	var window := Window.get_focused_window()
	while is_instance_valid(window) and window != _root.get_window():
		if visible(window) and (window is PopupMenu or window.exclusive):
			return window
		window = window.get_parent().get_window() if window.get_parent() != null else null
	var top: Control
	for host in _modal_roots:
		if visible(host) and (top == null or host.z_index > top.z_index or (host.z_index == top.z_index and host.is_greater_than(top))):
			top = host
	return top


func blocked(host: Node) -> bool:
	return is_instance_valid(front) and host != front and not front.is_ancestor_of(host)


static func _is_modal(model: Variant) -> bool:
	return model is Dictionary and model.get("role") == "dialog" and model.get("modal", false) and model.get("visible", true)


func blocked_now(host: Node) -> bool:
	# An earlier callback in the same drain may have opened a custom overlay.
	_modal_roots.clear()
	for entry in _providers.values():
		var current: Control = entry.host.get_ref()
		if current != null and visible(current) and (current == _root or _root.is_ancestor_of(current)) and entry.describe.is_valid():
			if _is_modal(entry.describe.call()):
				_modal_roots.append(current)
	front = _front_window()
	return blocked(host)


func _changed(key: int, model: bool) -> void:
	if _windows.has(key):
		_windows[key].epoch = _next()
		if model:
			_windows[key].model = _next()


func _watch(window: Window) -> Dictionary:
	var key := window.get_instance_id()
	_seen_windows[key] = true
	if not _windows.has(key):
		var seen := {"host": weakref(window), "epoch": _next(), "model": _next()}
		seen.visibility = _changed.bind(key, false)
		window.visibility_changed.connect(seen.visibility)
		if window is PopupMenu:
			seen.changed = _changed.bind(key, true)
			window.menu_changed.connect(seen.changed)
		_windows[key] = seen
	return _windows[key]


func _forget_window(key: int) -> void:
	var entry: Dictionary = _windows[key]
	var window: Window = entry.host.get_ref()
	if window != null:
		if window.visibility_changed.is_connected(entry.visibility):
			window.visibility_changed.disconnect(entry.visibility)
		if window is PopupMenu and window.menu_changed.is_connected(entry.changed):
			window.menu_changed.disconnect(entry.changed)
	_windows.erase(key)


func lifetime(id: String, target: Dictionary) -> int:
	var host: Node = target.host
	var window := host.get_window()
	var instance := host.get_instance_id()
	var epoch := 0
	if is_instance_valid(window) and _windows.has(window.get_instance_id()):
		epoch = _windows[window.get_instance_id()].epoch
		target.window_epoch = epoch
	var identity := [instance, epoch, target.get("identity"), target.get("registration")]
	var prior: Dictionary = _previous.get(id, {})
	var token: int = prior.token if prior.get("identity") == identity else _next()
	_current[id] = {"identity": identity, "token": token}
	return token


func still_bound(target: Dictionary) -> bool:
	if not target.has("window_epoch"):
		return true
	var window: Window = target.host.get_window()
	return is_instance_valid(window) and _windows.get(window.get_instance_id(), {}).get("epoch") == target.window_epoch


static func _policy(source: Object) -> Dictionary:
	return {
		"agent_exposure": str(source.get_meta(&"gua_agent_exposure", "auto")),
		"agent_field_rules": source.get_meta(&"gua_agent_field_rules", []),
		"agent_allowed_actions": source.get_meta(&"gua_agent_allowed_actions", []),
		"agent_allowed_actions_set": source.has_meta(&"gua_agent_allowed_actions"),
	}


static func _restrict(descriptor: Dictionary, policy: Dictionary) -> void:
	if policy.get("agent_exposure") == "private":
		descriptor.agent_exposure = "private"
	if policy.get("agent_allowed_actions_set", policy.has("agent_allowed_actions")):
		var allowed: Array = policy.agent_allowed_actions
		if descriptor.get("agent_allowed_actions_set", false):
			allowed = allowed.filter(func(action): return descriptor.agent_allowed_actions.has(action))
		descriptor.agent_allowed_actions = allowed
		descriptor.agent_allowed_actions_set = true
	# Apply the host's field rules last. A provider cannot unmask its owner.
	descriptor.agent_field_rules = policy.get("agent_field_rules", []) + descriptor.get("agent_field_rules", [])


static func _row_key(item: TreeItem) -> String:
	var key: Variant = item.get_meta(&"gua_id") if item.has_meta(&"gua_id") else item.get_metadata(0)
	if key is Dictionary:
		key = key.get("gua_id", key.get("id"))
	if key is int or ((key is String or key is StringName) and not str(key).is_empty()):
		return str(key)
	return "@" + str(item.get_instance_id())


static func _row_rect(tree: Tree, item: TreeItem) -> Rect2:
	if not visible(tree) or not item.is_visible_in_tree():
		return Rect2()
	var parent := item.get_parent()
	while parent != null:
		if parent.collapsed and not (tree.hide_root and parent == tree.get_root()):
			return Rect2()
		parent = parent.get_parent()
	var area := tree.get_item_area_rect(item).intersection(Rect2(Vector2.ZERO, tree.size))
	if not area.has_area() or tree.get_item_at_position(area.get_center()) != item:
		return Rect2()
	return _viewport_transform(tree) * area


func collect_tree(ui: RefCounted, tree: Tree, owner: String) -> void:
	var root := tree.get_root()
	if root == null:
		return
	if tree.hide_root:
		for child in root.get_children():
			_collect_row(ui, tree, child, owner, owner)
	else:
		_collect_row(ui, tree, root, owner, owner)


# A callback earlier in the same drain can move a live item, change the
# parent's key, or replace the hidden root without publishing a new frame.
static func _row_identity(tree: Tree, item: TreeItem) -> Array:
	var path := [tree.hide_root]
	while item != null:
		path.append(item.get_instance_id())
		path.append(_row_key(item))
		item = item.get_parent()
	return path


func _collect_row(ui: RefCounted, tree: Tree, item: TreeItem, owner: String, parent: String) -> void:
	var key := _row_key(item)
	var id := item_id(owner, key)
	var bounds := _row_rect(tree, item)
	var branch := item.get_child_count() > 0
	var descriptor := _policy(tree)
	_restrict(descriptor, _policy(item))
	if tree.hide_root:
		_restrict(descriptor, _policy(tree.get_root()))
	var actions := []
	if item.is_selectable(0) and tree.select_mode != Tree.SELECT_MULTI:
		actions.append("select")
	if branch:
		descriptor.expanded = not item.collapsed
		if not tree.hide_folding and not item.is_folding_disabled():
			actions.append_array(["expand", "collapse"])
	descriptor.merge({
		"id": id, "role": "treeitem", "parent_id": parent, "label": item.get_text(0),
		"text": item.get_text(0), "selected": item.is_selected(0), "actions": actions,
		"visible": bounds.has_area(), "enabled": ui._control_enabled(tree) and not actions.is_empty(),
		"bounds": bounds, "bounds_unknown": not bounds.has_area(),
	})
	ui._bind_node(descriptor, {"kind": "row", "host": tree, "item": item, "identity": _row_identity(tree, item)})
	for child in item.get_children():
		_collect_row(ui, tree, child, owner, id)


func _apply_row(target: Dictionary, request: Dictionary) -> int:
	var tree: Tree = target.host
	if not is_instance_valid(target.item):
		return -2
	var item: TreeItem = target.item
	if item.get_tree() != tree or _row_identity(tree, item) != target.identity:
		return -2
	if int(request.observation_profile) == 1:
		var ancestor := item
		while ancestor != null:
			if ancestor.get_meta(&"gua_agent_exposure", "auto") == "private":
				return -2
			if ancestor != item and not (tree.hide_root and ancestor == tree.get_root()) and not _row_rect(tree, ancestor).has_area():
				return -2
			if (ancestor == item or (tree.hide_root and ancestor == tree.get_root())) and ancestor.has_meta(&"gua_agent_allowed_actions") and not ancestor.get_meta(&"gua_agent_allowed_actions").has(request.action):
				return -5
			ancestor = ancestor.get_parent()
	if not _row_rect(tree, item).has_area():
		return -3
	if tree.mouse_filter == Control.MOUSE_FILTER_IGNORE:
		return -4
	if request.action == "select":
		if not item.is_selectable(0) or tree.select_mode == Tree.SELECT_MULTI:
			return -5
		item.select(0)
		return 0
	if item.get_child_count() == 0 or tree.hide_folding or item.is_folding_disabled():
		return -5
	var collapse: bool = request.action == "collapse"
	if item.collapsed != collapse:
		item.collapsed = collapse
	return 0


func popup(ui: RefCounted, menu: PopupMenu, id: String, parent: String) -> void:
	if not is_instance_valid(menu) or menu.is_native_menu() or not menu.is_embedded() or _seen_windows.has(menu.get_instance_id()):
		return
	var tracked := _watch(menu)
	var descriptor := _policy(menu)
	descriptor.merge({"id": id, "role": "menu", "parent_id": parent, "label": menu.title if not menu.title.is_empty() else str(menu.name),
		"bounds": Rect2(menu.position, menu.size), "visible": visible(menu), "enabled": true})
	ui._bind_node(descriptor, {"host": menu})
	var counts := {}
	for i in menu.item_count:
		var command := menu.get_item_id(i)
		counts[command] = counts.get(command, 0) + 1
	for i in menu.item_count:
		if menu.is_item_separator(i):
			continue
		var metadata: Variant = menu.get_item_metadata(i)
		var command := menu.get_item_id(i)
		var key: Variant = command if counts[command] == 1 and command != i else "@%s-%s" % [tracked.model, i]
		var row := _policy(menu)
		if metadata is Dictionary:
			key = metadata.get("gua_id", key)
			_restrict(row, metadata)
		var item := item_id(id, key)
		row.merge({"id": item, "parent_id": id, "role": "menuitem", "label": menu.get_item_text(i),
			"bounds": Rect2(), "bounds_unknown": true, "visible": visible(menu),
			"enabled": not menu.is_item_disabled(i)})
		if menu.is_item_checkable(i) or menu.is_item_radio_checkable(i):
			row.checked = menu.is_item_checked(i)
		ui._bind_node(row, {"kind": "menu", "host": menu, "index": i, "command": command,
			"identity": tracked.model})
		var submenu := menu.get_item_submenu_node(i)
		if submenu != null:
			popup(ui, submenu, fit_id(item + "/menu"), item)


func _menu_error(target: Dictionary, request: Dictionary) -> int:
	if not is_instance_valid(target.host) or not still_bound(target):
		return -2
	var menu: PopupMenu = target.host
	var i: int = target.index
	if not visible(menu):
		return -3
	if not menu.is_embedded() or menu.is_native_menu():
		return -5
	if i >= menu.item_count or menu.get_item_id(i) != target.command or menu.is_item_separator(i) or _windows[menu.get_instance_id()].model != target.identity:
		return -2
	if int(request.observation_profile) == 1:
		var data: Variant = menu.get_item_metadata(i)
		if data is Dictionary:
			if data.get("agent_exposure") == "private":
				return -2
			if data.has("agent_allowed_actions") and not data.agent_allowed_actions.has("click"):
				return -5
	if not menu.has_focus() or menu.is_item_disabled(i):
		return -4
	return 0


func _apply_menu(target: Dictionary, request: Dictionary) -> int:
	var error := _menu_error(target, request)
	if error != 0:
		return error
	var menu: PopupMenu = target.host
	var i: int = target.index
	var submenu := menu.get_item_submenu_node(i)
	menu.set_focused_item(i)
	error = _menu_error(target, request)
	if error != 0:
		return error
	if menu.get_focused_item() != i:
		return -4
	# An embedded Window receives ui_accept via its parent viewport. This runs
	# Godot's normal submenu, hide-on-selection and index/id signal machinery.
	var observed := []
	var listener := func(index: int): observed.append(index)
	menu.index_pressed.connect(listener, CONNECT_ONE_SHOT)
	var accept := InputEventAction.new()
	accept.action = &"ui_accept"
	accept.pressed = true
	var viewport := menu.get_parent().get_viewport()
	while viewport is Window and viewport.is_embedded():
		viewport = viewport.get_parent().get_viewport()
	viewport.push_input(accept, true)
	if is_instance_valid(menu) and menu.index_pressed.is_connected(listener):
		menu.index_pressed.disconnect(listener)
	if is_instance_valid(submenu):
		return 0 if submenu.visible and observed.is_empty() else -5
	return 0 if observed == [i] else -5


func dialog_window(ui: RefCounted, dialog: AcceptDialog, parent: String) -> void:
	_watch(dialog)
	var id := window_id(_root, dialog)
	var descriptor := _policy(dialog)
	descriptor.merge({"id": id, "parent_id": parent, "role": "dialog", "label": dialog.title,
		"bounds": Rect2(dialog.position, dialog.size), "visible": visible(dialog),
		"enabled": true, "modal": dialog.exclusive})
	ui._bind_node(descriptor, {"host": dialog})
	ui._collect_control(dialog.get_label(), id, id + "/body")
	var ok := dialog.get_ok_button()
	for button in ok.get_parent().get_children(true):
		if not button is BaseButton:
			continue
		var key := "ok" if button == ok else "@" + str(button.get_instance_id())
		if dialog is ConfirmationDialog and button == dialog.get_cancel_button():
			key = "cancel"
		ui._collect_control(button, id, id + "/" + escape_key(button.get_meta(&"gua_id", key)))
	for child in dialog.get_children():
		ui._collect_child(child, id)


# Public presets for existing game UI. The host owns the full subtree while
# registered, so its physical children are never also published as raw controls.
static func tree(label: String, items: Array) -> Dictionary:
	return {"role": "tree", "label": label, "items": items}


static func tree_item(key: Variant, label: String, selected: bool, select: Callable,
		expanded: Variant = null, set_expanded := Callable(), children: Array = []) -> Dictionary:
	var row := {"key": key, "role": "treeitem", "label": label, "selected": selected, "items": children, "actions": {}}
	if select.is_valid():
		row.actions.select = func(_r): return select.call()
	if expanded != null and not children.is_empty():
		row.expanded = expanded
		if set_expanded.is_valid():
			row.actions.expand = func(_r): return set_expanded.call(true)
			row.actions.collapse = func(_r): return set_expanded.call(false)
	return row


static func menu(label: String, items: Array) -> Dictionary:
	return {"role": "menu", "label": label, "items": items}


static func menu_item(key: Variant, label: String, click: Callable, checked: Variant = null) -> Dictionary:
	var row := {"key": key, "role": "menuitem", "label": label, "actions": {"click": func(_r): return click.call()}}
	if checked != null:
		row.checked = checked
	return row


static func dialog(title: String, body: String, buttons: Array, modal: Variant = null) -> Dictionary:
	var value := {"role": "dialog", "label": title,
		"items": [{"key": "body", "role": "text", "label": body, "text": body}] + buttons}
	if modal != null:
		value.modal = modal
	return value


static func button(key: Variant, control: BaseButton) -> Dictionary:
	return {"key": key, "role": "button", "label": control.text, "control": control}


func register(host: Control, describe: Callable) -> bool:
	if not describe.is_valid() or _providers.has(host.get_instance_id()):
		return false
	for entry in _providers.values():
		var other: Control = entry.host.get_ref()
		if other != null and (host.is_ancestor_of(other) or other.is_ancestor_of(host)):
			return false
	_providers[host.get_instance_id()] = {"host": weakref(host), "describe": describe, "registration": _next()}
	return true


func unregister(host: Control) -> bool:
	return is_instance_valid(host) and _providers.erase(host.get_instance_id())


func _flatten(host: Control, owner: String, model: Variant, parent: String, rows: Dictionary,
		root: bool, shown: bool, enabled: bool, inherited: Dictionary, depth := 0) -> bool:
	if not model is Dictionary or not model.get("role") is String or depth > 128:
		return false
	if not model.get("actions", {}) is Dictionary or not model.get("items", []) is Array:
		return false
	for name in ["visible", "enabled", "expanded", "modal", "selected", "checked"]:
		if model.has(name) and not model[name] is bool:
			return false
	if model.has("expanded") and (model.role != "treeitem" or model.get("items", []).is_empty()):
		return false
	if model.has("modal") and model.role != "dialog":
		return false
	var id := owner if root else item_id(owner, model.get("key", ""))
	if (not root and str(model.get("key", "")).is_empty()) or rows.has(id):
		return false
	var control: Control = host
	if model.has("control"):
		if not is_instance_valid(model.control) or not model.control is Control or not host.is_ancestor_of(model.control):
			return false
		control = model.control
	var active: bool = enabled and bool(model.get("enabled", true)) and not (control is BaseButton and control.disabled)
	var displayed := shown and visible(control) and bool(model.get("visible", true))
	var handlers: Dictionary = model.get("actions", {})
	for action in handlers:
		if not handlers[action] is Callable or not handlers[action].is_valid():
			return false
	var descriptor := inherited.duplicate()
	var ancestor: Node = control
	while ancestor != null and ancestor != host:
		_restrict(descriptor, _policy(ancestor))
		ancestor = ancestor.get_parent()
	_restrict(descriptor, model)
	var button_target: bool = control is BaseButton and model.role in ["button", "menuitem"]
	if button_target and not handlers.is_empty():
		return false
	if control != host:
		for existing in rows.values():
			if existing.physical == control:
				return false
	descriptor.merge({"id": id, "role": model.role, "label": str(model.get("label", "")),
		"visible": displayed, "enabled": active, "actions": ["click"] if button_target else handlers.keys(),
		"bounds": control_bounds(control) if root or control != host else Rect2(), "bounds_unknown": not root and control == host})
	if not parent.is_empty():
		descriptor.parent_id = parent
	for field in ["expanded", "selected", "checked", "modal", "text", "value", "focused", "range_value", "range_min", "range_max"]:
		if model.has(field):
			descriptor[field] = model[field]
	# Logical fields on the same panel can be sensitive independently.
	var field_key := "" if root else str(model.key)
	var sensitive: bool = control.get_meta(&"gua_sensitive", false) or host.get_meta(SENSITIVE_ITEMS, {}).has(field_key)
	if sensitive:
		descriptor.label = id
		for field in ["text", "value", "range_value"]:
			descriptor.erase(field)
	# One handler may replace an owner before the next request in this
	# frame. Carry the ancestor generations into the live comparison too.
	var identity: Array = [] if root else rows[parent].identity
	rows[id] = {"descriptor": descriptor, "handlers": handlers, "button": control if button_target else null,
		"physical": control if control != host else null, "field_key": field_key, "sensitive": sensitive,
		"identity": identity + [control.get_instance_id(), model.get("lifetime", 1), model.role, parent]}
	var policy := _policy(host)
	if descriptor.get("agent_exposure") == "private":
		policy.agent_exposure = "private"
	for child in model.get("items", []):
		if not _flatten(host, owner, child, id, rows, false, displayed and bool(model.get("expanded", true)),
				active, policy, depth + 1):
			return false
	return true


func collect_provider(ui: RefCounted, host: Control, owner: String, parent: String) -> bool:
	var entry: Dictionary = _providers.get(host.get_instance_id(), {})
	if entry.is_empty():
		return false
	var rows := {}
	if not _flatten(host, owner, entry.model, parent, rows, true, true, true, _policy(host)):
		# An invalid provider owns no actionable nodes, including physical fallback.
		return true
	for id in rows:
		var row: Dictionary = rows[id]
		ui._bind_node(row.descriptor, {"kind": "provider", "host": host, "owner": owner, "parent": parent,
			"identity": row.identity, "registration": entry.registration})
		if row.button != null:
			ui.buttons_by_id[id] = row.button
			ui._connect_button(row.button, id)
	return true


func apply(ui: RefCounted, id: String, target: Dictionary, request: Dictionary) -> int:
	if target.kind == "row":
		return _apply_row(target, request)
	if target.kind == "menu":
		return _apply_menu(target, request)
	var host: Control = target.host
	var entry: Dictionary = _providers.get(host.get_instance_id(), {})
	if entry.get("registration") != target.registration or not entry.describe.is_valid():
		return -2
	var rows := {}
	if not _flatten(host, target.owner, entry.describe.call(), target.parent, rows, true, true, true, _policy(host)):
		return -2
	var row: Dictionary = rows.get(id, {})
	if row.is_empty() or row.identity != target.identity:
		return -2
	var descriptor: Dictionary = row.descriptor
	if int(request.observation_profile) == 1:
		if descriptor.agent_exposure == "private":
			return -2
		if descriptor.agent_allowed_actions_set and not descriptor.agent_allowed_actions.has(request.action):
			return -5
		if request.action == "press_key" and str(request.node_id).is_empty() and not descriptor.get("focused", false):
			return -5
	if not descriptor.visible:
		return -3
	if not descriptor.enabled:
		return -4
	if not descriptor.actions.has(request.action):
		return -5
	if row.button != null:
		return ui._click_button(row.button, id)
	if request.action in ["expand", "collapse"] and descriptor.get("expanded") == (request.action == "expand"):
		return 0
	if request.action == "set_value" and request.get("sensitive", false):
		# Mark before calling game code, which can publish or unregister immediately.
		var fields: Dictionary = host.get_meta(SENSITIVE_ITEMS, {})
		fields[row.field_key] = true
		host.set_meta(SENSITIVE_ITEMS, fields)
		if row.physical != null:
			row.physical.set_meta(&"gua_sensitive", true)
		elif row.field_key.is_empty():
			host.set_meta(&"gua_sensitive", true)
	if row.sensitive:
		request.sensitive = true
	var applied: Variant = row.handlers[request.action].call(request)
	return -5 if applied is bool and not applied else 0
