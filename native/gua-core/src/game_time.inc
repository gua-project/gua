// Included in gua.cpp. All state transitions, including input-owner cleanup,
// are serialized by the context mutex. Only a tick token leaves this lock.
namespace {

bool game_time_pending(const GameTime& time)
{
    return time.status.step_state == GUA_STEP_PENDING || time.status.step_state == GUA_STEP_PUBLISHING;
}

void accrue_game_time(GameTime& time)
{
    const auto now = GameTime::Clock::now();
    time.credit_us += std::chrono::duration<double, std::micro>(now - time.updated).count() * time.status.scale;
    time.updated = now;
}

void set_time_state(GameTime& time, bool paused, double scale, bool keep_running_time = false)
{
    if (keep_running_time && !time.status.paused && !paused) {
        // Settle elapsed time at the old rate. Repeated commands must not
        // discard fractional ticks and accidentally stop the simulation.
        accrue_game_time(time);
    } else {
        time.credit_us = 0;
        time.updated = GameTime::Clock::now();
    }
    time.status.paused = paused;
    time.status.scale = scale;
}

void end_game_time(gua_context_t& ctx, uint32_t reason)
{
    auto& time = ctx.game_time;
    const auto owner = std::exchange(time.owner, 0);
    if (!owner) return;
    auto& state = time.status;
    state.last_end = reason;
    if (reason != GUA_TIME_RELEASED && reason != GUA_TIME_DISCONNECTED)
        time.revoked_owners.insert(owner);
    state.restored = reason != GUA_TIME_TAKEN_OVER;
    if (state.restored) set_time_state(time, time.saved_paused, time.saved_scale);
    if (game_time_pending(time)) state.step_state = GUA_STEP_ABORTED;

    // An expired control may leave a live input connection. Cancel queued
    // injections before priority cleanup so they cannot re-create a hold.
    // Keep the UI request's one-shot failure event correlated at consumption.
    for (auto& request : ctx.action_requests)
        if (request.owner_id == owner && request.observation_profile == GUA_OBSERVATION_PROFILE_PLAYER)
            request.invalidated = GUA_ACTION_ERROR_STALE_GUARD;
    std::erase_if(ctx.game_input_requests, [&](const GameInputRequest& request) {
        if (request.owner_id != owner) return false;
        trace_input(ctx, request, "completion", 0, GUA_GAME_INPUT_ERROR_LEASE);
        append_game_input_result(ctx, { request.request_id, owner, false, GUA_GAME_INPUT_ERROR_LEASE });
        return true;
    });
    state.cleanup = GUA_TIME_CLEANUP_CONFIRMED;
    if (!owner_requires_game_input_cleanup(ctx, owner)) return;
    time.cleanup_owner = owner;
    time.cleanup_acknowledged = false;
    state.cleanup = GUA_TIME_CLEANUP_PENDING;
    if (std::any_of(ctx.consumed_game_input_requests.begin(), ctx.consumed_game_input_requests.end(),
        [&](const auto& request) { return request.owner_id == owner && request.kind != GUA_GAME_INPUT_CLEANUP; }))
        ctx.released_game_input_cleanup_pending.insert(owner);
    // Both paths already replace the whole priority queue for this owner.
    if (reason == GUA_TIME_DISCONNECTED || reason == GUA_TIME_RESET) return;
    enqueue_trace_cleanup(ctx, { ctx.next_game_input_request_id++, owner, GUA_GAME_INPUT_CLEANUP,
        GUA_GAME_INPUT_RELEASE_ALL, "all", "null", 0, 0, 0, 0, false }, "game-time-end");
}

void complete_game_time_cleanup(gua_context_t& ctx, const GameInputRequest& request, bool succeeded)
{
    auto& time = ctx.game_time;
    if (request.owner_id != time.cleanup_owner) return;
    // Expiry of an individual key can enqueue another release after our
    // ReleaseAll. Only a successful ReleaseAll can confirm owner cleanup.
    if (request.kind == GUA_GAME_INPUT_CLEANUP) time.cleanup_acknowledged = succeeded;
    const auto same = [&](const auto& other) { return other.owner_id == time.cleanup_owner; };
    if (std::any_of(ctx.consumed_game_input_requests.begin(), ctx.consumed_game_input_requests.end(), same) ||
        std::any_of(ctx.game_input_cleanup_requests.begin(), ctx.game_input_cleanup_requests.end(), same)) return;
    if (!time.cleanup_acknowledged || owner_requires_game_input_cleanup(ctx, time.cleanup_owner)) {
        time.status.cleanup = GUA_TIME_CLEANUP_FAILED;
        return;
    }
    time.status.cleanup = GUA_TIME_CLEANUP_CONFIRMED;
    time.cleanup_owner = 0;
    time.updated = GameTime::Clock::now();
}

void expire_game_time(gua_context_t& ctx)
{
    auto& time = ctx.game_time;
    const auto owner = time.owner ? time.owner : time.cleanup_owner;
    if (!owner) return;
    const auto now = GameTime::Clock::now();
    // Holds start at consumption. Record their expiry before selecting the
    // end reason: a callback can outlive both deadlines, and even a pending
    // cleanup can erase the last evidence of an expired input.
    for (auto& held : ctx.held_game_inputs) {
        if (held.owner_id != owner || held.expiry_traced || now < held.deadline ||
            has_newer_live_hold(ctx, held, now)) continue;
        trace_phase(ctx, "input", held.owner_id, held.request_id, held.trace_epoch, "lease-expired");
        held.expiry_traced = true;
    }
    if (!time.owner) return;
    if (now >= time.deadline) return end_game_time(ctx, GUA_TIME_EXPIRED);
    if (ctx.expired_game_input_owners.contains(owner)) end_game_time(ctx, GUA_TIME_INPUT_EXPIRED);
}

bool game_time_allows_input(gua_context_t& ctx, uint64_t owner, int kind)
{
    auto& time = ctx.game_time;
    expire_game_time(ctx);
    if (kind == GUA_GAME_INPUT_CLEANUP) {
        // The caller's correlated ReleaseAll is the safety cleanup. Keep
        // the pause until it is confirmed, then normal release restores time.
        if (time.owner == owner && game_time_pending(time)) time.status.step_state = GUA_STEP_ABORTED;
        return true;
    }
    return owner != time.cleanup_owner && !time.revoked_owners.contains(owner) &&
        (time.owner != owner || !game_time_pending(time));
}

void publish_game_time(gua_context_t& ctx)
{
    auto& time = ctx.game_time;
    expire_game_time(ctx);
    if (time.status.step_state == GUA_STEP_PUBLISHING && time.staging_step == time.status.step_id) {
        time.status.step_state = GUA_STEP_COMPLETED;
        time.status.published_frame = ctx.frame_sequence;
    }
}

bool valid_host_time(int paused, double scale)
{
    return (paused == 0 || paused == 1) && std::isfinite(scale) && scale > 0 && scale <= 1;
}

bool valid_time_policy(const gua_game_time_config_v1_t& policy)
{
    return policy.struct_size >= sizeof(policy) && policy.scopes && !(policy.scopes & ~7U) &&
        policy.controls && !(policy.controls & ~15U) &&
        policy.tick_us >= 100 && policy.tick_us <= 1000000 &&
        policy.max_lease_ms >= 1 && policy.max_lease_ms <= 60000 &&
        (!(policy.controls & GUA_GAME_TIME_CAN_STEP) || (policy.max_step_ticks && policy.max_step_ticks <= 10000)) &&
        (!(policy.controls & GUA_GAME_TIME_CAN_SCALE) ||
            (policy.min_scale > 0 && policy.min_scale <= policy.max_scale && policy.max_scale < 1));
}

bool game_time_available()
{
    return !GUA_COMPILED_PLAYER_ONLY && std::string_view(GUA_DISTRIBUTION_FLAVOR) != "shipping";
}

} // namespace

