#include <gua/testing_artifacts.hpp>
#include "../src/internal.hpp"
#include <cassert>
#include <fstream>
#include <future>

using namespace std::chrono_literals;
using namespace gua::testing;
using namespace gua::test_detail;

using Context = std::unique_ptr<gua_context_t, decltype(&gua_destroy_context)>;

template<class F> void until(F operation)
{
    auto limit = std::chrono::steady_clock::now() + 3s;
    while (!operation()) {
        assert(std::chrono::steady_clock::now() < limit);
        std::this_thread::sleep_for(1ms);
    }
}

static void ui(const Json& fixture)
{
    Context ctx(gua_create_context(), gua_destroy_context);
    auto client = Client::local(ctx.get());
    gua_begin_frame(ctx.get(), "title");
    gua_register_node(ctx.get(), "password", "textbox", "Password", {0, 0, 1, 1}, 1, 1);
    gua_register_node(ctx.get(), "start", "button", "Start", {0, 0, 1, 1}, 1, 1);
    gua_end_frame(ctx.get());
    auto recording = dump(fixture.at("recording"));
    auto valid = gua::testing::validate_recording(recording);
    assert(valid.ok() && valid.text() == recording && get<int>(parse(valid.json().c_str()), "stepCount") == 2);
    assert(client.replay(recording).status() == GUA_TESTING_INVALID);
    Cancellation cancelled;
    cancelled.request();
    assert(client.replay(recording, "{}", "{}", &cancelled).status() == GUA_TESTING_CANCELLED);
    assert(client.replay(R"({"schemaVersion":1,"steps":[]})", "{}", "{}", &cancelled).status() == GUA_TESTING_CANCELLED);
    auto invalid = fixture.at("recording");
    invalid.fields["steps"].items[0].fields["value"] = str("plain-secret");
    auto bad = gua::testing::validate_recording(dump(invalid));
    assert(bad.status() == GUA_TESTING_INVALID && bad.bytes().empty() && bad.json().find("plain-secret") == std::string::npos);
    invalid = fixture.at("recording");
    invalid.fields["schemaVersion"] = num(3);
    assert(client.replay(dump(invalid)).status() == GUA_TESTING_UNSUPPORTED);
    invalid = fixture.at("recording");
    invalid.fields["steps"].items[1].fields["postRevision"] = num(0);
    assert(client.replay(dump(invalid), "{}", R"({"login":"resolved-secret"})").status() == GUA_TESTING_INVALID);
    gua_action_request_t action{};
    action.struct_size = sizeof(action);
    assert(!gua_consume_action_request(ctx.get(), GUA_ACTION_SET_VALUE, "password", &action));

    auto accept = [&](int type, const char* node) {
        until([&] { return gua_consume_action_request(ctx.get(), type, node, &action); });
        if (type == GUA_ACTION_SET_VALUE) assert(action.sensitive && std::string(action.value) == "resolved-secret");
        gua_action_result_t response{sizeof(response), action.request_id, action.action, GUA_ACTION_STATUS_SUCCEEDED, 0,
            action.node_id, action.value, action.sensitive};
        assert(gua_emit_action_result(ctx.get(), &response));
    };
    auto playing = std::async(std::launch::async, [&] {
        return client.replay(recording, "{}", R"({"login":"resolved-secret"})");
    });
    accept(GUA_ACTION_SET_VALUE, "password");
    accept(GUA_ACTION_CLICK, "start");
    auto done = playing.get();
    assert(done.ok() && done.request_id() == 2 && done.json().find("resolved-secret") == std::string::npos);
    auto report = parse(done.json().c_str());
    auto& steps = report.at("steps").items;
    assert(get<int>(report, "completedSteps") == 2 && steps.size() == 2);
    for (size_t i = 0; i < steps.size(); ++i) {
        assert(get<size_t>(steps[i], "recordedRequestId") == 47 + i);
        assert(flag(steps[i].at("result"), "hostConfirmed") && get<size_t>(steps[i].at("result"), "requestId") == i + 1);
    }

    auto request = std::async(std::launch::async, [&] { return client.by_id("password").set_value("resolved-secret", true); });
    accept(GUA_ACTION_SET_VALUE, "password");
    auto result = request.get();
    Recording captured;
    assert(captured.append(result, 0ms).status() == GUA_TESTING_INVALID);
    assert(captured.append(result, 0ms, "login", "visible:password").ok());
    assert(captured.json().find("resolved-secret") == std::string::npos);
    assert(gua::testing::validate_recording(captured.json()).ok());
    auto missed = client.by_id("absent").click({5ms, 1ms});
    assert(missed.status() == GUA_TESTING_TIMEOUT && captured.append(missed, 1ms).status() == GUA_TESTING_INVALID);
    auto saved = parse(captured.json().c_str());
    assert(saved.at("steps").items.size() == 1 && text(saved.at("steps").items[0], "secretKey") == "login");
    assert(get<uint64_t>(saved.at("steps").items[0], "requestId") == 3);

    // A focus-relative key must not turn into a permanent ID in the file.
    auto press = std::async(std::launch::async, [&] { return client.press_key("Enter", 1); });
    assert(press.wait_for(20ms) == std::future_status::timeout);
    accept(GUA_ACTION_PRESS_KEY, nullptr);
    auto pressed = press.get();
    assert(pressed.ok() && pressed.request_id() == 4 && std::string(action.key) == "Enter" && action.modifiers == 1);
    Recording keys;
    assert(keys.append(pressed, 0ms).ok());
    auto file = parse(keys.json().c_str());
    assert(file.at("steps").items.size() == 1);
    auto& target = file.at("steps").items[0].at("target");
    assert(flag(target, "currentFocus") && !find(target, "id"));
    auto replay_key = std::async(std::launch::async, [&] { return client.replay(keys.json()); });
    accept(GUA_ACTION_PRESS_KEY, nullptr);
    auto repeated = replay_key.get();
    assert(repeated.ok() && repeated.request_id() == 5 && std::string(action.key) == "Enter" && action.modifiers == 1);
    auto legacy = fixture.at("recording");
    auto& legacy_steps = legacy.fields["steps"].items;
    legacy_steps.erase(legacy_steps.begin());
    legacy_steps[0].fields["target"].fields["name"] = str("");
    auto by_role = std::async(std::launch::async, [&] { return client.replay(dump(legacy)); });
    accept(GUA_ACTION_CLICK, "start");
    assert(by_role.get().ok());
    auto invalid_focus = client.execute(R"({"op":"act","action":"press_key","currentFocus":true,"filter":{"focused":true},"arguments":{"key":"A"}})");
    assert(invalid_focus.status() == GUA_TESTING_INVALID && invalid_focus.request_id() == 0);
}

