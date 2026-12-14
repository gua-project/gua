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
        if (type == "get_ui_tree_v3") return gua_copy_ui_tree_v3_json(ctx, data, n);
        if (type == "get_world_object_tree") return gua_copy_world_object_tree_json(ctx, GUA_OBSERVATION_PROFILE_DEBUG, data, n);
        if (type == "get_diagnostics") return gua_copy_diagnostics_json(ctx, data, n);
        if (type == "get_screenshot") return gua_copy_screenshot_json(ctx, data, n);
        invalid("invalid_read");
    }, budget);
}

bool supports_composite_ui(gua_testing_client& client, const Budget& budget, std::string_view feature = {})
{
    if (!client.remote) return true;
    try {
        const auto version = read(client, "get_version", budget);
        const auto& features = field(version, "capabilities", Json::array).items;
        const auto supports = [&](std::string_view name) {
            return std::any_of(features.begin(), features.end(), [&](const Json& item) {
                return of(item, Json::string).text == name;
            });
        };
        return supports("semantic_ui_tree_v3") && (feature.empty() || supports(feature));
    } catch (const Failure& failure) {
        if (failure.code != GUA_TESTING_UNSUPPORTED) throw;
        return false;
    }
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

void validate_arguments(const Json& arguments, int action, bool guarded)
{
    switch (action) {
    case GUA_ACTION_SET_VALUE:
        allow(arguments, {"value", "sensitive"});
        field(arguments, "value", Json::string);
        break;
    case GUA_ACTION_SELECT:
        allow(arguments, {"value"});
        if (find(arguments, "value")) require(!text(arguments, "value").empty(), "missing_value");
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
        require(!text(arguments, "key").empty() && (get<uint32_t>(arguments, "modifiers") <= 15 || guarded), "invalid_key");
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
    const char* ui_command = "get_ui_tree";
    bool select_item = false;
    bool sent = false, confirmed = false;
    std::optional<DispatchGuard> guard;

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
        if (guard && (epoch != guard->epoch || revision != guard->revision))
            throw Failure{GUA_TESTING_REJECTED, "stale_guard", GUA_ACTION_ERROR_STALE_GUARD};
        frame = numeric<uint64_t>(tree.at("frameSequence"));
        screen = field(tree, "screen", Json::string).text;
    }

    Json resolve_nodes(const Json& selector, const Json& filter, std::string_view op)
    {
        for (;;) {
            auto before = read(client, ui_command, budget);
            observe(before);
            auto query = query_nodes(client, selector, budget);
            // An ID, text or pattern lookup can discover a row without a
            // role filter. Resolve it against a fresh pair of full snapshots.
            if (std::string_view(ui_command) == "get_ui_tree" && flag(query, "valid")) {
                const auto& matches = field(query, "matches", Json::array).items;
                if (std::any_of(matches.begin(), matches.end(), [](const Json& match) {
                        const auto role = text(match, "role");
                        return role == "tree" || role == "treeitem";
                    })) {
                    if (!supports_composite_ui(client, budget, "ui_tree_items_v1"))
                        throw Failure{GUA_TESTING_UNSUPPORTED, "ui_tree_v3_unavailable"};
                    ui_command = "get_ui_tree_v3";
                    continue;
                }
            }
            auto after = read(client, ui_command, budget);
            observe(after);
            auto decision = resolve(before, query, after, filter);
            budget.check();
            if (op != "query" && decision.status == GUA_TESTING_AMBIGUOUS)
                throw Failure{decision.status, "ambiguous_selector"};
            auto payload = parse(decision.json.c_str());
            const auto& ids = payload.at("ids").items;
            if (flag(payload, "stable")) {
                node = ids.size() == 1 ? ids.front().text : "";
                if (op == "query" || (op == "hidden" ? !flag(payload, "visible") : decision.status == GUA_TESTING_OK)) {
                    if (op == "act") {
                        if (select_item) {
                            const auto& nodes = after.at("nodes").items;
                            const auto item = std::find_if(nodes.begin(), nodes.end(), [&](const Json& n) { return text(n, "id") == node; });
                            require(item != nodes.end() && text(*item, "role") == "treeitem", "missing_value");
                        }
                        return {};
                    }
                    auto result = summary();
                    if (op == "query" || op == "resolve") {
                        // Return this same completed frame. A fourth read could associate
                        // a match with a different generation of the same node ID.
                        std::map<std::string, const Json*> by_id;
                        for (const auto& item : after.at("nodes").items)
                            by_id.emplace(item.at("id").text, &item);
                        auto selected = arr();
                        for (const auto& id : ids) selected.items.push_back(*by_id.at(id.text));
                        result.fields["nodes"] = std::move(selected);
                    }
                    budget.check();
                    return result;
                }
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
            if (guard) guard->apply(command);
            auto receipt = client.remote->request(std::move(command), budget);
            request = numeric<uint64_t>(receipt.at("requestId"));
            if (find(receipt, "sessionEpoch") && numeric<uint64_t>(receipt.at("sessionEpoch")) != epoch)
                throw Failure{GUA_TESTING_UNCONFIRMED, "stale_session"};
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
        if (client.remote) {
            auto command = obj({{"type", str(guard ? "poll_action" : "poll_events")}});
            if (request) command.fields["requestId"] = num(request);
            if (guard) guard->apply(command);
            return client.remote->request(std::move(command), budget);
        }
        gua_event_v3_t event{};
        event.struct_size = sizeof(event);
        event.base.struct_size = sizeof(event.base);
        int found = request ? gua_poll_event_v3_for_request(client.context, request, &event)
                            : gua_poll_event_v3(client.context, &event);
        if (!found) return {};
        auto& e = event.base;
        require(e.status == GUA_ACTION_STATUS_SUCCEEDED || e.status == GUA_ACTION_STATUS_FAILED, "invalid_status");
        return obj({{"requestId", num(e.request_id)}, {"action", num(e.action)}, {"nodeId", str(e.node_id)},
            {"succeeded", boolean(e.status == GUA_ACTION_STATUS_SUCCEEDED)}, {"error", num(e.error_code)},
            {"value", str(e.value)}, {"sensitive", boolean(e.sensitive != 0)}, {"sessionEpoch", num(event.session_epoch)},
            {"frameSequence", num(event.frame_sequence)}, {"revision", num(event.revision)}});
    }

    Result complete(bool focused, bool sensitive, bool single)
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
                if (code == GUA_TESTING_UNCONFIRMED || (guard && event_epoch != guard->epoch))
                    throw Failure{GUA_TESTING_UNCONFIRMED, "invalid_completion"};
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
            if (single) {
                budget.check();
                auto data = summary();
                data.fields["pending"] = boolean(true);
                return ok(data);
            }
            budget.delay(budget.interval);
        }
    }

    Result finish(const Json& args, bool focused, bool single)
    {
        const auto before = revision;
        auto result = complete(focused, flag(args, "sensitive"), single);
        if (confirmed && result.status == GUA_TESTING_OK)
            result.recording_step = dump(recorded_action(parse(result.json.c_str()), args, before, focused));
        return result;
    }

    Result run(const Json& command, bool begin_only = false)
    {
        allow(command, {"op", "selector", "filter", "action", "arguments", "timeoutMs", "pollMs", "currentFocus", "guard"});
        const auto op = text(command, "op");
        if (op == "tree" || op == "tree_v3" || op == "world" || op == "diagnostics" || op == "screenshot") {
            allow(command, {"op", "timeoutMs", "pollMs"});
            stage = "observation";
            if (op == "tree_v3" && !supports_composite_ui(client, budget))
                throw Failure{GUA_TESTING_UNSUPPORTED, "ui_tree_v3_unavailable"};
            auto result = read(client, op == "tree_v3" ? "get_ui_tree_v3" : op == "tree" ? "get_ui_tree" : op == "world" ? "get_world_object_tree" :
                op == "diagnostics" ? "get_diagnostics" : "get_screenshot", budget);
            budget.check();
            of(result, Json::object);
            return ok(result);
        }
        const bool dispatch = op == "act";
        const bool focused = flag(command, "currentFocus");
        require(dispatch || op == "query" || op == "resolve" || op == "actionable" || op == "hidden", "unknown_operation");
        if (!dispatch) require(!find(command, "currentFocus") && !find(command, "arguments") && !find(command, "guard"), "invalid_query");
        if (!dispatch && op != "actionable") require(!find(command, "action"), "invalid_query");
        Json filter = find(command, "filter") ? field(command, "filter", Json::object) : obj();
        require(!find(filter, "action"));
        if (dispatch || op == "actionable") {
            stage = "actionability";
            action = action_type(text(command, "action"));
            if (!focused) filter.fields["action"] = num(action);
        }
        Json args = find(command, "arguments") ? field(command, "arguments", Json::object) : obj();
        if (dispatch) {
            validate_arguments(args, action, find(command, "guard") != nullptr);
            if (auto* expected = find(command, "guard")) guard = verify_guard(client, *expected, budget);
        }
        if (focused) {
            require(dispatch && action == GUA_ACTION_PRESS_KEY && !find(command, "selector") &&
                filter.fields.empty(), "invalid_focus");
            observe(read(client, "get_ui_tree", budget));
        } else {
            auto selector = compile_selector(field(command, "selector", Json::object));
            require(op != "hidden" || filter.fields.empty(), "invalid_hidden_filter");
            select_item = dispatch && action == GUA_ACTION_SELECT && !find(args, "value");
            const auto role = text(selector, "role");
            const auto by_action = text(filter, "byAction");
            const bool extended = role == "tree" || role == "treeitem" || action >= GUA_ACTION_EXPAND ||
                select_item || by_action == "expand" || by_action == "collapse" || find(filter, "expanded") || find(filter, "modal");
            if (extended) {
                const auto feature = find(filter, "modal") ? "ui_dialog_v1" : "ui_tree_items_v1";
                if (!supports_composite_ui(client, budget, feature))
                    throw Failure{GUA_TESTING_UNSUPPORTED, "ui_tree_v3_unavailable"};
                ui_command = "get_ui_tree_v3";
            }
            auto resolved = resolve_nodes(selector, filter, op);
            if (!dispatch) return ok(resolved);
            const auto resolved_id = node;
            resolve_nodes(selector, filter, op);
            if (node != resolved_id) throw Failure{GUA_TESTING_REJECTED, "target_changed", GUA_ACTION_ERROR_NODE_NOT_FOUND};
            if (select_item) args.fields["value"] = str(node);
        }
        enqueue(args, focused);
        return begin_only ? ok(summary()) : finish(args, focused, false);
    }

    Result execute(const Json& command)
    {
        return attempt([&] { return run(command); });
    }

    template<class F> Result attempt(F body)
    {
        try { return body(); }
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
        if (guard && sent && !confirmed && (request || code != GUA_TESTING_REJECTED))
            client.remote->close();
        return Result(code, dump(payload));
    }
};
} // namespace

