#pragma once

#include "gua/testing.h"
#include <charconv>
#include <chrono>
#include <cmath>
#include <filesystem>
#include <memory>
#include <optional>
#include <span>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>

namespace gua::testing {
namespace detail {
inline void require_testing()
{
    if (gua_testing_abi_version() != GUA_TESTING_ABI_V1)
        throw std::runtime_error("Gua Testing ABI 1 required");
}

inline const char* input(const std::string& json)
{
    if (json.find('\0') != json.npos) throw std::invalid_argument("Invalid JSON");
    return json.c_str();
}
inline const char* input(const std::optional<std::string>& json)
{
    return json ? input(*json) : nullptr;
}

inline std::string quoted_json(std::string_view text)
{
    std::string out = "\"";
    constexpr char hex[] = "0123456789abcdef";
    for (unsigned char c : text) {
        if (c == '\\' || c == '"') out += '\\';
        if (c < 32) {
            out += "\\u00";
            out += hex[c >> 4];
            out += hex[c & 15];
        } else out += static_cast<char>(c);
    }
    return out + '"';
}

inline std::string decimal(float number)
{
    if (!std::isfinite(number)) throw std::invalid_argument("Non-finite Gua argument");
    char buffer[64];
    auto result = std::to_chars(buffer, buffer + sizeof(buffer), number);
    if (result.ec != std::errc{}) throw std::invalid_argument("Invalid Gua argument");
    return {buffer, result.ptr};
}
inline std::string criterion(std::string_view value)
{
    return "{\"value\":" + quoted_json(value) + "}";
}
inline std::string key_arguments(std::string_view key, unsigned modifiers)
{
    return "\"key\":" + quoted_json(key) + ",\"modifiers\":" + std::to_string(modifiers);
}
using ClientHandle = std::shared_ptr<gua_testing_client_t>;
} // namespace detail

class Result {
    friend class Recording;
    std::unique_ptr<gua_testing_result_t, decltype(&gua_testing_result_destroy)> handle_;
public:
    explicit Result(gua_testing_result_t* value) : handle_(value, gua_testing_result_destroy)
    {
        if (!value) throw std::bad_alloc();
    }
    [[nodiscard]] int status() const { return gua_testing_result_status(handle_.get()); }
    [[nodiscard]] bool ok() const { return status() == GUA_TESTING_OK; }
    [[nodiscard]] uint64_t request_id() const { return gua_testing_result_request_id(handle_.get()); }
    [[nodiscard]] bool matched() const { return gua_testing_result_matched(handle_.get()) == 1; }
    [[nodiscard]] std::string json() const { return gua_testing_result_json(handle_.get()); }
    [[nodiscard]] std::span<const uint8_t> bytes() const &
    {
        size_t size{};
        auto* data = gua_testing_result_bytes(handle_.get(), &size);
        return {data, size};
    }
    std::span<const uint8_t> bytes() const && = delete;
    [[nodiscard]] std::string text() const
    {
        auto data = bytes();
        return data.empty() ? std::string{} : std::string(reinterpret_cast<const char*>(data.data()), data.size());
    }
    void require_success() const
    {
        if (!ok() || gua_testing_result_matched(handle_.get()) == 0)
            throw std::runtime_error("Gua Testing failure (" + std::to_string(status()) + "): " + json());
    }
};

class Cancellation {
    std::unique_ptr<gua_testing_cancel_t, decltype(&gua_testing_cancel_destroy)> handle_;
public:
    Cancellation() : handle_((detail::require_testing(), gua_testing_cancel_create()), gua_testing_cancel_destroy)
    {
        if (!handle_) throw std::bad_alloc();
    }
    void request() const { gua_testing_cancel_request(handle_.get()); }
    const gua_testing_cancel_t* get() const { return handle_.get(); }
};

struct WaitOptions {
    std::chrono::milliseconds timeout{1000};
    std::chrono::milliseconds poll{10};
    const Cancellation* cancellation = nullptr;
};

class LiveLocator {
    detail::ClientHandle client_;
    std::string selector_;
    std::string filter_;
    friend class Client;
    LiveLocator(detail::ClientHandle client, std::string selector)
        : client_(std::move(client)), selector_(std::move(selector)) {}

