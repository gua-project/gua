#pragma once
#include "internal.hpp"
#include "../../gua-core/src/playtest_identity.hpp"
#include "gua/value.h"
#include <algorithm>

namespace gua::test_detail::observe_reply {
// A malformed successful reply has the same cursor uncertainty as a lost
// reply. Check it while the connection is still owned by the exchange.
inline void sample(const Json& row, const Json& catalogs, const char* name,
    const char* availability, const char* error)
{
    auto status = text(row, availability);
    auto* data = find(row, name);
    auto* definition = find(catalogs, name);
    auto* problem = find(row, error);
    if (!find(row, availability)) {
        require(!data && !definition && !problem);
        return;
    }
    if (status == "unavailable") {
        const auto code = numeric<int>(row.at(error));
        require(!data && !definition && ((code >= 1 && code <= 11) || (code >= 100 && code <= 102)));
        return;
    }
    require(status == "available" && data && !problem);
    // Reuse the Core Value decoder, including exact integer and enum rules.
    gua_enum_catalog_t* raw_catalog = nullptr;
    gua_value_error_t detail{};
    if (definition) {
        require(field(*definition, "enums", Json::array).items.size() == 1);
        auto encoded = dump(*definition);
        require(gua_enum_catalog_from_json({encoded.data(), static_cast<uint32_t>(encoded.size())},
            &raw_catalog, &detail) == GUA_VALUE_OK);
    }
    std::unique_ptr<gua_enum_catalog_t, decltype(&gua_enum_catalog_destroy)> catalog(
        raw_catalog, gua_enum_catalog_destroy);
    auto encoded = dump(*data);
    gua_value_t* raw = nullptr;
    require(gua_value_from_json({encoded.data(), static_cast<uint32_t>(encoded.size())},
        catalog.get(), &raw, &detail) == GUA_VALUE_OK);
    std::unique_ptr<gua_value_t, decltype(&gua_value_destroy)> value(raw, gua_value_destroy);
    const bool uses_enum = gua_value_get_type(raw) == GUA_VALUE_ENUM ||
        gua_value_get_element_type(raw) == GUA_VALUE_ENUM;
    require(uses_enum == (definition != nullptr));
}

inline void metadata(const Json& doc)
{
    require(numeric<int>(doc.at("schemaVersion")) == 1 && !text(doc, "sourceId").empty() &&
        numeric<uint64_t>(doc.at("sessionEpoch")) != 0);
    const auto profile = text(doc, "profile");
    require(profile == "player" || profile == "debug");
    for (auto key : {"sequence", "revision", "uiFrame", "uiRevision", "worldFrame", "worldRevision"})
        numeric<uint64_t>(doc.at(key));
}

// The optional public binding belongs to the transport, never the document.
// Return its canonical representation for continuity checks only.
inline std::string envelope(const Json& result, bool changes)
{
    allow(result, {"document", "catalogs", "networkPlaytest"});
    const auto& doc = field(result, "document", Json::object);
    metadata(doc);
    const auto* pair = find(result, "networkPlaytest");
    if (pair) {
        allow(*pair, {"deviceId", "instanceId", "role"});
        const auto role = text(*pair, "role");
        require(text(doc, "profile") == "player" && (role == "player" || role == "control") &&
            playtest::valid_device(text(*pair, "deviceId")) && playtest::valid_instance(text(*pair, "instanceId")));
    }
    require(text(doc, "kind") == (changes ? "changes" : "snapshot"));
    const auto& rows = field(doc, changes ? "events" : "entries", Json::array).items;
    const auto& catalogs = field(result, "catalogs", Json::array).items;
    require(rows.size() == catalogs.size());
    if (changes) {
        allow(doc, {"schemaVersion","sourceId","sessionEpoch","profile","sequence","revision",
            "uiFrame","uiRevision","worldFrame","worldRevision","kind","status","events"});
        auto status = text(doc, "status");
        require(status == "ok" || (rows.empty() && (status == "gap" || status == "stale_session")));
    } else {
        allow(doc, {"schemaVersion","sourceId","sessionEpoch","profile","sequence","revision",
            "uiFrame","uiRevision","worldFrame","worldRevision","kind","entries"});
    }
    uint64_t previous = 0;
    for (size_t i = 0; i < rows.size(); ++i) {
        const auto& row = rows[i];
        const auto& catalog = catalogs[i];
        const auto source = text(row, "source");
        require(source == "ui" || source == "object" || source == "world");
        require(numeric<uint64_t>(row.at("ownerId")) && numeric<uint64_t>(row.at("registrationId")));
        field(row, "runtimeId", Json::string);
        require(!field(row, "name", Json::string).text.empty());
        if (changes) {
            allow(row, {"schemaVersion","sourceId","sessionEpoch","profile","sequence","revision",
                "uiFrame","uiRevision","worldFrame","worldRevision","ownerId","registrationId",
                "source","runtimeId","name","kind","boundary","before","beforeStatus","beforeError",
                "after","afterStatus","afterError"});
            metadata(row);
            auto seq = numeric<uint64_t>(row.at("sequence"));
            require(seq > previous && seq <= numeric<uint64_t>(doc.at("sequence")) &&
                text(row, "profile") == text(doc, "profile") && text(row, "sourceId") == text(doc, "sourceId") &&
                numeric<uint64_t>(row.at("sessionEpoch")) == numeric<uint64_t>(doc.at("sessionEpoch")));
            previous = seq;
            const auto kind = text(row, "kind"), boundary = text(row, "boundary");
            require(kind == "added" || kind == "removed" || kind == "changed" ||
                kind == "unavailable" || kind == "recovered");
            require(boundary == "frame" || boundary == "explicit" || boundary == "lifecycle");
            allow(catalog, {"before", "after"});
            sample(row, catalog, "before", "beforeStatus", "beforeError");
            sample(row, catalog, "after", "afterStatus", "afterError");
            if (kind == "added") require(find(row, "after") && !find(row, "before"));
            if (kind == "removed") require(find(row, "beforeStatus") && !find(row, "afterStatus"));
            if (kind == "changed") require(find(row, "before") && find(row, "after"));
            if (kind == "unavailable") require(find(row, "afterError") != nullptr);
            if (kind == "recovered") require(find(row, "beforeError") && find(row, "after"));
        } else {
            allow(row, {"ownerId","registrationId","source","runtimeId","name","status","value","error"});
            field(row, "status", Json::string);
            allow(catalog, {"value"});
            sample(row, catalog, "value", "status", "error");
        }
    }
    return pair ? dump(*pair) : std::string{};
}

// Call after envelope(). A successful empty poll must leave the cursor
// unchanged. Neither the document's high-water mark nor individual events
// may skip a notification.
inline bool continuous(const Json& document, uint64_t cursor)
{
    for (const auto& change : document.at("events").items) {
        if (cursor == UINT64_MAX || numeric<uint64_t>(change.at("sequence")) != cursor + 1) return false;
        ++cursor;
    }
    return cursor == numeric<uint64_t>(document.at("sequence"));
}

// Each connection owns its own subscription IDs. Validate before returning
// to any binding, including callers of the low-level bridge command.
class Subscriptions {
    struct Cursor {
        std::string source, profile;
        uint64_t epoch, sequence;
        bool gap = false, stale = false;