DispatchGuard verify_guard(gua_testing_client& client, const Json& expected, const Budget& budget)
{
    if (!client.remote) throw Failure{GUA_TESTING_UNSUPPORTED, "remote_client_required"};
    allow(expected, {"sourceId", "sessionEpoch", "profile", "revision"});
    const auto source = field(expected, "sourceId", Json::string).text;
    DispatchGuard guard{numeric<uint64_t>(expected.at("sessionEpoch")),
        numeric<uint64_t>(expected.at("revision")), numeric<unsigned>(expected.at("profile"))};
    constexpr auto max_safe = 9007199254740991ULL;
    require(!source.empty() && source.size() <= 128 && guard.epoch && guard.epoch <= max_safe &&
        guard.revision <= max_safe && guard.profile <= 1, "invalid_guard");
    const auto version = read(client, "get_version", budget);
    const auto& capabilities = field(version, "capabilities", Json::array).items;
    for (auto required : {"guarded_dispatch_v1", "observe_v1"})
        if (std::none_of(capabilities.begin(), capabilities.end(), [&](auto& c) {
            return of(c, Json::string).text == required;
        })) throw Failure{GUA_TESTING_UNSUPPORTED, "guarded_dispatch_unavailable"};
    const auto snapshot = read(client, "get_observe_snapshot", budget);
    if (field(snapshot.at("document"), "sourceId", Json::string).text != source)
        throw Failure{GUA_TESTING_REJECTED, "source_mismatch"};
    return guard;
}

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