extern "C" int gua_bind_game_time_v1(gua_context_t* ctx, const gua_game_time_config_v1_t* policy, int paused, double scale)
{
    if (!ctx || (policy && (!valid_time_policy(*policy) || !valid_host_time(paused, scale)))) return GUA_GAME_TIME_INVALID;
    if (!game_time_available()) return GUA_GAME_TIME_DENIED;
    const std::lock_guard lock(ctx->mutex);
    auto& time = ctx->game_time;
    if (time.in_flight) return GUA_GAME_TIME_BUSY;
    if (!policy) {
        end_game_time(*ctx, GUA_TIME_REVOKED);
        time.status.config = {};
        return GUA_GAME_TIME_OK;
    }
    if (time.status.config.scopes || time.cleanup_owner) return GUA_GAME_TIME_BUSY;
    const auto previous = time.status;
    time.status = {};
    time.status.struct_size = sizeof(time.status);
    time.status.control_id = previous.control_id;
    time.status.step_id = previous.step_id;
    time.status.config = *policy;
    if (!(policy->controls & GUA_GAME_TIME_CAN_STEP)) time.status.config.max_step_ticks = 0;
    if (!(policy->controls & GUA_GAME_TIME_CAN_SCALE)) time.status.config.min_scale = time.status.config.max_scale = 0;
    set_time_state(time, paused != 0, scale);
    return GUA_GAME_TIME_OK;
}

