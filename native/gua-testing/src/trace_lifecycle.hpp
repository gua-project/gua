#pragma once
#include "internal.hpp"

namespace gua::test_detail::trace_lifecycle {
inline uint64_t number(const Json& row, const char* name)
{
    const auto& value = field(row, name, Json::string).text;
    uint64_t result{};
    auto end = value.data() + value.size();
    const auto parsed = std::from_chars(value.data(), end, result);
    require(parsed.ec == std::errc{} && parsed.ptr == end && value == std::to_string(result),
        "invalid_lifecycle_integer");
    return result;
}

// The journal is bounded and read-only. Validate every fact before accepting
// the high water mark, including the records before the watch baseline.
struct Journal {
    std::string source;
    uint64_t last;
    const std::vector<Json>& events;

    explicit Journal(const Json& data)
        : source(text(data, "sourceId")), last(number(data, "lastSequence")),
          events(field(data, "events", Json::array).items)
    {
        require(numeric<int>(data.at("schemaVersion")) == 1 && !source.empty() &&
                source.size() <= 64 && events.size() <= 256, "invalid_lifecycle");
        uint64_t previous = 0;
        for (auto& event : events) {
            auto sequence = number(event, "sequence");
            require(previous < sequence && sequence <= last, "invalid_lifecycle_sequence");
            previous = sequence;
            auto domain = text(event, "domain");
            require((domain == "input" || domain == "ui") && !text(event, "phase").empty() &&
                !text(event, "hostClockId").empty(), "invalid_lifecycle_fact");
            for (auto name : {"ownerId", "requestId", "sessionEpoch", "hostSessionEpoch", "hostFrame", "hostRevision"})
                number(event, name);
            numeric<uint64_t>(event.at("hostElapsedMilliseconds"));
            field(event, "result", Json::object);
        }
    }

    Json request(const Json& event) const
    {
        auto id = "native:" + source + ":" + text(event, "domain") + ":" + text(event, "ownerId");
        return obj({{"sourceId", str(id)}, {"sessionEpoch", event.at("sessionEpoch")},
                    {"requestId", event.at("requestId")}});
    }
};
} // namespace gua::test_detail::trace_lifecycle
