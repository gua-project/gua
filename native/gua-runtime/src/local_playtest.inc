// Included by runtime.cpp only in remote-enabled development and QA builds.
// The two listeners share one context. Only the keyed listener can use Debug
// Observe and game time. Its action map, guard and input pump remain Player.
namespace {
std::string control_version_locked(gua_runtime_t* runtime)
{
    auto version = decorate_version_json(runtime, core_version_json());
    constexpr std::string_view marker = "\"capabilities\":[";
    const auto at = version.find(marker);
    if (at == std::string::npos) return "{}";
    const auto begin = at + marker.size();
    const auto end = version.find(']', begin);
    if (end == std::string::npos) return "{}";
    std::string caps = "\"version_v1\",\"local_playtest_v1\",\"observe_v1\",\"guarded_dispatch_v1\"";
    if (runtime->playtest_simulation) caps += ",\"game_time_v1\"";
    const auto input = effective_game_input_capabilities(runtime, GUA_OBSERVATION_PROFILE_PLAYER);
    if (input & GUA_RUNTIME_GAME_INPUT_SEMANTIC) caps += ",\"semantic_game_input_v1\"";
    if (input & GUA_RUNTIME_GAME_INPUT_KEYBOARD) caps += ",\"raw_keyboard_input_v1\"";
    if (input & (GUA_RUNTIME_GAME_INPUT_SEMANTIC | GUA_RUNTIME_GAME_INPUT_KEYBOARD))
        caps += ",\"game_input_lease_v1\"";
    version.replace(begin, end - begin, caps);
    return version;
}

std::unique_ptr<gua::ws::BridgeServer> make_playtest_control(gua_runtime_t* runtime,
    const gua::ws::BridgeHandlers& player, int port, const char* key)
{
    // Build an allowlist, so new Inspector mutations cannot silently appear
    // here. BridgeServer authenticates before allocating owners or pushing data.
    gua::ws::BridgeHandlers control;
    control.create_observe_client = [runtime] {
        return create_observe_client(runtime, GUA_OBSERVATION_PROFILE_DEBUG, true);
    };
    control.release_observe_client = player.release_observe_client;
    control.observe_command = observe_handler(runtime, true);
    control.get_snapshot_json = player.get_snapshot_json;
    control.get_ui_tree_json = player.get_ui_tree_json;
    control.get_logs_json = player.get_logs_json;
    control.get_screenshot_json = player.get_screenshot_json;
    control.get_version_json = [runtime] {
        const std::lock_guard lock(runtime->context_mutex);
        return control_version_locked(runtime);
    };
    control.create_game_input_owner = player.create_game_input_owner;
    control.release_game_input_owner = player.release_game_input_owner;
    control.game_input_supported = player.game_input_supported;
    control.get_game_input_actions_json = player.get_game_input_actions_json;
    control.get_game_input_state_json = player.get_game_input_state_json;
    control.poll_game_input_result_json = player.poll_game_input_result_json;
    control.guarded_dispatch_supported = player.guarded_dispatch_supported;
    control.poll_guarded_result = player.poll_guarded_result;
    control.enqueue_game_input = game_input_handler(runtime, true);
    control.game_time_command = [runtime](uint64_t owner, int op, uint64_t guard, uint32_t count, double scale) {
        const std::lock_guard lock(runtime->context_mutex);
        if (!runtime->playtest_simulation) return gua::ws::CommandResult{false, {}, "unsupported"};
        gua_game_time_status_v1_t status{sizeof(status)};
        const auto result = gua_game_time_command_v1(runtime->context, owner, GUA_OBSERVATION_PROFILE_DEBUG,
            op, guard, count, scale, &status);
        if (result != GUA_GAME_TIME_OK) return gua::ws::CommandResult{false, {}, game_time_error(result)};
        return gua::ws::CommandResult{true, game_time_json(status), {}};
    };
    control.defer_snapshot_writes = player.defer_snapshot_writes;
    const gua::ws::BridgeAccessOptions local{gua::ws::BridgeAccessMode::Network,
        std::array<uint8_t, 4>{127, 0, 0, 1}};
    return std::make_unique<gua::ws::BridgeServer>(std::move(control),
        gua::ws::BridgeOptions{static_cast<unsigned short>(port)}, local, key);
}
} // namespace
