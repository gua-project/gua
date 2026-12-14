extends RefCounted

const Ui := preload("res://addons/gua/gua_composite_ui.gd")
const FOLDER := "saves/item/folder~1a~0"
const FILE := "saves/item/slot-7"
const MENU := "Actions/menu"
const MORE := MENU + "/item/200"
const DELETE := MORE + "/menu/item/301"
var sample: Variant
var ui: Variant
var errors: Array[String] = []
var provider_clicks := 0
var provider_open := false
var provider_session := 1


func check(ok: bool, message: String) -> void:
	if not ok:
		errors.append(message)


func snapshot(player := false) -> Dictionary:
	var json: String = ui.get_player_ui_tree_v3_json() if player else ui.get_ui_tree_v3_json()
	var tree: Dictionary = JSON.parse_string(json)
	check(tree.schemaVersion == 3 and tree.nodes.size() > 0, "v3 snapshot")
	var nodes := {}
	for node in tree.nodes:
		check(not nodes.has(node.id), "duplicate " + node.id)
		nodes[node.id] = node
	return nodes


func enqueue(action: String, id: String, extra := {}) -> int:
	var request := {"action": action, "node_id": id}
	request.merge(extra)
	var accepted: Dictionary = ui.enqueue_action(request)
	check(accepted.error_code == 0 and accepted.request_id > 0, "rejected %s %s %s" % [action, id, accepted])
	return accepted.request_id


func complete(request: int, id: String, action: String, error := 0) -> void:
	ui.update("saves")
	var result: Dictionary = ui.poll_action_result(request)
	check(result.get("requestId") == request and result.get("nodeId") == id and result.get("action") == action and
		result.get("succeeded") == (error == 0) and result.get("error") == error, "completion %s %s %s" % [action, id, result])
	check(ui.poll_action_result(request).is_empty(), "double completion")
	ui.update("saves")


func act(action: String, id: String, extra := {}) -> void:
	complete(enqueue(action, id, extra), id, action)


func reject(action: String, id: String, code: int, player := false) -> void:
	var request := {"action": action, "node_id": id}
	var result: Dictionary = ui.enqueue_player_action(request) if player else ui.enqueue_action(request)
	check(result.error_code == code and result.request_id == 0, "expected %d for %s, got %s" % [code, id, result])


