#include <gua/ws_bridge.hpp>
#include "../src/socket_platform.hpp"

#include <cassert>
#include <atomic>
#include <chrono>
#include <iostream>
#include <stdexcept>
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

template<typename Error>
static void expect_access_rejection(gua::ws::BridgeAccessOptions access, std::string_view reason)
{
    try {
        gua::ws::BridgeServer bridge({}, { .port = 0 }, access);
        assert(false && "invalid or unavailable access must fail during construction");
    } catch (const Error& error) {
        assert(error.what() == reason);
    }
}

static void check_access_options()
{
    using namespace gua::ws;
    using Address = std::array<std::uint8_t, 4>;
    const Address local{127, 0, 0, 1};
    const Address lan{192, 0, 2, 1};
    expect_access_rejection<std::invalid_argument>({ .bind_address = lan }, "Loopback requires 127.0.0.1");
    expect_access_rejection<std::invalid_argument>({ .mode = BridgeAccessMode::Network },
        "Network requires an explicit IPv4 bind address");
    expect_access_rejection<std::invalid_argument>({ .mode = BridgeAccessMode::Network, .bind_address = lan },
        "Network requires a 64-character lowercase hex key");
    expect_access_rejection<std::invalid_argument>({ .mode = BridgeAccessMode::Network, .bind_address = local },
        "Network requires a 64-character lowercase hex key");
    expect_access_rejection<std::invalid_argument>({ .mode = static_cast<BridgeAccessMode>(99) },
        "Unknown bridge access mode");

    BridgeServer bridge({}, { .port = 0 }, { .mode = BridgeAccessMode::Loopback, .bind_address = local });
    bridge.start();
    assert(bridge.running());
    const platform::NetworkSession network;
    assert(bridge.port() != 0 && platform::wake_listener({ .port = bridge.port() }));
    bridge.stop();
    assert(!bridge.running());
}

int main(int argc, char** argv)
{
    if (argc == 4 && std::string_view(argv[1]) == "--tls-fixture") {
        std::string key;
        std::getline(std::cin, key);
        std::atomic<int> commands{}, owners{};
        try {
            gua::ws::BridgeServer bridge({
                .get_logs_json = [&] { ++commands; return "[]"; },
                .get_snapshot_json = [] { return "{}"; },
                .create_game_input_owner = [&] { ++owners; return 1ULL; },
            }, { .port = 0 }, { .mode = gua::ws::BridgeAccessMode::Network,
                .bind_address = std::array<std::uint8_t, 4>{127, 0, 0, 1} }, std::move(key), {argv[2], argv[3]});
            bridge.start();
            if (!bridge.running()) return 1;
            std::cerr << "PORT=" << bridge.port() << std::endl;
            std::string stop;
            while (std::getline(std::cin, stop) && stop == "publish") bridge.publish_snapshot();
            bridge.stop();
            return owners == 2 && commands == 1 ? 0 : 1;
        } catch (const std::exception&) {
            std::cerr << "TLS setup failed" << std::endl;
            return 2;
        }
    }
    if (argc == 2 && std::string_view(argv[1]) == "--check-tls-disabled") {
        try {
            gua::ws::BridgeServer bridge({}, { .port = 0 }, { .mode = gua::ws::BridgeAccessMode::Network,
                .bind_address = std::array<std::uint8_t, 4>{127, 0, 0, 1} }, std::string(64, 'a'), {});
        } catch (const std::runtime_error& error) {
            return std::string_view(error.what()) == "Native bridge TLS was not enabled at build time" ? 0 : 1;
        }
        return 1;
    }
    if (argc == 2 && std::string_view(argv[1]) == "--check-network-disabled") {
        try {
            gua::ws::BridgeServer bridge({}, { .port = 0 }, { .mode = gua::ws::BridgeAccessMode::Network,
                .bind_address = std::array<std::uint8_t, 4>{127, 0, 0, 1} }, std::string(64, 'a'));
        } catch (const std::runtime_error& error) {
            return std::string_view(error.what()) == "Network requires a development or QA build" ? 0 : 1;
        }
        return 1;
    }
    const bool message_limit_fixture = argc == 2 && std::string_view(argv[1]) == "--message-limit-fixture";
    if (message_limit_fixture || (argc == 2 && std::string_view(argv[1]) == "--authentication-fixture")) {
        std::string key;
        std::getline(std::cin, key);
        std::atomic<int> owners{}, snapshots{}, commands{};
        std::array<std::uint8_t, 4> address{127, 0, 0, 1};
#if defined(_WIN32) || defined(__linux__)
        address[3] = 2;
#endif
        gua::ws::BridgeServer bridge({
            .get_snapshot_json = [&] { ++snapshots; return "{}"; },
            .get_version_json = [&] { ++commands; return "42"; },
            .create_game_input_owner = [&] { ++owners; return 1ULL; },
        }, { .port = 0 }, { .mode = gua::ws::BridgeAccessMode::Network,
            .bind_address = address }, std::move(key));
        bridge.start();
        if (!bridge.running()) return 1;
        std::cerr << "PORT=" << bridge.port() << std::endl;
        std::string stop;
        std::getline(std::cin, stop);
        bridge.stop();
        const int expected_sessions = message_limit_fixture ? 3 : 1;
        const int expected_commands = message_limit_fixture ? 2 : 1;
        return owners == expected_sessions && snapshots == expected_sessions && commands == expected_commands ? 0 : 1;
    }
    if (argc == 2 && std::string_view(argv[1]) == "--connection-limit-fixture") {
        gua::ws::BridgeServer bridge({ .get_snapshot_json = [] { return "{}"; } }, { .port = 0 });
        bridge.start();
        if (!bridge.running()) return 1;
        std::cerr << "PORT=" << bridge.port() << std::endl;
        std::string stop;
        std::getline(std::cin, stop);
        return 0;
    }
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
    check_access_options();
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
