#include "gua/runtime.h"
#include "gua/gua.hpp"
#include <cassert>
#include <chrono>
#include <limits>
#include <string>
#include <thread>

namespace {
struct Fixture {
    gua_runtime_t* runtime = gua_runtime_create();
    uint64_t owner = gua_runtime_create_game_input_owner(runtime);
    uint64_t other = gua_runtime_create_game_input_owner(runtime);
    gua_game_time_config_v1_t policy { sizeof(policy), GUA_GAME_TIME_LOGIC | GUA_GAME_TIME_TIMERS,
        15, 20000, 100, 5000, .25, .75 };
    gua_game_time_status_v1_t state { sizeof(state) };
    gua_game_tick_v1_t tick { sizeof(tick) };
    ~Fixture() { gua_runtime_destroy(runtime); }

    bool advertised() const {
        char version[8192] {};
        const auto size = gua_runtime_copy_version_json(runtime, version, sizeof(version));
        assert(size > 1 && size <= sizeof(version));
        return std::string(version).find("\"game_time_v1\"") != std::string::npos;
    }
    int command(int op, uint32_t count = 0, double scale = 0) {
        return gua_runtime_game_time_command_v1(runtime, owner, GUA_OBSERVATION_PROFILE_DEBUG, op,
            op == GUA_GAME_TIME_READ ? 0 : op == GUA_GAME_TIME_ACQUIRE ? 1 : state.control_id, count, scale, &state);
    }
    void read() { assert(command(GUA_GAME_TIME_READ) == GUA_GAME_TIME_OK); }
    void start(int paused = 1, double scale = .8, uint32_t lease = 5000) {
        assert(gua_runtime_bind_game_time_v1(runtime, &policy, paused, scale) == GUA_GAME_TIME_OK);
        assert(advertised());
        assert(command(GUA_GAME_TIME_ACQUIRE, lease) == GUA_GAME_TIME_OK);
        assert(state.owned && state.controlled && state.control_id && state.session_epoch == 1);
    }
    bool consume() { return gua_runtime_consume_game_tick_v1(runtime, &tick) == 1; }
    void frame() {
        gua_runtime_begin_frame(runtime, "test");
        assert(gua_runtime_end_frame_checked_v1(runtime));
    }
    uint64_t down(uint64_t input_owner, uint32_t lease_ms = 5000) {
        gua_runtime_set_game_input_capabilities(runtime, GUA_RUNTIME_GAME_INPUT_KEYBOARD);
        gua_game_input_request_descriptor_v2_t input { sizeof(input), input_owner,
            GUA_GAME_INPUT_KEYBOARD, GUA_GAME_INPUT_DOWN, "KeyA", "null", 0, 0, lease_ms };
        uint64_t id = 0;
        assert(gua_runtime_enqueue_game_input_v2(runtime, &input, &id) == GUA_GAME_INPUT_OK && id);
        return id;
    }
    uint64_t input(uint64_t input_owner, int operation) {
        gua_game_input_request_v1_t request { sizeof(request) };
        assert(gua_runtime_consume_game_input_request(runtime, &request));
        assert(request.owner_id == input_owner && request.operation == operation);
        return request.request_id;
    }
    void complete(uint64_t id, bool success = true) {
        assert(gua_runtime_complete_game_input_request(runtime, id, success, success ? 0 : -1));
    }
};

void capabilities() {
    Fixture f;
    assert(!f.advertised());
    assert(f.command(GUA_GAME_TIME_ACQUIRE, 100) == GUA_GAME_TIME_UNSUPPORTED);
    f.policy.min_scale = std::numeric_limits<double>::quiet_NaN();
    assert(gua_runtime_bind_game_time_v1(f.runtime, &f.policy, 0, 1) == GUA_GAME_TIME_INVALID);
    f.policy.min_scale = .25;
    f.policy.scopes |= 8;
    assert(gua_runtime_bind_game_time_v1(f.runtime, &f.policy, 0, 1) == GUA_GAME_TIME_INVALID);
    f.policy.scopes &= ~8U;
    f.policy.controls = GUA_GAME_TIME_CAN_PAUSE;
    f.start(0);
    assert(f.state.config.max_step_ticks == 0 && f.state.config.min_scale == 0 && f.state.config.max_scale == 0);
    assert(f.command(GUA_GAME_TIME_SLOW, 0, .5) == GUA_GAME_TIME_UNSUPPORTED);
    assert(f.command(GUA_GAME_TIME_PAUSE) == GUA_GAME_TIME_OK);
    assert(f.command(GUA_GAME_TIME_STEP, 1) == GUA_GAME_TIME_UNSUPPORTED);
    assert(f.command(GUA_GAME_TIME_RESUME) == GUA_GAME_TIME_UNSUPPORTED);
    assert(gua_runtime_game_time_command_v1(f.runtime, f.owner, GUA_OBSERVATION_PROFILE_PLAYER,
        GUA_GAME_TIME_READ, 0, 0, 0, &f.state) == GUA_GAME_TIME_DENIED);
    assert(gua_runtime_game_time_command_v1(f.runtime, f.other, GUA_OBSERVATION_PROFILE_DEBUG,
        GUA_GAME_TIME_RELEASE, f.state.control_id, 0, 0, &f.state) == GUA_GAME_TIME_DENIED);
    assert(f.command(GUA_GAME_TIME_ACQUIRE, 400) == GUA_GAME_TIME_BUSY);
    f.read();
    assert(f.state.owned && f.state.paused && f.state.scale == .8 && !f.consume());
    assert(gua_runtime_set_observation_profile(f.runtime, GUA_OBSERVATION_PROFILE_PLAYER));
    assert(!f.advertised() && !f.consume());
    assert(f.command(GUA_GAME_TIME_READ) == GUA_GAME_TIME_DENIED);
    assert(gua_runtime_bind_game_time_v1(f.runtime, &f.policy, 0, 1) == GUA_GAME_TIME_DENIED);
}

void exact_step() {
    Fixture f;
    f.start(0);
    assert(f.command(GUA_GAME_TIME_STEP, 1) == GUA_GAME_TIME_INVALID_STATE);
    for (const double scale : { 0., -1., .2, .8, 1., std::numeric_limits<double>::infinity(),
            std::numeric_limits<double>::quiet_NaN() })
        assert(f.command(GUA_GAME_TIME_SLOW, 0, scale) == GUA_GAME_TIME_INVALID);
    f.read();
    assert(!f.state.paused && f.state.scale == .8);
    assert(f.command(GUA_GAME_TIME_SLOW, 0, .5) == GUA_GAME_TIME_OK && f.state.scale == .5);
    assert(f.command(GUA_GAME_TIME_PAUSE) == GUA_GAME_TIME_OK && f.state.paused);
    assert(f.command(GUA_GAME_TIME_SLOW, 0, .5) == GUA_GAME_TIME_INVALID_STATE);
    assert(f.command(GUA_GAME_TIME_STEP, 0) == GUA_GAME_TIME_INVALID);
    assert(f.command(GUA_GAME_TIME_STEP, 101) == GUA_GAME_TIME_INVALID);
    for (int i = 0; i < 3; ++i) { f.frame(); assert(!f.consume()); }
    const auto id = f.down(f.owner);
    assert(f.command(GUA_GAME_TIME_STEP, 10) == GUA_GAME_TIME_BUSY);
    assert(f.input(f.owner, GUA_GAME_INPUT_DOWN) == id);
    assert(f.command(GUA_GAME_TIME_STEP, 10) == GUA_GAME_TIME_BUSY);
    f.complete(id);
    assert(f.command(GUA_GAME_TIME_STEP, 10) == GUA_GAME_TIME_OK);
    const auto step = f.state.step_id;
    assert(step && f.state.requested_ticks == 10 && !f.state.advanced_ticks);
    gua_game_input_request_descriptor_v2_t invalid { sizeof(invalid), f.owner,
        GUA_GAME_INPUT_CLEANUP, GUA_GAME_INPUT_DOWN, "", "null" };
    uint64_t unexpected = 0;
    assert(gua_runtime_enqueue_game_input_v2(f.runtime, &invalid, &unexpected) == GUA_GAME_INPUT_ERROR_INVALID_VALUE);
    assert(!unexpected);
    assert(f.command(GUA_GAME_TIME_RESUME) == GUA_GAME_TIME_BUSY);
    gua_runtime_begin_frame(f.runtime, "before-motion");
    for (int i = 1; i <= 10; ++i) {
        assert(f.consume() && f.tick.tick == i && f.tick.delta_us == 20000);
        const auto token = f.tick.token;
        assert(token && !f.consume());
        assert(!gua_runtime_complete_game_tick_v1(f.runtime, token + 1, 1));
        assert(gua_runtime_complete_game_tick_v1(f.runtime, token, 1));
        assert(!gua_runtime_complete_game_tick_v1(f.runtime, token, 1));
    }
    assert(!f.consume());
    f.read();
    assert(f.state.step_state == GUA_STEP_PUBLISHING && !f.state.published_frame);
    assert(f.command(GUA_GAME_TIME_STEP, 1) == GUA_GAME_TIME_BUSY);
    assert(gua_runtime_end_frame_checked_v1(f.runtime));
    f.read();
    assert(f.state.step_state == GUA_STEP_PUBLISHING && !f.state.published_frame);
    f.frame();
    f.read();
    assert(f.state.step_state == GUA_STEP_COMPLETED && f.state.step_id == step && f.state.published_frame == 5);
    assert(f.state.tick == 10 && f.state.game_time_us == 200000 && f.state.advanced_ticks == 10 && f.state.paused);
    assert(f.command(GUA_GAME_TIME_RELEASE) == GUA_GAME_TIME_OK);
    assert(f.state.restored && !f.state.paused && f.state.scale == .8 && f.state.cleanup == GUA_TIME_CLEANUP_PENDING);
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL));
    f.read();
    assert(f.state.cleanup == GUA_TIME_CLEANUP_CONFIRMED && !f.state.controlled);
}