func run(scene: SceneTree) -> String:
	sample = preload("res://CompositeUi.tscn").instantiate()
	sample.use_bridge = false
	scene.root.add_child(sample)
	sample.set_process(false)
	ui = sample.ui
	await scene.process_frame
	await scene.process_frame
	ui.update("saves")
	var nodes := snapshot()
	check(JSON.parse_string(ui.get_ui_tree_json()).schemaVersion == 2, "legacy snapshot")
	check(nodes[FOLDER].parentId == "saves" and not nodes[FOLDER].state.expanded, "hide_root")
	check(nodes[FILE].parentId == FOLDER and not nodes[FILE].visible and nodes[FILE].bounds.is_empty(), "collapsed leaf")
	check(not nodes[FILE].state.has("expanded") and not nodes[FILE].actions.has("expand"), "leaf capability")
	check(not snapshot(true).has(FILE), "hidden leaf projected")
	check(nodes["saves/item/first"].label == nodes["saves/item/second"].label, "same-name siblings")
	reject("select", FILE, -3)
	act("expand", FOLDER)
	act("expand", FOLDER)
	check(sample.callbacks.fold == 1 and sample.callbacks.select == 0 and snapshot()[FOLDER].state.expanded, "idempotent expansion")
	act("select", FILE)
	check(sample.selected == 7 and sample.callbacks.select == 1 and snapshot()[FILE].state.selected, "selected model")
	sample.other.move_before(sample.file)
	sample.file.set_text(0, "Save seven")
	ui.update("saves")
	check(snapshot()[FILE].label == "Save seven" and snapshot()[FILE].state.selected, "rename/reorder")
	act("scroll", "saves", {"delta_y": 550.0})
	await scene.process_frame
	ui.update("saves")
	check(not snapshot()[FILE].visible and snapshot()[FILE].bounds.is_empty(), "off-screen bounds")
	reject("select", FILE, -3)
	act("scroll", "saves", {"delta_y": -550.0})
	await scene.process_frame
	ui.update("saves")
	sample.other.set_meta(&"gua_agent_exposure", "private")
	ui.update("saves")
	check(not snapshot(true).has("saves/item/slot-8"), "private row")
	reject("select", "saves/item/slot-8", -2, true)
	sample.other.remove_meta(&"gua_agent_exposure")
	var stale := enqueue("select", FILE)
	sample.folder.collapsed = true
	# Godot moves its own cursor to the parent when a selected row is folded.
	var before_dispatch: int = sample.callbacks.select
	complete(stale, FILE, "select", -3)
	check(sample.callbacks.select == before_dispatch and sample.selected != 7, "collapsed stale callback")
	act("expand", FOLDER)
	act("collapse", FOLDER)
	act("expand", FOLDER)
	check(sample.callbacks.fold == 5, "fold callbacks")
	act("select", FILE)
	check(sample.selected == 7, "reselect after fold")
	reject("click", MORE, -3)
	act("click", "Actions")
	await scene.process_frame
	ui.update("saves")
	check(snapshot()[MENU].visible and snapshot()[MORE + "/menu"].parentId == MORE, "menu ownership")
	reject("click", MENU + "/item/117", -4)
	check(not snapshot()[MENU + "/item/117"].get("state", {}).has("checked"), "unchecked state on ordinary command")
	check(snapshot().values().filter(func(n): return n.get("parentId") == MENU).size() == 3, "published separator")
	sample.menu.set_item_metadata(0, {"agent_exposure": "private"})
	ui.update("saves")
	check(not snapshot(true).has(MENU + "/item/101"), "private command projected")
	reject("click", MENU + "/item/101", -2, true)
	sample.menu.set_item_metadata(0, null)
	ui.update("saves")
	stale = enqueue("click", MENU + "/item/101")
	sample.menu.set_item_id(0, 501)
	complete(stale, MENU + "/item/101", "click", -2)
	check(sample.callbacks.pin == 0 and not snapshot().has(MENU + "/item/101"), "stale index executed a replacement command")
	sample.menu.set_item_id(0, 101)
	ui.update("saves")
	stale = enqueue("click", MENU + "/item/101")
	sample.menu.hide()
	complete(stale, MENU + "/item/101", "click", -2)
	check(sample.callbacks.pin == 0 and sample.callbacks.disabled == 0, "stale menu callback")
	await scene.process_frame
	ui.update("saves")
	act("click", "Actions")
	await scene.process_frame
	ui.update("saves")
	act("click", MENU + "/item/101")
	check(sample.callbacks.pin == 1 and snapshot()[MENU + "/item/101"].state.checked, "check item")
	await scene.process_frame
	ui.update("saves")
	for attempt in 2:
		act("click", "Actions")
		await scene.process_frame
		ui.update("saves")
		act("click", MORE)
		await scene.process_frame
		ui.update("saves")
		act("click", DELETE)
		await scene.process_frame
		ui.update("saves")
		nodes = snapshot()
		check(nodes.Confirmation.state.modal and nodes.Confirmation.visible and not nodes[MENU].visible, "modal open")
		check(nodes["Confirmation/body"].text == "Remove Save 7?" and nodes["Confirmation/ok"].parentId == "Confirmation", "dialog scope")
		var button_bounds: Dictionary = nodes["Confirmation/ok"].bounds
		var ok: Button = sample.confirm.get_ok_button()
		if attempt == 0:
			var queued: Dictionary = ui.enqueue_player_action({"action": "click", "node_id": "Confirmation/ok"})
			check(queued.error_code == 0 and queued.request_id > 0, "queue public dialog button")
			sample.confirm.set_meta(&"gua_agent_exposure", "private")
			ui.update("saves")
			var projected := snapshot(true)
			check(not projected.has("Confirmation") and not projected.has("Confirmation/ok"), "private dialog subtree")
			reject("click", "Confirmation/ok", -2, true)
			sample.confirm.remove_meta(&"gua_agent_exposure")
			complete(queued.request_id, "Confirmation/ok", "click", -2)
			check(sample.callbacks.ok == 0 and sample.saves == [7, 8], "private dialog callback")
		var position: Vector2 = scene.root.get_screen_transform().affine_inverse() * ok.get_screen_transform().origin
		check(Vector2(button_bounds.x, button_bounds.y).is_equal_approx(position), "embedded window button coordinates")
		reject("click", "Actions", -4)
		if attempt == 0:
			sample.top.popup_centered()
			await scene.process_frame
			ui.update("saves")
			reject("click", "Confirmation/ok", -4)
			act("click", "Confirmation/Details/ok")
			await scene.process_frame
			ui.update("saves")
			check(sample.callbacks.top == 1 and sample.callbacks.ok == 0, "frontmost only")
			act("click", "Confirmation/cancel")
			await scene.process_frame
			ui.update("saves")
			check(sample.saves == [7, 8] and sample.callbacks.cancel == 1 and not snapshot().Confirmation.visible, "cancel preserved saves")
		else:
			act("click", "Confirmation/ok")
			check(sample.saves == [8] and sample.callbacks.ok == 1 and not snapshot().has(FILE) and snapshot().has("saves/item/slot-8"), "confirm removed only target")
	check(sample.callbacks.delete == 2, "one callback per activation")
	await _verify_dialog_replacement(scene)
	_verify_providers()
	_verify_sensitive_input()
	await _verify_reparent(scene)
	await _verify_generated_ids(scene)
	_verify_focus_binding()
	var button: Button = sample.confirm.get_ok_button()
	var original_connections := button.pressed.get_connections().size()
	ui.dispose()
	check(button.pressed.get_connections().size() == original_connections - 1, "dialog signal leaked")
	sample.queue_free()
	await scene.process_frame
	return "; ".join(errors)


