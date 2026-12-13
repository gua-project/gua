#include "internal.hpp"
#ifdef GUA_TESTING_PNG
#include <lodepng.h>
#endif

namespace gua::test_detail {
namespace {
struct Mask {
    int64_t left, top, right, bottom;
    bool contains(uint32_t x, uint32_t y) const
    {
        return x >= left && x < right && y >= top && y < bottom;
    }
};

struct Pixels {
    const uint8_t* data;
    size_t size;
    uint32_t width, height;

    void validate() const
    {
        // Do not allow an overflow in the required byte count or row offset.
        require(data && width && height && uint64_t(width) * height <= SIZE_MAX / 4 &&
            size == size_t(width) * height * 4, "invalid_rgba_buffer");
    }
};

Result compare(Pixels expected, Pixels actual, const char* options_json)
{
    actual.validate();
    if (expected.data) expected.validate();
    else require(!expected.size && !expected.width && !expected.height, "invalid_missing_baseline");
    const auto options = options_json ? parse(options_json) : obj();
    allow(options, {"pixelThreshold", "maxDifferentPixelRatio", "masks"});
    const auto threshold = get<float>(options, "pixelThreshold");
    const auto limit = get<double>(options, "maxDifferentPixelRatio");
    require(threshold >= 0 && threshold <= 1 && limit >= 0 && limit <= 1, "invalid_threshold");
    std::vector<Mask> masks;
    if (auto* list = find(options, "masks")) {
        for (const auto& m : of(*list, Json::array).items) {
            allow(m, {"x", "y", "width", "height"});
            int64_t x = numeric<int32_t>(m.at("x")), y = numeric<int32_t>(m.at("y"));
            auto w = numeric<int32_t>(m.at("width")), h = numeric<int32_t>(m.at("height"));
            require(w >= 0 && h >= 0, "invalid_mask");
            masks.push_back({x, y, x + w, y + h});
        }
    }
    const char* reason = "baseline_missing";
    uint64_t compared = 0, different = 0;
    double ratio = 0;
    bool matched = false;
    std::vector<uint8_t> diff;
    if (expected.data && (expected.width != actual.width || expected.height != actual.height))
        reason = "dimension_mismatch";
    else if (expected.data) {
        diff.resize(actual.size);
        size_t offset = 0;
        for (uint32_t y = 0; y < actual.height; ++y) {
            for (uint32_t x = 0; x < actual.width; ++x, offset += 4) {
                diff[offset + 3] = 255;
                if (std::any_of(masks.begin(), masks.end(), [&](auto& m) { return m.contains(x, y); })) continue;
                ++compared;
                bool changed = false;
                for (size_t i = offset; i < offset + 4; ++i) {
                    int delta = std::abs(expected.data[i] - actual.data[i]);
                    if (i < offset + 3) diff[i] = static_cast<uint8_t>(delta);
                    // Match the existing Single division and strict threshold.
                    if (delta / 255.0f > threshold) changed = true;
                }
                if (changed) ++different;
            }
        }
        ratio = compared ? double(different) / double(compared) : 0;
        matched = ratio <= limit;
        reason = matched ? "matched" : "pixel_difference";
    }
    auto result = ok(obj({{"matched", boolean(matched)}, {"reason", str(reason)},
        {"width", num(actual.width)}, {"height", num(actual.height)},
        {"expectedWidth", num(expected.width)}, {"expectedHeight", num(expected.height)},
        {"comparedPixels", num(compared)}, {"differentPixels", num(different)},
        {"differentPixelRatio", num(ratio)}}));
    result.matched = matched;
    result.bytes = std::move(diff);
    return result;
}

#ifdef GUA_TESTING_PNG
Pixels decode(const uint8_t* data, size_t length, std::vector<uint8_t>& buffer)
{
    require(data && length >= 33, "invalid_png");
    unsigned width{}, height{};
    lodepng::State state;
    require(!lodepng_inspect(&width, &height, &state, data, length) &&
        width && height && uint64_t(width) * height <= 64u * 1024 * 1024, "invalid_png_dimensions");
    require(!lodepng::decode(buffer, width, height, data, length, LCT_RGBA, 8), "invalid_png");
    return {buffer.data(), buffer.size(), width, height};
}
#endif
} // namespace
} // namespace gua::test_detail

using namespace gua::test_detail;

extern "C" gua_testing_result_t* gua_testing_compare_rgba_v1(
    const uint8_t* expected, size_t expected_size, uint32_t expected_width, uint32_t expected_height,
    const uint8_t* actual, size_t actual_size, uint32_t actual_width, uint32_t actual_height,
    const char* options_json)
{
    return protect([&] {
        return compare({expected, expected_size, expected_width, expected_height},
            {actual, actual_size, actual_width, actual_height}, options_json);
    });
}

extern "C" gua_testing_result_t* gua_testing_compare_png_v1(
    const uint8_t* expected, size_t expected_size, const uint8_t* actual, size_t actual_size, const char* options_json)
{
    return protect([&] {
#ifdef GUA_TESTING_PNG
        std::vector<uint8_t> a, b;
        require(expected || !expected_size, "invalid_missing_baseline");
        auto left = expected ? decode(expected, expected_size, a) : Pixels{};
        auto right = decode(actual, actual_size, b);
        auto result = compare(left, right, options_json);
        if (!result.bytes.empty()) {
            std::vector<uint8_t> png;
            require(!lodepng::encode(png, result.bytes, right.width, right.height), "png_encoding");
            result.bytes = std::move(png);
        }
        return result;
#else
        (void)expected; (void)expected_size; (void)actual; (void)actual_size; (void)options_json;
        return failure(GUA_TESTING_UNSUPPORTED, "png_disabled");
#endif
    });
}