void recovery() {
    Fixture f;
    f.start();
    assert(f.command(GUA_GAME_TIME_RESUME) == GUA_GAME_TIME_OK);
    assert(f.command(GUA_GAME_TIME_SLOW, 0, .5) == GUA_GAME_TIME_OK);
    const auto other = f.down(f.other);
    assert(f.input(f.other, GUA_GAME_INPUT_DOWN) == other);
    f.complete(other);
    const auto id = f.down(f.owner);
    assert(f.input(f.owner, GUA_GAME_INPUT_DOWN) == id);
    assert(gua_runtime_release_game_input_owner(f.runtime, f.owner));
    f.read();
    assert(f.state.restored && f.state.paused && f.state.scale == .8 && f.state.last_end == GUA_TIME_DISCONNECTED);
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL));
    f.read();
    assert(f.state.cleanup == GUA_TIME_CLEANUP_PENDING);
    f.complete(id);
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL));
    f.read();
    assert(f.state.cleanup == GUA_TIME_CLEANUP_CONFIRMED);
    char held[2048] {};
    assert(gua_runtime_copy_game_input_state_json(f.runtime, f.other, held, sizeof(held)) > 0);
    assert(std::string(held).find("KeyA") != std::string::npos);
    f.owner = f.other;
    assert(f.command(GUA_GAME_TIME_ACQUIRE, 5001) == GUA_GAME_TIME_INVALID);
    assert(f.command(GUA_GAME_TIME_ACQUIRE, 5000) == GUA_GAME_TIME_OK);
    assert(f.command(GUA_GAME_TIME_RESUME) == GUA_GAME_TIME_OK);
    assert(gua_runtime_set_host_game_time_v1(f.runtime, 0, .65) == GUA_GAME_TIME_OK);
    assert(f.command(GUA_GAME_TIME_RELEASE) == GUA_GAME_TIME_STALE);
    f.read();
    assert(!f.state.restored && f.state.last_end == GUA_TIME_TAKEN_OVER && !f.state.paused && f.state.scale == .65);
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL), false);
    f.read();
    assert(f.state.cleanup == GUA_TIME_CLEANUP_FAILED && f.command(GUA_GAME_TIME_ACQUIRE, 100) == GUA_GAME_TIME_HOST_FAILED);
    assert(!f.consume());
    assert(gua_runtime_release_game_input_owner(f.runtime, f.owner));
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL), false);
    gua_reset_options_t options { sizeof(options), GUA_RESET_NODES, 0, 1, GUA_RESET_FLAGS_VERSION_CURRENT };
    gua_reset_report_t report { sizeof(report) };
    assert(gua_runtime_reset_context(f.runtime, &options, &report) == GUA_RESET_SUCCEEDED);
    assert(!f.consume());
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL));
    f.read();
    assert(f.state.cleanup == GUA_TIME_CLEANUP_CONFIRMED && !f.state.restored && f.state.scale == .65);
}

