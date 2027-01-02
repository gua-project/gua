// Included by runtime.cpp only in remote-enabled development and QA builds.
// The two listeners share one context. Only the control listener can use Debug
// Observe and game time. Its action map, guard and input pump remain Player.
namespace {
// Public identity, never an authentication credential. A new generation is
// required even if a host reuses the same context, ports and session epoch.
std::string network_playtest_capability(const char* device, const char* build,
    std::string_view player_key, std::string_view control_key)
{
    constexpr std::string_view hex = "0123456789abcdef";
    const std::string_view id(device), name(build);
    if (id.size() != 32 || id.find_first_not_of(hex) != std::string_view::npos ||
        id.find_first_not_of('0') == std::string_view::npos || name.empty() || name.size() > 80 ||
        name.find_first_not_of("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-") != std::string_view::npos ||
        player_key == control_key || name.find(player_key) != std::string_view::npos ||
        name.find(control_key) != std::string_view::npos) return {};
    std::random_device random;
    std::uniform_int_distribution<unsigned> digit(0, 15);
    std::string instance(32, '0');
    for (auto& ch : instance) ch = hex[digit(random)];
    instance[12] = '4';
    instance[16] = hex[8 | (digit(random) & 3)];
    return "network_playtest_v1." + std::string(id) + "." + std::string(name) + "." + instance;
}

std::string control_version_locked(gua_runtime_t* runtime, const std::string& capability)
{
    auto version = decorate_version_json(runtime, core_version_json());
    constexpr std::string_view marker = "\"capabilities\":[";
    const auto at = version.find(marker);
    if (at == std::string::npos) return "{}";
    const auto begin = at + marker.size();
    const auto end = version.find(']', begin);
    if (end == std::string::npos) return "{}";
    std::string caps = "\"version_v1\",\"" + capability + "\",\"observe_v1\",\"guarded_dispatch_v1\"";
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
    const gua::ws::BridgeHandlers& player, int port, const char* key, const std::string& capability,
    const std::array<uint8_t, 4>& address, const gua_runtime_bridge_options_t& options)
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
    control.get_version_json = [runtime, capability] {
        const std::lock_guard lock(runtime->context_mutex);
        return control_version_locked(runtime, capability);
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
    const gua::ws::BridgeAccessOptions access{gua::ws::BridgeAccessMode::Network, address};
    const gua::ws::BridgeOptions listener{static_cast<unsigned short>(port)};
    if (options.certificate_chain_file)
        return std::make_unique<gua::ws::BridgeServer>(std::move(control), listener, access, key,
            gua::ws::BridgeTlsOptions{options.certificate_chain_file, options.private_key_file});
    return std::make_unique<gua::ws::BridgeServer>(std::move(control), listener, access, key);
}
} // namespace
