#include "stream.hpp"
#include "observe_reply.hpp"
#include "../../gua-ws-bridge/src/handshake.hpp"
#include <array>
#include <random>

#if defined(_WIN32)
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <winsock2.h>
#include <ws2tcpip.h>
#else
#include <arpa/inet.h>
#include <fcntl.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>
#endif

namespace gua::test_detail {
namespace {
#ifdef _WIN32
using Socket = SOCKET;
constexpr Socket none = INVALID_SOCKET;
bool retry()
{
    const int code = WSAGetLastError();
    return code == WSAEWOULDBLOCK || code == WSAEINTR || code == WSAEINPROGRESS;
}
#else
using Socket = int;
constexpr Socket none = -1;
bool retry() { return errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK || errno == EINPROGRESS; }
#endif

[[noreturn]] void disconnected() { throw Failure{GUA_TESTING_DISCONNECTED, "disconnected"}; }
[[noreturn]] void invalid_reply() { throw Failure{GUA_TESTING_UNCONFIRMED, "invalid_response"}; }

// Loopback owns its socket. Network uses only the transport provided by the
// binding and requires a separate authentication exchange. Never reconnect.
class Connection final : public Loopback {
    uint16_t port;
    std::shared_ptr<StreamQueue> stream;
    bool authenticated = false;
    Socket socket = none;
    bool closed = false;
    int next_id = 0;
    observe_reply::Subscriptions subscriptions;
    std::random_device random;
    std::array<char, 8192> input{};
    size_t offset = 0, available = 0;