extern "C" int gua_set_host_game_time_v1(gua_context_t* ctx, int paused, double scale)
{
    if (!ctx || !valid_host_time(paused, scale)) return GUA_GAME_TIME_INVALID;
    const std::lock_guard lock(ctx->mutex);
    auto& time = ctx->game_time;
    if (!time.status.config.scopes) return GUA_GAME_TIME_UNSUPPORTED;
    end_game_time(*ctx, GUA_TIME_TAKEN_OVER);
    set_time_state(time, paused != 0, scale);
    return GUA_GAME_TIME_OK;
}

extern "C" int gua_game_time_command_v1(gua_context_t* ctx, uint64_t owner, int profile,
    int command, uint64_t guard, uint32_t count, double scale, gua_game_time_status_v1_t* out)
{
    if (!ctx || !out || out->struct_size < sizeof(*out)) return GUA_GAME_TIME_INVALID;
    if (!game_time_available() || profile != GUA_OBSERVATION_PROFILE_DEBUG) return GUA_GAME_TIME_DENIED;
    const std::lock_guard lock(ctx->mutex);
    auto& time = ctx->game_time;
    auto& state = time.status;
    const auto& policy = state.config;
    if (!policy.scopes) return GUA_GAME_TIME_UNSUPPORTED;
    expire_game_time(*ctx);
    if ((command != GUA_GAME_TIME_SLOW && scale != 0) ||
        (command != GUA_GAME_TIME_STEP && command != GUA_GAME_TIME_ACQUIRE && count != 0))
        return GUA_GAME_TIME_INVALID;
    if (command == GUA_GAME_TIME_READ) {
        if (guard) return GUA_GAME_TIME_INVALID;
    } else if (!owner || !ctx->game_input_owners.contains(owner)) {
        return GUA_GAME_TIME_DENIED;
    } else if (command == GUA_GAME_TIME_ACQUIRE) {
        if (guard != ctx->session_epoch) return GUA_GAME_TIME_STALE;
        if (!count || count > policy.max_lease_ms) return GUA_GAME_TIME_INVALID;
        if (ctx->expired_game_input_owners.contains(owner)) return GUA_GAME_TIME_INVALID_STATE;
        if (state.faulted || state.cleanup == GUA_TIME_CLEANUP_FAILED) return GUA_GAME_TIME_HOST_FAILED;
        if (time.owner || time.in_flight || time.cleanup_owner) return GUA_GAME_TIME_BUSY;
        time.revoked_owners.erase(owner);
        time.owner = owner;
        time.saved_paused = state.paused != 0;
        time.saved_scale = state.scale;
        time.deadline = GameTime::Clock::now() + std::chrono::milliseconds(count);
        ++state.control_id;
        state.step_state = GUA_STEP_IDLE;
        state.requested_ticks = state.advanced_ticks = 0;
        state.published_frame = 0;
        state.last_end = state.restored = state.cleanup = 0;
    } else {
        if (guard != state.control_id || !time.owner) return GUA_GAME_TIME_STALE;
        if (time.owner != owner) return GUA_GAME_TIME_DENIED;
        if (command != GUA_GAME_TIME_RELEASE && (time.in_flight || game_time_pending(time))) return GUA_GAME_TIME_BUSY;
        switch (command) {
        case GUA_GAME_TIME_PAUSE:
        case GUA_GAME_TIME_RESUME:
            if (!(policy.controls & (command == GUA_GAME_TIME_PAUSE ? GUA_GAME_TIME_CAN_PAUSE : GUA_GAME_TIME_CAN_RESUME)))
                return GUA_GAME_TIME_UNSUPPORTED;
            set_time_state(time, command == GUA_GAME_TIME_PAUSE, state.scale, true);
            break;
        case GUA_GAME_TIME_SLOW:
        case GUA_GAME_TIME_NORMAL:
            if (!(policy.controls & GUA_GAME_TIME_CAN_SCALE)) return GUA_GAME_TIME_UNSUPPORTED;
            if (command == GUA_GAME_TIME_SLOW && !(scale >= policy.min_scale && scale <= policy.max_scale))
                return GUA_GAME_TIME_INVALID;
            if (state.paused) return GUA_GAME_TIME_INVALID_STATE;
            set_time_state(time, false, command == GUA_GAME_TIME_SLOW ? scale : 1, true);
            break;
        case GUA_GAME_TIME_STEP: {
            if (!(policy.controls & GUA_GAME_TIME_CAN_STEP)) return GUA_GAME_TIME_UNSUPPORTED;
            if (!count || count > policy.max_step_ticks) return GUA_GAME_TIME_INVALID;
            if (!state.paused) return GUA_GAME_TIME_INVALID_STATE;
            const auto same = [owner](const auto& request) { return request.owner_id == owner; };
            if (std::any_of(ctx->game_input_requests.begin(), ctx->game_input_requests.end(), same) ||
                std::any_of(ctx->game_input_cleanup_requests.begin(), ctx->game_input_cleanup_requests.end(), same) ||
                std::any_of(ctx->consumed_game_input_requests.begin(), ctx->consumed_game_input_requests.end(), same))
                return GUA_GAME_TIME_BUSY;
            ++state.step_id;
            state.requested_ticks = count;
            state.advanced_ticks = 0;
            state.published_frame = 0;
            state.step_state = GUA_STEP_PENDING;
            break;
        }
        case GUA_GAME_TIME_RELEASE:
            end_game_time(*ctx, GUA_TIME_RELEASED);
            break;
        default: return GUA_GAME_TIME_INVALID;
        }
    }
    *out = state;
    out->session_epoch = ctx->session_epoch;
    out->controlled = time.owner != 0;
    out->owned = time.owner != 0 && time.owner == owner;
    return GUA_GAME_TIME_OK;
}