struct gua_testing_ui_receipt {
    Operation operation;
    Json arguments;
    const bool focused;
    bool finished = false;

    gua_testing_ui_receipt(gua_testing_client& client, const Json& command)
        : operation(client, command, nullptr),
          arguments(find(command, "arguments") ? field(command, "arguments", Json::object) : obj()),
          focused(flag(command, "currentFocus"))
    {
        // The recorder needs only the sensitive marker after dispatch.
        if (flag(arguments, "sensitive")) arguments = obj({{"sensitive", boolean(true)}});
    }

    template<class F> Result invoke(const gua_testing_cancel* token, F body)
    {
        // Never retain a borrowed cancellation token between calls.
        operation.budget.cancel = token;
        struct Reset {
            Budget& budget;
            ~Reset() { budget.cancel = nullptr; }
        } reset{operation.budget};
        auto result = operation.attempt(body);
        result.request_id = operation.request;
        return result;
    }
};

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

gua_testing_result_t* gua_testing_ui_begin_v1(gua_testing_client_t* client, const char* command_json,
    const gua_testing_cancel_t* cancel, gua_testing_ui_receipt_t** receipt)
{
    if (receipt) *receipt = nullptr;
    std::unique_ptr<gua_testing_ui_receipt> created;
    auto* result = protect([&] {
        require(client && receipt);
        auto command = parse(command_json);
        require(text(command, "op") == "act", "expected_ui_action");
        created = std::make_unique<gua_testing_ui_receipt>(*client, command);
        return created->invoke(cancel, [&] { return created->operation.run(command, true); });
    });
    if (result && result->status == GUA_TESTING_OK) *receipt = created.release();
    return result;
}