    void close() noexcept override
    {
        closed = true;
        if (stream) stream->close();
        if (socket == none) return;
#ifdef _WIN32
        closesocket(socket);
#else
        ::close(socket);
#endif
        socket = none;
    }
    void wait(bool writing, const Budget& budget)
    {
        for (;;) {
#ifdef _WIN32
            fd_set ready, errors;
            FD_ZERO(&ready);
            FD_ZERO(&errors);
            FD_SET(socket, &ready);
            FD_SET(socket, &errors);
            timeval timeout{0, budget.slice() * 1000L};
            int rc = ::select(0, writing ? nullptr : &ready, writing ? &ready : nullptr, &errors, &timeout);
            if (rc > 0 && FD_ISSET(socket, &errors)) disconnected();
#else
            pollfd descriptor{socket, static_cast<short>(writing ? POLLOUT : POLLIN), 0};
            int rc = ::poll(&descriptor, 1, budget.slice());
#endif
            if (rc > 0) return;
            if (rc < 0 && !retry()) disconnected();
        }
    }
    void send(std::string_view bytes, const Budget& budget)
    {
        while (!bytes.empty()) {
            if (stream) {
                bytes.remove_prefix(stream->exchange(bytes.data(), nullptr, bytes.size(), budget));
                continue;
            }
            wait(true, budget);
#if defined(MSG_NOSIGNAL)
            constexpr int flags = MSG_NOSIGNAL;
#else
            constexpr int flags = 0;
#endif
            auto n = ::send(socket, bytes.data(), static_cast<int>(bytes.size()), flags);
            if (n < 0 && retry()) continue;
            if (n <= 0) disconnected();
            bytes.remove_prefix(static_cast<size_t>(n));
        }
    }
    void read(char* data, size_t size, const Budget& budget)
    {
        while (size > 0) {
            budget.check();
            if (available == 0 && stream) {
                offset = 0;
                available = stream->exchange(nullptr, input.data(), input.size(), budget);
            } else if (available == 0) {
                wait(false, budget);
                auto n = ::recv(socket, input.data(), static_cast<int>(input.size()), 0);
                if (n < 0 && retry()) continue;
                if (n <= 0) disconnected();
                offset = 0;
                available = static_cast<size_t>(n);
            }
            const size_t n = std::min(available, size);
            std::memcpy(data, input.data() + offset, n);
            available -= n;
            offset += n;
            data += n;
            size -= n;
        }
    }
    uint8_t byte(const Budget& budget)
    {
        char c;
        read(&c, 1, budget);
        return static_cast<uint8_t>(c);
    }
    void connect(const Budget& budget)
    {
        socket = ::socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
        if (socket == none) disconnected();
#ifdef _WIN32
        u_long on = 1;
        if (ioctlsocket(socket, FIONBIO, &on) != 0) disconnected();
#else
        if (fcntl(socket, F_SETFL, O_NONBLOCK) != 0 || fcntl(socket, F_SETFD, FD_CLOEXEC) != 0) disconnected();
#if defined(__APPLE__)
        int on = 1;
        if (setsockopt(socket, SOL_SOCKET, SO_NOSIGPIPE, &on, sizeof(on)) != 0) disconnected();
#endif
#endif
        sockaddr_in endpoint{};
        endpoint.sin_family = AF_INET;
        endpoint.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
        endpoint.sin_port = htons(port);
        if (::connect(socket, reinterpret_cast<sockaddr*>(&endpoint), sizeof(endpoint)) != 0) {
            if (!retry()) disconnected();
            wait(true, budget);
            int error = 0;
#ifdef _WIN32
            int length = sizeof(error);
#else
            socklen_t length = sizeof(error);
#endif
            if (getsockopt(socket, SOL_SOCKET, SO_ERROR, reinterpret_cast<char*>(&error), &length) != 0 || error)
                disconnected();
        }
        upgrade("127.0.0.1:" + std::to_string(port), budget);
    }
    void upgrade(const std::string& authority, const Budget& budget)
    {
        std::array<uint8_t, 16> bytes{};
        for (auto& b : bytes) b = static_cast<uint8_t>(random());
        auto key = ws::base64_encode(bytes.data(), bytes.size());
        send("GET / HTTP/1.1\r\nHost: " + authority +
            "\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: " + key +
            "\r\nSec-WebSocket-Version: 13\r\n\r\n", budget);
        std::string headers;
        while (!headers.ends_with("\r\n\r\n")) {
            if (headers.size() >= 16384) invalid_reply();
            headers += static_cast<char>(byte(budget));
        }
        if (!headers.starts_with("HTTP/1.1 101 ")) invalid_reply();
        bool accepted = false, upgrade = false, connection = false;
        for (size_t p = headers.find("\r\n") + 2; p + 2 < headers.size();) {
            const size_t end = headers.find("\r\n", p);
            auto line = headers.substr(p, end - p);
            p = end + 2;
            auto split = line.find(':');
            if (split == line.npos) invalid_reply();
            auto name = line.substr(0, split);
            auto value = line.substr(split + 1);
            value.erase(0, value.find_first_not_of(" \t"));
            value.erase(value.find_last_not_of(" \t") + 1);
            auto lower = [](std::string& s) {
                for (char& c : s) if (c >= 'A' && c <= 'Z') c += 'a' - 'A';
            };
            lower(name);
            if (name == "sec-websocket-accept") {
                if (accepted || value != ws::websocket_accept_key(key)) invalid_reply();
                accepted = true;
            }
            if (name == "sec-websocket-extensions" || name == "sec-websocket-protocol") invalid_reply();
            lower(value);
            if (name == "upgrade") upgrade = value == "websocket";
            if (name == "connection") connection = value == "upgrade";
        }
        if (!accepted || !upgrade || !connection) invalid_reply();
    }
    void write_frame(uint8_t opcode, std::string_view value, const Budget& budget)
    {
        if (value.size() > 1024 * 1024) invalid("command_too_large");
        std::string frame(1, static_cast<char>(0x80 | opcode));
        auto size = static_cast<uint64_t>(value.size());
        const int extra = size < 126 ? 0 : size <= 65535 ? 2 : 8;
        frame += static_cast<char>(0x80 | (extra == 0 ? size : extra == 2 ? 126 : 127));
        for (int i = extra - 1; i >= 0; --i) frame += static_cast<char>(size >> (8 * i));
        std::array<char, 4> mask{};
        for (auto& c : mask) { c = static_cast<char>(random()); frame += c; }
        frame.reserve(frame.size() + value.size());
        for (size_t i = 0; i < value.size(); ++i) frame += static_cast<char>(value[i] ^ mask[i % 4]);
        send(frame, budget);
    }
    Json receive(const Budget& budget, size_t limit = 64U * 1024U * 1024U)
    {
        std::string message;
        bool fragmented = false;
        for (;;) {
            const auto header = byte(budget);
            const auto length = byte(budget);
            if ((header & 0x70) || (length & 0x80)) invalid_reply();
            const auto op = header & 15;
            const bool fin = (header & 128) != 0;
            if (op >= 8 && (!fin || length > 125)) invalid_reply();
            uint64_t size = length;
            if (length >= 126) {
                size = 0;
                for (int i = 0; i < (length == 126 ? 2 : 8); ++i) size = (size << 8) | byte(budget);
                if (size < (length == 126 ? 126U : 65536U)) invalid_reply();
            }
            if (op == 8) disconnected();
            if (op == 9 || op == 10) {
                std::string payload(static_cast<size_t>(size), '\0');
                read(payload.data(), payload.size(), budget);
                if (op == 9) write_frame(10, payload, budget);
                continue;
            }
            if (op != (fragmented ? 0 : 1) || size > limit - message.size()) invalid_reply();
            const size_t previous = message.size();
            message.resize(previous + static_cast<size_t>(size));
            read(message.data() + previous, static_cast<size_t>(size), budget);
            if (fin) return gua_value_detail::parser(message).parse();
            fragmented = true;
        }
    }

public:
    explicit Connection(std::shared_ptr<StreamQueue> queue) : port(0), stream(std::move(queue)) {}
    explicit Connection(uint16_t number) : port(number)
    {
#ifdef _WIN32
        WSADATA data{};
        if (WSAStartup(MAKEWORD(2, 2), &data) != 0) disconnected();
#endif
    }
    ~Connection() override
    {
        close();
#ifdef _WIN32
        if (!stream) WSACleanup();
#endif
    }
    bool stream_closed() const noexcept override { return !stream || closed; }
    void authenticate(std::string_view authority, std::string_view key, const Budget& budget) override
    {
        require(stream && !closed && !authenticated, "not_new_stream");
        try {
            require(key.size() == 64 && key.find_first_not_of("0123456789abcdef") == key.npos, "invalid_key");
            std::string host(authority);
            require(!host.empty() && host.size() <= 265 &&
                host.find_first_not_of("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz.:-[]") == host.npos,
                "invalid_host");
            for (char& c : host) if (c >= 'A' && c <= 'Z') c += 'a' - 'A';
            require(host.find(key) == host.npos, "invalid_host");
            upgrade(host, budget);
            write_frame(1, key, budget);
            auto ack = receive(budget, 256);
            if (ack.type != Json::object || ack.fields.size() != 1 || text(ack, "type") != "authenticated")
                invalid_reply();
            budget.check();
            authenticated = true;
        } catch (const Failure&) {
            close();
            throw;
        } catch (...) {
            close();
            invalid_reply();
        }
    }
    Json request(Json command, const Budget& budget) override
    {
        if (closed || next_id == std::numeric_limits<int>::max()) disconnected();
        // No exchange has started. Preserve an idle connection for cleanup.
        budget.check();
        try {
            if (stream && !authenticated) throw Failure{GUA_TESTING_REJECTED, "authentication_required"};
            if (!stream && socket == none) connect(budget);
            command.fields["id"] = num(++next_id);
            write_frame(1, dump(command), budget);
            for (;;) {
                auto reply = receive(budget);
                if (!find(reply, "id") && text(reply, "type") == "snapshot") continue;
                if (numeric<int>(reply.at("id")) != next_id) invalid_reply();
                if (field(reply, "ok", Json::boolean).text == "false") {
                    if (find(reply, "result")) invalid_reply();
                    auto error = field(reply, "error", Json::string).text;
                    if (text(command, "type") == "capture_screenshot") {
                        if (error == "capture_screenshot timed out")
                            throw Failure{GUA_TESTING_TIMEOUT, "screenshot_timeout"};
                        if (error.starts_with("{")) {
                            auto detail = gua_value_detail::parser(error).parse();
                            auto reason = text(detail, "unavailable");
                            for (const char* known : {"headless", "rendering_disabled", "unsupported", "stale_session"})
                                if (reason == known) throw Failure{GUA_TESTING_REJECTED, known};
                        }
                    }
                    if (error == "unsupported" || error.ends_with(" is not supported by this bridge"))
                        throw Failure{GUA_TESTING_UNSUPPORTED, "unsupported"};
                    static constexpr const char* action_errors[] = {"invalid_argument", "node_not_found",
                        "hidden", "disabled", "unsupported", "invalid_value", "stale_guard"};
                    static constexpr const char* input_errors[] = {"invalid_argument", "action_not_found",
                        "inactive", "unsupported", "invalid_value", "invalid_lease", "confirmation_required"};
                    for (int i = 0; i < 7; ++i) {
                        if (error == std::string("Gua action rejected: ") + action_errors[i])
                            throw Failure{GUA_TESTING_REJECTED, action_errors[i], -i - 1};
                        if (error == std::string("Gua game input rejected: ") + input_errors[i])
                            throw Failure{GUA_TESTING_REJECTED, input_errors[i], -i - 1};
                    }
                    throw Failure{GUA_TESTING_REJECTED, "rejected"};
                }
                if (find(reply, "error")) invalid_reply();
                try {
                    const auto& result = reply.at("result");
                    if (text(command, "type") == "get_ui_tree_v3") {
                        if (numeric<int>(result.at("schemaVersion")) != 3) invalid_reply();
                        field(result, "nodes", Json::array);
                    }
                    subscriptions.verify(command, result, authenticated);
                } catch (const Failure&) { invalid_reply(); }
                return reply.at("result");
            }
        } catch (const Failure& error) {
            if (error.code != GUA_TESTING_REJECTED && error.code != GUA_TESTING_UNSUPPORTED) close();
            throw;
        } catch (const gua_value_detail::failure&) {
            close();
            invalid_reply();
        } catch (...) {
            close();
            throw;
        }
    }
};
} // namespace
std::unique_ptr<Loopback> loopback(uint16_t port) { return std::make_unique<Connection>(port); }
std::unique_ptr<Loopback> network_stream(std::shared_ptr<StreamQueue> stream)
{
    return std::make_unique<Connection>(std::move(stream));
}
} // namespace gua::test_detail
