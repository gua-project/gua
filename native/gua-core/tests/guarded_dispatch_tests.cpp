#include "gua/gua.hpp"
#include <cassert>

static void frame(gua_context_t* ctx, const char* label) {
    gua_begin_frame(ctx, "guard");
    gua_register_node(ctx, "buy", "button", label, {0, 0, 20, 20}, 1, 1);
    gua_end_frame(ctx);
}

static void fifo_host_support() {
    auto* ctx = gua_create_context_with_ui_actions(UINT64_C(1) << GUA_ACTION_CLICK);
    frame(ctx, "Buy");
    gua_context_status_t status {sizeof(status)};
    assert(gua_get_context_status(ctx, &status));
    const auto owner = gua_create_game_input_owner(ctx);
    gua_action_request_descriptor_t action {sizeof(action), GUA_ACTION_FOCUS, "buy"};
    uint64_t id = 0;
    assert(gua_enqueue_action_guarded_v1(ctx, &action, owner, GUA_OBSERVATION_PROFILE_DEBUG,
        status.session_epoch, status.revision, &id) == GUA_ACTION_ERROR_UNSUPPORTED);
    assert(id == 0);
    action.action = GUA_ACTION_CLICK;
    assert(gua_enqueue_action_guarded_v1(ctx, &action, owner, GUA_OBSERVATION_PROFILE_DEBUG,
        status.session_epoch, status.revision, &id) == GUA_ACTION_ACCEPTED);
    uint64_t second = 0;
    assert(gua_enqueue_action(ctx, &action, &second) == GUA_ACTION_ACCEPTED);
    assert(id != 0 && second > id);
    gua_action_request_t request {sizeof(request)};
    assert(!gua_consume_next_action_request_for_profile(ctx, GUA_OBSERVATION_PROFILE_PLAYER, &request));
    gua_event_v3_t event {sizeof(event), {sizeof(gua_event_v2_t)}};
    assert(!gua_poll_event_v3_for_request(ctx, id, &event));
    assert(gua_poll_owned_action_event_v1(ctx, owner, id, &event));
    assert(event.base.request_id == id && event.base.status == GUA_ACTION_STATUS_FAILED &&
        event.base.error_code == GUA_ACTION_ERROR_STALE_GUARD);
    assert(!gua_poll_owned_action_event_v1(ctx, owner, id, &event));
    assert(gua_consume_next_action_request_for_profile(ctx, GUA_OBSERVATION_PROFILE_DEBUG, &request));
    assert(request.request_id == second && request.action == GUA_ACTION_CLICK);
    assert(!gua_consume_next_action_request_for_profile(ctx, GUA_OBSERVATION_PROFILE_DEBUG, &request));
    assert(gua_release_game_input_owner(ctx, owner));
    gua_destroy_context(ctx);
}