static void preflight(Json recording)
{
    Context ctx(gua_create_context(), gua_destroy_context);
    auto client = Client::local(ctx.get());
    gua_begin_frame(ctx.get(), "title");
    gua_register_node(ctx.get(), "start", "button", "Start", {0, 0, 1, 1}, 1, 1);
    gua_end_frame(ctx.get());
    auto& steps = recording.fields["steps"].items;
    std::swap(steps[0], steps[1]);
    auto& input = steps[1].fields;
    auto rejects = [&](const char* operation, Json args, const char* error, const char* secrets = nullptr) {
        input["operation"] = str(operation);
        input["arguments"] = std::move(args);
        auto json = dump(recording);
        auto validated = gua::testing::validate_recording(json);
        // A secret value is available only to replay. Never write it into the file or diagnostic.
        if (secrets) assert(validated.ok());
        else assert(validated.status() == GUA_TESTING_INVALID && validated.bytes().empty() &&
            text(parse(validated.json().c_str()), "error") == error);
        auto result = client.replay(json, R"({"allowGameInput":true,"timeoutMs":100})", secrets ? secrets : "{}");
        assert(result.status() == GUA_TESTING_INVALID && result.request_id() == 0 &&
            text(parse(result.json().c_str()), "error") == error && result.json().find("secret-value") == std::string::npos);
        gua_action_request_t action{};
        action.struct_size = sizeof(action);
        assert(!gua_consume_action_request(ctx.get(), GUA_ACTION_CLICK, "start", &action));
    };
    rejects("key_down", obj({{"code", str("KeyDefinitelyInvalid")}}), "invalid_key_code");
    rejects("pointer_button_up", obj({{"button", str("absent")}}), "invalid_pointer_button");
    rejects("gamepad_button_down", obj({{"button", str("absent")}}), "invalid_gamepad_button");
    rejects("set_gamepad_axis", obj({{"axis", str("absent")}, {"value", num(0)}}), "invalid_gamepad_axis");
    rejects("press_game_input_action", obj({{"actionId", str("Bad id")}}), "invalid_action_id");
    rejects("set_game_input_action", obj({{"actionId", str("move")}, {"value", arr()}}), "invalid_input_value");
    std::string text40;
    for (int i = 0; i < 40; ++i) text40 += "\U0001f3ae";
    rejects("text_input", obj({{"text", str(text40 + "!")}}), "invalid_input_value");
    input["arguments"] = obj({{"text", str(text40)}});
    assert(gua::testing::validate_recording(dump(recording)).ok());
    input["sensitive"] = boolean(true);
    input["secretKey"] = str("entry");
    auto secrets = dump(obj({{"entry", str(text40 + "secret-value")}}));
    rejects("text_input", obj(), "invalid_input_value", secrets.c_str());
}

