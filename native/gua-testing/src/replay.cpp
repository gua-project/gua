#include "client.hpp"
#include "recording.hpp"

struct gua_testing_input_receipt {
    gua_testing_client& client;
    uint64_t epoch = 0, id = 0;
    gua::test_detail::Json step;
    std::optional<gua::test_detail::DispatchGuard> guard;
    bool terminal = false;

    explicit gua_testing_input_receipt(gua_testing_client& c) : client(c) {}
    ~gua_testing_input_receipt()
    {
        if (id && !terminal) client.remote->close();
    }
};

namespace gua::test_detail {
namespace {
void check_epoch(uint64_t actual, uint64_t& expected)
{
    if (!actual || (expected && actual != expected)) throw Failure{GUA_TESTING_UNCONFIRMED, "stale_session"};
    expected = actual;
}

std::string unescape(std::string_view input)
{
    std::string decoded;
    for (size_t i = 0; i < input.size(); ++i) {
        if (input[i] != '%') {
            decoded += input[i];
            continue;
        }
        require(i + 2 < input.size(), "invalid_condition");
        unsigned byte{};
        auto begin = input.data() + i + 1;
        auto parsed = std::from_chars(begin, begin + 2, byte, 16);
        require(parsed.ec == std::errc{} && parsed.ptr == begin + 2, "invalid_condition");
        decoded += static_cast<char>(byte);
        i += 2;
    }
    require(gua_value_detail::unicode(decoded) && decoded.find('\0') == decoded.npos, "invalid_condition");
    return decoded;
}

struct Condition {
    std::string kind, id, expected;

    explicit Condition(std::string_view expression)
    {
        auto first = expression.find(':');
        require(first != expression.npos, "invalid_condition");
        kind = expression.substr(0, first);
        expression.remove_prefix(first + 1);
        auto next = expression.find(':');
        id = unescape(expression.substr(0, next));
        require(!id.empty(), "invalid_condition");
        if (kind == "value" || kind == "text") {
            require(next != expression.npos && expression.find(':', next + 1) == expression.npos, "invalid_condition");
            expected = unescape(expression.substr(next + 1));
        } else {
            require(next == expression.npos && (kind == "visible" || kind == "hidden" || kind == "enabled" ||
                kind == "disabled" || kind == "focused" || kind == "unfocused" ||
                kind == "checked" || kind == "unchecked"), "invalid_condition");
        }
    }

