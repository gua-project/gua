#include <gua/testing_artifacts.hpp>
#include <gua/testing_trace.hpp>
#include <fstream>
#include <future>
#include <iostream>
#include <thread>

using namespace gua::testing;
using namespace std::chrono_literals;

static void check(bool ok, std::string_view what)
{
    if (!ok) throw std::runtime_error(std::string(what));
}

static std::string read_file(const std::filesystem::path& path)
{
    std::ifstream input(path, std::ios::binary);
    check(input.good(), "artifact missing");
    return {std::istreambuf_iterator<char>(input), {}};
}

static void artifacts(const std::filesystem::path& dir, bool round_trip)
{
    auto write = [&](const char* name, std::string_view content) {
        std::ofstream output(dir / name, std::ios::binary);
        output << content;
        output.close();
        check(output.good(), "could not save artifact");
    };
    const auto png = read_file(dir / "frame.png");
    auto bytes = std::span(reinterpret_cast<const uint8_t*>(png.data()), png.size());
    auto missing = compare_png({}, bytes);
    check(missing.ok() && !missing.matched() && missing.json().find("baseline_missing") != std::string::npos,
        "missing image must not pass");
    compare_png(bytes, bytes).require_success();
    std::unique_ptr<gua_context_t, decltype(&gua_destroy_context)> context(gua_create_context(), gua_destroy_context);
    auto client = Client::local(context.get());
    auto publish = [&](bool done) {
        gua_begin_frame(context.get(), done ? "game" : "title");
        if (done) gua_register_node(context.get(), "ready", "text", "Ready", {0, 0, 40, 20}, 1, 1);
        else gua_register_node(context.get(), "start", "button", "Start", {0, 0, 40, 20}, 1, 1);
        gua_end_frame(context.get());
    };
    publish(false);
    auto future = std::async(std::launch::async, [&] {
        if (round_trip) return client.replay(read_file(dir / "managed.json"), R"({"timeoutMs":3000})");
        return client.by_id("start").click({3s});
    });
    gua_action_request_t req{};
    req.struct_size = sizeof(req);
    auto limit = std::chrono::steady_clock::now() + 3s;
    while (!gua_consume_action_request(context.get(), GUA_ACTION_CLICK, "start", &req)) {
        check(std::chrono::steady_clock::now() < limit, "action was not accepted");
        std::this_thread::sleep_for(1ms);
    }
    check(req.request_id == 1 && future.wait_for(10ms) == std::future_status::timeout, "premature completion");
    publish(true);
    gua_action_result_t done{sizeof(done), req.request_id, req.action, GUA_ACTION_STATUS_SUCCEEDED, 0, req.node_id, "", 0};
    check(gua_emit_action_result(context.get(), &done), "host emission");
    auto result = future.get();
    result.require_success();
    check(result.request_id() == 1, "lost request ID");
    client.by_id("ready").resolve().require_success();
    auto ui = client.tree();
    ui.require_success();
    if (round_trip) {
        snapshot(ui.json(), {}, read_file(dir / "managed-baseline.json")).require_success();
        check(result.json().find("\"completedSteps\":1") != std::string::npos, "managed replay step count");
        std::cout << "C++ read the C# baseline and replayed its recording\n";
        return;
    }
    auto normalized = snapshot(ui.json());
    check(normalized.ok() && !normalized.matched(), "missing baseline must not pass");
    write("native-baseline.json", normalized.text());
    Recording recording;
    recording.append(result, 0ms).require_success();
    write("native.json", recording.json());
    Trace trace(dir, R"({"captureMode":"streaming","savePolicy":"always","secrets":["fixture-secret"]})");
    auto step = trace.begin("action", "Start").text();
    trace.action(step, "game", result).require_success();
    trace.attach(step, "consumer.v1", R"({"label":"fixture-secret","private":{"sensitive":true,"value":"hidden"}})").require_success();
    trace.end(step, "passed").require_success();
    trace.complete("passed").require_success();
    write("trace-id", trace.id());
    std::cout << "C++ saved one confirmed click, its trace and the observed state\n";
}

