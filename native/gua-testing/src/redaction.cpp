#include "redaction.hpp"

namespace gua::test_detail {
namespace {
size_t utf16_length(std::string_view utf8)
{
    size_t units = 0;
    for (unsigned char ch : utf8)
        if ((ch & 0xc0) != 0x80) units += ch >= 0xf0 ? 2 : 1;
    return units;
}

bool marked(const Json& data, const char* field_name)
{
    auto* marker = find(data, field_name);
    return marker && marker->type == Json::boolean && marker->text == "true";
}
} // namespace

Redaction::Redaction(const Json& secrets)
{
    std::set<std::string_view> seen;
    for (auto& key : of(secrets, Json::array).items) {
        if (key.type == Json::null) continue;
        if (!of(key, Json::string).text.empty() && seen.insert(key.text).second) secrets_.push_back(key.text);
    }
    std::stable_sort(secrets_.begin(), secrets_.end(), [](auto& a, auto& b) {
        return utf16_length(a) > utf16_length(b);
    });
}

std::string Redaction::clean(std::string value) const
{
    if (secrets_.empty()) return value;
    // Match only the original input. Reprocessing the replacement for a
    // repeated one-character secret can otherwise expand it exponentially.
    std::string output;
    output.reserve(value.size());
    // Check every start, including positions within a previous match. A
    // later overlap can extend the masked interval past its original end.
    size_t masked_until = 0;
    for (size_t i = 0; i < value.size(); ++i) {
        auto rest = std::string_view(value).substr(i);
        auto match = std::find_if(secrets_.begin(), secrets_.end(), [&](const auto& s) { return rest.starts_with(s); });
        if (match != secrets_.end()) {
            if (i >= masked_until) output += "[redacted]";
            masked_until = std::max(masked_until, i + match->size());
        } else if (i >= masked_until) output += value[i];
    }
    return output;
}

Json Redaction::apply(const Json& data, bool sensitive) const
{
    if (sensitive) return str("[redacted]");
    if (data.type == Json::object) {
        if (marked(data, "sensitive") || marked(data, "mask")) return obj({{"redacted", boolean(true)}});
        auto redacted = obj();
        for (auto& [name, child] : data.fields) {
            // A collision must not silently change the meaning of the payload.
            require(redacted.fields.emplace(clean(name), apply(child)).second, "redacted_key_collision");
        }
        return redacted;
    }
    if (data.type == Json::array) {
        auto redacted = arr();
        for (auto& item : data.items) redacted.items.push_back(apply(item));
        return redacted;
    }
    if (data.type == Json::string) return str(clean(data.text));
    return data;
}
} // namespace gua::test_detail

extern "C" gua_testing_result_t* gua_testing_redact_v1(const char* data, const char* secrets, int32_t sensitive)
{
    using namespace gua::test_detail;
    return protect([&] {
        require(sensitive == 0 || sensitive == 1);
        return ok(Redaction(secrets ? parse(secrets) : arr()).apply(parse(data), sensitive != 0));
    });
}