    Result run(std::string_view op, std::string_view action, const std::string& args, WaitOptions wait) const
    {
        const std::string job = "{\"op\":" + detail::quoted_json(op) + ",\"selector\":" + selector_ +
            (filter_.empty() ? "" : ",\"filter\":{" + filter_ + "}") +
            (action.empty() ? "" : ",\"action\":" + detail::quoted_json(action)) +
            (args.empty() ? "" : ",\"arguments\":{" + args + "}") +
            ",\"timeoutMs\":" + std::to_string(wait.timeout.count()) +
            ",\"pollMs\":" + std::to_string(wait.poll.count()) + "}";
        return Result(gua_testing_execute_v1(client_.get(), job.c_str(),
            wait.cancellation ? wait.cancellation->get() : nullptr));
    }
    LiveLocator filtered(std::string criterion) const
    {
        auto copy = *this;
        if (!copy.filter_.empty()) copy.filter_ += ',';
        copy.filter_ += criterion;
        return copy;
    }
public:
    LiveLocator by_value(std::string_view value) const { return filtered("\"value\":" + detail::quoted_json(value)); }
    LiveLocator where_checked(bool value = true) const { return filtered(value ? "\"checked\":true" : "\"checked\":false"); }
    LiveLocator where_expanded(bool value = true) const { return filtered(value ? "\"expanded\":true" : "\"expanded\":false"); }
    LiveLocator where_modal(bool value = true) const { return filtered(value ? "\"modal\":true" : "\"modal\":false"); }
    LiveLocator where_selected(bool value = true) const { return filtered(value ? "\"selected\":true" : "\"selected\":false"); }
    LiveLocator where_focused(bool value = true) const { return filtered(value ? "\"focused\":true" : "\"focused\":false"); }
    LiveLocator by_action(std::string_view action) const { return filtered("\"byAction\":" + detail::quoted_json(action)); }
    [[nodiscard]] Result resolve(WaitOptions w = {}) const { return run("resolve", "", "", w); }
    [[nodiscard]] Result wait_for_hidden(WaitOptions w = {}) const { return run("hidden", "", "", w); }
    [[nodiscard]] Result wait_for_actionable(std::string_view action, WaitOptions w = {}) const { return run("actionable", action, "", w); }
    [[nodiscard]] Result expand(WaitOptions w = {}) const { return run("act", "expand", "", w); }
    [[nodiscard]] Result collapse(WaitOptions w = {}) const { return run("act", "collapse", "", w); }
    [[nodiscard]] Result select(WaitOptions w = {}) const { return run("act", "select", "", w); }
    [[nodiscard]] Result click(WaitOptions w = {}) const { return run("act", "click", "", w); }
    [[nodiscard]] Result focus(WaitOptions w = {}) const { return run("act", "focus", "", w); }
    [[nodiscard]] Result set_value(std::string_view value, bool sensitive = false, WaitOptions w = {}) const
    {
        return run("act", "set_value", "\"value\":" + detail::quoted_json(value) +
            ",\"sensitive\":" + (sensitive ? "true" : "false"), w);
    }
    [[nodiscard]] Result set_checked(bool value, WaitOptions w = {}) const
    {
        return run("act", "set_checked", value ? "\"checked\":true" : "\"checked\":false", w);
    }
    [[nodiscard]] Result select(std::string_view value, WaitOptions w = {}) const
    {
        return run("act", "select", "\"value\":" + detail::quoted_json(value), w);
    }
    [[nodiscard]] Result scroll(float x, float y, int unit = 0, WaitOptions w = {}) const
    {
        return run("act", "scroll", "\"deltaX\":" + detail::decimal(x) + ",\"deltaY\":" + detail::decimal(y) +
            ",\"scrollUnit\":" + std::to_string(unit), w);
    }
    [[nodiscard]] Result press_key(std::string_view key, unsigned modifiers = 0, WaitOptions w = {}) const
    {
        return run("act", "press_key", detail::key_arguments(key, modifiers), w);
    }
};

class Client {
    detail::ClientHandle handle_;
    explicit Client(gua_testing_client_t* value) : handle_(value, gua_testing_client_destroy)
    {
        if (!value) throw std::invalid_argument("Cannot open Gua testing client");
    }
public:
    static Client local(gua_context_t* context)
    {
        detail::require_testing();
        return Client(gua_testing_local_v1(context));
    }
    static Client loopback(uint16_t port)
    {
        detail::require_testing();
        return Client(gua_testing_loopback_v1(port));
    }
    [[nodiscard]] Result execute(const std::string& job, const Cancellation* cancel = nullptr) const
    {
        return Result(gua_testing_execute_v1(handle_.get(), detail::input(job), cancel ? cancel->get() : nullptr));
    }
    [[nodiscard]] Result press_key(std::string_view key, unsigned modifiers = 0, WaitOptions w = {}) const
    {
        return execute("{\"op\":\"act\",\"action\":\"press_key\",\"currentFocus\":true,\"arguments\":{" +
            detail::key_arguments(key, modifiers) + "},\"timeoutMs\":" + std::to_string(w.timeout.count()) +
            ",\"pollMs\":" + std::to_string(w.poll.count()) + "}", w.cancellation);
    }
    [[nodiscard]] Result replay(const std::string& recording, const std::string& options = "{}",
        const std::string& secrets = "{}", const Cancellation* cancel = nullptr) const
    {
        return Result(gua_testing_replay_v1(handle_.get(), detail::input(recording),
            detail::input(options), detail::input(secrets), cancel ? cancel->get() : nullptr));
    }
    [[nodiscard]] Result tree_v3() const { return execute(R"({"op":"tree_v3"})"); }
    [[nodiscard]] Result tree() const { return execute(R"({"op":"tree"})"); }
    [[nodiscard]] Result world() const { return execute(R"({"op":"world"})"); }
    [[nodiscard]] Result diagnostics() const { return execute(R"({"op":"diagnostics"})"); }
    [[nodiscard]] Result screenshot() const { return execute(R"({"op":"screenshot"})"); }
    [[nodiscard]] LiveLocator locate(std::string selector_json) const { detail::input(selector_json); return LiveLocator(handle_, std::move(selector_json)); }
    [[nodiscard]] LiveLocator by_id(std::string_view id) const { return locate("{\"id\":" + detail::criterion(id) + "}"); }
    [[nodiscard]] LiveLocator by_role(std::string_view role, std::optional<std::string_view> name = {}) const
    {
        return locate("{\"role\":" + detail::criterion(role) +
            (name ? ",\"name\":" + detail::criterion(*name) : "") + "}");
    }
    [[nodiscard]] LiveLocator by_text(std::string_view text) const { return locate("{\"text\":" + detail::criterion(text) + "}"); }
};

} // namespace gua::testing