        void advance(const Json& document)
        {
            require(text(document, "sourceId") == source && text(document, "profile") == profile);
            const auto status = text(document, "status");
            if (status == "stale_session") { stale = true; return; }
            require(!stale && numeric<uint64_t>(document.at("sessionEpoch")) == epoch);
            if (status == "gap") { gap = true; return; }
            require(!gap && continuous(document, sequence));
            sequence = numeric<uint64_t>(document.at("sequence"));
        }
    };
    std::map<uint64_t, Cursor> cursors;
    std::optional<std::string> role, binding;

    void observe(const Json& result, bool changes)
    {
        const auto current = envelope(result, changes);
        if (!role) role = "";
        if (role->empty()) require(current.empty());
        else require(!current.empty() && text(result.at("networkPlaytest"), "role") == *role);
        if (!binding) binding = current;
        require(*binding == current);
    }

public:
    void verify(const Json& command, const Json& result, bool authenticated)
    {
        const auto type = text(command, "type");
        if (type == "get_version") {
            const auto* capabilities = find(result, "capabilities");
            const auto has = [&](const char* feature) {
                return capabilities && capabilities->type == Json::array &&
                    std::any_of(capabilities->items.begin(), capabilities->items.end(), [&](const Json& value) {
                        return value.type == Json::string && value.text == feature;
                    });
            };
            const bool paired = has("network_playtest_v1");
            require(!paired || (authenticated && has("observe_v1")));
            const std::string expected = paired ? (has("game_time_v1") ? "control" : "player") : "";
            require(!role || *role == expected);
            role = expected;
        } else if (type == "subscribe_observations") {
            allow(result, {"subscriptionId", "snapshot"});
            const auto id = numeric<uint64_t>(result.at("subscriptionId"));
            require(id > 0 && id <= 9007199254740991ULL && cursors.size() < 64);
            observe(result.at("snapshot"), false);
            const auto& doc = result.at("snapshot").at("document");
            require(cursors.emplace(id, Cursor{text(doc, "sourceId"), text(doc, "profile"),
                numeric<uint64_t>(doc.at("sessionEpoch")), numeric<uint64_t>(doc.at("sequence"))}).second);
        } else if (type == "get_observe_snapshot") {
            observe(result, false);
        } else if (type == "poll_observations") {
            auto it = cursors.find(numeric<uint64_t>(command.at("subscriptionId")));
            require(it != cursors.end());
            observe(result, true);
            it->second.advance(result.at("document"));
        } else if (type == "unsubscribe_observations") {
            require(result.type == Json::null);
            require(cursors.erase(numeric<uint64_t>(command.at("subscriptionId"))) == 1);
        }
    }
};
} // namespace gua::test_detail::observe_reply
