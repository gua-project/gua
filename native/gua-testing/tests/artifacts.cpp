#include <gua/testing_artifacts.hpp>
#include "../src/internal.hpp"
#include <cassert>
#include <fstream>

using namespace gua::testing;
using namespace gua::test_detail;

static std::vector<uint8_t> bytes(const Json& value)
{
    std::vector<uint8_t> result;
    for (auto& item : of(value, Json::array).items) result.push_back(numeric<uint8_t>(item));
    return result;
}

static void snapshots(const Json& fixture)
{
    const auto ui = dump(fixture.at("ui")), world = dump(fixture.at("world"));
    const auto baseline = dump(fixture.at("baseline")), rules = dump(fixture.at("options"));
    auto diff = snapshot(ui, world, baseline, rules);
    assert(diff.ok() && !diff.matched());
    assert(diff.json().find("secret") == std::string::npos);
    auto summary = parse(diff.json().c_str());
    assert(text(summary, "reason") == "semantic_difference");
    assert(summary.at("differences").items.size() == 2);
    assert(dump(summary.at("differences")) == dump(fixture.at("differences")));
    assert(diff.text() == dump(fixture.at("normalized")) + "\n");
    auto again = snapshot(ui, world, diff.text(), rules);
    assert(again.matched() && again.ok() && again.text() == diff.text());

    auto missing = snapshot(ui, world, {}, rules);
    assert(missing.ok() && !missing.matched() && text(parse(missing.json().c_str()), "reason") == "baseline_missing");
    assert(snapshot(ui, {}, R"({"snapshotVersion":2})").status() == GUA_TESTING_UNSUPPORTED);
    assert(snapshot(R"({"screen":"s","nodes":[{"id":"a"},{"id":"a"}]})").status() == GUA_TESTING_INVALID);
    for (auto* path : {"/*", "/ui/nodes/*/id", "/ui/nodes/0/value", "/ui/~2"}) {
        auto options = std::string(R"({"rules":[{"path":")") + path + R"(","action":"mask"}]})";
        auto invalid = snapshot(ui, world, baseline, options);
        assert(invalid.status() == GUA_TESTING_INVALID_RULE && invalid.bytes().empty());
        assert(invalid.json().find("secret") == std::string::npos);
    }
    auto exact = snapshot(R"({"screen":"s","nodes":[],"values":[-0.0,10e9999999999999999999999,0.1e-99,1.00e+0002,1.2e1,1.20e-1]})");
    assert(exact.ok() && exact.text().find("[0,1e10000000000000000000000,1e-100,1e2,12,12e-2]") != std::string::npos);
}

static void visual(const Json& fixture)
{
    auto& pixels = fixture.at("pixels");
    auto expected = bytes(pixels.at("expected")), actual = bytes(pixels.at("actual")), diff = bytes(pixels.at("diff"));
    auto options = dump(obj({{"pixelThreshold", pixels.at("threshold")}, {"maxDifferentPixelRatio", pixels.at("maxRatio")},
        {"masks", pixels.at("masks")}}));
    Rgba before{expected, 3, 1}, after{actual, 3, 1};
    auto checked = compare_rgba(before, after, options);
    assert(checked.ok() && checked.matched());
    auto summary = parse(checked.json().c_str());
    assert(get<int>(summary, "comparedPixels") == get<int>(pixels, "compared"));
    assert(get<int>(summary, "differentPixels") == get<int>(pixels, "different"));
    assert(get<double>(summary, "differentPixelRatio") == get<double>(pixels, "ratio"));
    assert(checked.bytes().size() == 12 && std::ranges::equal(checked.bytes(), diff));

    auto missing = compare_rgba({}, after);
    assert(missing.ok() && !missing.matched() && missing.bytes().empty());
    assert(text(parse(missing.json().c_str()), "reason") == "baseline_missing");
    auto dimensions = compare_rgba(Rgba{expected, 1, 3}, after);
    assert(dimensions.ok() && !dimensions.matched() && dimensions.bytes().empty());
    assert(text(parse(dimensions.json().c_str()), "reason") == "dimension_mismatch");
    assert(!compare_rgba(before, after).matched());
    assert(compare_rgba(before, {actual, 4, 1}).status() == GUA_TESTING_INVALID);
    assert(compare_rgba(before, after, R"({"maxDifferentPixelRatio":1.1})").status() == GUA_TESTING_INVALID);
    assert(compare_rgba(before, after, R"({"masks":[{"x":0,"y":0,"width":-1,"height":1}]})").status() == GUA_TESTING_INVALID);
    auto masked = compare_rgba(before, after, R"({"masks":[{"x":0,"y":0,"width":2147483647,"height":1}]})");
    assert(masked.matched() && get<int>(parse(masked.json().c_str()), "comparedPixels", -1) == 0);

    auto png = bytes(fixture.at("png"));
    auto same = compare_png(png, png);
#ifdef GUA_TESTING_PNG
    assert(same.ok() && same.matched() && !same.bytes().empty());
    auto mismatch = compare_png(png, same.bytes());
    assert(mismatch.ok() && !mismatch.matched());
    assert(get<int>(parse(mismatch.json().c_str()), "differentPixels") == 1);
    assert(compare_png(png, actual).status() == GUA_TESTING_INVALID);
#else
    assert(same.status() == GUA_TESTING_UNSUPPORTED);
#endif
}

int main()
{
    std::ifstream input(GUA_FIXTURE, std::ios::binary);
    assert(input);
    auto fixture = parse(std::string(std::istreambuf_iterator<char>(input), {}).c_str());
    snapshots(fixture);
    visual(fixture);
    auto data = dump(fixture.at("traceData")), secrets = dump(fixture.at("secrets"));
    auto redacted = redact(data, secrets);
    assert(redacted.ok() && redacted.json() == dump(fixture.at("redacted")));
    assert(redact(data, secrets, true).json() == R"("[redacted]")");
    assert(redact(R"("e")", R"(["e","e","e","red"])").json() == R"("[redacted]")");
    auto& overlap = fixture.at("overlap");
    auto masked = redact(dump(overlap.at("input")), dump(overlap.at("secrets")));
    assert(masked.ok() && masked.json() == dump(overlap.at("expected")));
    auto collision = redact(R"({"key-one":1,"key-two":2})", R"(["one","two"])");
    assert(collision.status() == GUA_TESTING_INVALID && collision.json().find("key-one") == std::string::npos);
}
