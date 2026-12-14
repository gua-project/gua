extends Control

# Standard controls need no semantic registration. Ids and model keys are
# optional overrides for tests that must survive reordering and localization.
const Adapter := preload("res://addons/gua/gua_auto_adapter.gd")

var ui := Adapter.new()
var tree := Tree.new()
var trigger := MenuButton.new()
var menu := trigger.get_popup()
var more := PopupMenu.new()
var confirm := ConfirmationDialog.new()
var top := ConfirmationDialog.new()
var status := Label.new()
var events := Label.new()
var folder: TreeItem
var file: TreeItem
var other: TreeItem
var callbacks := {"fold": 0, "select": 0, "pin": 0, "delete": 0, "cancel": 0, "ok": 0, "top": 0, "disabled": 0}
var saves := [7, 8]
var selected := -1
var use_bridge := true


func _ready() -> void:
	tree.name = "Saves"
	tree.set_meta(&"gua_id", "saves")
	tree.position = Vector2(30, 30)
	tree.size = Vector2(280, 240)
	tree.hide_root = true
	tree.select_mode = Tree.SELECT_ROW
	add_child(tree)
	var model := tree.create_item()
	folder = _row(model, "folder/a~", "Folder")
	file = _row(folder, "slot-7", "Save 7")
	other = _row(folder, "slot-8", "Save 8")
	folder.collapsed = true
	_row(model, "first", "Archive")
	_row(model, "second", "Archive")
	_row(model, "secret", "Secret").set_meta(&"gua_agent_exposure", "private")
	for i in 18:
		_row(model, "extra-%d" % i, "Backup %d" % i)
	tree.item_collapsed.connect(func(_item): callbacks.fold += 1)
	tree.item_selected.connect(_selected)

	trigger.name = "Actions"
	trigger.text = "Actions"
	trigger.position = Vector2(330, 30)
	add_child(trigger)
	menu.add_check_item("Pin", 101)
	menu.add_separator()
	menu.add_item("Disabled", 117)
	menu.set_item_disabled(2, true)
	more.name = "More"
	more.add_item("Delete", 301)
	menu.add_submenu_node_item("More", more, 200)
	menu.id_pressed.connect(_command)
	more.id_pressed.connect(_command)

	confirm.name = "Confirmation"
	confirm.title = "Delete save?"
	confirm.dialog_text = "Remove Save 7?"
	confirm.ok_button_text = "OK"
	confirm.cancel_button_text = "Cancel"
	confirm.add_button("Details", false, "details")
	confirm.custom_action.connect(func(_name): top.popup_centered())
	confirm.confirmed.connect(_delete)
	confirm.canceled.connect(_cancel)
	add_child(confirm)
	top.name = "Details"
	top.title = "Details"
	top.dialog_text = "Selected save"
	top.ok_button_text = "OK"
	top.confirmed.connect(func(): callbacks.top += 1)
	confirm.add_child(top)
	status.name = "Result"
	status.position = Vector2(330, 85)
	status.text = "Ready"
	add_child(status)
	var reorder := Button.new()
	reorder.name = "Reorder"
	reorder.text = "Reorder"
	reorder.position = Vector2(440, 30)
	reorder.pressed.connect(func():
		if is_instance_valid(file):
			other.move_before(file))
	add_child(reorder)
	events.name = "Events"
	events.position = Vector2(30, 300)
	add_child(events)

	ui.attach(self)
	ui.update("saves")
	if use_bridge:
		var port := int(OS.get_environment("GUA_BRIDGE_PORT")) if OS.has_environment("GUA_BRIDGE_PORT") else 8765
		if ui.start_inspector_bridge(port):
			print("Gua Inspector bridge listening on %s" % ui.inspector_bridge_url())


func _row(parent: TreeItem, key: String, label: String) -> TreeItem:
	var item := parent.create_child()
	item.set_metadata(0, key)
	item.set_text(0, label)
	return item


func _selected() -> void:
	callbacks.select += 1
	selected = 7 if tree.get_selected() == file else (8 if tree.get_selected() == other else -1)
	status.text = "Selected %d" % selected


func _command(id: int) -> void:
	match id:
		101:
			callbacks.pin += 1
			menu.toggle_item_checked(menu.get_item_index(id))
		117:
			callbacks.disabled += 1
		301:
			callbacks.delete += 1
			if selected == 7:
				confirm.popup_centered()


func _cancel() -> void:
	callbacks.cancel += 1
	status.text = "Kept 7" if saves.has(7) else "Missing 7"


func _delete() -> void:
	callbacks.ok += 1
	if selected == 7 and saves.has(7):
		saves.erase(7)
		file.free()
		selected = -1
		status.text = "Deleted 7"


func _process(_delta: float) -> void:
	events.text = "fold=%d select=%d pin=%d delete=%d cancel=%d ok=%d top=%d disabled=%d saves=%d" % [
		callbacks.fold, callbacks.select, callbacks.pin, callbacks.delete, callbacks.cancel,
		callbacks.ok, callbacks.top, callbacks.disabled, saves.size()]
	ui.update("saves")


func _exit_tree() -> void:
	ui.dispose()