int main() {
    fifo_host_support();
    auto* ctx = gua_create_context();
    frame(ctx, "Buy");
    gua_context_status_t status {sizeof(status)};
    assert(gua_get_context_status(ctx, &status));
    const auto owner = gua_create_game_input_owner(ctx);
    const auto other = gua_create_game_input_owner(ctx);
    gua_action_request_descriptor_t action {sizeof(action), GUA_ACTION_CLICK, "buy"};
    uint64_t id = 0;
    assert(gua_enqueue_action_guarded_v1(ctx, &action, owner, 0, 0, status.revision, &id) == GUA_ACTION_ERROR_STALE_GUARD);
    assert(id == 0);
    assert(gua_enqueue_action_guarded_v1(ctx, &action, owner, 0, status.session_epoch, status.revision + 1, &id) == GUA_ACTION_ERROR_STALE_GUARD);
    assert(id == 0);
    assert(gua_enqueue_action_guarded_v1(ctx, &action, owner, 0, status.session_epoch, status.revision, &id) == 1);
    gua_action_request_t request {sizeof(request)};
    // Authoritative profile changes between enqueue and host consumption.
    assert(!gua_consume_action_request_for_profile(ctx, GUA_ACTION_CLICK, "buy", 1, &request));
    gua_event_v3_t event {sizeof(event), {sizeof(gua_event_v2_t)}};
    assert(!gua_poll_event_v3_for_request(ctx, id, &event));
    assert(!gua_poll_owned_action_event_v1(ctx, other, id, &event));
    assert(gua_poll_owned_action_event_v1(ctx, owner, id, &event));
    assert(event.base.request_id == id && event.base.error_code == GUA_ACTION_ERROR_STALE_GUARD);
    assert(!gua_poll_owned_action_event_v1(ctx, owner, id, &event));
    assert(gua_enqueue_action_guarded_v1(ctx, &action, owner, 0, status.session_epoch, status.revision, &id) == 1);
    frame(ctx, "Changed");
    assert(!gua_consume_action_request_for_profile(ctx, GUA_ACTION_CLICK, "buy", 0, &request));
    assert(gua_poll_owned_action_event_v1(ctx, owner, id, &event));
    assert(event.base.error_code == GUA_ACTION_ERROR_STALE_GUARD);
    assert(gua_get_context_status(ctx, &status));
    assert(gua_enqueue_action_guarded_v1(ctx, &action, owner, 0, status.session_epoch, status.revision, &id) == 1);
    assert(gua_consume_action_request_for_profile(ctx, GUA_ACTION_CLICK, "buy", 0, &request));
    assert(gua_release_game_input_owner(ctx, owner));
    // Disconnect cannot destroy the consumed request's host completion path.
    gua_action_result_t result {sizeof(result), id, GUA_ACTION_CLICK, GUA_ACTION_STATUS_SUCCEEDED, 0, "buy"};
    assert(gua_emit_action_result(ctx, &result));
    assert(!gua_poll_event_v3(ctx, &event));
    assert(!gua_poll_owned_action_event_v1(ctx, other, id, &event));
    assert(gua_enqueue_action_for_profile(ctx, &action, 0, &id) == 1);
    assert(gua_consume_action_request(ctx, GUA_ACTION_CLICK, "buy", &request));
    result.request_id = id;
    assert(gua_emit_action_result(ctx, &result));
    assert(gua_poll_event_v3(ctx, &event)); // Legacy path is unchanged.
    for (int i = 0; i < 256; ++i)
        assert(gua_enqueue_action_guarded_v1(ctx, &action, other, 0, status.session_epoch, status.revision, &id) == 1);
    uint64_t overflow = 0;
    assert(gua_enqueue_action_guarded_v1(ctx, &action, other, 0, status.session_epoch, status.revision, &overflow) == GUA_ACTION_ERROR_INVALID_ARGUMENT);
    assert(overflow == 0);
    assert(gua_release_game_input_owner(ctx, other));
    assert(gua_get_context_status(ctx, &status));
    const auto cancelled_owner = gua_create_game_input_owner(ctx);
    assert(gua_enqueue_action_guarded_v1(ctx, &action, cancelled_owner, 0, status.session_epoch, status.revision, &id) == 1);
    assert(gua_cancel_action_request(ctx, id) == GUA_ACTION_CANCELLED);
    assert(gua_release_game_input_owner(ctx, cancelled_owner));
    assert(!gua_poll_owned_action_event_v1(ctx, cancelled_owner, id, &event));
    const auto test_owner = gua_create_game_input_owner(ctx);
    const auto intruder = gua_create_game_input_owner(ctx);
    // Generic consumers cannot establish the authoritative current profile.
    for (const int profile : {-1, 2}) {
        assert(gua_enqueue_action_guarded_v1(ctx, &action, test_owner, 0, status.session_epoch, status.revision, &id) == 1);
        assert(!gua_consume_action_request_for_profile(ctx, GUA_ACTION_CLICK, "buy", profile, &request));
        assert(gua_poll_owned_action_event_v1(ctx, test_owner, id, &event));
        assert(event.base.request_id == id && event.base.error_code == GUA_ACTION_ERROR_STALE_GUARD);
    }
    assert(gua_enqueue_action_guarded_v1(ctx, &action, test_owner, 0, status.session_epoch, status.revision, &id) == 1);
    assert(!gua_consume_action_request(ctx, GUA_ACTION_CLICK, "buy", &request));
    assert(gua_poll_owned_action_event_v1(ctx, test_owner, id, &event));
    assert(event.base.error_code == GUA_ACTION_ERROR_STALE_GUARD);
    // Queued cancellation retains an owner-only, one-shot terminal completion.
    for (int i = 0; i < 300; ++i) {
        assert(gua_enqueue_action_guarded_v1(ctx, &action, test_owner, 0, status.session_epoch, status.revision, &id) == 1);
        assert(gua_cancel_action_request(ctx, id) == GUA_ACTION_CANCELLED);
        assert(gua_cancel_action_request(ctx, id) == GUA_ACTION_CANCEL_NOT_FOUND);
        assert(!gua_consume_action_request_for_profile(ctx, GUA_ACTION_CLICK, "buy", 0, &request));
        assert(!gua_poll_event_v3_for_request(ctx, id, &event));
        assert(!gua_poll_owned_action_event_v1(ctx, intruder, id, &event));
        assert(gua_poll_owned_action_event_v1(ctx, test_owner, id, &event));
        assert(event.base.request_id == id && event.base.status == GUA_ACTION_STATUS_FAILED);
        assert(event.base.error_code == GUA_ACTION_ERROR_CANCELLED && event.session_epoch == status.session_epoch);
        assert(!gua_poll_owned_action_event_v1(ctx, test_owner, id, &event));
    }

    assert(gua_release_game_input_owner(ctx, test_owner));
    assert(gua_release_game_input_owner(ctx, intruder));
    assert(gua_get_context_status(ctx, &status) && status.pending_request_count == 0);
    // Aggregate retention remains bounded when consumed requests outlive owners.
    const auto gone = gua_create_game_input_owner(ctx);
    assert(gua_enqueue_action_guarded_v1(ctx, &action, gone, 0, status.session_epoch, status.revision, &id) == 1);
    assert(gua_consume_action_request_for_profile(ctx, GUA_ACTION_CLICK, "buy", 0, &request));
    const auto in_flight = id;
    assert(gua_release_game_input_owner(ctx, gone));
    const auto live = gua_create_game_input_owner(ctx);
    for (int i = 0; i < 255; ++i)
        assert(gua_enqueue_action_guarded_v1(ctx, &action, live, 0, status.session_epoch, status.revision, &id) == 1);
    const auto third = gua_create_game_input_owner(ctx);
    assert(gua_enqueue_action_guarded_v1(ctx, &action, third, 0, status.session_epoch, status.revision, &overflow) == GUA_ACTION_ERROR_INVALID_ARGUMENT);
    assert(overflow == 0);
    result.request_id = in_flight;
    assert(gua_emit_action_result(ctx, &result)); // late host completion frees its slot
    assert(gua_enqueue_action_guarded_v1(ctx, &action, third, 0, status.session_epoch, status.revision, &id) == 1);
    assert(gua_release_game_input_owner(ctx, live));
    assert(gua_release_game_input_owner(ctx, third));
    assert(gua_get_context_status(ctx, &status) && status.pending_request_count == 0);
    // The thin C++ overload supplies explicit current authority; legacy generic fails closed.
    gua::Context cpp;
    frame(cpp.native_handle(), "Buy");
    assert(gua_get_context_status(cpp.native_handle(), &status));
    const auto cpp_owner = gua_create_game_input_owner(cpp.native_handle());
    assert(gua_enqueue_action_guarded_v1(cpp.native_handle(), &action, cpp_owner, 0, status.session_epoch, status.revision, &id) == 1);
    gua::ActionRequest cpp_request;
    assert(!cpp.consume_action(gua::ActionType::click, "buy", cpp_request));
    assert(gua_poll_owned_action_event_v1(cpp.native_handle(), cpp_owner, id, &event));
    assert(event.base.error_code == GUA_ACTION_ERROR_STALE_GUARD);
    assert(gua_enqueue_action_guarded_v1(cpp.native_handle(), &action, cpp_owner, 0, status.session_epoch, status.revision, &id) == 1);
    assert(cpp.consume_action(gua::ActionType::click, "buy", gua::ObservationProfile::debug, cpp_request));
    assert(gua_release_game_input_owner(cpp.native_handle(), cpp_owner));
    gua_destroy_context(ctx);
}
