#include "recording.hpp"
#include "../../gua-core/src/input_targets.hpp"
#include "../../gua-core/src/input_value_schema.hpp"
#include <tuple>

namespace gua::test_detail {
namespace {
int bound(const Json& value, const char* key, int min = 0, int max = 60000)
{
    int n = numeric<int>(value.at(key));
    require(n >= min && n <= max, "timed_range");
    return n;
}
bool bit(const Json& value, const char* key) { return field(value, key, Json::boolean).text == "true"; }
bool present(const Json& value, const char* key) { auto p = find(value, key); return p && p->type != Json::null; }

Json convert(Json recording, Json options)
{
    allow(options, {"durationMilliseconds", "maxLatenessMilliseconds", "executionTimeoutMilliseconds",
        "cleanupTimeoutMilliseconds", "semanticValueTypes"});
    const auto types = find(options, "semanticValueTypes") ? field(options, "semanticValueTypes", Json::object) : obj();
    options.fields.erase("semanticValueTypes");
    options.fields["schemaVersion"] = num(1);
    options.fields["timingProvenance"] = str("legacy-unknown");
    require(get<int>(recording, "schemaVersion") == 2, "timed_requires_v2");
    require(find(recording, "steps"), "missing_steps");
    auto& steps = recording.fields.at("steps");
    of(steps, Json::array);
    for (auto& step : steps.items) {
        require(text(step, "action") == "game_input" && !find(step, "waitCondition"), "timed_requires_input_only");
        require(find(step, "arguments"), "missing_arguments");
        auto& args = step.fields.at("arguments");
        if (find(args, "leaseMs") && !get<unsigned>(args, "leaseMs")) args.fields["leaseMs"] = num(5000);
    }
    validate_recording(recording);
    auto inputs = arr();
    for (const auto& step : steps.items) {
        auto input = input_for(step);
        const auto& args = step.at("arguments");
        if (input.operation == GUA_GAME_INPUT_RESET || input.kind == GUA_GAME_INPUT_TEXT_INPUT ||
            input.kind == GUA_GAME_INPUT_CLEANUP) input.target.clear();
        auto item = obj({{"offsetMilliseconds", step.at("relativeMilliseconds")}, {"kind", num(input.kind)},
            {"operation", num(input.operation)}, {"target", str(input.target)}, {"deviceIndex", num(input.device)},
            {"x", num(input.x)}, {"y", num(input.y)}, {"sensitive", step.at("sensitive")}});
        if (input.operation == GUA_GAME_INPUT_DOWN ||
            (input.operation == GUA_GAME_INPUT_SET && input.kind != GUA_GAME_INPUT_TEXT_INPUT))
            item.fields["leaseMilliseconds"] = num(input.lease);
        if (auto key = find(step, "secretKey")) item.fields["secretKey"] = *key;
        auto value = find(args, input.kind == GUA_GAME_INPUT_TEXT_INPUT ? "text" : "value");
        if (value) item.fields["value"] = *value;
        if (input.kind == GUA_GAME_INPUT_SEMANTIC) {
            if (auto type = find(types, input.target)) item.fields["semanticValueType"] = *type;
            else if (value && value->type == Json::string) item.fields["semanticValueType"] = num(GUA_GAME_INPUT_TEXT);
        }
        inputs.items.emplace_back(std::move(item));
    }
    options.fields["inputs"] = std::move(inputs);
    return options;
}

bool valid_target(int kind, int op, const std::string& target, double x, double y)
{
    using namespace gua_input_detail;
    switch (kind) {
    case GUA_GAME_INPUT_SEMANTIC:
        return (op == GUA_GAME_INPUT_PRESS || op == GUA_GAME_INPUT_RELEASE || op == GUA_GAME_INPUT_SET) &&
            valid_game_input_id(target);
    case GUA_GAME_INPUT_KEYBOARD:
        return (op == GUA_GAME_INPUT_PRESS || op == GUA_GAME_INPUT_DOWN || op == GUA_GAME_INPUT_UP) &&
            valid_keyboard_code(target);
    case GUA_GAME_INPUT_POINTER:
        if (op == GUA_GAME_INPUT_DOWN || op == GUA_GAME_INPUT_UP) return valid_pointer_button(target);
        if (op == GUA_GAME_INPUT_MOVE_ABSOLUTE) return target == "absolute:viewport_pixels" ||
            (target == "absolute:viewport_normalized" && x >= 0 && x <= 1 && y >= 0 && y <= 1);
        if (op == GUA_GAME_INPUT_MOVE_DELTA) return target == "delta:";
        return op == GUA_GAME_INPUT_WHEEL && (target == "pixels" || target == "lines");
    case GUA_GAME_INPUT_GAMEPAD:
        if (op == GUA_GAME_INPUT_DOWN || op == GUA_GAME_INPUT_UP) return valid_gamepad_button(target);
        if (op == GUA_GAME_INPUT_SET) return valid_gamepad_axis(target);
        return op == GUA_GAME_INPUT_RESET && target.empty();
    case GUA_GAME_INPUT_TEXT_INPUT: return op == GUA_GAME_INPUT_SET && target.empty();
    case GUA_GAME_INPUT_CLEANUP: return op == GUA_GAME_INPUT_RELEASE_ALL && target.empty();
    default: return false;
    }
}

void validate_plan(const Json& plan)
{
    allow(plan, {"schemaVersion", "durationMilliseconds", "maxLatenessMilliseconds", "executionTimeoutMilliseconds",
        "cleanupTimeoutMilliseconds", "inputs", "clock", "requireApplicationTimes", "requireSameTickApplication",
        "timingProvenance"});
    auto provenance = text(plan, "timingProvenance", "planned");
    require(get<int>(plan, "schemaVersion") == 1 && get<unsigned>(plan, "clock") <= 1 &&
        (provenance == "planned" || provenance == "legacy-unknown"), "invalid_timed_header");
    (void)flag(plan, "requireApplicationTimes");
    (void)flag(plan, "requireSameTickApplication");
    int duration = bound(plan, "durationMilliseconds"), late = bound(plan, "maxLatenessMilliseconds");
    int timeout = bound(plan, "executionTimeoutMilliseconds", 1);
    bound(plan, "cleanupTimeoutMilliseconds", 1);
    require(timeout > duration + late, "insufficient_timed_budget");
    const auto& inputs = field(plan, "inputs", Json::array).items;
    require(!inputs.empty() && inputs.size() <= 1000, "timed_input_count");
    std::set<std::tuple<int, std::string, int>> held;
    int offset = 0;
    for (auto& item : inputs) {
        allow(item, {"offsetMilliseconds", "kind", "operation", "target", "value", "leaseMilliseconds",
            "x", "y", "deviceIndex", "sensitive", "secretKey", "semanticValueType"});
        offset = bound(item, "offsetMilliseconds", offset, duration);
        int kind = bound(item, "kind", 1, 6), op = bound(item, "operation", 1, 10);
        const auto& target = field(item, "target", Json::string).text;
        int device = get<int>(item, "deviceIndex");
        int type = present(item, "semanticValueType") ? bound(item, "semanticValueType", 1, 4) : 0;
        int lease = get<int>(item, "leaseMilliseconds");
        require(lease >= 0 && lease <= 60000 && device >= 0 && device <= 3 &&
            (kind == GUA_GAME_INPUT_GAMEPAD || !device) && (kind == GUA_GAME_INPUT_SEMANTIC || !type) &&
            valid_target(kind, op, target, get<double>(item, "x"), get<double>(item, "y")), "invalid_timed_input");
        bool sensitive = flag(item, "sensitive");
        if (sensitive) {
            require(op == GUA_GAME_INPUT_SET && (kind == GUA_GAME_INPUT_SEMANTIC || kind == GUA_GAME_INPUT_TEXT_INPUT) &&
                nonblank(text(item, "secretKey")) && !present(item, "value"), "invalid_secret_reference");
        } else {
            require(!present(item, "secretKey"), "unexpected_secret");
            if (op != GUA_GAME_INPUT_SET) require(!present(item, "value"), "unexpected_value");
            else if (kind == GUA_GAME_INPUT_GAMEPAD)
                require(std::abs(numeric<double>(item.at("value"))) <= 1, "invalid_axis");
            else {
                const auto& value = item.at("value");
                validate_input_value(value, kind == GUA_GAME_INPUT_TEXT_INPUT);
                if (type) require(gua_input_detail::value_valid(value, type, false, 0, 0, nullptr), "timed_value_type");
            }
        }
        auto key = std::make_tuple(kind, target, device);
        if (kind == GUA_GAME_INPUT_CLEANUP) held.clear();
        else if (op == GUA_GAME_INPUT_RESET) {
            std::erase_if(held, [&](const auto& v) { return std::get<0>(v) == kind && std::get<2>(v) == device; });
        } else if (op == GUA_GAME_INPUT_RELEASE || op == GUA_GAME_INPUT_UP) held.erase(key);
        else if ((op == GUA_GAME_INPUT_DOWN || op == GUA_GAME_INPUT_SET) &&
                 kind != GUA_GAME_INPUT_TEXT_INPUT && type != GUA_GAME_INPUT_TEXT) {
            require((lease ? lease : 5000) > timeout + late, "insufficient_lease");
            held.insert(key);
        }
    }
    require(held.empty(), "unreleased_input");
}

double timestamp(const Json& item, const char* key)
{
    auto& node = item.at(key);
    if (node.type == Json::null) return -1;
    double n = numeric<double>(node);
    require(n >= 0, "invalid_time");
    return n;
}
} // namespace

void validate_timed_result(const Json& envelope)
{
    allow(envelope, {"schemaVersion", "result"});
    require(get<int>(envelope, "schemaVersion") == 1, "timed_result_version");
    auto& result = envelope.at("result");
    allow(result, {"outcome", "cleanupSucceeded", "neutralConfirmed", "failureCode", "clock", "simulationScope",
        "maxLatenessMilliseconds", "executionTimeoutMilliseconds", "cleanupTimeoutMilliseconds",
        "applicationTimingConfirmed", "inputs"});
    int outcome = bound(result, "outcome", 0, 4), clock = bound(result, "clock", 0, 1);
    int late = bound(result, "maxLatenessMilliseconds"), timeout = bound(result, "executionTimeoutMilliseconds", 1);
    bound(result, "cleanupTimeoutMilliseconds", 1);
    bool cleanup = bit(result, "cleanupSucceeded"), neutral = bit(result, "neutralConfirmed");
    bool timing = bit(result, "applicationTimingConfirmed");
    require((!neutral || cleanup) && (outcome || neutral) && (!timing || outcome == 0), "invalid_timed_outcome");
    const auto& scope = result.at("simulationScope");
    require((scope.type == Json::null && !clock) || (scope.type == Json::string && (!clock || nonblank(scope.text))));
    static const std::set<std::string> codes[] = {
        {}, {"lifecycle-source-changed", "lifecycle-evidence-gap", "lease-expired-before-release",
        "lifecycle-or-session-unconfirmed", "host-health-failed", "host-rejected-or-failed",
        "application-time-unconfirmed", "host-or-clock-exception", "cleanup-unconfirmed", "application-order-or-tick-violation"},
        {"caller-cancelled"}, {"execution-timeout", "completion-or-boundary-timeout"},
        {"max-lateness-exceeded", "send-exceeded-max-lateness", "application-time-violation"}
    };
    require(outcome ? codes[outcome].contains(text(result, "failureCode")) : result.at("failureCode").type == Json::null,
        "timed_failure_code");
    const auto& inputs = field(result, "inputs", Json::array).items;
    require(!inputs.empty() && inputs.size() <= 1000, "timed_input_count");
    int index = 0, offset = 0;
    double previous = -1;
    std::set<uint64_t> ids;
    for (auto& item : inputs) {
        allow(item, {"index", "scheduledMilliseconds", "sentMilliseconds", "requestId",
            "resultReceivedMilliseconds", "hostAppliedMilliseconds", "succeeded", "errorCode"});
        require(bound(item, "index") == index++, "timed_index");
        offset = bound(item, "scheduledMilliseconds", offset);
        double sent = timestamp(item, "sentMilliseconds"), received = timestamp(item, "resultReceivedMilliseconds");
        double applied = timestamp(item, "hostAppliedMilliseconds");
        if (!clock && sent >= 0) require(sent >= offset && (outcome || sent - offset <= late), "timed_send");
        auto& id = item.at("requestId");
        if (id.type != Json::null) {
            uint64_t n = 0;
            auto end = id.text.data() + id.text.size();
            auto parsed = std::from_chars(id.text.data(), end, n);
            require(id.type == Json::string && parsed.ec == std::errc{} && parsed.ptr == end && n > 0 &&
                id.text[0] != '0' && ids.insert(n).second && sent >= 0, "timed_request_id");
        }
        if (received < 0) {
            require(applied < 0 && item.at("succeeded").type == Json::null && item.at("errorCode").type == Json::null &&
                outcome != 0, "unconfirmed_timed_input");
        } else {
            bool success = bit(item, "succeeded");
            numeric<int>(item.at("errorCode"));
            require(id.type == Json::string && sent <= received && (outcome || (success && received < timeout)),
                "timed_completion");
        }
        require(!timing || applied >= 0, "missing_application_time");
        if (applied >= 0) {
            require(outcome || (applied >= offset && applied <= offset + late && applied >= previous), "timed_application");
            previous = applied;
        }
    }
}
} // namespace gua::test_detail

using namespace gua::test_detail;

gua_testing_result_t* gua_testing_timed_segment_v1(const char* document_json, const char* conversion_json)
{
    return protect([&] {
        auto plan = parse(document_json);
        if (conversion_json) plan = convert(std::move(plan), parse(conversion_json));
        validate_plan(plan);
        return ok(plan);
    });
}
gua_testing_result_t* gua_testing_timed_result_v1(const char* envelope_json)
{
    return protect([&] {
        auto envelope = parse(envelope_json);
        validate_timed_result(envelope);
        return ok(envelope);
    });
}
