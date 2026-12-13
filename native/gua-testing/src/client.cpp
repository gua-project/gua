#include "client.hpp"
#include "gua/build_config.h"
#include "recording.hpp"

namespace gua::test_detail {
namespace {
const char* cstring(const Json& value, const std::string& name)
{
    auto* p = find(value, name);
    if (!p) return nullptr;
    const auto& s = of(*p, Json::string).text;
    require(s.find('\0') == s.npos, "embedded_nul");
    return s.c_str();
}

Json read(gua_testing_client& client, std::string_view type, const Budget& budget)
{
    budget.check();
    if (client.remote) return client.remote->request(obj({{"type", str(std::string(type))}}), budget);
    auto* ctx = client.context;
    return capture([&](char* data, int n) {
        if (type == "get_ui_tree") return gua_copy_ui_tree_json(ctx, data, n);
        if (type == "get_world_object_tree") return gua_copy_world_object_tree_json(ctx, GUA_OBSERVATION_PROFILE_DEBUG, data, n);
        if (type == "get_diagnostics") return gua_copy_diagnostics_json(ctx, data, n);
        if (type == "get_screenshot") return gua_copy_screenshot_json(ctx, data, n);
        invalid("invalid_read");
    }, budget);
}

// Flatten the public protocol selector once for the Core and bridge descriptors.
Json compile_selector(const Json& value)
{
    allow(value, {"id", "role", "name", "text", "scope", "visible", "enabled"});
    auto selector = obj();
    for (const std::string key : {"id", "role", "name", "text"}) {
        auto* criterion = find(value, key);
        if (!criterion) continue;
        allow(*criterion, {"value", "match"});
        auto& pattern = field(*criterion, "value", Json::string);
        require(!pattern.text.empty() && pattern.text.find('\0') == std::string::npos, "empty_criterion");
        auto mode = text(*criterion, "match", "exact");
        require(mode == "exact" || mode == "contains" || mode == "regex", "invalid_match");
        selector.fields[key] = pattern;
        selector.fields[key + "Match"] = num(mode == "exact" ? GUA_MATCH_EXACT :
            mode == "contains" ? GUA_MATCH_CONTAINS : GUA_MATCH_REGEX);
    }
    if (auto* scope = find(value, "scope")) {
        allow(*scope, {"parentId", "directChild"});
        auto& parent = field(*scope, "parentId", Json::string);
        require(!parent.text.empty() && parent.text.find('\0') == std::string::npos, "invalid_scope");
        selector.fields["parentId"] = parent;
        selector.fields["directChild"] = boolean(flag(*scope, "directChild"));
    }
    for (auto key : {"visible", "enabled"})
        if (find(value, key)) selector.fields[key] = num(flag(value, key) ? GUA_FILTER_TRUE : GUA_FILTER_FALSE);
    return selector;
}

Json query_nodes(gua_testing_client& client, const Json& selector, const Budget& budget)
{
    gua_selector_v1_t descriptor{
        sizeof(gua_selector_v1_t), cstring(selector, "id"), get<int>(selector, "idMatch"),
        cstring(selector, "role"), get<int>(selector, "roleMatch"),
        cstring(selector, "name"), get<int>(selector, "nameMatch"),
        cstring(selector, "text"), get<int>(selector, "textMatch"),
        cstring(selector, "parentId"), flag(selector, "directChild") ? 1 : 0,
        get<int>(selector, "visible"), get<int>(selector, "enabled")};
    budget.check();
    if (client.remote) {
        auto command = selector;
        if (auto* id = find(selector, "id")) {
            command.fields["selectorId"] = *id;
            command.fields.erase("id");
        }
        command.fields["type"] = str("query_nodes");
        command.fields["directChild"] = num(descriptor.direct_child);
        return client.remote->request(std::move(command), budget);
    }
    return capture([&](char* data, int n) {
        return gua_query_nodes_json(client.context, &descriptor, data, n);
    }, budget);
}

const char* verb(int action)
{
    if (action == GUA_ACTION_CLICK) return "click_node";
    if (action == GUA_ACTION_FOCUS) return "focus_node";
    return action_name(action);
}

void validate_arguments(const Json& arguments, int action)
{
    switch (action) {
    case GUA_ACTION_SET_VALUE:
        allow(arguments, {"value", "sensitive"});
        field(arguments, "value", Json::string);
        break;
    case GUA_ACTION_SELECT:
        allow(arguments, {"value"});
        require(!text(arguments, "value").empty(), "missing_value");
        break;
    case GUA_ACTION_SET_CHECKED:
        allow(arguments, {"checked"});
        field(arguments, "checked", Json::boolean);
        break;
    case GUA_ACTION_SCROLL:
        allow(arguments, {"deltaX", "deltaY", "scrollUnit"});
        numeric<float>(arguments.at("deltaX"));
        numeric<float>(arguments.at("deltaY"));
        require(get<unsigned>(arguments, "scrollUnit") <= 1, "invalid_unit");
        break;
    case GUA_ACTION_PRESS_KEY:
        allow(arguments, {"key", "modifiers"});
        require(!text(arguments, "key").empty() && get<unsigned>(arguments, "modifiers") <= 15, "invalid_key");
        break;
    default: allow(arguments, {}); break;
    }
    cstring(arguments, "value");
    cstring(arguments, "key");
    flag(arguments, "sensitive");
}

struct Operation {
    gua_testing_client& client;
    Budget budget;
    const char* stage = "resolve";
    uint64_t request = 0, epoch = 0, revision = 0, frame = 0;
    int action = 0, host_error = 0;
    std::string node, screen;
    bool sent = false, confirmed = false;