gua_testing_result_t* gua_testing_ui_poll_v1(gua_testing_ui_receipt_t* receipt,
    int wait_for_completion, const char* options_json, const gua_testing_cancel_t* cancel)
{
    return protect([&] {
        require(receipt && !receipt->finished, "invalid_receipt");
        receipt->finished = true;
        require(wait_for_completion == 0 || wait_for_completion == 1);
        auto options = options_json ? parse(options_json) : obj();
        allow(options, {"timeoutMs", "pollMs"});
        auto& op = receipt->operation;
        op.budget = Budget(options, nullptr);
        auto result = receipt->invoke(cancel, [&] {
            return op.finish(receipt->arguments, receipt->focused, !wait_for_completion);
        });
        receipt->finished = result.status != GUA_TESTING_OK || op.confirmed;
        return result;
    });
}

void gua_testing_ui_receipt_destroy(gua_testing_ui_receipt_t* receipt) { delete receipt; }

gua_testing_result_t* gua_testing_next_event_v1(gua_testing_client_t* client, const char* options_json,
    const gua_testing_cancel_t* cancel)
{
    return protect([&] {
        require(client != nullptr);
        auto options = options_json ? parse(options_json) : obj();
        allow(options, {"timeoutMs", "pollMs"});
        Operation operation(*client, options, cancel);
        operation.budget.check();
        auto event = operation.poll();
        operation.budget.check();
        if (event.type == Json::null) return ok(event);
        allow(event, {"requestId", "action", "nodeId", "succeeded", "error", "value", "sensitive",
                      "sessionEpoch", "frameSequence", "revision"});
        auto action = numeric<int>(event.at("action"));
        const bool success = field(event, "succeeded", Json::boolean).text == "true";
        require(action >= GUA_ACTION_CLICK && action <= GUA_ACTION_COLLAPSE &&
            success == (numeric<int>(event.at("error")) == 0), "invalid_event");
        for (auto key : {"requestId", "sessionEpoch", "frameSequence", "revision"}) numeric<uint64_t>(event.at(key));
        field(event, "nodeId", Json::string);
        field(event, "value", Json::string);
        if (field(event, "sensitive", Json::boolean).text == "true") event.fields["value"] = str("");
        return ok(event);
    });
}

