#pragma once

#include "gua/testing_client.hpp"

namespace gua::testing {

// Explicit capture of observed facts. Trace errors are independent of the
// result of an action. No automatic polling, replay, approval or screenshot IO.
class Trace {
    std::unique_ptr<gua_testing_trace_t, decltype(&gua_testing_trace_destroy)> handle_{nullptr, gua_testing_trace_destroy};
    std::string id_;
public:
    explicit Trace(const std::filesystem::path& directory, const std::string& options = "{}")
    {
        detail::require_testing();
        auto utf8 = directory.u8string();
        auto root = std::string(utf8.begin(), utf8.end());
        gua_testing_trace_t* trace = nullptr;
        Result created(gua_testing_trace_create_v1(detail::input(root), detail::input(options), &trace));
        handle_.reset(trace);
        created.require_success();
        id_ = created.text();
    }
    [[nodiscard]] const std::string& id() const { return id_; }
    [[nodiscard]] Result write(const std::string& command) const
    {
        return Result(gua_testing_trace_write_v1(handle_.get(), detail::input(command)));
    }
    [[nodiscard]] Result begin(std::string_view kind, std::string_view label) const
    {
        return write("{\"op\":\"begin\",\"kind\":" + detail::quoted_json(kind) +
            ",\"label\":" + detail::quoted_json(label) + "}");
    }
    [[nodiscard]] Result record(std::string_view step, std::string_view type, const std::string& data,
        bool sensitive = false) const
    {
        return write("{\"op\":\"record\",\"stepId\":" + detail::quoted_json(step) +
            ",\"type\":" + detail::quoted_json(type) + ",\"sensitive\":" + (sensitive ? "true" : "false") +
            ",\"data\":" + data + "}");
    }
    [[nodiscard]] Result action(std::string_view step, std::string_view source, const Result& result) const
    {
        return write("{\"op\":\"action\",\"stepId\":" + detail::quoted_json(step) +
            ",\"sourceId\":" + detail::quoted_json(source) + ",\"status\":" + std::to_string(result.status()) +
            ",\"result\":" + result.json() + "}");
    }
    [[nodiscard]] Result attach(std::string_view step, std::string_view schema, const std::string& content,
        bool sensitive = false) const
    {
        return write("{\"op\":\"attach\",\"stepId\":" + detail::quoted_json(step) +
            ",\"schema\":" + detail::quoted_json(schema) + ",\"sensitive\":" + (sensitive ? "true" : "false") +
            ",\"content\":" + content + "}");
    }
    [[nodiscard]] Result end(std::string_view step, std::string_view outcome) const
    {
        return write("{\"op\":\"end\",\"stepId\":" + detail::quoted_json(step) +
            ",\"outcome\":" + detail::quoted_json(outcome) + "}");
    }
    [[nodiscard]] Result flush() const { return write(R"({"op":"flush"})"); }
    [[nodiscard]] Result complete(std::string_view outcome) const
    {
        return write("{\"op\":\"complete\",\"outcome\":" + detail::quoted_json(outcome) + "}");
    }
};
} // namespace gua::testing
