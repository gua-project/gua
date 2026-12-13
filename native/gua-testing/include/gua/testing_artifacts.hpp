#pragma once

#include "gua/testing_client.hpp"

namespace gua::testing {

// The caller owns paths and approval. On a successful comparison call, text()
// contains only the normalized, masked actual document, ready for explicit approval.
[[nodiscard]] inline Result snapshot(const std::string& ui,
    const std::optional<std::string>& world = {}, const std::optional<std::string>& baseline = {},
    const std::string& options = "{}")
{
    detail::require_testing();
    return Result(gua_testing_snapshot_v1(detail::input(ui), detail::input(world),
        detail::input(baseline), detail::input(options)));
}

struct Rgba {
    std::span<const uint8_t> pixels;
    uint32_t width, height;
};

[[nodiscard]] inline Result compare_rgba(std::optional<Rgba> baseline, Rgba actual,
    const std::string& options = "{}")
{
    detail::require_testing();
    if (baseline && baseline->pixels.empty()) throw std::invalid_argument("Empty RGBA baseline");
    auto expected = baseline.value_or(Rgba{});
    return Result(gua_testing_compare_rgba_v1(expected.pixels.data(), expected.pixels.size(),
        expected.width, expected.height, actual.pixels.data(), actual.pixels.size(), actual.width,
        actual.height, detail::input(options)));
}

[[nodiscard]] inline Result compare_png(std::optional<std::span<const uint8_t>> baseline,
    std::span<const uint8_t> actual, const std::string& options = "{}")
{
    detail::require_testing();
    if (baseline && baseline->empty()) throw std::invalid_argument("Empty PNG baseline");
    return Result(gua_testing_compare_png_v1(baseline ? baseline->data() : nullptr,
        baseline ? baseline->size() : 0, actual.data(), actual.size(), detail::input(options)));
}

[[nodiscard]] inline Result redact(const std::string& data, const std::string& secrets = "[]", bool sensitive = false)
{
    detail::require_testing();
    return Result(gua_testing_redact_v1(detail::input(data), detail::input(secrets), sensitive));
}

[[nodiscard]] inline Result validate_recording(const std::string& recording)
{
    detail::require_testing();
    return Result(gua_testing_recording_v1(detail::input(recording)));
}

class Recording {
    std::string steps_;
    int64_t previous_ = 0;
public:
    // The offset is supplied by the caller at dispatch, not inferred from
    // completion time. Only a correlated successful act can supply a step.
    [[nodiscard]] Result append(const Result& action, std::chrono::milliseconds offset,
        const std::optional<std::string>& secret_key = {}, const std::optional<std::string>& wait_condition = {})
    {
        detail::require_testing();
        if (offset.count() < previous_) throw std::invalid_argument("Non-monotonic recording time");
        Result step(gua_testing_record_step_v1(action.handle_.get(), offset.count(),
            detail::input(secret_key), detail::input(wait_condition)));
        if (step.ok()) {
            steps_ += (steps_.empty() ? "" : ",") + step.json();
            previous_ = offset.count();
        }
        return step;
    }
    [[nodiscard]] std::string json() const { return "{\"schemaVersion\":1,\"steps\":[" + steps_ + "]}"; }
};

} // namespace gua::testing