static gua_game_input_request_v1_t consume(gua_context_t* ctx)
{
    gua_game_input_request_v1_t input{};
    input.struct_size = sizeof(input);
    until([&] { return gua_consume_game_input_request(ctx, &input); });
    return input;
}

static void mixed(Json recording, bool reset)
{
    Context ctx(gua_create_context(), gua_destroy_context);
    auto client = Client::local(ctx.get());
    auto& steps = recording.fields["steps"].items;
    steps.resize(1);
    auto json = dump(recording);
    assert(client.replay(json).status() == GUA_TESTING_UNSUPPORTED);
    auto task = std::async(std::launch::async, [&] {
        return client.replay(json, R"({"allowGameInput":true,"pollMs":1})");
    });
    auto key = consume(ctx.get());
    assert(key.kind == GUA_GAME_INPUT_KEYBOARD && key.operation == GUA_GAME_INPUT_DOWN);
    assert(key.owner_id && key.request_id == 1 && key.lease_ms == 5000);
    if (reset) {
        gua_reset_options_t options{sizeof(options), GUA_RESET_DEFAULT_V3, 0, 1, GUA_RESET_FLAGS_VERSION_CURRENT};
        gua_reset_report_t report{};
        report.struct_size = sizeof(report);
        assert(gua_reset_context(ctx.get(), &options, &report) == GUA_RESET_SUCCEEDED);
        auto interrupted = task.get();
        assert(interrupted.status() == GUA_TESTING_UNCONFIRMED);
        auto result = parse(interrupted.json().c_str());
        assert(get<int>(result, "completedSteps", -1) == 0 && result.at("steps").items.size() == 1);
        assert(!flag(result.at("cleanup"), "hostConfirmed", true));
        assert(flag(result.at("steps").items[0].at("result"), "sideEffectsUnknown"));
    }
    if (!reset) assert(gua_complete_game_input_request(ctx.get(), key.request_id, 1, 0));
    auto release = consume(ctx.get());
    assert(release.kind == GUA_GAME_INPUT_CLEANUP && release.owner_id == key.owner_id);
    if (reset) {
        assert(gua_complete_game_input_request(ctx.get(), release.request_id, 1, 0));
        assert(gua_complete_game_input_request(ctx.get(), key.request_id, 1, 0));
        auto repeated = consume(ctx.get());
        assert(repeated.owner_id == key.owner_id && repeated.operation == GUA_GAME_INPUT_RELEASE_ALL);
        assert(gua_complete_game_input_request(ctx.get(), repeated.request_id, 1, 0));
    } else {
        assert(gua_complete_game_input_request(ctx.get(), release.request_id, 0, -5));
        auto failed = task.get();
        assert(failed.status() == GUA_TESTING_FAILED);
        auto result = parse(failed.json().c_str());
        assert(get<int>(result, "primaryStatus", -1) == 0 && get<int>(result, "completedSteps") == 1);
        assert(get<int>(result, "cleanupStatus") == GUA_TESTING_FAILED && get<int>(result.at("cleanup"), "hostError") == -5);
        auto on_dispose = consume(ctx.get());
        assert(on_dispose.owner_id == key.owner_id && on_dispose.operation == GUA_GAME_INPUT_RELEASE_ALL);
        assert(gua_complete_game_input_request(ctx.get(), on_dispose.request_id, 1, 0));
    }
    assert(gua_copy_game_input_state_json(ctx.get(), key.owner_id, nullptr, 0) == 0);
    assert(!gua_consume_game_input_request(ctx.get(), &key));
}