void input_expiry() {
    Fixture f;
    f.start(0, .6);
    assert(f.command(GUA_GAME_TIME_PAUSE) == GUA_GAME_TIME_OK);
    const auto down = f.down(f.owner);
    assert(f.input(f.owner, GUA_GAME_INPUT_DOWN) == down);
    f.complete(down);
    assert(f.command(GUA_GAME_TIME_STEP, 10) == GUA_GAME_TIME_OK && f.consume());
    // Expiry races an already dispatched tick. Count that tick once but never
    // issue another one, even though the saved state is running.
    assert(gua_runtime_tick_game_input_leases(f.runtime, 5000) == 1);
    assert(gua_runtime_complete_game_tick_v1(f.runtime, f.tick.token, 1));
    f.read();
    assert(f.state.step_state == GUA_STEP_ABORTED && f.state.advanced_ticks == 1);
    assert(f.state.tick == 1 && f.state.game_time_us == 20000 && !f.state.published_frame);
    assert(f.state.last_end == GUA_TIME_INPUT_EXPIRED && f.state.restored && !f.state.paused && f.state.scale == .6);
    assert(f.state.cleanup == GUA_TIME_CLEANUP_PENDING && !f.consume());
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE));
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL));
    f.read();
    assert(!f.state.controlled && f.state.cleanup == GUA_TIME_CLEANUP_CONFIRMED);
    assert(f.command(GUA_GAME_TIME_ACQUIRE, 100) == GUA_GAME_TIME_INVALID_STATE);
}

