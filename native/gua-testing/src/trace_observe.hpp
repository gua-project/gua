#pragma once
#include "observe_reply.hpp"
#include "redaction.hpp"

namespace gua::test_detail::trace_observe {
struct Interval {
    std::string source = "unconfirmed", broken;
    uint64_t epoch = 0, sequence = 0;
};

// Trace IDs are decimal strings. Leave Value payloads (including integers)
// and catalog contents in their original transport representation.
inline Json normalize(Json data)
{
    for (auto key : {"sessionEpoch", "sequence", "revision", "uiFrame", "uiRevision",
                     "worldFrame", "worldRevision", "ownerId", "registrationId"}) {
        if (find(data, key)) data.fields[key] = str(std::to_string(numeric<uint64_t>(data.at(key))));
    }
    return data;
}

inline Json host(const Json& normalized)
{
    return obj({{"sourceId", normalized.at("sourceId")}, {"sessionEpoch", normalized.at("sessionEpoch")},
                {"revision", normalized.at("revision")}});
}

struct Projection {
    Json publication = {}, rows = arr();
    std::string availability = "failed";
    uint64_t sequence = 0;

    void prepare(const Json& data, const Redaction& redaction, const std::string& profile,
                 const Interval& interval, bool start, bool poll)
    {
        // Validate the complete reply before writing even its first change.
        observe_reply::envelope(data, poll);
        const auto& document = data.at("document");
        require(text(document, "profile") == profile);
        require(dump(redaction.apply(data)) == dump(data));
        auto metadata = obj();
        for (auto key : {"sourceId", "sessionEpoch", "sequence", "revision", "uiFrame", "uiRevision",
                         "worldFrame", "worldRevision"}) metadata.fields[key] = document.at(key);
        metadata = normalize(std::move(metadata));
        for (const auto& row : document.at(poll ? "events" : "entries").items)
            rows.items.push_back(normalize(row));
        // Masking any identity or Value would make this purported receipt
        // unverifiable. Keep the failure, never a partially redacted receipt.
        require(dump(redaction.apply(metadata)) == dump(metadata) &&
                dump(redaction.apply(rows)) == dump(rows));
        publication = std::move(metadata);
        sequence = numeric<uint64_t>(document.at("sequence"));
        if (start) { availability = "available"; return; }
        if (text(document, "sourceId") != interval.source ||
            numeric<uint64_t>(document.at("sessionEpoch")) != interval.epoch ||
            (poll && text(document, "status") == "stale_session")) {
            availability = "stale";
            return;
        }
        if (!poll) {
            availability = sequence < interval.sequence ? "stale" : "available";
            return;
        }
        availability = "gap";
        if (text(document, "status") != "ok") return;
        auto next = interval.sequence;
        for (const auto& change : document.at("events").items) {
            if (next == UINT64_MAX || numeric<uint64_t>(change.at("sequence")) != next + 1) return;
            ++next;
        }
        if (next == sequence) availability = "available";
    }
};
} // namespace gua::test_detail::trace_observe
