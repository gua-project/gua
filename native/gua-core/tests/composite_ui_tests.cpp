#include "gua/gua.hpp"
#include "gua/semantic_lint.h"
#include <cassert>
#include <cstdlib>

using namespace gua;

static void frame(Context& ctx, uint64_t lifetime, bool expanded, bool restricted = false)
{
    ctx.begin_frame("saves");
    ctx.node_v2("tree", "tree", "Saves", {}, {.lifetime = 1});
    AgentPolicy policy;
    if (restricted) policy.allowed_actions = 0;
    if (lifetime) {
        ctx.node_v2("branch", "treeitem", "Same", {}, {.parent_id = "tree", .selected = false,
            .expanded = expanded, .lifetime = lifetime}, true, true, policy);
        ctx.node_v2("file", "treeitem", "Same", {}, {.parent_id = "branch", .selected = false,
            .lifetime = 3, .bounds_unknown = !expanded});
    }
    ctx.node_v2("private", "menu", "Menu", {}, {.lifetime = 4}, true, true, {AgentExposure::private_});
    ctx.node_v2("delete", "menuitem", "Delete", {}, {.parent_id = "private", .checked = false, .lifetime = 5});
    ctx.node_v2("disabled", "button", "Disabled", {}, {.lifetime = 6}, true, false);
    ctx.node_v2("custom", "button", "Click only", {}, {.action_mask = 1ULL << GUA_ACTION_CLICK, .lifetime = 7});
    ctx.end_frame();
}

static std::string lint_json(gua_context_t* core, int profile)
{
    gua_semantic_lint_options_v1_t options{sizeof(options), profile, 0};
    gua_semantic_lint_report_t* report = nullptr;
    assert(gua_semantic_lint_analyze(core, &options, &report) == 0);
    const int length = gua_semantic_lint_report_copy_json(report, nullptr, 0);
    std::string lint(static_cast<size_t>(length), '\0');
    assert(length > 0 && gua_semantic_lint_report_copy_json(report, lint.data(), length) == length);
    gua_semantic_lint_report_destroy(report);
    return lint;
}

static std::string public_report(bool include_private)
{
    Context ctx;
    ctx.begin_frame("mixed");
    ctx.node_v2("button", "button", "Public", {}, {});
    if (include_private)
        ctx.node_v2("secret", "dialog", "Hidden", {}, {.modal = true, .lifetime = 1},
            true, true, {AgentExposure::private_});
    ctx.end_frame();
    return lint_json(ctx.native_handle(), GUA_OBSERVATION_PROFILE_PLAYER);
}

static void observation_limit_keeps_the_newest_events()
{
    Context ctx;
    auto* core = ctx.native_handle();
    frame(ctx, 2, true);
    const auto observe = [&](const char* id) {
        assert(ctx.emit_action_result({0, ActionType::click, GUA_ACTION_STATUS_SUCCEEDED, 0, id}));
    };
    observe("disabled");
    observe("custom");
    observe("delete");
    gua_trim_observed_events_v1(core, 1);
    gua_event_v2_t result{sizeof(result)};
    assert(gua_poll_event_v2(core, &result) && !result.request_id);
#if GUA_TEST_PLAYER_ONLY
    assert(std::string(result.node_id) == "custom");
#else
    assert(std::string(result.node_id) == "delete");
#endif
    assert(!gua_poll_event_v2(core, &result));
    observe("custom");
    gua_trim_observed_events_v1(core, 0);
    assert(!gua_poll_event_v2(core, &result));
}

static void focused_request_is_bound_to_the_authorized_input()
{
    Context ctx;
    auto* core = ctx.native_handle();
    const auto publish = [&](bool first, uint64_t generation) {
        ctx.begin_frame("inputs");
        ctx.node_v2("a", "textbox", "A", {}, {.focused = first, .lifetime = generation});
        ctx.node_v2("b", "textbox", "B", {}, {.focused = !first, .lifetime = 3});
        ctx.end_frame();
    };
    const gua_action_request_descriptor_t key{sizeof(key), GUA_ACTION_PRESS_KEY, nullptr, nullptr, 0, 0, 0, "A"};
    for (bool move_focus : {true, false}) {
        publish(true, 1);
        uint64_t id = 0;
        assert(gua_enqueue_action_for_profile(core, &key, GUA_OBSERVATION_PROFILE_PLAYER, &id) == GUA_ACTION_ACCEPTED && id);
        publish(!move_focus, move_focus ? 1 : 2);
        gua_action_request_t request{sizeof(request)};
        assert(!gua_consume_next_action_request_v1(core, GUA_OBSERVATION_PROFILE_PLAYER, &request));
        gua_event_v2_t result{sizeof(result)};
        assert(gua_poll_event_v2_for_request_and_profile(core, id, GUA_OBSERVATION_PROFILE_PLAYER, &result));
        assert(result.request_id == id && result.action == GUA_ACTION_PRESS_KEY && !result.node_id[0]);
        assert(result.status == GUA_ACTION_STATUS_FAILED && result.error_code == GUA_ACTION_ERROR_NODE_NOT_FOUND);
        assert(!gua_poll_event_v2_for_request_and_profile(core, id, GUA_OBSERVATION_PROFILE_PLAYER, &result));
    }
}