void real_lease_during_callback() {
    Fixture f;
    f.start();
    const auto id = f.down(f.owner, 100);
    assert(f.input(f.owner, GUA_GAME_INPUT_DOWN) == id);
    f.complete(id);
    assert(f.command(GUA_GAME_TIME_STEP, 10) == GUA_GAME_TIME_OK && f.consume());
    std::this_thread::sleep_for(std::chrono::milliseconds(130));
    assert(gua_runtime_complete_game_tick_v1(f.runtime, f.tick.token, 1));
    assert(!f.consume());
    f.read();
    assert(f.state.last_end == GUA_TIME_INPUT_EXPIRED && f.state.advanced_ticks == 1 && f.state.restored);
    assert(f.state.step_state == GUA_STEP_ABORTED && f.state.cleanup == GUA_TIME_CLEANUP_PENDING);
    assert(gua_runtime_tick_game_input_leases(f.runtime, 130) == 1);
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL));
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE));
    f.read();
    assert(f.state.cleanup == GUA_TIME_CLEANUP_CONFIRMED);
}

void real_lease_during_input() {
    const auto check = [](int operation, uint32_t control_ms, int delay_ms, uint32_t expected_end) {
        Fixture f;
        f.start(1, .8, control_ms);
        auto id = f.down(f.owner, 100);
        assert(f.input(f.owner, GUA_GAME_INPUT_DOWN) == id);
        if (operation == GUA_GAME_INPUT_UP) {
            f.complete(id);
            gua_game_input_request_descriptor_v2_t up { sizeof(up), f.owner,
                GUA_GAME_INPUT_KEYBOARD, GUA_GAME_INPUT_UP, "KeyA", "null" };
            assert(gua_runtime_enqueue_game_input_v2(f.runtime, &up, &id) == GUA_GAME_INPUT_OK);
            assert(f.input(f.owner, GUA_GAME_INPUT_UP) == id);
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(delay_ms));
        // The release must not erase the expired hold before it is checked.
        if (operation == GUA_GAME_INPUT_UP) f.complete(id);
        f.read();
        assert(!f.state.controlled && f.state.last_end == expected_end && f.state.restored);
        assert(f.state.cleanup == GUA_TIME_CLEANUP_PENDING && !f.consume());
        assert(f.command(GUA_GAME_TIME_STEP, 1) == GUA_GAME_TIME_STALE);
        f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL));
        if (operation == GUA_GAME_INPUT_DOWN) {
            // Late application must be neutralized even if cleanup already ran.
            f.complete(id);
            f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL));
        }
        f.read();
        assert(f.state.cleanup == GUA_TIME_CLEANUP_CONFIRMED && f.state.tick == 0);
        uint64_t epoch = 0;
        int expired = 0;
        assert(gua_runtime_get_game_input_owner_health(f.runtime, f.owner, &epoch, &expired));
        assert(epoch == 1 && expired == 1);
        assert(f.command(GUA_GAME_TIME_ACQUIRE, 100) == GUA_GAME_TIME_INVALID_STATE);
    };
    check(GUA_GAME_INPUT_DOWN, 5000, 130, GUA_TIME_INPUT_EXPIRED);
    check(GUA_GAME_INPUT_UP, 5000, 130, GUA_TIME_INPUT_EXPIRED);
    check(GUA_GAME_INPUT_UP, 300, 400, GUA_TIME_EXPIRED);
    // A pending refresh of the same input takes precedence over the old lease.
    Fixture f;
    f.start();
    const auto old = f.down(f.owner, 100);
    assert(f.input(f.owner, GUA_GAME_INPUT_DOWN) == old);
    f.complete(old);
    const auto newer = f.down(f.owner);
    assert(f.input(f.owner, GUA_GAME_INPUT_DOWN) == newer);
    std::this_thread::sleep_for(std::chrono::milliseconds(130));
    f.read();
    assert(f.state.owned && f.state.last_end == GUA_TIME_END_NONE);
    assert(gua_runtime_tick_game_input_leases(f.runtime, 130) == 0);
    f.complete(newer);
    assert(f.command(GUA_GAME_TIME_STEP, 1) == GUA_GAME_TIME_OK);
}