func _verify_dialog_replacement(scene: SceneTree) -> void:
	var calls := []
	var window := AcceptDialog.new()
	window.name = "Notice"
	window.dialog_text = "Ready"
	sample.add_child(window)
	window.confirmed.connect(func(): calls.append("old"))
	window.popup_centered()
	await scene.process_frame
	ui.update("saves")
	var stale := enqueue("click", "Notice/ok")
	window.hide()
	window.popup_centered()
	await scene.process_frame
	complete(stale, "Notice/ok", "click", -2)
	check(calls.is_empty() and window.visible, "closed dialog accepted old request")
	stale = enqueue("click", "Notice/ok")
	window.free()
	var replacement := AcceptDialog.new()
	replacement.name = "Notice"
	replacement.dialog_text = "Ready"
	replacement.dialog_hide_on_ok = false
	replacement.confirmed.connect(func(): calls.append("new"))
	sample.add_child(replacement)
	replacement.popup_centered()
	await scene.process_frame
	complete(stale, "Notice/ok", "click", -2)
	check(calls.is_empty() and replacement.visible, "replaced dialog accepted old request")
	act("click", "Notice/ok")
	check(calls == ["new"] and replacement.visible, "host hide_on_ok or confirmation was overridden")
	replacement.free()
	await scene.process_frame
	ui.update("saves")
	check(not snapshot().has("Notice/ok"), "removed dialog button present")


func _describe() -> Dictionary:
	var model := Ui.tree("Custom", [Ui.tree_item("a/b", "Branch", false, Callable(), provider_open,
		func(value): provider_open = value, [Ui.tree_item("leaf", "Leaf", false, func(): provider_clicks += 1)])])
	model.items.append(Ui.tree_item("replace", "Replace", false, func(): provider_session += 1))
	model.lifetime = provider_session
	return model


func _verify_providers() -> void:
	var host := Panel.new()
	host.name = "Provider"
	sample.add_child(host)
	check(not ui.register_ui_provider(sample.trigger, _describe), "overrode standard button")
	check(ui.register_ui_provider(host, _describe) and not ui.register_ui_provider(host, _describe), "duplicate registration")
	ui.update("saves")
	act("expand", "Provider/item/a~1b")
	act("select", "Provider/item/leaf")
	check(provider_open and provider_clicks == 1, "provider dispatch")
	# A replaced parent invalidates its logical descendants, even when the
	# old and new models share the same panel, keys and child controls.
	var previous := enqueue("select", "Provider/item/leaf")
	provider_session += 1
	complete(previous, "Provider/item/leaf", "select", -2)
	check(provider_clicks == 1, "replaced owner dispatched an old child request")
	var replace := enqueue("select", "Provider/item/replace")
	var second := enqueue("select", "Provider/item/leaf")
	complete(replace, "Provider/item/replace", "select")
	complete(second, "Provider/item/leaf", "select", -2)
	check(provider_clicks == 1, "same-frame owner replacement reached a stale handler")
	host.set_meta(&"gua_agent_allowed_actions", [])
	ui.update("saves")
	reject("select", "Provider/item/leaf", -5, true)
	var stale := enqueue("select", "Provider/item/leaf")
	check(ui.unregister_ui_provider(host) and ui.register_ui_provider(host, _describe), "rebind")
	complete(stale, "Provider/item/leaf", "select", -2)
	stale = enqueue("select", "Provider/item/leaf")
	host.free()
	complete(stale, "Provider/item/leaf", "select", -2)
	check(provider_clicks == 1 and not snapshot().has("Provider"), "stale provider dispatched")


