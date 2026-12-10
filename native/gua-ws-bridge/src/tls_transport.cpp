#include "transport.hpp"
#include <asio.hpp>
#include <asio/ssl.hpp>
#include <future>
#include <thread>

namespace gua::ws {
namespace {
using Tcp = asio::ip::tcp;

class TlsTransport final : public Transport, public std::enable_shared_from_this<TlsTransport> {
public:
    TlsTransport(asio::io_context& loop, asio::ssl::context& context, platform::Socket socket)
        : stream_(loop, context), handle_(socket.get())
    {
        stream_.lowest_layer().assign(Tcp::v4(), static_cast<Tcp::socket::native_handle_type>(handle_));
        socket.release(); // Ownership passes to Asio after successful assignment.
    }

    platform::SocketHandle handle() const override { return handle_; }
    void interrupt() override {
        asio::post(stream_.get_executor(), [self = shared_from_this()] { self->stop_io(); });
    }

    void handshake(Deadline deadline) override {
        perform(deadline, [this](auto complete) {
            stream_.async_handshake(asio::ssl::stream_base::server,
                [complete](asio::error_code ec) { complete(ec, 0); });
        });
    }

    std::ptrdiff_t send(const std::uint8_t* p, std::size_t n) override {
        return perform({}, [this, p, n](auto complete) { stream_.async_write_some(asio::buffer(p, n), complete); });
    }
    std::ptrdiff_t receive(std::uint8_t* p, std::size_t n) override { return read(p, n, {}); }
    std::optional<std::ptrdiff_t> receive_for(std::uint8_t* p, std::size_t n, int ms) override {
        return read(p, n, std::chrono::steady_clock::now() + std::chrono::milliseconds(ms));
    }

private:
    void stop_io() {
        stopped_ = true;
        asio::error_code ignored;
        stream_.lowest_layer().shutdown(Tcp::socket::shutdown_both, ignored);
        stream_.lowest_layer().cancel(ignored);
    }
    std::ptrdiff_t read(std::uint8_t* p, std::size_t n, std::optional<Deadline> deadline) {
        return perform(deadline, [this, p, n](auto complete) { stream_.async_read_some(asio::buffer(p, n), complete); });
    }

    // All OpenSSL operations on this stream run on one executor, including
    // concurrent snapshot writes while the client worker waits for input.
    template<typename Start>
    std::ptrdiff_t perform(std::optional<Deadline> deadline, Start start) {
        auto result = std::make_shared<std::promise<std::size_t>>();
        auto future = result->get_future();
        asio::post(stream_.get_executor(), [self = shared_from_this(), start, result, deadline] {
            try {
                if (self->stopped_) throw std::runtime_error("TLS connection closed");
                std::shared_ptr<asio::steady_timer> timer;
                if (deadline) {
                    timer = std::make_shared<asio::steady_timer>(self->stream_.get_executor(), *deadline);
                    timer->async_wait([self, weak = std::weak_ptr(timer)](asio::error_code ec) {
                        if (ec || weak.expired()) return;
                        self->stop_io();
                    });
                }
                start([self, timer, result](asio::error_code ec, std::size_t count) {
                    if (timer) timer->cancel();
                    if (ec) result->set_exception(std::make_exception_ptr(std::runtime_error("TLS connection failed")));
                    else result->set_value(count);
                });
            } catch (...) {
                result->set_exception(std::current_exception());
            }
        });
        return static_cast<std::ptrdiff_t>(future.get());
    }
    asio::ssl::stream<Tcp::socket> stream_;
    const platform::SocketHandle handle_;
    bool stopped_ = false; // Accessed only on the TLS executor.
};

class Server final : public TlsServer {
public:
    explicit Server(const BridgeTlsOptions& options) {
        if (!SSL_CTX_set_min_proto_version(context_.native_handle(), TLS1_2_VERSION))
            throw std::runtime_error("TLS minimum version configuration failed");
        context_.set_password_callback([](auto, auto) { return std::string(); });
        context_.use_certificate_chain_file(options.certificate_chain_file);
        context_.use_private_key_file(options.private_key_file, asio::ssl::context::pem);
        if (SSL_CTX_check_private_key(context_.native_handle()) != 1)
            throw std::runtime_error("TLS certificate and private key do not match");
        thread_ = std::thread([this] { loop_.run(); });
    }
    ~Server() override {
        work_.reset();
        thread_.join();
    }
    std::shared_ptr<Transport> accept(platform::Socket socket) override {
        return std::make_shared<TlsTransport>(loop_, context_, std::move(socket));
    }
private:
    asio::ssl::context context_{asio::ssl::context::tls_server};
    asio::io_context loop_;
    asio::executor_work_guard<asio::io_context::executor_type> work_{loop_.get_executor()};
    std::thread thread_;
};
}

std::unique_ptr<TlsServer> make_tls_server(const BridgeTlsOptions& options) {
    return std::make_unique<Server>(options);
}
} // namespace gua::ws