extern "C" int gua_consume_game_tick_v1(gua_context_t* ctx, gua_game_tick_v1_t* tick)
{
    if (!ctx || !tick || tick->struct_size < sizeof(*tick)) return 0;
    const std::lock_guard lock(ctx->mutex);
    auto& time = ctx->game_time;
    const auto& state = time.status;
    expire_game_time(*ctx);
    if (!state.config.scopes || time.in_flight || time.cleanup_owner || state.faulted) return 0;
    if (state.paused) {
        if (state.step_state != GUA_STEP_PENDING) return 0;
    } else {
        accrue_game_time(time);
        if (time.credit_us < state.config.tick_us) return 0;
        time.credit_us -= state.config.tick_us;
    }
    time.manual_tick = state.paused != 0;
    time.in_flight = time.next_token++;
    *tick = { sizeof(*tick), state.config.tick_us, time.in_flight, state.tick + 1 };
    return 1;
}

extern "C" int gua_complete_game_tick_v1(gua_context_t* ctx, uint64_t token, int succeeded)
{
    if (!ctx || !token) return 0;
    const std::lock_guard lock(ctx->mutex);
    auto& time = ctx->game_time;
    if (token != time.in_flight) return 0;
    time.in_flight = 0;
    auto& state = time.status;
    if (!succeeded) {
        state.faulted = 1;
        end_game_time(*ctx, GUA_TIME_TICK_FAILED);
        return 1;
    }
    ++state.tick;
    state.game_time_us += state.config.tick_us;
    if (time.manual_tick && ++state.advanced_ticks == state.requested_ticks && state.step_state == GUA_STEP_PENDING)
        state.step_state = GUA_STEP_PUBLISHING;
    expire_game_time(*ctx);
    return 1;
}