int main(int argc, char** argv)
try {
    check(argc == 3 || argc == 4, "port mode [recording]");
    if (std::string_view(argv[1]) == "--produce" || std::string_view(argv[1]) == "--consume") {
        artifacts(argv[2], std::string_view(argv[1]) == "--consume");
        return 0;
    }
    const std::string mode = argv[2];
    const auto client = Client::loopback(static_cast<uint16_t>(std::stoi(argv[1])));
    if (mode.starts_with("tree-")) {
        const bool read = mode == "tree-version";
        auto result = read ? client.tree_v3() : client.by_id("start").expand();
        check(result.status() == GUA_TESTING_UNCONFIRMED && result.request_id() == 0 &&
            result.json().find("\"error\":\"invalid_response\"") != std::string::npos &&
            result.json().find(read ? "\"stage\":\"observation\"" : "\"stage\":\"actionability\"") != std::string::npos &&
            result.json().find("\"sideEffectsUnknown\":false") != std::string::npos, "malformed v3 response");
        return 0;
    }
    if (mode.starts_with("input-")) {
        check(argc == 4, "missing mixed recording");
        std::ifstream input(argv[3], std::ios::binary);
        std::string recording(std::istreambuf_iterator<char>(input), {});
        check(client.replay(recording).status() == GUA_TESTING_UNSUPPORTED, "input must be opt-in");
        if (mode == "input-mcp") {
            const auto secrets = R"({"chat-secret":"resolved-secret"})";
            auto denied = client.replay(recording, R"({"allowGameInput":true})", secrets);
            check(denied.status() == GUA_TESTING_REJECTED && denied.request_id() == 0 &&
                denied.json().find("confirmation_required") != std::string::npos, "recorded confirmation was trusted");
            auto replay = client.replay(recording, R"({"allowGameInput":true,"confirmedActionIds":["chat"]})", secrets);
            std::cout << replay.json() << std::endl;
            check(replay.ok() && replay.request_id() == 3, "MCP replay did not complete");
            for (auto required : {"\"completedSteps\":3", "\"recordedRequestId\":12", "\"recordedRequestId\":13",
                    "\"recordedRequestId\":14", "\"cleanupStatus\":0", "\"requestId\":4"})
                check(replay.json().find(required) != std::string::npos, "incomplete MCP replay");
            return 0;
        }
        Cancellation token;
        std::future<void> interrupt;
        if (mode.ends_with("-cancel")) interrupt = std::async(std::launch::async, [&] {
            std::this_thread::sleep_for(500ms);
            token.request();
        });
        auto replay = client.replay(recording, R"({"timeoutMs":3000,"allowGameInput":true})", "{}", &token);
        auto expected = mode == "input-success" ? GUA_TESTING_OK : mode == "input-failure" ? GUA_TESTING_FAILED :
            mode == "input-duplicate" ? GUA_TESTING_UNCONFIRMED :
            mode.ends_with("-cancel") ? GUA_TESTING_CANCELLED : GUA_TESTING_DISCONNECTED;
        auto summary = replay.json();
        std::cout << summary << std::endl;
        check(replay.status() == expected, "mixed replay result");
        auto done = mode == "input-success" ? 2 : mode == "input-disconnect" ? 0 : 1;
        check(summary.find("\"completedSteps\":" + std::to_string(done)) != summary.npos, "mixed completion count");
        if (mode == "input-duplicate") {
            check(summary.find("\"primaryStatus\":0") != summary.npos && summary.find("\"cleanupStatus\":-8") != summary.npos,
                "cleanup reused the key receipt");
            for (auto required : {"\"stage\":\"cleanup-enqueue\"", "\"error\":\"invalid_receipt\"",
                    "\"hostConfirmed\":false", "\"sideEffectsUnknown\":true"})
                check(summary.find(required) != summary.npos, "missing cleanup diagnostic");
        } else if (mode == "input-disconnect") {
            check(summary.find("\"sideEffectsUnknown\":true") != summary.npos, "missing unknown result");
            check(summary.find("\"cleanupStatus\":-9") != summary.npos, "unconfirmed cleanup");
        } else if (mode == "input-poll-cancel" && summary.find("\"cleanupStatus\":-9") != summary.npos) {
            check(summary.find("\"cleanup\":{\"error\":\"disconnected\",\"hostConfirmed\":false") != summary.npos,
                "disconnect cleanup must be unconfirmed");
        } else {
            check(summary.find("\"cleanupStatus\":0") != summary.npos, "cleanup was not confirmed");
            check(summary.find("\"requestId\":2") != summary.npos, "missing cleanup ID");
        }
        if (mode == "input-success") client.by_id("ready").resolve({2s}).require_success();
        return 0;
    }
    auto start = client.by_id("start");
    start.wait_for_actionable("click", {3s}).require_success();
    if (mode == "duplicate") {
        auto first = start.click({3s});
        check(first.ok() && first.request_id() == 72, "missing first receipt");
    }
    if (mode == "replay") {
        check(argc == 4, "missing recording");
        std::ifstream input(argv[3], std::ios::binary);
        std::string recording(std::istreambuf_iterator<char>(input), {});
        auto replay = client.replay(recording, R"({"timeoutMs":3000})", R"({"login":"resolved-secret"})");
        check(replay.ok() && replay.request_id() == 2, "replay failed: " + replay.json());
        auto summary = replay.json();
        for (auto required : {"\"completedSteps\":2", "\"recordedRequestId\":47", "\"recordedRequestId\":48",
                "\"requestId\":1", "\"requestId\":2", "\"sensitive\":true", "\"value\":\"\""}) {
            check(summary.find(required) != summary.npos, "missing replay result");
        }
        check(summary.find("resolved-secret") == summary.npos, "sensitive input leaked");
        client.by_id("ready").resolve({2s}).require_success();
        std::cout << "replayed and observed" << std::endl;
        return 0;
    }
    Cancellation stop;
    std::future<void> interrupt;
    if (mode == "cancel") interrupt = std::async(std::launch::async, [&] { std::this_thread::sleep_for(350ms); stop.request(); });
    auto timeout = mode == "late" || mode == "missing" ? 500ms : 3s;
    auto action = start.click({timeout, 5ms, &stop});
    auto expected = mode == "success" ? GUA_TESTING_OK : mode == "failure" ? GUA_TESTING_FAILED :
        mode == "wrong" || mode == "duplicate" || mode == "reset" ? GUA_TESTING_UNCONFIRMED :
        mode == "disconnect" ? GUA_TESTING_DISCONNECTED :
        mode == "cancel" ? GUA_TESTING_CANCELLED : GUA_TESTING_TIMEOUT;
    std::cout << action.status() << " " << action.json() << std::endl;
    check(action.status() == expected, "unexpected outcome");
    check(action.request_id() == (mode == "wrong" || mode == "duplicate" ? 72U : 1U), "receipt lost");
    auto stage = mode == "duplicate" ? "\"stage\":\"enqueue\"" : "\"stage\":\"completion\"";
    check(action.json().find(stage) != std::string::npos, "wrong failure phase");
    if (mode == "success") {
        client.locate(R"({"id":{"value":"ready"},"visible":true})").resolve({2s}).require_success();
        start.wait_for_hidden().require_success();
        check(client.tree().json().find("\"screen\":\"game\"") != std::string::npos, "postcondition");
    } else if (mode == "failure") {
        check(action.json().find("\"hostError\":-4") != std::string::npos, "host error");
        start.resolve().require_success();
    } else {
        check(action.json().find("\"sideEffectsUnknown\":true") != std::string::npos, "unknown side effects");
    }
    return 0;
} catch (const std::exception& error) {
    std::cerr << error.what() << std::endl;
    return 1;
}