    bool matches(const Json& tree) const
    {
        const Json* node = nullptr;
        for (auto& item : field(tree, "nodes", Json::array).items) {
            if (field(item, "id", Json::string).text != id) continue;
            require(!node, "duplicate_node");
            node = &item;
        }
        if (!node) return kind == "hidden";
        if (kind == "visible" || kind == "hidden")
            return field(*node, "visible", Json::boolean).text == (kind == "visible" ? "true" : "false");
        if (kind == "enabled" || kind == "disabled")
            return field(*node, "enabled", Json::boolean).text == (kind == "enabled" ? "true" : "false");
        if (kind == "text" || kind == "value") {
            auto* value = find(*node, kind);
            return value && (value->type == Json::string || (kind == "value" &&
                (value->type == Json::number || value->type == Json::boolean))) && value->text == expected;
        }
        auto* state = find(*node, "state");
        if (!state) return false;
        bool positive = !kind.starts_with("un");
        auto* value = find(*state, positive ? kind : kind.substr(2));
        return value && of(*value, Json::boolean).text == (positive ? "true" : "false");
    }
};

void check_cancel(const gua_testing_cancel* token)
{
    if (token && token->requested.load()) throw Failure{GUA_TESTING_CANCELLED, "cancelled"};
}

void wait_delay(int64_t duration, const gua_testing_cancel* token)
{
    while (duration > 0) {
        check_cancel(token);
        auto slice = std::min<int64_t>(duration, token ? 10 : 1000);
        std::this_thread::sleep_for(Milliseconds(slice));
        duration -= slice;
    }
    check_cancel(token);
}

const Json& resolve_secret(const Json& step, const Json& secrets)
{
    auto* p = find(secrets, text(step, "secretKey"));
    require(p && p->type == Json::string && p->text.find('\0') == p->text.npos, "missing_secret");
    return *p;
}

Json ui_command(const Json& step, const Json& options, const Json& secrets)
{
    auto& target = step.at("target");
    auto job = obj({{"op", str("act")}, {"action", step.at("action")},
        {"timeoutMs", num(get<int>(options, "timeoutMs", 1000))}, {"pollMs", num(get<int>(options, "pollMs", 10))}});
    if (flag(target, "currentFocus")) job.fields["currentFocus"] = boolean(true);
    else {
        auto selector = obj();
        // A v1 recording may store an empty optional name. Core and the
        // original C# role query both treat this as no label constraint.
        for (auto key : {"id", "role", "name"})
            if (auto* pattern = find(target, key); pattern && !pattern->text.empty())
                selector.fields[key] = obj({{"value", *pattern}});
        if (auto* scope = find(target, "scope")) selector.fields["scope"] = obj({{"parentId", *scope}});
        job.fields["selector"] = std::move(selector);
    }
    auto arguments = obj();
    switch (action_type(text(step, "action"))) {
    case GUA_ACTION_SET_VALUE:
        arguments.fields["sensitive"] = step.at("sensitive");
        arguments.fields["value"] = flag(step, "sensitive") ? resolve_secret(step, secrets) : step.at("value");
        break;
    case GUA_ACTION_SET_CHECKED: arguments.fields["checked"] = boolean(recorded_check(text(step, "value"))); break;
    case GUA_ACTION_SELECT: arguments.fields["value"] = step.at("value"); break;
    case GUA_ACTION_PRESS_KEY:
        arguments.fields["key"] = step.at("value");
        arguments.fields["modifiers"] = num(get<uint32_t>(step, "modifiers"));
        break;
    case GUA_ACTION_SCROLL:
        for (auto name : {"deltaX", "deltaY", "scrollUnit"})
            arguments.fields[name] = find(step, name) ? step.at(name) : num(0);
        break;
    }
    job.fields["arguments"] = std::move(arguments);
    return job;
}

struct InputSession {
    gua_testing_client& client;
    uint64_t& epoch;
    uint64_t owner = 0;
    bool attempted = false;
    bool unconfirmed = false;
    bool released = false;
    bool live = false;

    ~InputSession()
    {
        if (owner) gua_release_game_input_owner(client.context, owner);
        if (client.remote && attempted && ((!live && !released) || unconfirmed)) client.remote->close();
    }

    void check_session(const Budget& budget, bool cleanup)
    {
        budget.check();
        if (client.remote) {
            auto status = client.remote->request(obj({{"type", str("get_context_status")}}), budget);
            check_epoch(numeric<uint64_t>(status.at("sessionEpoch")), epoch);
        } else {
            if (!owner) owner = gua_create_game_input_owner(client.context);
            uint64_t current{};
            int expired{};
            if (!owner || !gua_get_game_input_owner_health(client.context, owner, &current, &expired))
                throw Failure{GUA_TESTING_UNCONFIRMED, "owner_lost"};
            check_epoch(current, epoch);
            if (!cleanup && expired) throw Failure{GUA_TESTING_UNCONFIRMED, "lease_expired"};
        }
    }

    uint64_t describe(const Input& input, bool confirmed, const Budget& budget)
    {
        if (input.kind != GUA_GAME_INPUT_SEMANTIC || input.operation == GUA_GAME_INPUT_RELEASE) return 0;
        auto actions = client.remote ? client.remote->request(obj({{"type", str("get_game_input_actions")}}), budget) :
            capture([&](char* dst, int size) { return gua_copy_game_input_actions_json(client.context, dst, size); }, budget);
        check_epoch(numeric<uint64_t>(actions.at("sessionEpoch")), epoch);
        bool found = false;
        for (auto& action : field(actions, "actions", Json::array).items) {
            if (text(action, "id") != input.target) continue;
            require(!found, "duplicate_input_action");
            found = true;
            if (!flag(action, "active")) throw Failure{GUA_TESTING_REJECTED, "inactive", GUA_GAME_INPUT_ERROR_INACTIVE};
            if (field(action, "requiresConfirmation", Json::boolean).text == "true" && !confirmed)
                throw Failure{GUA_TESTING_REJECTED, "confirmation_required", GUA_GAME_INPUT_ERROR_CONFIRMATION_REQUIRED};
        }
        if (!found) throw Failure{GUA_TESTING_REJECTED, "action_not_found", GUA_GAME_INPUT_ERROR_ACTION_NOT_FOUND};
        return numeric<uint64_t>(actions.at("revision"));
    }