void completed_frame_reset() {
    for (const bool released : { false, true }) {
        Fixture f;
        f.start();
        assert(f.command(GUA_GAME_TIME_STEP, 1) == GUA_GAME_TIME_OK && f.consume());
        const auto step = f.state.step_id;
        assert(gua_runtime_complete_game_tick_v1(f.runtime, f.tick.token, 1));
        f.frame();
        f.read();
        assert(f.state.step_state == GUA_STEP_COMPLETED && f.state.published_frame == 1);
        if (released) assert(f.command(GUA_GAME_TIME_RELEASE) == GUA_GAME_TIME_OK);
        gua_reset_options_t options { sizeof(options), GUA_RESET_NODES, 0, 1, GUA_RESET_FLAGS_VERSION_CURRENT };
        gua_reset_report_t report { sizeof(report) };
        assert(gua_runtime_reset_context(f.runtime, &options, &report) == GUA_RESET_SUCCEEDED);
        f.read();
        assert(f.state.session_epoch == 2 && f.state.step_state == GUA_STEP_IDLE && !f.state.published_frame);
        assert(!f.state.requested_ticks && !f.state.advanced_ticks && f.state.tick == 1 && f.state.restored);
        assert(f.state.last_end == (released ? GUA_TIME_RELEASED : GUA_TIME_RESET));
        assert(gua_runtime_game_time_command_v1(f.runtime, f.owner, GUA_OBSERVATION_PROFILE_DEBUG,
            GUA_GAME_TIME_ACQUIRE, 2, 5000, 0, &f.state) == GUA_GAME_TIME_OK);
        assert(f.command(GUA_GAME_TIME_STEP, 1) == GUA_GAME_TIME_OK && f.state.step_id > step);
    }
}

