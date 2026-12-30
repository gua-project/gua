extern "C" int gua_runtime_bind_game_time_v1(gua_runtime_t* runtime,
    const gua_game_time_config_v1_t* policy, int paused, double scale)
{
    if (!valid_runtime(runtime)) return GUA_GAME_TIME_INVALID;
    const std::lock_guard lock(runtime->context_mutex);
    if (policy && runtime->observation_profile != GUA_OBSERVATION_PROFILE_DEBUG) return GUA_GAME_TIME_DENIED;
    const int result = gua_bind_game_time_v1(runtime->context, policy, paused, scale);
#if GUA_RUNTIME_WITH_WS && !GUA_COMPILED_PLAYER_ONLY
    if (result == GUA_GAME_TIME_OK && !policy) runtime->playtest_simulation = false;
#endif
    return result;
}

extern "C" int gua_runtime_set_host_game_time_v1(gua_runtime_t* runtime, int paused, double scale)
{
    if (!valid_runtime(runtime)) return GUA_GAME_TIME_INVALID;
    const std::lock_guard lock(runtime->context_mutex);
    return gua_set_host_game_time_v1(runtime->context, paused, scale);
}

extern "C" int gua_runtime_consume_game_tick_v1(gua_runtime_t* runtime, gua_game_tick_v1_t* tick)
{
    if (!valid_runtime(runtime)) return 0;
    const std::lock_guard lock(runtime->context_mutex);
    if (runtime->observation_profile != GUA_OBSERVATION_PROFILE_DEBUG
#if GUA_RUNTIME_WITH_WS && !GUA_COMPILED_PLAYER_ONLY
        && !runtime->playtest_simulation
#endif
    ) return 0;
    return gua_consume_game_tick_v1(runtime->context, tick);
}

extern "C" int gua_runtime_complete_game_tick_v1(gua_runtime_t* runtime, uint64_t token, int succeeded)
{
    if (!valid_runtime(runtime)) return 0;
    const std::lock_guard lock(runtime->context_mutex);
    return gua_complete_game_tick_v1(runtime->context, token, succeeded);
}

extern "C" int gua_runtime_game_time_command_v1(gua_runtime_t* runtime, uint64_t owner, int profile,
    int command, uint64_t guard, uint32_t count, double scale, gua_game_time_status_v1_t* status)
{
    if (!valid_runtime(runtime)) return GUA_GAME_TIME_INVALID;
    const std::lock_guard lock(runtime->context_mutex);
    if (runtime->observation_profile != GUA_OBSERVATION_PROFILE_DEBUG) return GUA_GAME_TIME_DENIED;
    return gua_game_time_command_v1(runtime->context, owner, profile, command, guard, count, scale, status);
}

#if GUA_RUNTIME_WITH_WS && !GUA_COMPILED_PLAYER_ONLY
namespace {

const char* game_time_error(int code)
{
    switch (code) {
    case GUA_GAME_TIME_UNSUPPORTED: return "unsupported";
    case GUA_GAME_TIME_DENIED: return "permission_denied";
    case GUA_GAME_TIME_INVALID: return "invalid_request";
    case GUA_GAME_TIME_BUSY: return "busy";
    case GUA_GAME_TIME_STALE: return "stale_session";
    case GUA_GAME_TIME_INVALID_STATE: return "invalid_state";
    default: return "host_failed";
    }
}

std::string game_time_json(const gua_game_time_status_v1_t& s)
{
    using gua_value_detail::number;
    static constexpr const char* steps[] = { "idle", "pending", "publishing", "completed", "aborted" };
    static constexpr const char* ends[] = { "none", "released", "disconnected", "expired", "reset",
        "takenOver", "revoked", "tickFailed", "inputExpired" };
    static constexpr const char* cleanups[] = { "none", "pending", "confirmed", "failed" };
    const auto flag = [](uint32_t value) { return value ? "true" : "false"; };
    const auto& c = s.config;
    return "{\"schemaVersion\":1,\"sessionEpoch\":" + std::to_string(s.session_epoch) +
        ",\"gameLogic\":" + flag(c.scopes & GUA_GAME_TIME_LOGIC) +
        ",\"timers\":" + flag(c.scopes & GUA_GAME_TIME_TIMERS) +
        ",\"physics\":" + flag(c.scopes & GUA_GAME_TIME_PHYSICS) +
        ",\"tickUs\":" + std::to_string(c.tick_us) +
        ",\"canPause\":" + flag(c.controls & GUA_GAME_TIME_CAN_PAUSE) +
        ",\"canResume\":" + flag(c.controls & GUA_GAME_TIME_CAN_RESUME) +
        ",\"canStep\":" + flag(c.controls & GUA_GAME_TIME_CAN_STEP) +
        ",\"canScale\":" + flag(c.controls & GUA_GAME_TIME_CAN_SCALE) +
        ",\"maxStepTicks\":" + std::to_string(c.max_step_ticks) +
        ",\"maxLeaseMs\":" + std::to_string(c.max_lease_ms) +
        ",\"minScale\":" + number(c.min_scale) + ",\"maxScale\":" + number(c.max_scale) +
        ",\"controlled\":" + flag(s.controlled) + ",\"owned\":" + flag(s.owned) +
        ",\"controlId\":" + std::to_string(s.control_id) +
        ",\"paused\":" + flag(s.paused) + ",\"scale\":" + number(s.scale) +
        ",\"tick\":" + std::to_string(s.tick) + ",\"gameTimeUs\":" + std::to_string(s.game_time_us) +
        ",\"stepId\":" + std::to_string(s.step_id) + ",\"stepState\":\"" + steps[s.step_state] +
        "\",\"requestedTicks\":" + std::to_string(s.requested_ticks) +
        ",\"advancedTicks\":" + std::to_string(s.advanced_ticks) +
        ",\"publishedFrame\":" + std::to_string(s.published_frame) +
        ",\"lastEnd\":\"" + ends[s.last_end] + "\",\"restored\":" + flag(s.restored) +
        ",\"cleanup\":\"" + cleanups[s.cleanup] + "\",\"faulted\":" + flag(s.faulted) + "}";
}

} // namespace
#endif
