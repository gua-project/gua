#pragma once

#include "socket_platform.hpp"
#include <gua/ws_bridge.hpp>
#include <chrono>

namespace gua::ws {
using Deadline = std::chrono::steady_clock::time_point;

// The worker retains this connection through cleanup. Snapshot writers share
// its lifetime so that a recycled descriptor cannot identify another peer.
class Transport {
public:
    virtual ~Transport() = default;
    virtual platform::SocketHandle handle() const = 0;
    virtual void handshake(Deadline) {}
    virtual std::ptrdiff_t send(const std::uint8_t*, std::size_t) = 0;
    virtual std::ptrdiff_t receive(std::uint8_t*, std::size_t) = 0;
    virtual std::optional<std::ptrdiff_t> receive_for(std::uint8_t*, std::size_t, int milliseconds) = 0;
};

class PlainTransport final : public Transport {
public:
    explicit PlainTransport(platform::Socket socket) : socket_(std::move(socket)) {}
    platform::SocketHandle handle() const override { return socket_.get(); }
    std::ptrdiff_t send(const std::uint8_t* p, std::size_t n) override { return platform::send_some(handle(), p, n); }
    std::ptrdiff_t receive(std::uint8_t* p, std::size_t n) override { return platform::receive_some(handle(), p, n); }
    std::optional<std::ptrdiff_t> receive_for(std::uint8_t* p, std::size_t n, int ms) override {
        return platform::receive_for(handle(), p, n, ms);
    }
private:
    platform::Socket socket_;
};

class TlsServer {
public:
    virtual ~TlsServer() = default;
    virtual std::shared_ptr<Transport> accept(platform::Socket socket) = 0;
};
std::unique_ptr<TlsServer> make_tls_server(const BridgeTlsOptions&);
} // namespace gua::ws