    Result send(const Json& step, const Json& secrets, const std::set<std::string>& confirmations,
        const Budget& budget, bool cleanup, const DispatchGuard* guard = nullptr,
        gua_testing_input_receipt_t* pending = nullptr, bool single = false)
    {
        const bool resume = pending && pending->id;
        auto input = resume ? Input{} : input_for(step, live);
        auto verb = text(step, "operation");
        auto args = step.at("arguments");
        args.fields.erase("confirmed");
        args.fields.erase("sensitive");
        bool sensitive = flag(step, "sensitive");
        if (sensitive && !live) args.fields[verb == "text_input" ? "text" : "value"] = resolve_secret(step, secrets);
        bool confirmed = input.kind == GUA_GAME_INPUT_SEMANTIC &&
            input.operation != GUA_GAME_INPUT_RELEASE && confirmations.contains(input.target);
        uint64_t receipt = resume ? pending->id : 0;
        bool sent = resume;
        const char* phase = "input-preflight";
        auto finish = [&](int code, const char* reason, bool observed, int host_error) {
            auto payload = obj({{"requestId", num(receipt)}, {"stage", str(phase)}, {"operation", str(verb)},
                {"sessionEpoch", num(epoch)}, {"hostConfirmed", boolean(observed)}, {"hostError", num(host_error)}});
            if (observed) payload.fields["succeeded"] = boolean(code == GUA_TESTING_OK);
            if (pending) {
                pending->terminal = observed || code != GUA_TESTING_OK;
                if (!pending->terminal) payload.fields["pending"] = boolean(true);
            }
            if (reason) payload.fields["error"] = str(reason);
            if (sent && !observed && code != GUA_TESTING_OK && (code != GUA_TESTING_REJECTED || receipt)) {
                payload.fields["sideEffectsUnknown"] = boolean(true);
                unconfirmed = true;
            }
            if (cleanup && observed && code == GUA_TESTING_OK) released = true;
            Result result(code, dump(payload));
            result.request_id = receipt;
            if (observed && code == GUA_TESTING_OK) {
                auto recorded = step;
                auto& fields = recorded.fields.at("arguments").fields;
                for (auto key : {"confirmed", "secretKey", "sensitive"}) fields.erase(key);
                if (sensitive) {
                    fields.erase("text");
                    fields.erase("value");
                }
                // The input receipt has no associated UI revision.
                recorded.fields["preRevision"] = recorded.fields["postRevision"] = num(0);
                recorded.fields["requestId"] = num(receipt);
                result.recording_step = dump(recorded);
            }
            return result;
        };
        auto dispatch = [&]() -> std::optional<Result> {
            check_session(budget, cleanup);
            auto revision = describe(input, confirmed, budget);
            budget.check();
            phase = cleanup ? "cleanup-enqueue" : "input-enqueue";
            attempted = sent = true;
            if (client.remote) {
                args.fields["type"] = str(verb);
                if (guard) guard->apply(args);
                if (sensitive) args.fields["sensitive"] = boolean(true);
                if (confirmed) args.fields["confirmed"] = boolean(true);
                auto result = client.remote->request(std::move(args), budget);
                receipt = numeric<uint64_t>(result.at("requestId"));
                if (find(result, "sessionEpoch")) check_epoch(numeric<uint64_t>(result.at("sessionEpoch")), epoch);
            } else {
                auto* value = find(args, verb == "text_input" ? "text" : "value");
                auto encoded = value ? dump(*value) : "null";
                gua_game_input_request_descriptor_v2_t descriptor{sizeof(descriptor), owner, input.kind,
                    input.operation, input.target.c_str(), encoded.c_str(), input.x, input.y,
                    input.lease, input.device, sensitive, confirmed};
                uint64_t request = 0;
                auto status = input.operation == GUA_GAME_INPUT_RELEASE || cleanup
                    ? gua_enqueue_game_input_v2(client.context, &descriptor, &request)
                    : gua_enqueue_game_input_guarded_v2(client.context, &descriptor, GUA_OBSERVATION_PROFILE_DEBUG,
                        epoch, revision, &request);
                if (status != GUA_GAME_INPUT_OK) return finish(GUA_TESTING_REJECTED, "input_rejected", false, status);
                receipt = request;
            }
            if (receipt <= client.last_input) return finish(GUA_TESTING_UNCONFIRMED, "invalid_receipt", false, 0);
            client.last_input = receipt;
            return std::nullopt;
        };
        try {
            if (!resume) {
                if (auto error = dispatch()) return std::move(*error);
                if (pending) {
                    budget.check();
                    pending->id = receipt;
                    pending->epoch = epoch;
                    return finish(GUA_TESTING_OK, nullptr, false, 0);
                }
            } else attempted = true;
            phase = cleanup ? "cleanup-completion" : "input-completion";
            for (;;) {
                check_session(budget, cleanup);
                auto poll = obj({{"type", str("poll_game_input")}, {"requestId", num(receipt)}});
                if (guard) guard->apply(poll);
                auto result = client.remote ? client.remote->request(std::move(poll), budget) :
                    capture([&](char* dst, int size) {
                        return gua_copy_game_input_result_json(client.context, owner, receipt, dst, size);
                    }, budget);
                budget.check();
                // Unguarded legacy results may omit the epoch. An explicit
                // epoch must match even when adjacent status reads agree.
                if (guard || find(result, "sessionEpoch"))
                    check_epoch(numeric<uint64_t>(result.at("sessionEpoch")), epoch);
                if (field(result, "completed", Json::boolean).text == "true") {
                    auto id = numeric<uint64_t>(result.at("requestId"));
                    auto succeeded = field(result, "succeeded", Json::boolean).text == "true";
                    auto error = numeric<int>(result.at("errorCode"));
                    if (id != receipt || (succeeded && error != 0))
                        return finish(GUA_TESTING_UNCONFIRMED, "invalid_input_completion", false, 0);
                    check_session(budget, cleanup);
                    return finish(succeeded ? GUA_TESTING_OK : GUA_TESTING_FAILED,
                        succeeded ? nullptr : "host_failed", true, error);
                }
                if (single) return finish(GUA_TESTING_OK, nullptr, false, 0);
                budget.delay(budget.interval);
            }
        } catch (const Failure& failure) {
            if (sent && (failure.code == GUA_TESTING_INVALID || (receipt && failure.code == GUA_TESTING_REJECTED)))
                return finish(GUA_TESTING_UNCONFIRMED, "invalid_response", false, 0);
            return finish(failure.code, failure.reason, false, failure.host_error);
        } catch (const gua_value_detail::failure&) {
            return finish(sent ? GUA_TESTING_UNCONFIRMED : GUA_TESTING_INVALID, "invalid_response", false, 0);
        }
    }
};

Result replay(gua_testing_client& client, const Json& recording, const Json& options, const Json& secrets,
    const gua_testing_cancel* cancel)
{
    validate_recording(recording);
    check_cancel(cancel);
    allow(options, {"timingMode", "timeoutMs", "pollMs", "allowGameInput", "confirmedActionIds", "cleanupTimeoutMs"});
    of(secrets, Json::object);
    auto timing = text(options, "timingMode", "preferConditions");
    require(timing == "preferConditions" || timing == "preserveDelays", "invalid_timing");
    int cleanup_ms = get<int>(options, "cleanupTimeoutMs", 1000);
    require(cleanup_ms > 0 && get<int>(options, "timeoutMs", 1000) >= 0 && get<int>(options, "pollMs", 10) > 0);
    std::set<std::string> confirmations;
    if (auto* list = find(options, "confirmedActionIds"))
        for (auto& id : of(*list, Json::array).items) confirmations.insert(of(id, Json::string).text);
    auto& steps = recording.at("steps").items;
    for (auto& step : steps) {
        check_cancel(cancel);
        if (find(step, "coordinateFallback")) throw Failure{GUA_TESTING_UNSUPPORTED, "coordinate_executor_required"};
        if (text(step, "action") == "game_input" && !flag(options, "allowGameInput"))
            throw Failure{GUA_TESTING_UNSUPPORTED, "game_input_not_enabled"};
        if (timing == "preferConditions" && find(step, "waitCondition")) (void)Condition(text(step, "waitCondition"));
    }
    for (auto& step : steps) {
        check_cancel(cancel);
        if (!flag(step, "sensitive")) continue;
        auto& secret = resolve_secret(step, secrets);
        if (text(step, "action") == "game_input")
            validate_input_value(secret, text(step, "operation") == "text_input");
    }

    uint64_t epoch = 0, request_id = 0;
    int64_t previous = 0;
    int status = GUA_TESTING_OK;
    InputSession inputs{client, epoch};
    auto results = arr();
    size_t count = 0;
    for (auto& step : steps) {
        auto item = obj({{"index", num(count)}, {"action", step.at("action")},
            {"recordedRequestId", num(get<uint64_t>(step, "requestId"))}});
        request_id = 0;
        try {
            check_cancel(cancel);
            auto offset = get<int64_t>(step, "relativeMilliseconds");
            if (timing == "preferConditions" && find(step, "waitCondition")) {
                Condition condition(text(step, "waitCondition"));
                Budget wait(options, cancel);
                for (;;) {
                    auto tree = current_tree(client, wait);
                    check_epoch(numeric<uint64_t>(tree.at("sessionEpoch")), epoch);
                    wait.check();
                    if (condition.matches(tree)) break;
                    wait.delay(wait.interval);
                }
            } else wait_delay(offset - previous, cancel);
            previous = offset;
            auto result = text(step, "action") == "game_input"
                ? inputs.send(step, secrets, confirmations, Budget(options, cancel), false)
                : execute_one(client, ui_command(step, options, secrets), cancel, epoch);
            status = result.status;
            request_id = result.request_id;
            auto outcome = parse(result.json.c_str());
            if (status == GUA_TESTING_OK && (!request_id || !flag(outcome, "hostConfirmed") ||
                !flag(outcome, "succeeded"))) status = GUA_TESTING_UNCONFIRMED;
            item.fields["result"] = std::move(outcome);
        } catch (const Failure& error) {
            status = error.code;
            item.fields["result"] = obj({{"stage", str("wait")}, {"error", str(error.reason)}, {"hostConfirmed", boolean(false)}});
        } catch (const gua_value_detail::failure&) {
            status = GUA_TESTING_INVALID;
            item.fields["result"] = obj({{"stage", str("wait")}, {"error", str("invalid_response")}, {"hostConfirmed", boolean(false)}});
        }
        item.fields["status"] = num(status);
        results.items.push_back(std::move(item));
        if (status != GUA_TESTING_OK) break;
        ++count;
    }

    auto payload = obj({{"stepCount", num(steps.size())}, {"completedSteps", num(count)}, {"primaryStatus", num(status)}});
    payload.fields["steps"] = std::move(results);
    if (inputs.attempted) {
        // A separate, finite cleanup budget survives cancellation. When an
        // in-flight input is unresolved, also drop its owner to cover late
        // completion after this explicit release has already been consumed.
        auto release = obj({{"action", str("game_input")}, {"operation", str("release_all_game_inputs")},
            {"arguments", obj()}, {"sensitive", boolean(false)}});
        auto cleanup_options = obj({{"timeoutMs", num(cleanup_ms)}, {"pollMs", num(get<int>(options, "pollMs", 10))}});
        auto cleanup = inputs.send(release, obj(), {}, Budget(cleanup_options, nullptr), true);
        payload.fields["cleanup"] = parse(cleanup.json.c_str());
        payload.fields["cleanupStatus"] = num(cleanup.status);
        if (status == GUA_TESTING_OK && cleanup.status != GUA_TESTING_OK) status = cleanup.status;
    }
    auto result = Result(status, dump(payload));
    result.request_id = request_id;
    return result;
}
} // namespace

Result live_input(gua_testing_client& client, const Json& command, const Budget& budget,
    gua_testing_input_receipt_t* pending)
{
    if (!client.remote) return failure(GUA_TESTING_UNSUPPORTED, "remote_client_required");
    uint64_t epoch = 0;
    InputSession session{client, epoch};
    if (text(command, "op") == "release_inputs") {
        allow(command, {"op", "timeoutMs", "pollMs"});
        auto release = obj({{"action", str("game_input")}, {"operation", str("release_all_game_inputs")},
            {"arguments", obj()}, {"sensitive", boolean(false)}});
        return session.send(release, obj(), {}, budget, true);
    }
    session.live = true;
    allow(command, {"op", "operation", "arguments", "allowGameInput", "allowRawInput", "guard", "timeoutMs", "pollMs"});
    (void)flag(command, "allowRawInput");
    if (!flag(command, "allowGameInput")) return failure(GUA_TESTING_UNSUPPORTED, "game_input_not_enabled");
    const auto& args = field(command, "arguments", Json::object);
    auto step = obj({{"action", str("game_input")}, {"operation", field(command, "operation", Json::string)},
        {"arguments", args}, {"sensitive", boolean(flag(args, "sensitive"))}});
    auto input = input_for(step, true);
    if (input.kind == GUA_GAME_INPUT_CLEANUP || (input.operation == GUA_GAME_INPUT_RESET && find(command, "guard")))
        return failure(GUA_TESTING_UNSUPPORTED, "unsupported_operation");
    if (input.kind != GUA_GAME_INPUT_SEMANTIC && !flag(command, "allowRawInput"))
        return failure(GUA_TESTING_UNSUPPORTED, "raw_input_not_enabled");
    std::set<std::string> confirmations;
    if (flag(args, "confirmed")) confirmations.insert(input.target);
    std::optional<DispatchGuard> guard;
    if (auto* expected = find(command, "guard")) {
        guard = verify_guard(client, *expected, budget);
        epoch = guard->epoch;
    }
    if (pending) {
        pending->guard = guard;
        pending->step = step;
        if (flag(step, "sensitive")) {
            auto& stored = pending->step.fields.at("arguments").fields;
            stored.erase("value");
            stored.erase("text");
        }
    }
    return session.send(step, obj(), confirmations, budget, false, guard ? &*guard : nullptr, pending);
}
} // namespace gua::test_detail