func _verify_sensitive_input() -> void:
	var host := Panel.new()
	host.name = "Fields"
	sample.add_child(host)
	var field := {"value": ""}
	var describe := func(): return {"role": "panel", "items": [
		{"key": "pin", "role": "textbox", "label": field.value, "text": field.value, "value": field.value,
			"actions": {"set_value": func(request): field.value = request.value}},
		{"key": "info", "role": "text", "text": "Public"}]}
	check(ui.register_ui_provider(host, describe), "custom input registration")
	ui.update("saves")
	var secret := "synthetic-test-value"
	act("set_value", "Fields/item/pin", {"value": secret, "sensitive": true})
	check(field.value == secret, "custom input did not receive sensitive data")
	for json in [ui.get_ui_tree_json(), ui.get_ui_tree_v3_json(), ui.get_player_ui_tree_v3_json()]:
		check(not json.contains(secret), "custom input disclosed a sensitive value")
	check(snapshot(true)["Fields/item/info"].text == "Public", "redacted unrelated field")
	host.free()


func _verify_reparent(scene: SceneTree) -> void:
	var tree := Tree.new()
	tree.name = "Moving"
	tree.position = Vector2(350, 150)
	tree.size = Vector2(200, 120)
	tree.hide_root = true
	tree.select_mode = Tree.SELECT_ROW
	sample.add_child(tree)
	var model := tree.create_item()
	var left: TreeItem = sample._row(model, "left", "Group")
	var right: TreeItem = sample._row(model, "right", "Group")
	var leaf: TreeItem = sample._row(left, "leaf", "Leaf")
	var calls := []
	tree.item_selected.connect(func(): calls.append(tree.get_selected()))
	var move := Button.new()
	move.name = "Move"
	move.pressed.connect(func():
		left.remove_child(leaf)
		right.add_child(leaf))
	sample.add_child(move)
	await scene.process_frame
	await scene.process_frame
	ui.update("saves")
	var change_parent := enqueue("click", "Move")
	var stale := enqueue("select", "Moving/item/leaf")
	complete(change_parent, "Move", "click")
	complete(stale, "Moving/item/leaf", "select", -2)
	check(calls.is_empty() and snapshot()["Moving/item/leaf"].parentId == "Moving/item/right",
		"queued selection followed a reparented TreeItem")
	act("select", "Moving/item/leaf")
	check(calls == [leaf], "live selection after reparent")
	tree.free()
	move.free()


func _verify_generated_ids(scene: SceneTree) -> void:
	var panel := Panel.new()
	panel.name = "保存画面".repeat(12)
	sample.add_child(panel)
	var long_button := Button.new()
	long_button.name = "Open"
	long_button.text = "Long path button"
	panel.add_child(long_button)
	var menu := MenuButton.new()
	menu.name = "項".repeat(41)
	menu.get_popup().add_item("Entry", 9)
	sample.add_child(menu)
	var calls := []
	long_button.pressed.connect(func(): calls.append("long"))
	sample.get_node("Reorder").pressed.connect(func(): calls.append("normal"), CONNECT_ONE_SHOT)
	await scene.process_frame
	ui.update("saves")
	var nodes := snapshot()
	var long_nodes := nodes.values().filter(func(n): return n.get("label") == "Long path button")
	var menus := nodes.values().filter(func(n): return n.get("parentId") == menu.name and n.role == "menu")
	check(long_nodes.size() == 1 and menus.size() == 1, "long path or derived menu ID broke publication")
	if long_nodes.size() == 1:
		var button: Dictionary = long_nodes[0]
		check(button.id.to_utf8_buffer().size() < 128 and nodes.has(button.parentId), "long path parent")
		act("click", button.id)
	act("click", "Reorder")
	check(calls == ["long", "normal"], "long path blocked unrelated clicks")
	panel.free()
	menu.free()
	ui.update("saves")


func _verify_focus_binding() -> void:
	var input := LineEdit.new()
	input.set_meta(&"gua_id", "input")
	sample.add_child(input)
	var button := Button.new()
	button.set_meta(&"gua_id", "other")
	sample.add_child(button)
	var delivered := []
	button.gui_input.connect(func(event):
		if event is InputEventKey:
			delivered.append(event)
	)
	input.grab_focus()
	ui.update("saves")
	var allowed: Dictionary = ui.enqueue_player_action({"action": "press_key", "key": "A"})
	check(allowed.error_code == 0 and allowed.request_id > 0, "implicit key on original input")
	complete(allowed.request_id, "", "press_key")
	var focus: Dictionary = ui.enqueue_player_action({"action": "focus", "node_id": "other"})
	var key: Dictionary = ui.enqueue_player_action({"action": "press_key", "key": "A"})
	check(focus.error_code == 0 and focus.request_id > 0 and key.error_code == 0 and key.request_id > focus.request_id,
		"queue focus and implicit key: %s %s" % [focus, key])
	complete(focus.request_id, "other", "focus")
	check(button.has_focus(), "first request did not transfer focus")
	complete(key.request_id, "", "press_key", -5)
	check(delivered.is_empty(), "implicit Player key reached a different control")
	input.queue_free()
	button.queue_free()
