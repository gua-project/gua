#include <gua/ws_bridge.hpp>
#include "../src/socket_platform.hpp"

#include <cassert>
#include <chrono>
#include <iostream>
#include <string>
#include <vector>

static void check_listener_endpoint(gua::ws::platform::IPv4Endpoint requested)
{
    using namespace gua::ws::platform;
    const NetworkSession network;
    const Socket listener = create_listen_socket(requested);
    const auto actual = bound_endpoint(listener.get());
    assert(actual.address == requested.address);
    assert(actual.port != 0);
    assert(wake_listener(actual));
    assert(accept_socket(listener.get()).valid());
}

int main(int argc, char** argv)
{
    if (argc == 2 && std::string_view(argv[1]) == "--metadata-revocation-fixture") {
        // Preflight succeeds; authoritative callbacks simulate later revocation.
        gua::ws::BridgeServer fixture({
            .game_input_supported = [](unsigned int) { return true; },
            .get_game_input_actions_json_v2 = [] { return std::string(); },
            .query_game_input_actions_json_v2 = [](const auto&) { return std::string(); },
        }, { .port = 0 });
        fixture.start();
        std::cerr << "GUA_REVOCATION_PORT=" << fixture.port() << std::endl;
        std::string stop;
        std::getline(std::cin, stop);
        return 0;
    }
    const gua::ws::GameInputQuerySelector valid { .id = "jump", .query = "Jump", .value_type = 1,
        .active = 2, .context = "gameplay", .category = "movement", .tags = { "core", "player" }, .limit = 20 };
    assert(gua::ws::detail::valid_game_input_query_selector(valid));
    auto invalid = valid;
    invalid.id = "Invalid";
    assert(!gua::ws::detail::valid_game_input_query_selector(invalid));
    invalid = valid; invalid.category = std::string(128, 'a');
    assert(!gua::ws::detail::valid_game_input_query_selector(invalid));
    invalid = valid; invalid.query = std::string(129, 'q');
    assert(!gua::ws::detail::valid_game_input_query_selector(invalid));
    invalid = valid; invalid.tags = { std::string(65, 't') };
    assert(!gua::ws::detail::valid_game_input_query_selector(invalid));
    invalid = valid; invalid.tags = { "same", "same" };
    assert(!gua::ws::detail::valid_game_input_query_selector(invalid));
    invalid = valid; invalid.tags = std::vector<std::string>(17, "tag");
    assert(!gua::ws::detail::valid_game_input_query_selector(invalid));
    invalid = valid; invalid.limit = 101;
    assert(!gua::ws::detail::valid_game_input_query_selector(invalid));
    invalid = valid; invalid.query = std::string("before\0after", 12);
    assert(!gua::ws::detail::valid_game_input_query_selector(invalid));
    assert(gua::ws::detail::valid_game_input_query_request_json(
        R"({"id":1,"type":"find_game_input_actions","tags":["x"]})"));
    assert(!gua::ws::detail::valid_game_input_query_request_json(
        R"({"id":1,"type":"find_game_input_actions","tags":["x",]})"));

    const gua::ws::platform::IPv4Endpoint defaults;
    assert(defaults.address == 0x7f000001);
    check_listener_endpoint(defaults);
#if defined(_WIN32) || defined(__linux__)
    // Exercise a different local address without requiring a LAN interface.
    check_listener_endpoint({ .address = 0x7f000002 });
#endif
    gua::ws::BridgeServer bridge({}, { .port = 0 });
    bridge.start();
    assert(bridge.running());
    assert(bridge.port() != 0);
#if defined(_WIN32) || defined(__linux__)
    {
        using namespace gua::ws::platform;
        const NetworkSession network;
        assert(wake_listener({ .port = bridge.port() }));
        assert(!wake_listener({ .address = 0x7f000002, .port = bridge.port() }));
    }
#endif

    const auto started = std::chrono::steady_clock::now();
    bridge.stop();
    assert(!bridge.running());
    assert(std::chrono::steady_clock::now() - started < std::chrono::seconds(3));
    bridge.start();
    assert(bridge.running());
    bridge.stop();
    assert(!bridge.running());
}
