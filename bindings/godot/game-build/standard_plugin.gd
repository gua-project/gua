@tool
extends "res://addons/gua/editor/plugin.gd"

# The separate opt-in plugin keeps the original addon's enabled state meaningful
# on upgrade. A hidden backup keeps standard assets out of protected exports.
const BACKUP := ROOT + ".standard/"
const DESCRIPTOR := ROOT + "gua.gdextension"
const ACTIVE := BACKUP + "active-descriptor.txt"
const SCRIPTS := ["gua_auto_adapter.gd", "gua_observe_owner.gd", "gua_composite_ui.gd", "gua_spatial.gd", "gua_webmcp_bridge.gd"]

func _prepare(target: String = "") -> bool:
	if OS.get_name() not in ["Windows", "Linux"] or ProjectSettings.has_setting("dotnet/project/assembly_name") or "C#" in ProjectSettings.get_setting("application/config/features", PackedStringArray()):
		push_error("Game Build requires the Windows or Linux GDScript editor. Disable Gua Game Build to use the standard adapter.")
		return false
	if FileAccess.file_exists(DESCRIPTOR):
		if FileAccess.get_sha256(DESCRIPTOR) != FileAccess.get_sha256(BACKUP + "descriptor.txt"):
			push_error("The standard Gua descriptor has local changes. Restore the packaged descriptor before selecting Game Build.")
			return false
		for name: String in SCRIPTS:
			if FileAccess.get_sha256(ROOT + name) != FileAccess.get_sha256(BACKUP + name + ".txt"):
				push_error("Restore the packaged Gua script before switching modes: " + name)
				return false
		if DirAccess.rename_absolute(DESCRIPTOR, ACTIVE) != OK:
			push_error("Cannot disable the standard Gua descriptor.")
			return false
	if not FileAccess.file_exists(ACTIVE):
		push_error("The standard Gua descriptor is missing. Reinstall the complete addon.")
		return false
	var prepared := super._prepare(target)
	if prepared:
		print("Gua Game Build: ", ProjectSettings.get_setting(SETTING, "off"), " ", target if not target.is_empty() else OS.get_name())
	return prepared

func _exit_tree() -> void:
	super._exit_tree()
	# On the first import Godot discovers the development descriptor before
	# enabling editor plugins. A following game launch reads this cached list.
	if FileAccess.file_exists(ACTIVE) and not FileAccess.file_exists(DESCRIPTOR):
		var cache := "res://.godot/extension_list.cfg"
		if FileAccess.file_exists(cache):
			var entries := FileAccess.get_file_as_string(cache).split("\n", false)
			if entries.has(DESCRIPTOR):
				entries.remove_at(entries.find(DESCRIPTOR))
				var file := FileAccess.open(cache, FileAccess.WRITE)
				if file != null:
					for entry in entries:
						file.store_line(entry)

func _disable_plugin() -> void:
	if not FileAccess.file_exists(ACTIVE):
		return
	if FileAccess.file_exists(DESCRIPTOR):
		push_error("A second Gua descriptor exists. Resolve the conflict before restoring standard mode.")
		return
	for name: String in SCRIPTS:
		if not FileAccess.file_exists(BACKUP + name + ".txt"):
			push_error("Missing standard Gua script backup: " + name)
			return
	for name: String in SCRIPTS:
		if DirAccess.copy_absolute(BACKUP + name + ".txt", ROOT + name) != OK:
			push_error("Cannot restore standard Gua script: " + name)
			return
	if DirAccess.rename_absolute(ACTIVE, DESCRIPTOR) != OK:
		push_error("Cannot restore the standard Gua descriptor.")
		return
	if ProjectSettings.get_setting("autoload/GuaGamePolicy", "") in ["*" + POLICY, "*" + WEB_POLICY]:
		remove_autoload_singleton("GuaGamePolicy")
		if ProjectSettings.save() != OK:
			push_error("Cannot save the restored project settings.")
	EditorInterface.get_resource_filesystem().scan()
