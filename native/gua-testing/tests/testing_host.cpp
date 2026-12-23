#include <gua/runtime.h>
#include <gua/ws_bridge.hpp>
#include <atomic>
#include <chrono>
#include <iostream>
#include <memory>
#include <string>
#include <thread>

using namespace std::chrono_literals;

// An intentionally malformed completion cannot be emitted by Core. Exercise
// the same WebSocket framing and command dispatcher with a faulty host handler.
static int faulty_id(unsigned short port, const std::string& mode)
{
    using namespace gua::ws;
    std::atomic<int> sends{0}, polls{0};
    BridgeHandlers handlers;
    handlers.get_ui_tree_json = [] {
        return R"({"schemaVersion":2,"screen":"title","sessionEpoch":1,"frameSequence":1,"revision":1,"nodes":[{"id":"start","role":"button","label":"Start","visible":true,"enabled":true,"actions":["click"],"bounds":{"x":0,"y":0,"w":1,"h":1}}]})";
    };
    if (mode.starts_with("tree-")) {
        handlers.get_version_json = [] { return R"({"capabilities":["semantic_ui_tree_v3","ui_tree_items_v1"]})"; };
        handlers.get_ui_tree_v3_json = [&] {
            ++polls;
            return mode == "tree-version" ? R"({"schemaVersion":2,"nodes":[]})" :
                R"({"schemaVersion":3,"nodes":{},"screen":"title","sessionEpoch":1,"revision":1,"frameSequence":1})";
        };
    }
    handlers.get_logs_json = [] { return "[]"; };
    handlers.get_context_status_json = [] { return R"({"sessionEpoch":1})"; };
    handlers.get_screenshot_json = [] { return "null"; };
    handlers.query_nodes_json = [](const QuerySelector& selector) {
        return selector.id == "start" ? R"({"valid":true,"matches":[{"id":"start","role":"button","label":"Start","parentId":null}]})"
                                      : R"({"valid":true,"matches":[]})";
    };
    handlers.enqueue_action = [&](const ActionCommand& action) {
        if (mode.starts_with("tree-")) { ++sends; return -1; }
        if (action.type != "click_node" || action.node_id != "start") return -1;
        ++sends;
        return 72;
    };
    handlers.poll_action_event_json = [&](uint64_t id) -> std::string {
        if (id != 72) return "null";
        ++polls;
        if (mode == "duplicate" || mode == "legacy-duplicate")
            return R"({"requestId":72,"action":1,"nodeId":"start","succeeded":true,"error":0,"sensitive":false,"value":"","sessionEpoch":1,"frameSequence":2,"revision":1})";
        return R"({"requestId":73,"action":1,"nodeId":"start","succeeded":true,"error":0,"sensitive":false,"value":"","sessionEpoch":1,"frameSequence":2,"revision":1})";
    };
    handlers.create_game_input_owner = [] { return 1; };
    handlers.release_game_input_owner = [](uint64_t) {};
    handlers.game_input_supported = [](unsigned) { return true; };
    handlers.enqueue_game_input = [&](uint64_t owner, const GameInputCommand& input) {
        if (mode != "input-duplicate" || owner != 1 ||
            input.type != (sends == 0 ? "key_down" : "release_all_game_inputs")) return -1;
        ++sends;
        return 1;
    };
    handlers.poll_game_input_result_json = [&](uint64_t owner, uint64_t id) {
        if (owner != 1 || id != 1) return "null";
        ++polls;
        return R"({"requestId":1,"completed":true,"succeeded":true,"errorCode":0})";
    };
    BridgeServer server(std::move(handlers), {port});
    server.start();
    std::cerr << "READY" << std::endl;
    std::cin.get();
    server.stop();
    std::cerr << mode << ' ' << sends << ' ' << polls << std::endl;
    if (mode.starts_with("tree-")) return sends == 0 && polls == 1 ? 0 : 1;
    return sends == (mode == "wrong" ? 1 : 2) && polls == (mode == "legacy-duplicate" ? 0 : 1) ? 0 : 1;
}

