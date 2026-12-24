extends Control

const GuaAutoAdapterScript := preload("res://addons/gua/gua_auto_adapter.gd")

@export var start_inspector_bridge_on_ready := true
@export var inspector_bridge_port := 8765

var ui := GuaAutoAdapterScript.new()
var loading := false
var title_label: Label
var start_button: Button
var settings_button: Button
var loading_label: Label
var visual_e2e := false
var v2_e2e := false
var visual_e2e_update_elapsed := 0.0
var actor: Node2D


func _ready() -> void:
	visual_e2e = OS.get_environment("GUA_VISUAL_E2E") == "1"
	v2_e2e = OS.get_environment("GUA_V2_E2E") == "1"
	if OS.has_environment("GUA_BRIDGE_PORT"):
		inspector_bridge_port = int(OS.get_environment("GUA_BRIDGE_PORT"))
	_build_ui()
	ui.attach(self)
	if OS.get_environment("GUA_GAME_TIME_FIXTURE") == "1":
		actor = Node2D.new()
		add_child(actor)
		title_label.text = "Position 0"
		if not ui.configure_game_input_actions("sample", [{
			"id": "right", "description": "Move right", "value_type": "button", "holdable": true,
		}]) or not ui.bind_game_time(_simulate, 20000, GuaAutoAdapterScript.GameTimeScope.LOGIC,
				GuaAutoAdapterScript.GameTimeControl.ALL, 100, 30000, 0.1, 0.9, true, 0.8):
			push_error("Fixed simulation fixture failed to initialize.")
	elif not ui.configure_game_input_actions("sample", [{
		"id": "jump", "description": "Jump", "value_type": "button", "holdable": false,
	}], true):
		push_warning("Failed to publish the sample game input action map.")
	ui.update(_current_screen())

	if start_inspector_bridge_on_ready:
		_start_inspector_bridge()
	if visual_e2e:
		_capture_visual_e2e.call_deferred()


func _simulate(_tick: int, delta: float) -> bool:
	if ui.get_game_input_action_value("right", false):
		actor.position.x += 50.0 * delta
	title_label.text = "Position %d" % roundi(actor.position.x)
	return true


func _process(delta: float) -> void:
	if visual_e2e:
		visual_e2e_update_elapsed += delta
		if visual_e2e_update_elapsed < 0.1:
			return
		visual_e2e_update_elapsed = 0.0
	ui.update(_current_screen())


func _exit_tree() -> void:
	ui.dispose()


func _build_ui() -> void:
	title_label = Label.new()
	title_label.name = "title"
	title_label.text = "Gua GDScript Sample"
	title_label.position = Vector2(420, 220)
	title_label.size = Vector2(440, 56)
	title_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	add_child(title_label)

	start_button = Button.new()
	start_button.name = "start"
	start_button.text = "Start Game"
	start_button.position = Vector2(512, 312)
	start_button.size = Vector2(256, 56)
	start_button.set_meta(&"gua_agent_allowed_actions", ["click"])
	start_button.pressed.connect(_show_loading)
	add_child(start_button)

	settings_button = Button.new()
	settings_button.name = "settings"
	settings_button.text = "Settings"
	settings_button.position = Vector2(512, 384)
	settings_button.size = Vector2(256, 56)
	add_child(settings_button)

	loading_label = Label.new()
	loading_label.name = "loading"
	loading_label.text = "Loading..."
	loading_label.position = Vector2(544, 328)
	loading_label.size = Vector2(192, 48)
	loading_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	loading_label.visible = false
	add_child(loading_label)

	if visual_e2e:
		_build_visual_e2e_controls()
	if v2_e2e:
		_build_v2_e2e_controls()


