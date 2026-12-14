#include "recording.hpp"
#include "../../gua-core/src/input_targets.hpp"
#include "../../gua-core/src/input_value_schema.hpp"

namespace gua::test_detail {
bool nonblank(std::string_view value)
{
    require(value.find('\0') == value.npos, "embedded_nul");
    // Same whitespace set as String.IsNullOrWhiteSpace on valid UTF-8.
    constexpr std::string_view spaces[] = {"\u0085", "\u00a0", "\u1680", "\u2000", "\u2001", "\u2002",
        "\u2003", "\u2004", "\u2005", "\u2006", "\u2007", "\u2008", "\u2009", "\u200a", "\u2028",
        "\u2029", "\u202f", "\u205f", "\u3000"};
    while (!value.empty()) {
        if (value.front() == ' ' || (value.front() >= '\t' && value.front() <= '\r')) {
            value.remove_prefix(1);
            continue;
        }
        auto p = std::find_if(std::begin(spaces), std::end(spaces), [&](auto s) { return value.starts_with(s); });
        if (p == std::end(spaces)) return true;
        value.remove_prefix(p->size());
    }
    return false;
}

namespace {
std::string required_text(const Json& value, const char* key)
{
    auto s = field(value, key, Json::string).text;
    require(nonblank(s), "empty_string");
    return s;
}

void validate_ui(const Json& step)
{
    allow(step, {"action", "relativeMilliseconds", "preRevision", "postRevision", "requestId", "eventId",
        "sensitive", "target", "coordinateFallback", "waitCondition", "value", "secretKey",
        "deltaX", "deltaY", "scrollUnit", "modifiers"});
    auto action = action_type(text(step, "action"));
    auto* target = find(step, "target");
    auto* coordinate = find(step, "coordinateFallback");
    require(bool(target) != bool(coordinate), "invalid_target");
    if (target) {
        allow(*target, {"id", "role", "name", "scope", "currentFocus"});
        bool id = find(*target, "id"), role = find(*target, "role"), focus = find(*target, "currentFocus");
        require(int(id) + int(role) + int(focus) == 1, "ambiguous_target");
        require(role || (!find(*target, "name") && !find(*target, "scope")), "invalid_target");
        if (focus) require(flag(*target, "currentFocus") && action == GUA_ACTION_PRESS_KEY, "invalid_focus");
        if (id) required_text(*target, "id");
        if (role) required_text(*target, "role");
        if (find(*target, "scope")) required_text(*target, "scope");
        auto name = text(*target, "name");
        require(name.find('\0') == name.npos, "embedded_nul");
    } else {
        allow(*coordinate, {"x", "y"});
        numeric<float>(coordinate->at("x"));
        numeric<float>(coordinate->at("y"));
    }
    const bool sensitive = flag(step, "sensitive");
    auto* value = find(step, "value");
    if (value) require(of(*value, Json::string).text.find('\0') == std::string::npos, "embedded_nul");
    if (sensitive) require(action == GUA_ACTION_SET_VALUE, "invalid_secret_action");
    if (action == GUA_ACTION_SET_VALUE && !sensitive) require(value, "missing_value");
    if (action == GUA_ACTION_SELECT || action == GUA_ACTION_PRESS_KEY)
        require(value && !value->text.empty(), "missing_value");
    if (action == GUA_ACTION_SET_CHECKED) recorded_check(text(step, "value"));
    auto unit = get<unsigned>(step, "scrollUnit");
    auto x = get<float>(step, "deltaX"), y = get<float>(step, "deltaY");
    require(unit <= 1 && (action == GUA_ACTION_SCROLL || (!unit && !x && !y)), "invalid_scroll");
    auto modifiers = get<uint32_t>(step, "modifiers");
    require(modifiers <= 15 && (action == GUA_ACTION_PRESS_KEY || !modifiers), "invalid_modifiers");
}
} // namespace

bool recorded_check(const std::string& value)
{
    // Preserve legacy bool.TryParse casing for previously saved .NET steps.
    auto start = value.find_first_not_of(" \r\n\t");
    require(start != value.npos, "invalid_checked");
    auto token = value.substr(start, value.find_last_not_of(" \r\n\t") - start + 1);
    for (auto& c : token) if (c >= 'A' && c <= 'Z') c += 'a' - 'A';
    require(token == "true" || token == "false", "invalid_checked");
    return token == "true";
}

void validate_input_value(const Json& value, bool text_only)
{
    // Validate the portable shape here. The current action's type, range and
    // schema can only be checked by the host when that step is reached.
    int type = GUA_GAME_INPUT_TEXT;
    if (!text_only) {
        if (value.type == Json::boolean) type = GUA_GAME_INPUT_BUTTON;
        if (value.type == Json::number) type = GUA_GAME_INPUT_AXIS1D;
        if (value.type == Json::object) type = GUA_GAME_INPUT_VECTOR2;
    }
    require(dump(value).size() < 512 && gua_input_detail::value_valid(value, type, false, 0, 0, nullptr),
        "invalid_input_value");
}

Input input_for(const Json& step, bool live)
{
    allow(step, {"action", "relativeMilliseconds", "preRevision", "postRevision", "requestId", "eventId",
        "sensitive", "waitCondition", "secretKey", "operation", "arguments"});
    const auto& args = field(step, "arguments", Json::object);
    auto op = text(step, "operation");
    auto sensitive = flag(step, "sensitive");
    // MCP v2 repeats sensitivity in arguments and can retain a historical
    // confirmation. Neither may override the step or the replay caller.
    if (find(args, "sensitive")) require(flag(args, "sensitive") == sensitive, "inconsistent_sensitivity");
    if (find(args, "confirmed")) (void)flag(args, "confirmed");
    if (sensitive) require((op == "set_game_input_action" || op == "text_input") &&
        (live || (!find(args, "value") && !find(args, "text"))), "invalid_secret_action");
    Input input{};
    if (op == "press_game_input_action" || op == "release_game_input_action" || op == "set_game_input_action") {
        input = {GUA_GAME_INPUT_SEMANTIC, GUA_GAME_INPUT_PRESS, required_text(args, "actionId")};
        require(gua_input_detail::valid_game_input_id(input.target), "invalid_action_id");
        if (op == "set_game_input_action") {
            allow(args, {"actionId", "value", "leaseMs", "sensitive", "confirmed"});
            require(sensitive || find(args, "value"), "missing_value");
            if (!sensitive || live) validate_input_value(args.at("value"), false);
            input.operation = GUA_GAME_INPUT_SET;
        } else if (op == "press_game_input_action") {
            allow(args, {"actionId", "confirmed"});
        } else {
            allow(args, {"actionId"});
            input.operation = GUA_GAME_INPUT_RELEASE;
        }
    } else if (op == "key_down" || op == "key_up" || op == "press_physical_key") {
        allow(args, {"code", "leaseMs"});
        input = {GUA_GAME_INPUT_KEYBOARD, op == "key_down" ? GUA_GAME_INPUT_DOWN :
            op == "key_up" ? GUA_GAME_INPUT_UP : GUA_GAME_INPUT_PRESS, required_text(args, "code")};
        require(gua_input_detail::valid_keyboard_code(input.target), "invalid_key_code");
    } else if (op == "pointer_move") {
        allow(args, {"mode", "x", "y", "coordinateSpace"});
        auto mode = text(args, "mode"), space = text(args, "coordinateSpace");
        require((mode == "delta" && !find(args, "coordinateSpace")) ||
            (mode == "absolute" && (space == "viewport_normalized" || space == "viewport_pixels")), "invalid_position");
        input = {GUA_GAME_INPUT_POINTER, mode == "delta" ? GUA_GAME_INPUT_MOVE_DELTA : GUA_GAME_INPUT_MOVE_ABSOLUTE,
            mode + ":" + space, numeric<double>(args.at("x")), numeric<double>(args.at("y"))};
        if (space == "viewport_normalized") require(input.x >= 0 && input.x <= 1 && input.y >= 0 && input.y <= 1);
    } else if (op == "pointer_button_down" || op == "pointer_button_up") {
        allow(args, {"button", "leaseMs"});
        input = {GUA_GAME_INPUT_POINTER, op.ends_with("down") ? GUA_GAME_INPUT_DOWN : GUA_GAME_INPUT_UP,
            required_text(args, "button")};
        require(gua_input_detail::valid_pointer_button(input.target), "invalid_pointer_button");
    } else if (op == "pointer_wheel") {
        allow(args, {"deltaX", "deltaY", "wheelUnit"});
        auto unit = text(args, "wheelUnit", "pixels");
        require(unit == "lines" || unit == "pixels", "invalid_unit");
        input = {GUA_GAME_INPUT_POINTER, GUA_GAME_INPUT_WHEEL, unit,
            numeric<double>(args.at("deltaX")), numeric<double>(args.at("deltaY"))};
    } else if (op == "gamepad_button_down" || op == "gamepad_button_up") {
        allow(args, {"button", "gamepadIndex", "leaseMs"});
        input = {GUA_GAME_INPUT_GAMEPAD, op.ends_with("down") ? GUA_GAME_INPUT_DOWN : GUA_GAME_INPUT_UP,
            required_text(args, "button")};
        require(gua_input_detail::valid_gamepad_button(input.target), "invalid_gamepad_button");
    } else if (op == "set_gamepad_axis") {
        allow(args, {"axis", "value", "gamepadIndex", "leaseMs"});
        require(std::abs(numeric<double>(args.at("value"))) <= 1);
        input = {GUA_GAME_INPUT_GAMEPAD, GUA_GAME_INPUT_SET, required_text(args, "axis")};
        require(gua_input_detail::valid_gamepad_axis(input.target), "invalid_gamepad_axis");
    } else if (op == "reset_gamepad") {
        allow(args, {"gamepadIndex"});
        input = {GUA_GAME_INPUT_GAMEPAD, GUA_GAME_INPUT_RESET, "all"};
    } else if (op == "text_input") {
        if (live && find(args, "secretKey")) {
            allow(args, {"text", "sensitive", "secretKey"});
            required_text(args, "secretKey");
        } else allow(args, {"text", "sensitive"});
        if (!sensitive || live) validate_input_value(field(args, "text", Json::string), true);
        input = {GUA_GAME_INPUT_TEXT_INPUT, GUA_GAME_INPUT_SET, "text"};
    } else if (op == "release_all_game_inputs") {
        allow(args, {});
        input = {GUA_GAME_INPUT_CLEANUP, GUA_GAME_INPUT_RELEASE_ALL, "all"};
    } else invalid("unknown_input");
    input.device = get<int>(args, "gamepadIndex");
    input.lease = get<unsigned>(args, "leaseMs", 5000);
    require(input.device >= 0 && input.device <= 3 && input.lease && input.lease <= 60000, "invalid_device_or_lease");
    return input;
}

void validate_recording(const Json& recording)
{
    allow(recording, {"schemaVersion", "steps"});
    auto version = numeric<int>(recording.at("schemaVersion"));
    if (version != 1 && version != 2) throw Failure{GUA_TESTING_UNSUPPORTED, "recording_version"};
    int64_t previous = 0;
    for (auto& step : field(recording, "steps", Json::array).items) {
        auto offset = numeric<int64_t>(step.at("relativeMilliseconds"));
        require(offset >= previous, "non_monotonic_offset");
        previous = offset;
        require(numeric<uint64_t>(step.at("postRevision")) >= numeric<uint64_t>(step.at("preRevision")), "invalid_revision");
        get<uint64_t>(step, "requestId");
        get<uint64_t>(step, "eventId");
        if (find(step, "waitCondition")) required_text(step, "waitCondition");
        if (field(step, "sensitive", Json::boolean).text == "true") {
            require(!find(step, "value"), "sensitive_value");
            required_text(step, "secretKey");
        } else require(!find(step, "secretKey"), "unexpected_secret");
        if (text(step, "action") == "game_input") {
            require(version == 2, "recording_requires_v2");
            input_for(step);
        } else validate_ui(step);
    }
}

Json recorded_action(const Json& result, const Json& args, uint64_t pre_revision, bool current_focus)
{
    const int action = get<int>(result, "action");
    auto target = current_focus ? obj({{"currentFocus", boolean(true)}}) : obj({{"id", result.at("nodeId")}});
    auto step = obj({{"action", str(action_name(action))}, {"requestId", result.at("requestId")},
        {"preRevision", num(pre_revision)}, {"postRevision", result.at("revision")},
        {"sensitive", result.at("sensitive")}, {"target", target}});
    if (!flag(result, "sensitive")) {
        if (action == GUA_ACTION_SET_CHECKED) step.fields["value"] = str(args.at("checked").text);
        if (action == GUA_ACTION_SELECT && !find(args, "value")) step.fields["value"] = result.at("nodeId");
        else if (action == GUA_ACTION_SELECT || action == GUA_ACTION_SET_VALUE) step.fields["value"] = args.at("value");
        if (action == GUA_ACTION_PRESS_KEY) {
            step.fields["value"] = args.at("key");
            step.fields["modifiers"] = num(get<unsigned>(args, "modifiers"));
        }
        if (action == GUA_ACTION_SCROLL) step.fields.insert(args.fields.begin(), args.fields.end());
    }
    return step;
}
} // namespace gua::test_detail

