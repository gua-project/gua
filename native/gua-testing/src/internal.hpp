#pragma once

#include "gua/testing.h"
#include "../../gua-core/src/value_json.hpp"

#include <atomic>
#include <chrono>
#include <cstring>
#include <limits>
#include <locale>
#include <memory>
#include <optional>
#include <set>
#include <sstream>
#include <thread>
#include <utility>

struct gua_testing_result {
    int32_t status;
    std::string json;
    std::vector<uint8_t> bytes;
    uint64_t request_id = 0;
    int matched = -1;
    std::string recording_step; // only populated by a successful act, never stores a sensitive value
    explicit gua_testing_result(int32_t code, std::string payload, std::vector<uint8_t> binary = {})
        : status(code), json(std::move(payload)), bytes(std::move(binary)) {}
};

struct gua_testing_cancel {
    std::atomic<bool> requested{false};
};

namespace gua::test_detail {
using namespace std::string_view_literals;
using Json = gua_value_detail::json;
using gua_value_detail::quote;
using Result = gua_testing_result;
using Clock = std::chrono::steady_clock;
using Milliseconds = std::chrono::milliseconds;

struct Failure {
    int32_t code;
    const char* reason; // fixed messages only, never a supplied value
    int host_error = 0;
};

[[noreturn]] inline void invalid(const char* reason) { throw Failure{GUA_TESTING_INVALID, reason}; }
inline void require(bool condition, const char* reason = "invalid_argument")
{
    if (!condition) invalid(reason);
}

inline Json parse(const char* input)
{
    require(input != nullptr);
    return gua_value_detail::parser(input).parse();
}
inline Json obj(std::map<std::string, Json> fields = {})
{
    return Json{Json::object, {}, {}, std::move(fields)};
}
inline Json arr(std::vector<Json> items = {}) { return Json{Json::array, {}, std::move(items), {}}; }
inline Json str(std::string value) { return Json{Json::string, std::move(value), {}, {}}; }
inline Json boolean(bool value) { return Json{Json::boolean, value ? "true" : "false", {}, {}}; }
template<class T> Json num(T value)
{
    if constexpr (std::is_floating_point_v<T>) {
        require(std::isfinite(value));
        return Json{Json::number, gua_value_detail::number(value), {}, {}};
    } else {
        return Json{Json::number, std::to_string(value), {}, {}};
    }
}

inline const Json* find(const Json& value, const std::string& name)
{
    auto p = value.fields.find(name);
    return p == value.fields.end() ? nullptr : &p->second;
}
inline const Json& of(const Json& value, Json::kind type)
{
    require(value.type == type, "invalid_json_type");
    return value;
}
inline const Json& field(const Json& value, std::string name, Json::kind type)
{
    return of(value.at(name), type);
}
inline std::string text(const Json& value, const std::string& name, std::string fallback = {})
{
    const auto* p = find(value, name);
    return p ? of(*p, Json::string).text : std::move(fallback);
}
inline bool flag(const Json& value, const std::string& name, bool fallback = false)
{
    const auto* p = find(value, name);
    return p ? of(*p, Json::boolean).text == "true" : fallback;
}
template<class T> T numeric(const Json& value)
{
    auto& s = of(value, Json::number).text;
    T out{};
    if constexpr (std::is_floating_point_v<T>) {
        // Like Core Value, support libc++ versions without floating from_chars.
        // The parser already checked the grammar. Ignore the host's locale.
        std::istringstream stream(s);
        stream.imbue(std::locale::classic());
        stream >> out;
        const bool subnormal = gua_value_detail::decimal_order(s) < std::numeric_limits<T>::min_exponent10 &&
            std::abs(out) < std::numeric_limits<T>::min();
        require(std::isfinite(out) && (!stream.fail() || subnormal), "invalid_number");
    } else {
        const auto end = s.data() + s.size();
        const auto r = std::from_chars(s.data(), end, out);
        require(r.ec == std::errc{} && r.ptr == end, "invalid_number");
    }
    return out;
}
template<class T> T get(const Json& value, const std::string& name, T fallback = {})
{
    const auto* p = find(value, name);
    return p ? numeric<T>(*p) : fallback;
}
inline void allow(const Json& value, std::initializer_list<std::string_view> keys)
{
    of(value, Json::object);
    for (const auto& [key, child] : value.fields)
        require(std::find(keys.begin(), keys.end(), key) != keys.end(), "unknown_member");
}

// Match StringComparer.Ordinal on valid UTF-8. UTF-16 surrogate pairs precede
// U+E000..FFFF, while their UTF-8 leading bytes sort after those scalars.
struct Ordinal {
    bool operator()(std::string_view a, std::string_view b) const
    {
        auto rank = [](unsigned char c) { return c == 0xee || c == 0xef ? int(c) + 16 : int(c); };
        const size_t n = std::min(a.size(), b.size());
        for (size_t i = 0; i < n; ++i)
            if (a[i] != b[i]) return rank(a[i]) < rank(b[i]);
        return a.size() < b.size();
    }
};
inline void append_json(std::string& out, const Json& value)
{
    if (value.type == Json::array) {
        out += '[';
        bool first = true;
        for (const auto& item : value.items) {
            if (!first) out += ',';
            first = false;
            append_json(out, item);
        }
        out += ']';
    } else if (value.type == Json::object) {
        out += '{';
        std::vector<const decltype(value.fields)::value_type*> entries;
        entries.reserve(value.fields.size());
        for (auto& pair : value.fields) entries.push_back(&pair);
        std::sort(entries.begin(), entries.end(), [](auto a, auto b) { return Ordinal{}(a->first, b->first); });
        for (auto p : entries) {
            if (p != entries.front()) out += ',';
            out += quote(p->first);
            out += ':';
            append_json(out, p->second);
        }
        out += '}';
    } else if (value.type == Json::string) out += quote(value.text);
    else if (value.type == Json::null) out += "null";
    else out += value.text;
}
inline std::string dump(const Json& value)
{
    std::string out;
    append_json(out, value);
    return out;
}
inline Result ok(const Json& payload) { return Result(GUA_TESTING_OK, dump(payload)); }
inline Result failure(int code, const char* reason)
{
    return Result(code, dump(obj({{"error", str(reason)}})));
}
template<class Fn> Result* protect(Fn&& fn) noexcept
{
    try {
        try { return new Result(fn()); }
        catch (const Failure& e) { return new Result(failure(e.code, e.reason)); }
        catch (const gua_value_detail::failure&) { return new Result(failure(GUA_TESTING_INVALID, "invalid_json")); }
        catch (const std::bad_alloc&) { return nullptr; }
        catch (...) { return new Result(failure(GUA_TESTING_INTERNAL, "internal")); }
    } catch (...) { return nullptr; }
}

const char* action_name(int action);
int action_type(std::string_view action);
Result resolve(const Json& before, const Json& query, const Json& after, const Json& options);
void validate_recording(const Json& recording);
} // namespace gua::test_detail