int main(int argc, char** argv)
{
    if (argc != 3) return 2;
    auto port = static_cast<unsigned short>(std::stoi(argv[1]));
    const std::string mode = argv[2];
    if (mode.starts_with("tree-") || mode == "wrong" || mode == "duplicate" || mode == "legacy-duplicate" || mode == "input-duplicate")
        return faulty_id(port, mode);

    std::unique_ptr<gua_runtime_t, decltype(&gua_runtime_destroy)> runtime(gua_runtime_create(), gua_runtime_destroy);
    auto* host = runtime.get();
    auto publish = [&](bool done) {
        gua_runtime_begin_frame(host, done ? "game" : "title");
        if (!done) {
            gua_runtime_register_node(host, "password", "textbox", "Password", {0, 0, 40, 20}, 1, 1);
            gua_runtime_register_node(host, "start", "button", "Start", {0, 20, 40, 20}, 1, 1);
        } else gua_runtime_register_node(host, "ready", "text", "Ready", {0, 0, 40, 20}, 1, 1);
        gua_runtime_end_frame(host);
        gua_runtime_publish_inspector_snapshot(host);
    };
    if (!host) return 3;
    publish(false);
    const bool input_mode = mode.starts_with("input-");
    if (mode == "input-mcp") {
        gua_runtime_set_game_input_capabilities(host, GUA_RUNTIME_GAME_INPUT_SEMANTIC | GUA_RUNTIME_GAME_INPUT_TEXT);
        gua_game_input_action_descriptor_v1_t chat{sizeof(chat), "chat", "Chat", GUA_GAME_INPUT_TEXT,
            0, 0, 0, 0, 1, "[]", "safe", 1};
        if (!gua_runtime_begin_game_input_frame(host, "menu") ||
            !gua_runtime_register_game_input_action_v1(host, &chat) || !gua_runtime_end_game_input_frame(host)) return 6;
    } else if (input_mode) gua_runtime_set_game_input_capabilities(host, GUA_RUNTIME_GAME_INPUT_KEYBOARD);
    if (!gua_runtime_start_inspector_bridge(host, port)) return 4;
    std::cerr << "READY" << std::endl;
    std::atomic<bool> stop{false};
    std::thread input([&] { std::cin.get(); stop = true; });
    int consumed = 0, completed = 0;
    bool ready = false, failed = false;
    uint64_t input_owner = 0;
    int held = 0, released = 0;
    auto complete_input = [&](const gua_game_input_request_v1_t& request) {
        failed |= !gua_runtime_complete_game_input_request(host, request.request_id, 1, 0);
    };
    auto neutralize = [&](const gua_game_input_request_v1_t& release) {
        failed |= !input_owner || release.owner_id != input_owner || release.kind != GUA_GAME_INPUT_CLEANUP ||
            release.operation != GUA_GAME_INPUT_RELEASE_ALL;
        ++released;
        held = 0;
        std::cerr << "cleanup " << release.request_id << std::endl;
        complete_input(release);
    };
    while (!stop) {
        gua_game_input_request_v1_t key{};
        key.struct_size = sizeof(key);
        if (input_mode && gua_runtime_consume_game_input_request(host, &key)) {
            if (key.kind == GUA_GAME_INPUT_CLEANUP) {
                neutralize(key);
                continue;
            }
            if (mode == "input-mcp") {
                const bool chat = key.request_id == 1;
                const bool sensitive = key.request_id != 2;
                failed |= (input_owner && input_owner != key.owner_id) ||
                    key.kind != (chat ? GUA_GAME_INPUT_SEMANTIC : GUA_GAME_INPUT_TEXT_INPUT) ||
                    key.operation != GUA_GAME_INPUT_SET || key.sensitive != int(sensitive) ||
                    std::string(key.target) != (chat ? "chat" : "text") ||
                    std::string(key.value_json) != (sensitive ? "\"resolved-secret\"" : "\"public\"");
                input_owner = key.owner_id;
                std::cerr << key.target << ' ' << key.request_id << std::endl;
                complete_input(key);
                continue;
            }
            failed |= input_owner || key.kind != GUA_GAME_INPUT_KEYBOARD || key.operation != GUA_GAME_INPUT_DOWN ||
                std::string(key.target) != "KeyW" || key.lease_ms != 5000;
            input_owner = key.owner_id;
            std::cerr << "hold " << key.request_id << std::endl;
            if (mode == "input-disconnect") {
                std::this_thread::sleep_for(75ms);
                gua_runtime_stop_inspector_bridge(host);
                gua_game_input_request_v1_t cleanup{};
                cleanup.struct_size = sizeof(cleanup);
                auto drain = [&] {
                    if (gua_runtime_consume_game_input_request(host, &cleanup)) neutralize(cleanup);
                    else failed = true;
                };
                drain();
                // The delayed host injection can still arrive after disconnect.
                held = 1;
                complete_input(key);
                drain();
            } else {
                held = 1;
                complete_input(key);
            }
            continue;
        }
        gua_action_request_t req{};
        req.struct_size = sizeof(req);
        if (!gua_runtime_consume_action_request(host, GUA_ACTION_CLICK, "start", &req) &&
            !gua_runtime_consume_action_request(host, GUA_ACTION_SET_VALUE, "password", &req)) {
            std::this_thread::sleep_for(1ms);
            continue;
        }
        ++consumed;
        std::cerr << "consume " << req.request_id << std::endl;
        if (mode == "missing" || mode == "cancel") continue;
        if (mode == "disconnect") {
            // Let the receipt reach the client, then terminate its poll path.
            std::this_thread::sleep_for(75ms);
            gua_runtime_stop_inspector_bridge(host);
            continue;
        }
        if (mode == "reset") {
            gua_reset_options_t options{sizeof(options), GUA_RESET_DEFAULT_V3, 0, 1, GUA_RESET_FLAGS_VERSION_CURRENT};
            gua_reset_report_t report{};
            report.struct_size = sizeof(report);
            failed |= gua_runtime_reset_context(host, &options, &report) != GUA_RESET_SUCCEEDED;
            publish(false);
            continue;
        }
        if (req.action == GUA_ACTION_SET_VALUE && (!req.sensitive || std::string(req.value) != "resolved-secret"))
            failed = true;
        std::this_thread::sleep_for(mode == "late" ? 900ms : 35ms);
        const bool ok = mode != "failure" && mode != "input-failure";
        gua_action_result_t result{sizeof(result), req.request_id, req.action,
            ok ? GUA_ACTION_STATUS_SUCCEEDED : GUA_ACTION_STATUS_FAILED,
            ok ? 0 : GUA_ACTION_ERROR_DISABLED, req.node_id, req.value, req.sensitive};
        if (gua_runtime_emit_action_result(host, &result)) ++completed;
        else failed = true;
        if (ok && req.action == GUA_ACTION_CLICK) {
            std::this_thread::sleep_for(45ms);
            publish(true);
            ready = true;
        }
    }
    input.join();
    gua_runtime_stop_inspector_bridge(host);
    // Closing the connection during a poll drops the input owner. The host
    // still has to drain those release requests before destroying its runtime.
    if (input_mode) {
        gua_game_input_request_v1_t pending{};
        pending.struct_size = sizeof(pending);
        while (gua_runtime_consume_game_input_request(host, &pending)) neutralize(pending);
    }
    gua_context_status_t status{};
    status.struct_size = sizeof(status);
    gua_runtime_get_context_status(host, &status);
    if (input_mode) {
        failed |= !input_owner || held != 0 || released != (mode == "input-disconnect" ? 2 : 1);
        std::cerr << "released " << released << ' ' << held << std::endl;
    }
    std::cerr << "result " << consumed << ' ' << completed << ' ' << ready << ' ' << status.pending_request_count
              << ' ' << status.session_epoch << std::endl;
    return failed ? 5 : 0;
}