int main()
{
#ifdef _MSC_VER
    _set_error_mode(_OUT_TO_STDERR);
    _set_abort_behavior(0, _WRITE_ABORT_MSG | _CALL_REPORTFAULT);
#endif
    Context ctx;
    observation_limit_keeps_the_newest_events();
    focused_request_is_bound_to_the_authorized_input();
    assert(public_report(false) == public_report(true));
    auto* core = ctx.native_handle();
    frame(ctx, 2, false);
    const auto legacy = ctx.ui_tree_json();
    assert(legacy.find("\"role\":\"treeitem\"") == std::string::npos && legacy.find("expanded") == std::string::npos);
    const auto tree = ctx.ui_tree_v3_json();
    assert(tree.find("\"expanded\":false") != std::string::npos);
    const auto player = ctx.ui_tree_v3_json(ObservationProfile::player);
    assert(player.find("delete") == std::string::npos && player.find("file") == std::string::npos);
    uint64_t id = 0;
    const auto enqueue = [&](ActionType action, const char* target, ObservationProfile profile = ObservationProfile::debug) {
        return ctx.enqueue_action({0, action, target}, profile, id);
    };
    assert(enqueue(ActionType::click, "delete", ObservationProfile::player) == GUA_ACTION_ERROR_NODE_NOT_FOUND);
#if GUA_TEST_PLAYER_ONLY
    assert(tree == player && !gua_copy_ui_tree_v3_json_for_profile(core, 0, nullptr, 0));
    assert(enqueue(ActionType::select, "file", ObservationProfile::player) == GUA_ACTION_ERROR_NODE_NOT_FOUND);
    assert(enqueue(ActionType::expand, "branch", ObservationProfile::debug) == GUA_ACTION_ERROR_INVALID_ARGUMENT);
    assert(enqueue(ActionType::expand, "branch", ObservationProfile::player) == GUA_ACTION_ACCEPTED);
    gua_action_request_t allowed{sizeof(allowed)};
    assert(!gua_consume_next_action_request_v1(core, 0, &allowed));
    assert(!gua_consume_next_action_request_v1(core, 2, &allowed));
    assert(gua_consume_next_action_request_v1(core, -1, &allowed) && allowed.request_id == id);
    assert(ctx.emit_action_result({id, ActionType::expand, GUA_ACTION_STATUS_SUCCEEDED, 0, "branch"}));
    ActionEvent completed;
    assert(ctx.poll_action_event(id, completed) && completed.request_id == id);
    assert(!ctx.poll_action_event(id, completed));
    return 0;
#endif
    assert(tree.find("\"bounds\":{}") != std::string::npos);
    assert(enqueue(ActionType::click, "disabled") == GUA_ACTION_ERROR_DISABLED);
    assert(enqueue(ActionType::select, "file") == GUA_ACTION_ERROR_HIDDEN);
    assert(enqueue(ActionType::focus, "custom") == GUA_ACTION_ERROR_UNSUPPORTED);
    assert(!id);
    assert(enqueue(ActionType::expand, "branch") == GUA_ACTION_ACCEPTED);
    ActionRequest request;
    assert(ctx.consume_action(ActionType::expand, "branch", request) && request.request_id == id);
    ActionEvent event{id, ActionType::expand, GUA_ACTION_STATUS_SUCCEEDED, 0, "branch"};
    assert(ctx.emit_action_result(event) && !ctx.emit_action_result(event));
    assert(ctx.poll_action_event(id, event) && event.request_id == id && event.action == ActionType::expand);
    assert(!ctx.poll_action_event(id, event));
    frame(ctx, 2, true);
    assert(ctx.ui_tree_v3_json().find("\"revision\":2") != std::string::npos);
    assert(enqueue(ActionType::expand, "file") == GUA_ACTION_ERROR_UNSUPPORTED);
    assert(ctx.enqueue_action({0, ActionType::select, "file", "branch"}, id) == GUA_ACTION_ERROR_INVALID_VALUE);
    gua_action_request_t next{sizeof(next)};
    const auto failed_once = [&](int error, int profile) {
        assert(!gua_consume_next_action_request_v1(core, 0, &next));
        gua_event_v3_t result{sizeof(result), {sizeof(gua_event_v2_t)}};
        assert(gua_poll_event_v3_for_request_and_profile(core, id, profile, &result));
        assert(result.base.request_id == id && result.base.status == GUA_ACTION_STATUS_FAILED && result.base.error_code == error);
        assert(!gua_poll_event_v3_for_request_and_profile(core, id, profile, &result));
    };
    assert(enqueue(ActionType::collapse, "branch", ObservationProfile::player) == 1);
    frame(ctx, 2, true, true);
    frame(ctx, 2, true);
    failed_once(GUA_ACTION_ERROR_UNSUPPORTED, 1);
    assert(enqueue(ActionType::select, "file") == 1);
    frame(ctx, 2, false);
    frame(ctx, 2, true);
    failed_once(GUA_ACTION_ERROR_HIDDEN, 0);
    // The child retains its own key and token. Replacing the ancestor
    // still retires any queued action scoped to the previous model.
    assert(enqueue(ActionType::select, "file") == 1);
    frame(ctx, 7, true);
    failed_once(GUA_ACTION_ERROR_NODE_NOT_FOUND, 0);
    assert(enqueue(ActionType::click, "delete") == 1);
    assert(!gua_consume_next_action_request_v1(core, GUA_OBSERVATION_PROFILE_PLAYER, &next));
    failed_once(GUA_ACTION_ERROR_NODE_NOT_FOUND, 0);
    assert(enqueue(ActionType::collapse, "branch") == 1);
    frame(ctx, 8, true);
    failed_once(GUA_ACTION_ERROR_NODE_NOT_FOUND, 0);
    assert(enqueue(ActionType::collapse, "branch") == 1);
    frame(ctx, 0, true);
    frame(ctx, 8, true);
    failed_once(GUA_ACTION_ERROR_NODE_NOT_FOUND, 0);
    assert(lint_json(core, 0).find("contradiction") == std::string::npos);
}