    Operation(gua_testing_client& target, const Json& command, const gua_testing_cancel* token)
        : client(target), budget(command, token) {}

    Json summary() const
    {
        return obj({{"stage", str(stage)}, {"requestId", num(request)}, {"hostConfirmed", boolean(confirmed)},
            {"nodeId", str(node)}, {"screen", str(screen)}, {"action", num(action)}, {"hostError", num(host_error)},
            {"sessionEpoch", num(epoch)}, {"frameSequence", num(frame)}, {"revision", num(revision)}});
    }
    void observe(const Json& tree)
    {
        auto current = numeric<uint64_t>(tree.at("sessionEpoch"));
        if (!current || (epoch && current != epoch)) throw Failure{GUA_TESTING_UNCONFIRMED, "stale_session"};
        epoch = current;
        revision = numeric<uint64_t>(tree.at("revision"));
        frame = numeric<uint64_t>(tree.at("frameSequence"));
        screen = field(tree, "screen", Json::string).text;
    }

    void resolve_one(const Json& selector, const Json& filter, bool hidden)
    {
        for (;;) {
            auto before = read(client, "get_ui_tree", budget);
            observe(before);
            auto query = query_nodes(client, selector, budget);
            auto after = read(client, "get_ui_tree", budget);
            observe(after);
            auto decision = resolve(before, query, after, filter);
            budget.check();
            if (decision.status == GUA_TESTING_AMBIGUOUS)
                throw Failure{decision.status, "ambiguous_selector"};
            auto payload = parse(decision.json.c_str());
            const auto& ids = payload.at("ids").items;
            if (flag(payload, "stable")) {
                node = ids.empty() ? "" : ids.front().text;
                if (hidden ? !flag(payload, "visible") : decision.status == GUA_TESTING_OK) return;
            }
            budget.delay(budget.interval);
        }
    }

    void enqueue(const Json& args, bool focused)
    {
        stage = "enqueue";
        gua_action_request_descriptor_t desc{sizeof(gua_action_request_descriptor_t), action,
            focused ? nullptr : node.c_str(), cstring(args, "value"), get<float>(args, "deltaX"),
            get<float>(args, "deltaY"), flag(args, "checked") ? 1 : 0, cstring(args, "key"),
            get<uint32_t>(args, "modifiers"), flag(args, "sensitive") ? 1 : 0, get<int>(args, "scrollUnit")};
        budget.check();
        sent = true;
        if (client.remote) {
            Json command = args;
            command.fields["type"] = str(verb(action));
            if (!focused) command.fields["nodeId"] = str(node);
            auto receipt = client.remote->request(std::move(command), budget);
            request = numeric<uint64_t>(receipt.at("requestId"));
        } else {
            int code = gua_enqueue_action(client.context, &desc, &request);
            if (code != GUA_ACTION_ACCEPTED) {
                host_error = code;
                throw Failure{GUA_TESTING_REJECTED, "action_rejected"};
            }
        }
        if (request <= client.last_action) throw Failure{GUA_TESTING_UNCONFIRMED, "invalid_receipt"};
        client.last_action = request;
        budget.check();
    }