func _build_visual_e2e_controls() -> void:
	if OS.get_environment("GUA_VISUAL_E2E_DIFF") == "1":
		title_label.text = "Gua Visual Difference"

	var input := LineEdit.new()
	input.name = "visual_password"
	input.set_meta("gua_id", "visual-password")
	input.set_meta("gua_sensitive", true)
	input.secret = true
	input.placeholder_text = "Password"
	input.position = Vector2(512, 456)
	input.size = Vector2(256, 40)
	add_child(input)

	var checkbox := CheckBox.new()
	checkbox.name = "visual_checkbox"
	checkbox.set_meta("gua_id", "visual-checkbox")
	checkbox.text = "Enable visual mode"
	checkbox.position = Vector2(512, 512)
	checkbox.size = Vector2(256, 40)
	add_child(checkbox)

	var select := OptionButton.new()
	select.name = "visual_select"
	select.set_meta("gua_id", "visual-select")
	select.add_item("Alpha")
	select.add_item("Beta")
	select.position = Vector2(512, 568)
	select.size = Vector2(256, 40)
	add_child(select)


func _build_v2_e2e_controls() -> void:
	var form := VBoxContainer.new()
	form.name = "V2Form"
	form.set_meta("gua_id", "v2-form")
	form.position = Vector2(32, 32)
	form.size = Vector2(360, 620)
	add_child(form)

	var user_name := LineEdit.new()
	user_name.name = "UserNameLine"
	user_name.set_meta("gua_id", "v2-user-name")
	user_name.placeholder_text = "User name"
	form.add_child(user_name)

	var secret := LineEdit.new()
	secret.name = "SecretLine"
	secret.set_meta("gua_id", "v2-secret")
	secret.set_meta("gua_sensitive", true)
	secret.secret = true
	form.add_child(secret)

	var notes := TextEdit.new()
	notes.name = "NotesText"
	notes.set_meta("gua_id", "v2-notes")
	notes.custom_minimum_size = Vector2(340, 80)
	form.add_child(notes)

	var provider := OptionButton.new()
	provider.name = "ProviderOption"
	provider.set_meta("gua_id", "v2-provider")
	provider.add_item("local")
	provider.add_item("google")
	form.add_child(provider)

	var remember := CheckBox.new()
	remember.name = "RememberMe"
	remember.set_meta("gua_id", "v2-remember")
	remember.text = "Remember me"
	form.add_child(remember)

	var servers := ItemList.new()
	servers.name = "ServerList"
	servers.set_meta("gua_id", "v2-servers")
	servers.add_item("Tokyo")
	servers.add_item("Osaka")
	servers.custom_minimum_size = Vector2(340, 80)
	form.add_child(servers)

	var tabs := TabContainer.new()
	tabs.name = "SettingsTabs"
	tabs.set_meta("gua_id", "v2-tabs")
	tabs.custom_minimum_size = Vector2(340, 90)
	var general := Control.new()
	general.name = "General"
	tabs.add_child(general)
	var advanced := Control.new()
	advanced.name = "Advanced"
	tabs.add_child(advanced)
	form.add_child(tabs)

	var scroll := ScrollContainer.new()
	scroll.name = "ManagementContent"
	scroll.set_meta("gua_id", "v2-scroll")
	scroll.custom_minimum_size = Vector2(340, 100)
	var content := Control.new()
	content.custom_minimum_size = Vector2(700, 700)
	scroll.add_child(content)
	form.add_child(scroll)


func _capture_visual_e2e() -> void:
	await get_tree().process_frame
	await get_tree().process_frame
	await RenderingServer.frame_post_draw
	ui.update(_current_screen())
	var result := ui.capture_viewport_screenshot()
	if not result.get("ok", false):
		push_error("Gua real-renderer visual E2E capture failed: %s" % result)
	else:
		print("GUA_VISUAL_E2E_CAPTURED %sx%s" % [result.get("width", 0), result.get("height", 0)])


func _show_loading() -> void:
	loading = true
	title_label.visible = false
	start_button.visible = false
	start_button.disabled = true
	settings_button.visible = false
	settings_button.disabled = true
	loading_label.visible = true
	ui.update(_current_screen())


func _start_inspector_bridge() -> void:
	if ui.start_inspector_bridge(inspector_bridge_port):
		print("Gua Inspector bridge listening on %s" % ui.inspector_bridge_url())
		return

	push_warning("Failed to start Gua Inspector bridge on ws://127.0.0.1:%d" % inspector_bridge_port)


func _current_screen() -> String:
	return "loading" if loading else "title"
