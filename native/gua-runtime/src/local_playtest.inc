// Included by runtime.cpp only in remote-enabled development and QA builds.
// The two listeners share one context. Local controllers have Debug Observe.
// Network controllers only see Player data. Both use the Player input map.
namespace {
bool valid_playtest_device(std::string_view id)
{
    if (id.size() != 36 || id == "00000000-0000-0000-0000-000000000000") return false;
    for (size_t i = 0; i < id.size(); ++i) {
        if (i == 8 || i == 13 || i == 18 || i == 23) {
            if (id[i] != '-') return false;
        } else if (!((id[i] >= '0' && id[i] <= '9') || (id[i] >= 'a' && id[i] <= 'f'))) return false;
    }
    return true;
}

// A public nonce belongs to this listener pair, even if the runtime is
// stopped and started again on the same context, ports, device and keys.
std::string playtest_identity(std::string_view device)
{
    std::random_device random;
    std::string instance;
    for (int i = 0; i < 4; ++i) {
        const auto word = random();
        for (int shift = 28; shift >= 0; shift -= 4)
            instance += "0123456789abcdef"[(word >> shift) & 15];
    }
    if (instance.find_first_not_of('0') == std::string::npos) return {};
    return ",\"networkPlaytest\":{\"deviceId\":\"" + std::string(device) +
        "\",\"instanceId\":\"" + instance + "\",\"role\":";
}

std::string control_version_locked(gua_runtime_t* runtime, bool network)
{
    auto version = decorate_version_json(runtime, core_version_json());
    constexpr std::string_view marker = "\"capabilities\":[";
    const auto at = version.find(marker);
    if (at == std::string::npos) return "{}";
    const auto begin = at + marker.size();
    const auto end = version.find(']', begin);
    if (end == std::string::npos) return "{}";
    std::string caps = "\"version_v1\",\"observe_v1\",\"guarded_dispatch_v1\",";
    caps += network ? "\"network_playtest_v1\"" : "\"local_playtest_v1\"";
    if (network && (runtime->ui_features & GUA_UI_FEATURE_TREE_ITEMS))
        caps += ",\"semantic_ui_tree_v3\",\"ui_tree_items_v1\"";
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
    const gua::ws::BridgeHandlers& player, int port, const char* key, std::array<uint8_t, 4> address,
    const std::string& identity, const gua_runtime_bridge_options_t* tls)
{
    // Build an allowlist, so new Inspector mutations cannot silently appear
    // here. BridgeServer authenticates before allocating owners or pushing data.
    gua::ws::BridgeHandlers control;
    const bool network = !identity.empty();
    control.create_observe_client = [runtime, network] {
        return create_observe_client(runtime, network ? GUA_OBSERVATION_PROFILE_PLAYER : GUA_OBSERVATION_PROFILE_DEBUG, true);
    };
    control.release_observe_client = player.release_observe_client;
    control.observe_command = observe_handler(runtime, true, network ? identity + "\"control\"}" : "");
    if (network) {
        control.enqueue_action = player.enqueue_action;
        control.get_ui_tree_v3_json = player.get_ui_tree_v3_json;
        control.accepts_legacy_item_select = true;
    }
    control.get_snapshot_json = player.get_snapshot_json;
    control.get_ui_tree_json = player.get_ui_tree_json;
    control.get_logs_json = player.get_logs_json;
    control.get_screenshot_json = player.get_screenshot_json;
    control.get_version_json = [runtime, network] {
        const std::lock_guard lock(runtime->context_mutex);
        return control_version_locked(runtime, network);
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
    if (!network) address = {127, 0, 0, 1};
    const gua::ws::BridgeAccessOptions access{gua::ws::BridgeAccessMode::Network, address};
    const gua::ws::BridgeOptions listener{static_cast<unsigned short>(port)};
    if (tls) return std::make_unique<gua::ws::BridgeServer>(std::move(control), listener, access, key,
        gua::ws::BridgeTlsOptions{tls->certificate_chain_file, tls->private_key_file});
    return std::make_unique<gua::ws::BridgeServer>(std::move(control), listener, access, key);
}
} // namespace
