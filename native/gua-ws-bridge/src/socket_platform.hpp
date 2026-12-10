#pragma once

#include <cstddef>
#include <cstdint>
#include <limits>
#include <optional>

namespace gua::ws::platform {

using SocketHandle = std::uintptr_t;
inline constexpr SocketHandle invalid_socket = std::numeric_limits<SocketHandle>::max();

class NetworkSession {
public:
    NetworkSession();
    NetworkSession(const NetworkSession&) = delete;
    NetworkSession& operator=(const NetworkSession&) = delete;
    ~NetworkSession();
};

class Socket {
public:
    explicit Socket(SocketHandle value = invalid_socket) noexcept;
    Socket(const Socket&) = delete;
    Socket& operator=(const Socket&) = delete;
    Socket(Socket&& other) noexcept;
    Socket& operator=(Socket&& other) noexcept;
    ~Socket();

    [[nodiscard]] SocketHandle get() const noexcept;
    [[nodiscard]] bool valid() const noexcept;
    SocketHandle release() noexcept;
    void close() noexcept;

private:
    SocketHandle value_;
};

struct IPv4Endpoint {
    // IPv4 address and port in host byte order.
    std::uint32_t address = 0x7f000001;
    unsigned short port = 0;
};

Socket create_listen_socket(IPv4Endpoint endpoint);
IPv4Endpoint bound_endpoint(SocketHandle listen_socket);
Socket accept_socket(SocketHandle listen_socket) noexcept;
bool wake_listener(IPv4Endpoint endpoint) noexcept;
std::ptrdiff_t send_some(SocketHandle socket, const std::uint8_t* data, std::size_t size) noexcept;
std::ptrdiff_t receive_some(SocketHandle socket, std::uint8_t* data, std::size_t size) noexcept;
// Empty on timeout or interrupted wait. Zero is EOF; a negative result is a socket error.
std::optional<std::ptrdiff_t> receive_for(SocketHandle socket, std::uint8_t* data, std::size_t size,
    int timeout_ms) noexcept;
void shutdown_socket(SocketHandle socket) noexcept;
void close_socket(SocketHandle socket) noexcept;

} // namespace gua::ws::platform
