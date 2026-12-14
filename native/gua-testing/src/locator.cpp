#include "internal.hpp"

namespace gua::test_detail {
const char* action_name(int action)
{
    switch (action) {
    case GUA_ACTION_CLICK: return "click";
    case GUA_ACTION_FOCUS: return "focus";
    case GUA_ACTION_SET_VALUE: return "set_value";
    case GUA_ACTION_SET_CHECKED: return "set_checked";
    case GUA_ACTION_SELECT: return "select";
    case GUA_ACTION_SCROLL: return "scroll";
    case GUA_ACTION_PRESS_KEY: return "press_key";
    case GUA_ACTION_EXPAND: return "expand";
    case GUA_ACTION_COLLAPSE: return "collapse";
    default: invalid("invalid_action");
    }
}

int action_type(std::string_view action)
{
    for (int i = GUA_ACTION_CLICK; i <= GUA_ACTION_COLLAPSE; ++i)
        if (action_name(i) == action) return i;
    invalid("invalid_action");
}

static bool same(const Json& a, const Json& b)
{
    if (a.type != b.type || a.text != b.text || a.items.size() != b.items.size() ||
        a.fields.size() != b.fields.size()) return false;
    if (!std::equal(a.items.begin(), a.items.end(), b.items.begin(), same)) return false;
    return std::equal(a.fields.begin(), a.fields.end(), b.fields.begin(), [](const auto& x, const auto& y) {
        return x.first == y.first && same(x.second, y.second);
    });
}

static bool publishes(const Json& node, std::string_view action)
{
    const auto* actions = find(node, "actions");
    if (!actions) return false;
    const auto& items = of(*actions, Json::array).items;
    return std::any_of(items.begin(), items.end(), [&](const Json& a) {
        return a.type == Json::string && a.text == action;
    });
}

static bool matches(const Json& node, const Json& options)
{
    for (auto key : {"focused", "selected", "checked", "expanded", "modal"}) {
        if (const auto* desired = find(options, key)) {
            auto* state = find(node, "state");
            if (!state || !find(*state, key) || !same(state->at(key), of(*desired, Json::boolean))) return false;
        }
    }
    if (const auto* desired = find(options, "byAction"))
        if (!publishes(node, of(*desired, Json::string).text)) return false;
    if (const auto* desired = find(options, "value")) {
        auto* value = find(node, "value");
        if (!value || value->type == Json::null) return false;
        auto& expected = of(*desired, Json::string).text;
        if (flag(options, "contains") ? value->text.find(expected) == std::string::npos : value->text != expected)
            return false;
    }
    return true;
}

Result resolve(const Json& before, const Json& query, const Json& after, const Json& options)
{
    allow(options, {"action", "focused", "selected", "checked", "expanded", "modal", "byAction", "value", "contains"});
    // Invalid filters must not turn into a wait timeout on an empty result.
    for (auto key : {"focused", "selected", "checked", "expanded", "modal", "contains"}) (void)flag(options, key);
    for (auto key : {"byAction", "value"}) (void)text(options, key);
    const int action = get<int>(options, "action");
    const char* required = action ? action_name(action) : nullptr;
    require(flag(query, "valid"), "invalid_selector");
    const auto& nodes = field(after, "nodes", Json::array).items;
    field(before, "nodes", Json::array);
    // The frame may advance with unchanged semantics. Include the nodes for
    // legacy providers that lack a revision, or change values without one.
    for (auto name : {"sessionEpoch", "revision", "nodes"}) {
        auto a = find(before, name), b = find(after, name);
        if ((a != nullptr) != (b != nullptr) || (a && !same(*a, *b)))
            return Result(GUA_TESTING_PENDING, R"({"stable":false,"ids":[]})");
    }

    std::map<std::string, const Json*> by_id;
    for (const auto& node : nodes) {
        auto& id = field(node, "id", Json::string).text;
        require(!id.empty() && id.find('\0') == id.npos && by_id.emplace(id, &node).second, "invalid_node_id");
    }
    Json ids = arr();
    std::set<std::string> seen;
    const Json* selected = nullptr;
    for (const auto& match : field(query, "matches", Json::array).items) {
        auto& id = field(match, "id", Json::string).text;
        require(seen.insert(id).second, "duplicate_query_match");
        auto it = by_id.find(id);
        if (it == by_id.end())
            return Result(GUA_TESTING_PENDING, R"({"stable":false,"ids":[]})");
        if (matches(*it->second, options)) {
            selected = it->second;
            ids.items.push_back(str(id));
        }
    }
    const size_t count = ids.items.size();
    const bool visible = count == 1 && field(*selected, "visible", Json::boolean).text == "true";
    const bool enabled = count == 1 && field(*selected, "enabled", Json::boolean).text == "true";
    const bool published = count == 1 && (!required || publishes(*selected, required));
    const int code = count > 1 ? GUA_TESTING_AMBIGUOUS :
        count == 0 || (required && !(visible && enabled && published)) ? GUA_TESTING_PENDING : GUA_TESTING_OK;
    return Result(code, dump(obj({{"stable", boolean(true)}, {"ids", std::move(ids)},
        {"visible", boolean(visible)}, {"enabled", boolean(enabled)}, {"actionPublished", boolean(published)}})));
}
} // namespace gua::test_detail

using namespace gua::test_detail;

extern "C" gua_testing_result_t* gua_testing_resolve_v1(
    const char* before, const char* query, const char* after, const char* options)
{
    return protect([&] { return resolve(parse(before), parse(query), parse(after), options ? parse(options) : obj()); });
}

extern "C" int32_t gua_testing_completion_v1(
    uint64_t request_id, int32_t action, const char* node_id, uint64_t epoch,
    uint64_t event_id, int32_t event_action, const char* event_node_id, uint64_t event_epoch,
    int32_t succeeded, int32_t error)
{
    if (request_id == 0 || event_id != request_id ||
        action < GUA_ACTION_CLICK || action > GUA_ACTION_COLLAPSE || event_action != action ||
        !event_node_id || (node_id && std::strcmp(node_id, event_node_id) != 0) ||
        (!node_id && action != GUA_ACTION_PRESS_KEY) ||
        (epoch && event_epoch != epoch) || (succeeded != 0 && succeeded != 1) ||
        (succeeded && error != 0)) return GUA_TESTING_UNCONFIRMED;
    return succeeded ? GUA_TESTING_OK : GUA_TESTING_FAILED;
}