using namespace gua::test_detail;

extern "C" gua_testing_result_t* gua_testing_recording_v1(const char* recording_json)
{
    return protect([&] {
        auto recording = parse(recording_json);
        validate_recording(recording);
        auto result = ok(obj({{"schemaVersion", recording.at("schemaVersion")},
            {"stepCount", num(recording.at("steps").items.size())}}));
        auto json = dump(recording);
        result.bytes.assign(json.begin(), json.end());
        return result;
    });
}

extern "C" gua_testing_result_t* gua_testing_record_step_v1(const gua_testing_result_t* action,
    int64_t relative_milliseconds, const char* secret_key, const char* wait_condition)
{
    return protect([&] {
        require(action && action->status == GUA_TESTING_OK && !action->recording_step.empty(), "no_confirmed_action");
        auto step = parse(action->recording_step.c_str());
        step.fields["relativeMilliseconds"] = num(relative_milliseconds);
        if (secret_key) {
            require(gua_value_detail::unicode(secret_key));
            step.fields["secretKey"] = str(secret_key);
        }
        if (wait_condition) {
            require(gua_value_detail::unicode(wait_condition));
            step.fields["waitCondition"] = str(wait_condition);
        }
        int version = text(step, "action") == "game_input" ? 2 : 1;
        validate_recording(obj({{"schemaVersion", num(version)}, {"steps", arr({step})}}));
        return ok(step);
    });
}