gua_testing_result_t* gua_testing_execute_v1(gua_testing_client_t* client, const char* command_json,
    const gua_testing_cancel_t* cancel)
{
    return protect([&] {
        require(client != nullptr);
        uint64_t epoch = 0;
        auto command = parse(command_json);
        if (text(command, "op") == "game_input" || text(command, "op") == "release_inputs")
            return live_input(*client, command, Budget(command, cancel));
        return execute_one(*client, command, cancel, epoch);
    });
}

gua_testing_result_t* gua_testing_bridge_v1(gua_testing_client_t* client, const char* command_json,
    const char* options_json, const gua_testing_cancel_t* cancel)
{
    return protect([&] {
        require(client != nullptr);
        if (!client->remote) return failure(GUA_TESTING_UNSUPPORTED, "remote_client_required");
        const auto options = options_json ? parse(options_json) : obj();
        allow(options, {"timeoutMs", "pollMs"});
        Budget budget(options, cancel);
        auto command = parse(command_json);
        const auto type = field(command, "type", Json::string).text;
        // The host still owns authorization and wire validation. In particular,
        // this API cannot be used to bypass the shared dispatch/completion path.
        static const std::set<std::string> allowed{
            "get_version", "get_logs", "get_context_status", "reset_context", "capture_screenshot",
            "query_world_objects", "semantic_lint", "get_observe_snapshot", "subscribe_observations",
            "poll_observations", "unsubscribe_observations", "get_spatial_info", "query_spatial_batch",
            "poll_spatial_batch", "cancel_spatial_batch", "get_clock", "clock_install", "clock_pause",
            "clock_resume", "clock_run_for", "get_game_input_actions", "find_game_input_actions",
            "get_game_input_actions_v2", "find_game_input_actions_v2", "get_game_input_state"};
        require(!find(command, "id") && !find(command, "profile") && !find(command, "observationProfile"),
            "reserved_field");
        if (!allowed.contains(type)) return failure(GUA_TESTING_UNSUPPORTED, "unsupported_command");
        auto& remote = *client->remote;
        auto result = remote.request(std::move(command), budget);
        budget.check();
        if (type == "clock_run_for") {
            const auto operation = numeric<uint64_t>(result.at("operationSequence"));
            const auto epoch = numeric<uint64_t>(result.at("completionSessionEpoch"));
            const auto frame = numeric<uint64_t>(result.at("completionAfterFrameSequence"));
            require(operation && epoch, "invalid_clock_receipt");
            auto status = result;
            for (;;) {
                auto context = remote.request(obj({{"type", str("get_context_status")}}), budget);
                budget.check();
                if (numeric<uint64_t>(context.at("sessionEpoch")) != epoch)
                    return failure(GUA_TESTING_UNCONFIRMED, "stale_session");
                auto completed = numeric<uint64_t>(status.at("completedOperationSequence"));
                if (completed >= operation && numeric<uint64_t>(context.at("frameSequence")) > frame) {
                    result.fields["completedOperationSequence"] = num(completed);
                    break;
                }
                budget.delay(budget.interval);
                status = remote.request(obj({{"type", str("get_clock")}}), budget);
            }
        }
        return ok(result);
    });
}
}