    Json poll()
    {
        if (client.remote)
            return client.remote->request(obj({{"type", str("poll_events")}, {"requestId", num(request)}}), budget);
        gua_event_v3_t event{};
        event.struct_size = sizeof(event);
        event.base.struct_size = sizeof(event.base);
        if (!gua_poll_event_v3_for_request(client.context, request, &event)) return {};
        auto& e = event.base;
        require(e.status == GUA_ACTION_STATUS_SUCCEEDED || e.status == GUA_ACTION_STATUS_FAILED, "invalid_status");
        return obj({{"requestId", num(e.request_id)}, {"action", num(e.action)}, {"nodeId", str(e.node_id)},
            {"succeeded", boolean(e.status == GUA_ACTION_STATUS_SUCCEEDED)}, {"error", num(e.error_code)},
            {"value", str(e.value)}, {"sensitive", boolean(e.sensitive != 0)}, {"sessionEpoch", num(event.session_epoch)},
            {"frameSequence", num(event.frame_sequence)}, {"revision", num(event.revision)}});
    }

    Result complete(bool focused, bool sensitive)
    {
        stage = "completion";
        for (;;) {
            budget.check();
            auto event = poll();
            budget.check();
            if (event.type != Json::null) {
                const auto event_epoch = numeric<uint64_t>(event.at("sessionEpoch"));
                const auto event_frame = numeric<uint64_t>(event.at("frameSequence"));
                const auto event_revision = numeric<uint64_t>(event.at("revision"));
                const auto error = numeric<int>(event.at("error"));
                const bool succeeded = field(event, "succeeded", Json::boolean).text == "true";
                field(event, "sensitive", Json::boolean);
                field(event, "value", Json::string);
                const int code = gua_testing_completion_v1(request, action, focused ? nullptr : node.c_str(), epoch,
                    numeric<uint64_t>(event.at("requestId")), numeric<int>(event.at("action")), cstring(event, "nodeId"),
                    event_epoch, succeeded, error);
                if (code == GUA_TESTING_UNCONFIRMED) throw Failure{code, "invalid_completion"};
                confirmed = true;
                frame = event_frame;
                revision = event_revision;
                host_error = error;
                Json result = summary();
                result.fields["succeeded"] = boolean(succeeded);
                result.fields["sensitive"] = boolean(sensitive || flag(event, "sensitive"));
                result.fields["value"] = sensitive || flag(event, "sensitive") ? str("") : event.at("value");
                if (!succeeded) result.fields["error"] = str("host_failed");
                return Result(code, dump(result));
            }
            if (client.remote) {
                auto status = client.remote->request(obj({{"type", str("get_context_status")}}), budget);
                if (numeric<uint64_t>(status.at("sessionEpoch")) != epoch)
                    throw Failure{GUA_TESTING_UNCONFIRMED, "stale_session"};
            } else {
                gua_context_status_t status{};
                status.struct_size = sizeof(status);
                if (!gua_get_context_status(client.context, &status) || status.session_epoch != epoch)
                    throw Failure{GUA_TESTING_UNCONFIRMED, "stale_session"};
            }
            budget.delay(budget.interval);
        }
    }

