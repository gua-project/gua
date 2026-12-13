#include "recording.hpp"

namespace gua::test_detail {
namespace {
struct Entry {
    const Json* item;
    uint64_t sequence, request, time;
    bool legacy;
    explicit Entry(const Json& v)
        : item(&v), sequence(get<uint64_t>(v, "sequence")), request(get<uint64_t>(v, "requestId")),
          time(get<uint64_t>(v, "elapsedMilliseconds", sequence)), legacy(!find(v, "elapsedMilliseconds")) {}
};

// Preserve the history import policy of GuaRecordingFile. The operation is
// the source of the arguments, the observed event contributes only metadata.
Result import_history(const Json& history)
{
    of(history, Json::object);
    auto revision = get<uint64_t>(history, "revision");
    std::map<std::pair<bool, uint64_t>, Entry> operations;
    std::map<uint64_t, Entry> events;
    std::vector<Entry> source;
    if (auto* list = find(history, "operations")) {
        for (auto& item : of(*list, Json::array).items) {
            auto phase = text(item, "phase");
            if (!phase.empty() && phase != "enqueued") continue;
            Entry e(item);
            auto [it, added] = operations.emplace(std::make_pair(e.request != 0, e.request ? e.request : e.sequence), e);
            if (!added && e.sequence < it->second.sequence) it->second = e;
        }
    }
    for (auto& pair : operations) source.push_back(pair.second);
    if (auto* list = find(history, "events")) {
        for (auto& item : of(*list, Json::array).items) {
            auto phase = text(item, "phase");
            if (!phase.empty() && phase != "observed") continue;
            Entry e(item);
            if (!e.request) source.push_back(e);
            else {
                auto [it, added] = events.emplace(e.request, e);
                if (!added && e.sequence >= it->second.sequence) it->second = e;
            }
        }
    }
    std::stable_sort(source.begin(), source.end(), [](const auto& a, const auto& b) {
        return a.time == b.time ? a.sequence < b.sequence : a.time < b.time;
    });
    bool legacy = false;
    size_t paired = 0, unpaired = 0;
    auto steps = arr();
    for (auto& e : source) {
        legacy |= e.legacy;
        auto& item = *e.item;
        auto action = text(item, "action");
        for (char& c : action) if (c >= 'A' && c <= 'Z') c += 'a' - 'A';
        int kind = GUA_ACTION_CLICK;
        while (kind <= GUA_ACTION_PRESS_KEY && action != action_name(kind)) ++kind;
        if (kind > GUA_ACTION_PRESS_KEY) continue;
        auto event = events.find(e.request);
        const Entry* completion = event == events.end() ? nullptr : &event->second;
        if (completion) ++paired;
        else ++unpaired;
        auto node = text(item, "nodeId");
        bool focus = !nonblank(node);
        if (focus && kind != GUA_ACTION_PRESS_KEY) continue;
        auto pre = get<uint64_t>(item, "revision", revision);
        bool sensitive = flag(item, "sensitive") || (completion && flag(*completion->item, "sensitive"));
        auto step = obj({{"action", str(action)}, {"relativeMilliseconds", num(e.time - source.front().time)},
            {"requestId", num(e.request)}, {"eventId", num(completion ? completion->sequence : 0)},
            {"preRevision", num(pre)}, {"postRevision", num(completion ? get<uint64_t>(*completion->item, "revision", pre) : pre)},
            {"sensitive", boolean(sensitive)}, {"target", focus ? obj({{"currentFocus", boolean(true)}}) : obj({{"id", str(node)}})}});
        if (sensitive) step.fields["secretKey"] = str(e.request ? "request-" + std::to_string(e.request) :
            "event-" + std::to_string(e.sequence));
        else if (kind == GUA_ACTION_SET_VALUE || kind == GUA_ACTION_SELECT) step.fields["value"] = str(text(item, "value"));
        else if (kind == GUA_ACTION_PRESS_KEY) step.fields["value"] = str(text(item, "key"));
        else if (kind == GUA_ACTION_SET_CHECKED) step.fields["value"] = str(flag(item, "boolValue") ? "true" : "false");
        for (auto key : {"deltaX", "deltaY", "scrollUnit", "modifiers"})
            if (auto value = find(item, key)) step.fields[key] = *value;
        steps.items.emplace_back(std::move(step));
    }
    auto recording = obj({{"schemaVersion", num(1)}, {"steps", std::move(steps)}});
    validate_recording(recording);
    auto result = ok(obj({{"legacyTiming", boolean(legacy)}, {"paired", num(paired)}, {"unpaired", num(unpaired)},
        {"stepCount", num(recording.at("steps").items.size())}}));
    auto bytes = dump(recording);
    result.bytes.assign(bytes.begin(), bytes.end());
    return result;
}
} // namespace
} // namespace gua::test_detail

gua_testing_result_t* gua_testing_import_diagnostics_v1(const char* diagnostics_json)
{
    using namespace gua::test_detail;
    return protect([&] { return import_history(parse(diagnostics_json)); });
}