static void mcp_recording(Json recording)
{
    auto file = dump(recording);
    auto accepted = gua::testing::validate_recording(file);
    assert(accepted.ok() && accepted.text() == file && get<int>(parse(accepted.json().c_str()), "stepCount") == 3);
    auto& steps = recording.fields["steps"].items;
    auto& args = steps[0].fields["arguments"].fields;
    args.erase("confirmed");
    assert(gua::testing::validate_recording(dump(recording)).ok());
    args["confirmed"] = str("true");
    assert(gua::testing::validate_recording(dump(recording)).status() == GUA_TESTING_INVALID);
    args.erase("confirmed");
    for (auto& step : steps) {
        auto& arguments = step.fields["arguments"].fields;
        auto sensitive = flag(step, "sensitive");
        arguments["sensitive"] = boolean(!sensitive);
        auto invalid = gua::testing::validate_recording(dump(recording));
        assert(invalid.status() == GUA_TESTING_INVALID && invalid.bytes().empty() &&
            text(parse(invalid.json().c_str()), "error") == "inconsistent_sensitivity");
        arguments["sensitive"] = boolean(sensitive);
    }
    args["value"] = str("literal-private");
    auto leaked = gua::testing::validate_recording(dump(recording));
    assert(leaked.status() == GUA_TESTING_INVALID && leaked.bytes().empty() &&
        text(parse(leaked.json().c_str()), "error") == "invalid_secret_action");
}

static void confirmation(Json recording)
{
    Context ctx(gua_create_context(), gua_destroy_context);
    auto client = Client::local(ctx.get());
    gua_game_input_action_descriptor_v1_t action{sizeof(action), "confirm", "Accept", GUA_GAME_INPUT_BUTTON,
        0, 0, 0, 0, 1, "[]", "safe", 1};
    assert(gua_begin_game_input_frame(ctx.get(), "menu"));
    assert(gua_register_game_input_action_v1(ctx.get(), &action));
    assert(gua_end_game_input_frame(ctx.get()));
    auto& steps = recording.fields["steps"].items;
    steps.resize(1);
    steps[0].fields["operation"] = str("press_game_input_action");
    steps[0].fields["arguments"] = obj({{"actionId", str("confirm")}, {"confirmed", boolean(false)}});
    auto json = dump(recording);
    auto rejected = client.replay(json, R"({"allowGameInput":true})");
    assert(rejected.status() == GUA_TESTING_REJECTED && rejected.request_id() == 0);
    assert(rejected.json().find("confirmation_required") != std::string::npos);
    steps[0].fields["arguments"].fields["confirmed"] = boolean(true);
    auto historical = client.replay(dump(recording), R"({"allowGameInput":true})");
    assert(historical.status() == GUA_TESTING_REJECTED && historical.request_id() == 0 &&
        historical.json().find("confirmation_required") != std::string::npos);
    auto task = std::async(std::launch::async, [&] {
        return client.replay(json, R"({"allowGameInput":true,"confirmedActionIds":["confirm"]})");
    });
    auto press = consume(ctx.get());
    assert(press.request_id == 1 && press.kind == GUA_GAME_INPUT_SEMANTIC && press.operation == GUA_GAME_INPUT_PRESS);
    assert(gua_complete_game_input_request(ctx.get(), press.request_id, 1, 0));
    auto cleanup = consume(ctx.get());
    assert(cleanup.operation == GUA_GAME_INPUT_RELEASE_ALL && cleanup.owner_id == press.owner_id);
    assert(gua_complete_game_input_request(ctx.get(), cleanup.request_id, 1, 0));
    assert(task.get().ok());
}

int main()
{
    std::ifstream stream(GUA_FIXTURE, std::ios::binary);
    auto fixture = parse(std::string(std::istreambuf_iterator<char>(stream), {}).c_str());
    ui(fixture);
    preflight(fixture.at("mixed"));
    mcp_recording(fixture.at("mcpRecording"));
    mixed(fixture.at("mixed"), false);
    mixed(fixture.at("mixed"), true);
    confirmation(fixture.at("mixed"));
}