    Result run(const Json& command)
    {
        allow(command, {"op", "selector", "filter", "action", "arguments", "timeoutMs", "pollMs", "currentFocus"});
        const auto op = text(command, "op");
        if (op == "tree" || op == "world" || op == "diagnostics" || op == "screenshot") {
            allow(command, {"op", "timeoutMs", "pollMs"});
            stage = "observation";
            auto result = read(client, op == "tree" ? "get_ui_tree" : op == "world" ? "get_world_object_tree" :
                op == "diagnostics" ? "get_diagnostics" : "get_screenshot", budget);
            budget.check();
            of(result, Json::object);
            return ok(result);
        }
        const bool dispatch = op == "act";
        const bool focused = flag(command, "currentFocus");
        require(dispatch || op == "resolve" || op == "actionable" || op == "hidden", "unknown_operation");
        if (!dispatch) require(!find(command, "currentFocus") && !find(command, "arguments"), "invalid_query");
        if (!dispatch && op != "actionable") require(!find(command, "action"), "invalid_query");
        Json filter = find(command, "filter") ? field(command, "filter", Json::object) : obj();
        require(!find(filter, "action"));
        if (dispatch || op == "actionable") {
            stage = "actionability";
            action = action_type(text(command, "action"));
            if (!focused) filter.fields["action"] = num(action);
        }
        const Json args = find(command, "arguments") ? field(command, "arguments", Json::object) : obj();
        if (dispatch) validate_arguments(args, action);
        if (focused) {
            require(dispatch && action == GUA_ACTION_PRESS_KEY && !find(command, "selector") &&
                filter.fields.empty(), "invalid_focus");
            observe(read(client, "get_ui_tree", budget));
        } else {
            auto selector = compile_selector(field(command, "selector", Json::object));
            require(op != "hidden" || filter.fields.empty(), "invalid_hidden_filter");
            resolve_one(selector, filter, op == "hidden");
            if (!dispatch) return ok(summary());
            resolve_one(selector, filter, false);
        }
        const auto before = revision;
        enqueue(args, focused);
        auto result = complete(focused, flag(args, "sensitive"));
        if (result.status == GUA_TESTING_OK)
            result.recording_step = dump(recorded_action(parse(result.json.c_str()), args, before, focused));
        return result;
    }

    Result execute(const Json& command)
    {
        try { return run(command); }
        catch (const gua_value_detail::failure&) {
            return error(sent ? GUA_TESTING_UNCONFIRMED : GUA_TESTING_INVALID, "invalid_response");
        }
        catch (const Failure& f) {
            if (f.host_error) host_error = f.host_error;
            if (sent && (f.code == GUA_TESTING_INVALID ||
                (f.code == GUA_TESTING_REJECTED && request != 0)))
                return error(GUA_TESTING_UNCONFIRMED, "invalid_response");
            return error(f.code, f.reason);
        }
    }

    Result error(int code, const char* reason) const
    {
        auto payload = summary();
        payload.fields["error"] = str(reason);
        payload.fields["sideEffectsUnknown"] = boolean(sent && !confirmed && code != GUA_TESTING_REJECTED);
        return Result(code, dump(payload));
    }
};
} // namespace

Result execute_one(gua_testing_client& client, const Json& command, const gua_testing_cancel* cancel, uint64_t& epoch)
{
    Operation operation(client, command, cancel);
    operation.epoch = epoch;
    auto result = operation.execute(command);
    result.request_id = operation.request;
    epoch = operation.epoch;
    return result;
}

Json current_tree(gua_testing_client& client, const Budget& budget)
{
    return read(client, "get_ui_tree", budget);
}
} // namespace gua::test_detail

using namespace gua::test_detail;

extern "C" {
gua_testing_client_t* gua_testing_local_v1(gua_context_t* context)
{
    if (!context) return nullptr;
    return new (std::nothrow) gua_testing_client{context, {}};
}
gua_testing_client_t* gua_testing_loopback_v1(uint16_t port)
{
#if GUA_COMPILED_REMOTE
    if (!port) return nullptr;
    try { return new gua_testing_client{nullptr, loopback(port)}; }
    catch (...) { return nullptr; }
#else
    (void)port;
    return nullptr;
#endif
}
void gua_testing_client_destroy(gua_testing_client_t* client) { delete client; }

gua_testing_result_t* gua_testing_execute_v1(gua_testing_client_t* client, const char* command_json,
    const gua_testing_cancel_t* cancel)
{
    return protect([&] {
        require(client != nullptr);
        uint64_t epoch = 0;
        return execute_one(*client, parse(command_json), cancel, epoch);
    });
}
}