void expiry_and_reset() {
    Fixture f;
    f.start(1, .8, 80);
    assert(f.command(GUA_GAME_TIME_RESUME) == GUA_GAME_TIME_OK);
    assert(f.command(GUA_GAME_TIME_SLOW, 0, .5) == GUA_GAME_TIME_OK);
    auto id = f.down(f.owner);
    assert(f.input(f.owner, GUA_GAME_INPUT_DOWN) == id);
    f.complete(id);
    const auto queued = f.down(f.owner); // expired before consumption
    std::this_thread::sleep_for(std::chrono::milliseconds(100));
    f.complete(f.input(f.owner, GUA_GAME_INPUT_RELEASE_ALL));
    f.read();
    assert(f.state.last_end == GUA_TIME_EXPIRED && f.state.restored && f.state.paused && f.state.scale == .8);
    gua_game_input_request_v1_t input { sizeof(input) };
    assert(!gua_runtime_consume_game_input_request(f.runtime, &input));
    char result[1024] {};
    assert(gua_runtime_copy_game_input_result_json(f.runtime, f.owner, queued, result, sizeof(result)) > 0);
    assert(std::string(result).find("\"succeeded\":false") != std::string::npos);
    assert(std::string(result).find("\"errorCode\":-6") != std::string::npos);
    gua_game_input_request_descriptor_v2_t late { sizeof(late), f.owner,
        GUA_GAME_INPUT_KEYBOARD, GUA_GAME_INPUT_DOWN, "KeyA", "null", 0, 0, 5000 };
    uint64_t unexpected = 0;
    assert(gua_runtime_enqueue_game_input_v2(f.runtime, &late, &unexpected) == GUA_GAME_INPUT_ERROR_LEASE);
    assert(!unexpected);
    auto old = f.state.control_id;
    assert(f.command(GUA_GAME_TIME_ACQUIRE, 1000) == GUA_GAME_TIME_OK);
    assert(gua_runtime_game_time_command_v1(f.runtime, f.owner, 0, GUA_GAME_TIME_RESUME,
        old, 0, 0, &f.state) == GUA_GAME_TIME_STALE);
    assert(f.command(GUA_GAME_TIME_STEP, 10) == GUA_GAME_TIME_OK && f.consume());
    assert(gua_runtime_complete_game_tick_v1(f.runtime, f.tick.token, 1));
    gua_reset_options_t options { sizeof(options), GUA_RESET_NODES, 0, 1, GUA_RESET_FLAGS_VERSION_CURRENT };
    gua_reset_report_t report { sizeof(report) };
    assert(gua_runtime_reset_context(f.runtime, &options, &report) == GUA_RESET_SUCCEEDED);
    f.frame();
    f.read();
    assert(f.state.last_end == GUA_TIME_RESET && f.state.restored && f.state.session_epoch == 2);
    assert(f.state.step_state == GUA_STEP_ABORTED && f.state.advanced_ticks == 1 && !f.consume());
    assert(f.command(GUA_GAME_TIME_ACQUIRE, 1000) == GUA_GAME_TIME_STALE);
}

void fault() {
    Fixture f;
    f.start();
    assert(f.command(GUA_GAME_TIME_STEP, 10) == GUA_GAME_TIME_OK && f.consume());
    assert(gua_runtime_complete_game_tick_v1(f.runtime, f.tick.token, 0));
    f.frame();
    f.read();
    assert(f.state.last_end == GUA_TIME_TICK_FAILED && f.state.restored && f.state.faulted);
    assert(f.state.step_state == GUA_STEP_ABORTED && !f.state.advanced_ticks && !f.state.tick && !f.consume());
}

void cpp_session_scope() {
    gua::Context host;
    const gua_game_time_config_v1_t policy { sizeof(policy), GUA_GAME_TIME_LOGIC, GUA_GAME_TIME_CAN_STEP,
        10000, 2, 5000 };
    host.bind_game_time(policy, true);
    gua::GameInputSession observer(host);
    {
        gua::GameInputSession session(host);
        auto acquired = session.game_time(GUA_GAME_TIME_ACQUIRE, observer.game_time().session_epoch, 5000);
        assert(acquired.owned && !observer.game_time().owned);
        auto receipt = session.game_time(GUA_GAME_TIME_STEP, acquired.control_id, 2);
        gua_game_tick_v1_t work {};
        assert(host.poll_game_tick(work) && work.tick == 1 && work.delta_us == policy.tick_us);
        host.complete_game_tick(work.token, true);
        assert(session.game_time().step_id == receipt.step_id);
    }
    const auto status = observer.game_time();
    assert(status.last_end == GUA_TIME_DISCONNECTED && status.restored && status.paused &&
        status.step_state == GUA_STEP_ABORTED && status.advanced_ticks == 1 && !status.controlled);
    gua_game_tick_v1_t work {};
    assert(!host.poll_game_tick(work));
    host.unbind_game_time();
}
}

int main() {
    const std::string flavor = GUA_TEST_FLAVOR;
    if (flavor == "shipping" || flavor == "ai-player") {
        Fixture f;
        assert(!f.advertised());
        assert(gua_runtime_bind_game_time_v1(f.runtime, &f.policy, 0, 1) == GUA_GAME_TIME_DENIED);
        assert(f.command(GUA_GAME_TIME_ACQUIRE, 100) == GUA_GAME_TIME_DENIED);
        return 0;
    }
    capabilities();
    exact_step();
    recovery();
    input_expiry();
    real_lease_during_callback();
    real_lease_during_input();
    completed_frame_reset();
    expiry_and_reset();
    fault();
    cpp_session_scope();
}