extern "C" gua_testing_result_t* gua_testing_input_begin_v1(gua_testing_client_t* client,
    const char* command_json, const gua_testing_cancel_t* cancel, gua_testing_input_receipt_t** receipt)
{
    using namespace gua::test_detail;
    if (receipt) *receipt = nullptr;
    std::unique_ptr<gua_testing_input_receipt> created;
    auto* result = protect([&] {
        require(client && receipt);
        auto command = parse(command_json);
        require(text(command, "op") == "game_input", "expected_game_input");
        created = std::make_unique<gua_testing_input_receipt>(*client);
        return live_input(*client, command, Budget(command, cancel), created.get());
    });
    if (result && result->status == GUA_TESTING_OK) *receipt = created.release();
    return result;
}

extern "C" gua_testing_result_t* gua_testing_input_poll_v1(gua_testing_input_receipt_t* receipt,
    int wait_for_completion, const char* options_json, const gua_testing_cancel_t* cancel)
{
    using namespace gua::test_detail;
    return protect([&] {
        require(receipt && !receipt->terminal && receipt->id, "invalid_receipt");
        require(wait_for_completion == 0 || wait_for_completion == 1);
        auto options = options_json ? parse(options_json) : obj();
        allow(options, {"timeoutMs", "pollMs"});
        InputSession session{receipt->client, receipt->epoch};
        session.live = true;
        return session.send(receipt->step, obj(), {}, Budget(options, cancel), false,
            receipt->guard ? &*receipt->guard : nullptr, receipt, !wait_for_completion);
    });
}

extern "C" void gua_testing_input_receipt_destroy(gua_testing_input_receipt_t* receipt)
{
    delete receipt;
}

extern "C" gua_testing_result_t* gua_testing_replay_v1(gua_testing_client_t* client, const char* recording_json,
    const char* options_json, const char* secrets_json, const gua_testing_cancel_t* cancel)
{
    using namespace gua::test_detail;
    return protect([&] {
        require(client != nullptr);
        return replay(*client, parse(recording_json), options_json ? parse(options_json) : obj(),
            secrets_json ? parse(secrets_json) : obj(), cancel);
    });
}
