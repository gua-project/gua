extends SceneTree

# The game, not the remote owner, takes back the simulation when Settings opens.
func _initialize() -> void:
	call_deferred("_start")


func _start() -> void:
	var game = load("res://Main.tscn").instantiate()
	root.add_child(game)
	game.settings_button.pressed.connect(func():
		if not game.ui.set_host_game_time(true, 0.35):
			push_error("Failed to take over the test simulation.")
	)
