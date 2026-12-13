#pragma once
#include "internal.hpp"
#include "gua/value.h"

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

inline void envelope(const Json& result, bool changes)
{
    allow(result, {"document", "catalogs"});
    const auto& doc = field(result, "document", Json::object);
    metadata(doc);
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
        field(row, "name", Json::string);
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
}

inline void verify(const std::string& command, const Json& result)
{
    if (command == "subscribe_observations") {
        allow(result, {"subscriptionId", "snapshot"});
        auto id = numeric<uint64_t>(result.at("subscriptionId"));
        require(id > 0 && id <= 9007199254740991ULL);
        envelope(result.at("snapshot"), false);
    } else if (command == "get_observe_snapshot") envelope(result, false);
    else if (command == "poll_observations") envelope(result, true);
    else if (command == "unsubscribe_observations") require(result.type == Json::null);
}
} // namespace gua::test_detail::observe_reply
