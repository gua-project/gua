#include "gua/runtime.h"
#include "gua/build_config.h"
#include <emscripten/bind.h>
#include <deque>
#include <string>
#include <vector>

namespace {
using emscripten::val;

template<class Copy>
std::string json(Copy copy)
{
    const int size = copy(nullptr, 0);
    if (size <= 0) return {};
    std::string result(size, '\0');
    if (copy(result.data(), size) != size) return {};
    result.pop_back();
    return result;
}

template<class T>
T field(const val& object, const char* name, T fallback = {})
{
    const auto value = object[name];
    return value.isUndefined() ? fallback : value.as<T>();
}

// Keep pointers into UTF-8 storage valid for one synchronous C ABI call.
// Embedded NULs must never alias a different ID at that boundary.
struct Strings {
    std::deque<std::string> values;
    bool valid = true;

    const char* get(const val& value)
    {
        if (value.isUndefined()) return nullptr;
        if (!value.isString()) { valid = false; return nullptr; }
        const auto& text = values.emplace_back(value.as<std::string>());
        if (text.find('\0') != std::string::npos) valid = false;
        return text.c_str();
    }

    std::vector<const char*> list(const val& array)
    {
        std::vector<const char*> items;
        if (!array.isUndefined()) {
            const auto count = array["length"].as<unsigned>();
            for (unsigned i = 0; i < count; ++i) items.push_back(get(array[i]));
        }
        return items;
    }

    int exposure(const val& item)
    {
        const auto name = field<std::string>(item, "agentExposure", "auto");
        if (name == "private") return GUA_AGENT_EXPOSURE_PRIVATE;
        if (name != "auto") valid = false;
        return GUA_AGENT_EXPOSURE_AUTO;
    }
};

bool add_node(gua_runtime_t* runtime, const val& node)
{
    Strings strings;
    gua_node_descriptor_v5_t desc{};
    auto& policy = desc.base.agent_policy;
    auto& base = desc.base.base.base;
    desc.struct_size = sizeof(desc);
    desc.base.struct_size = sizeof(desc.base);
    desc.base.base.struct_size = sizeof(desc.base.base);
    base.struct_size = sizeof(base);
    base.id = strings.get(node["id"]);
    base.role = strings.get(node["role"]);
    base.label = strings.get(node["label"]);
    base.parent_id = strings.get(node["parentId"]);
    base.text = strings.get(node["text"]);
    base.value = strings.get(node["value"]);
    if (base.parent_id) base.known_mask |= GUA_NODE_KNOWN_PARENT_ID;
    if (base.text) base.known_mask |= GUA_NODE_KNOWN_TEXT;
    if (base.value) base.known_mask |= GUA_NODE_KNOWN_VALUE;
    const auto state = [&](const char* key, uint64_t bit) {
        if (!node[key].isUndefined()) base.known_mask |= bit;
        return field<bool>(node, key);
    };
    base.focused = state("focused", GUA_NODE_KNOWN_FOCUSED);
    base.pressed = state("pressed", GUA_NODE_KNOWN_PRESSED);
    base.checked = state("checked", GUA_NODE_KNOWN_CHECKED);
    base.selected = state("selected", GUA_NODE_KNOWN_SELECTED);
    base.visible = node["visible"].isTrue();
    base.enabled = node["enabled"].isTrue();
    const auto bounds = node["bounds"];
    desc.bounds_unknown = bounds.isUndefined();
    if (!desc.bounds_unknown) {
        base.bounds = {field<float>(bounds, "x"), field<float>(bounds, "y"),
                       field<float>(bounds, "w"), field<float>(bounds, "h")};
    }
    desc.lifetime = node["lifetime"].as<double>();
    desc.action_mask = node["actionMask"].as<unsigned>();
    policy.struct_size = sizeof(policy);
    policy.exposure = strings.exposure(node);
    policy.has_allowed_actions = !node["playerMask"].isUndefined();
    policy.allowed_actions = field<unsigned>(node, "playerMask");
    return strings.valid && base.label && gua_runtime_register_node_v5(runtime, &desc);
}

bool add_object(gua_runtime_t* runtime, const val& object)
{
    Strings strings;
    gua_world_object_descriptor_v1_t desc{};
    desc.struct_size = sizeof(desc);
    desc.id = strings.get(object["id"]);
    desc.parent_id = strings.get(object["parentId"]);
    desc.kind = strings.get(object["kind"]);
    desc.label = strings.get(object["label"]);
    desc.description = strings.get(object["description"]);
    desc.domain_id = strings.get(object["domainId"]);
    desc.related_ui_node_id = strings.get(object["relatedUiNodeId"]);
    desc.visible_to_player = object["visibleToPlayer"].isTrue();
    desc.active = object["active"].isTrue();
    desc.agent_exposure = strings.exposure(object);
    const auto space = object["space"].as<std::string>();
    desc.space = space == "world2d" ? GUA_WORLD_SPACE_2D : space == "world3d" ? GUA_WORLD_SPACE_3D : 0;
    const auto position = object["position"];
    desc.position_x = position["x"].as<double>();
    desc.position_y = position["y"].as<double>();
    desc.position_z = desc.space == GUA_WORLD_SPACE_3D ? position["z"].as<double>() : 0;
    const auto tags = strings.list(object["tags"]);
    desc.tag_count = tags.size();
    desc.tags = tags.data();
    std::vector<gua_world_state_value_v1_t> state;
    const auto entries = object["entries"];
    const auto count = entries["length"].as<unsigned>();
    for (unsigned i = 0; i < count; ++i) {
        const auto pair = entries[i], value = pair[1];
        gua_world_state_value_v1_t item{};
        item.struct_size = sizeof(item);
        item.key = strings.get(pair[0]);
        if (value.isString()) {
            item.type = GUA_WORLD_VALUE_STRING;
            item.string_value = strings.get(value);
        } else if (value.isNumber()) {
            item.type = GUA_WORLD_VALUE_NUMBER;
            item.number_value = value.as<double>();
        } else if (value.isTrue() || value.isFalse()) {
            item.type = GUA_WORLD_VALUE_BOOLEAN;
            item.bool_value = value.isTrue();
        } else if (!value.isNull()) return false;
        state.push_back(item);
    }
    desc.state_value_count = state.size();
    desc.state_values = state.data();
    return strings.valid && gua_runtime_register_world_object_v1(runtime, &desc);
}

#if GUA_COMPILED_REMOTE
int input_type(const val& action)
{
    const auto type = field<std::string>(action, "valueType");
    if (type == "button") return GUA_GAME_INPUT_BUTTON;
    if (type == "axis1d") return GUA_GAME_INPUT_AXIS1D;
    if (type == "vector2") return GUA_GAME_INPUT_VECTOR2;
    if (type == "text") return GUA_GAME_INPUT_TEXT;
    return 0;
}

bool add_input(gua_runtime_t* runtime, const val& action)
{
    Strings strings;
    gua_game_input_action_descriptor_v2_t desc{};
    desc.struct_size = sizeof(desc);
    auto& base = desc.base;
    base.struct_size = sizeof(base);
    base.id = strings.get(action["id"]);
    base.description = strings.get(action["description"]);
    base.value_type = input_type(action);
    base.holdable = action["holdable"].isTrue();
    base.active = action["active"].isTrue();
    base.requires_confirmation = action["requiresConfirmation"].isTrue();
    base.risk = strings.get(action["risk"]);
    const auto range = action["range"];
    if (!range.isUndefined()) {
        base.has_range = 1;
        base.minimum = range["minimum"].as<double>();
        base.maximum = range["maximum"].as<double>();
    }
    desc.agent_exposure = strings.exposure(action);
    desc.category = strings.get(action["category"]);
    const auto aliases = strings.list(action["aliases"]), tags = strings.list(action["tags"]);
    desc.aliases = aliases.data();
    desc.alias_count = aliases.size();
    desc.tags = tags.data();
    desc.tag_count = tags.size();
    return strings.valid && gua_runtime_register_game_input_action_v2(runtime, &desc);
}
#endif

// Each game has one native runtime. Zero denotes the private game API. The
// browser port only closes over the non-zero generation returned by open().
class Game {
    gua_runtime_t* runtime = gua_runtime_create();
    gua_action_request_t current{};
#if GUA_COMPILED_REMOTE
    unsigned generation = 0, session = 0;
    uint64_t owner = 0;
#endif

public:
    Game()
    {
        if (!runtime) return;
        // The v5 registration ABI requires the binding feature even when
        // consumers only request the existing v2 snapshot.
        gua_runtime_enable_composite_ui_v1(runtime, GUA_UI_FEATURE_TREE_V3);
        gua_runtime_set_world_object_tree_enabled(runtime, 1);
    }
    ~Game() { gua_runtime_destroy(runtime); }
    Game(const Game&) = delete;
    Game& operator=(const Game&) = delete;

    bool active(unsigned token) const
    {
        if (!runtime) return false;
#if GUA_COMPILED_REMOTE
        if (token) return token == session;
#endif
        return token == 0;
    }

    bool publish_ui(const std::string& screen, const val& nodes)
    {
        gua_runtime_begin_frame(runtime, screen.c_str());
        const unsigned count = nodes["length"].as<unsigned>();
        for (unsigned i = 0; i < count; ++i)
            if (!add_node(runtime, nodes[i])) return false; // next begin discards staging
        return gua_runtime_end_frame_checked_v1(runtime);
    }

    bool publish_world(const std::string& scene, const val& objects)
    {
        if (!gua_runtime_begin_world_frame(runtime, scene.c_str())) return false;
        const unsigned count = objects["length"].as<unsigned>();
        for (unsigned i = 0; i < count; ++i) {
            if (!add_object(runtime, objects[i])) {
                gua_runtime_abort_world_frame(runtime);
                return false;
            }
        }
        return gua_runtime_end_world_frame(runtime);
    }

    // A JavaScript exception in an Embind conversion can leave the native
    // transaction open without returning through publish_world's error path.
    void abort_world() { gua_runtime_abort_world_frame(runtime); }

    std::string ui(unsigned token) const
    {
        return active(token) ? json([&](char* p, int n) { return gua_runtime_copy_ui_tree_json(runtime, p, n); }) : "";
    }

    std::string world(unsigned token) const
    {
        return active(token) ? json([&](char* p, int n) { return gua_runtime_copy_world_object_tree_json(runtime, p, n); }) : "";
    }

    std::string find(unsigned token, const val& query) const
    {
        if (!active(token)) return {};
        Strings strings;
        gua_world_selector_v2_t selector{};
        selector.struct_size = sizeof(selector);
        auto& base = selector.base;
        base.struct_size = sizeof(base);
        base.id = strings.get(query["worldId"]);
        base.kind = strings.get(query["kind"]);
        base.label = strings.get(query["label"]);
        base.tag = strings.get(query["tag"]);
        base.parent_id = strings.get(query["parentId"]);
        base.direct_child = field<int>(query, "directChild");
        base.active = field<int>(query, "active");
        base.visible_to_player = field<int>(query, "visibleToPlayer");
        gua_world_state_value_v1_t state{};
        if (!query["stateKey"].isUndefined()) {
            state.struct_size = sizeof(state);
            state.key = strings.get(query["stateKey"]);
            state.type = query["stateType"].as<int>();
            state.string_value = strings.get(query["stateString"]);
            state.number_value = field<double>(query, "stateNumber");
            state.bool_value = field<bool>(query, "stateBool");
            base.state = &state;
        }
        gua_world_near_v1_t near{};
        if (!query["relativeToObjectId"].isUndefined()) {
            near.struct_size = sizeof(near);
            near.relative_to_object_id = strings.get(query["relativeToObjectId"]);
            near.max_distance = query["maxDistance"].as<double>();
            selector.near = &near;
        }
        selector.limit = field<unsigned>(query, "limit");
        if (!strings.valid) return {};
        return json([&](char* p, int n) { return gua_runtime_query_world_objects_v2_json(runtime, &selector, p, n); });
    }

    double enqueue(unsigned token, int action, const val& request)
    {
        if (!active(token)) return GUA_ACTION_ERROR_CANCELLED;
        Strings strings;
        gua_action_request_descriptor_t desc{};
        desc.struct_size = sizeof(desc);
        desc.action = action;
        desc.node_id = strings.get(request["nodeId"]);
        desc.value = strings.get(request["value"]);
        desc.key = strings.get(request["key"]);
        desc.modifiers = field<unsigned>(request, "modifiers");
        desc.bool_value = field<bool>(request, "checked");
        desc.delta_x = field<float>(request, "deltaX");
        desc.delta_y = field<float>(request, "deltaY");
        desc.scroll_unit = field<int>(request, "scrollUnit");
        desc.sensitive = field<bool>(request, "sensitive");
        if (!strings.valid) return GUA_ACTION_ERROR_INVALID_VALUE;
        uint64_t id = 0;
        const auto code = gua_runtime_enqueue_action(runtime, &desc, &id);
        return code == GUA_ACTION_ACCEPTED ? static_cast<double>(id) : code;
    }

    val consume()
    {
        current.struct_size = sizeof(current);
        if (!gua_runtime_consume_next_action_request_v1(runtime, &current)) return val::null();
        auto result = val::object();
        result.set("requestId", static_cast<double>(current.request_id));
        result.set("action", current.action);
        if (current.node_id[0]) result.set("nodeId", std::string(current.node_id));
        switch (current.action) {
        case GUA_ACTION_SET_VALUE:
            result.set("sensitive", current.sensitive != 0);
            [[fallthrough]];
        case GUA_ACTION_SELECT: result.set("value", std::string(current.value)); break;
        case GUA_ACTION_SET_CHECKED: result.set("checked", current.bool_value != 0); break;
        case GUA_ACTION_PRESS_KEY:
            result.set("key", std::string(current.key));
            result.set("modifiers", current.modifiers);
            break;
        case GUA_ACTION_SCROLL:
            result.set("deltaX", current.delta_x);
            result.set("deltaY", current.delta_y);
            result.set("scrollUnit", current.scroll_unit);
            break;
        }
        return result;
    }

    bool complete(bool applied)
    {
        const gua_action_result_t event{sizeof(event), current.request_id, current.action,
            applied ? GUA_ACTION_STATUS_SUCCEEDED : GUA_ACTION_STATUS_FAILED,
            applied ? 0 : 1, current.node_id, current.value, current.sensitive};
        const bool ok = gua_runtime_emit_action_result(runtime, &event);
        current = {};
        return ok;
    }

    val poll(double id)
    {
        gua_event_v3_t event{};
        event.struct_size = sizeof(event);
        if (!gua_runtime_poll_event_v3_for_request(runtime, id, &event)) return val::null();
        const auto& data = event.base;
        auto result = val::object();
        result.set("requestId", static_cast<double>(data.request_id));
        result.set("action", data.action);
        result.set("nodeId", std::string(data.node_id));
        result.set("succeeded", data.status == GUA_ACTION_STATUS_SUCCEEDED);
        result.set("error", data.error_code);
        result.set("sensitive", data.sensitive != 0);
        result.set("value", std::string(data.value));
        result.set("sessionEpoch", static_cast<double>(event.session_epoch));
        result.set("frameSequence", static_cast<double>(event.frame_sequence));
        result.set("revision", static_cast<double>(event.revision));
        return result;
    }

    void cancel(double id) { gua_runtime_cancel_action_request(runtime, id); }

#if GUA_COMPILED_REMOTE
    bool configure_input(const std::string& context, const val& actions, bool allow_player)
    {
        if (session || !gua_runtime_begin_game_input_frame(runtime, context.c_str())) return false;
        const unsigned count = actions["length"].as<unsigned>();
        for (unsigned i = 0; i < count; ++i) {
            if (!add_input(runtime, actions[i])) {
                gua_runtime_abort_game_input_frame(runtime);
                return false;
            }
        }
        if (!gua_runtime_end_game_input_frame(runtime)) return false;
        gua_runtime_set_game_input_capabilities(runtime, GUA_RUNTIME_GAME_INPUT_SEMANTIC);
        if (allow_player) gua_runtime_set_player_game_input_capabilities(runtime, GUA_RUNTIME_GAME_INPUT_SEMANTIC);
        return true;
    }

    unsigned open(bool testing)
    {
        const int expected = testing ? GUA_OBSERVATION_PROFILE_DEBUG : GUA_OBSERVATION_PROFILE_PLAYER;
        if (session || !gua_build_profile_allowed(expected) ||
            gua_runtime_get_observation_profile(runtime) != expected || generation == UINT32_MAX) return 0;
        owner = gua_runtime_create_game_input_owner(runtime);
        if (!owner) return 0;
        return session = ++generation;
    }

    void close(unsigned token)
    {
        if (!token || token != session) return;
        session = 0;
        gua_runtime_release_game_input_owner(runtime, owner);
        owner = 0;
    }

    bool reset_input(unsigned token)
    {
        if (!has_input(token)) return false;
        gua_runtime_release_game_input_owner(runtime, owner);
        owner = gua_runtime_create_game_input_owner(runtime);
        return owner != 0;
    }

    bool has_input(unsigned token) const
    {
        return token && token == session && owner && (gua_runtime_get_game_input_capabilities(
            runtime, gua_runtime_get_observation_profile(runtime)) & GUA_RUNTIME_GAME_INPUT_SEMANTIC);
    }

    std::string inputs(unsigned token, const val& query) const
    {
        if (!has_input(token)) return {};
        if (query.isNull())
            return json([&](char* p, int n) { return gua_runtime_copy_game_input_actions_json(runtime, p, n); });
        Strings strings;
        gua_game_input_action_selector_v1_t selector{};
        selector.struct_size = sizeof(selector);
        selector.id = strings.get(query["id"]);
        selector.query = strings.get(query["query"]);
        selector.value_type = input_type(query);
        selector.active = query["active"].isUndefined() ? GUA_FILTER_ANY :
            query["active"].isTrue() ? GUA_FILTER_TRUE : GUA_FILTER_FALSE;
        selector.context = strings.get(query["context"]);
        selector.category = strings.get(query["category"]);
        const auto tags = strings.list(query["tags"]);
        selector.tags = tags.data();
        selector.tag_count = tags.size();
        selector.limit = field<unsigned>(query, "limit");
        if (!strings.valid) return {};
        return json([&](char* p, int n) {
            return gua_runtime_query_game_input_actions_json(runtime, &selector,
                gua_runtime_get_observation_profile(runtime), p, n);
        });
    }

    std::string input_state(unsigned token) const
    {
        if (!has_input(token)) return {};
        return json([&](char* p, int n) { return gua_runtime_copy_game_input_state_json(runtime, owner, p, n); });
    }

    double enqueue_input(unsigned token, const val& request, const std::string& value)
    {
        if (!has_input(token)) return GUA_GAME_INPUT_ERROR_UNSUPPORTED;
        Strings strings;
        gua_game_input_request_descriptor_v2_t desc{};
        desc.struct_size = sizeof(desc);
        desc.owner_id = owner;
        desc.kind = GUA_GAME_INPUT_SEMANTIC;
        desc.target = strings.get(request["actionId"]);
        const auto type = request["type"].as<std::string>();
        if (type == "press_game_input_action") desc.operation = GUA_GAME_INPUT_PRESS;
        else if (type == "set_game_input_action") desc.operation = GUA_GAME_INPUT_SET;
        else if (type == "release_game_input_action") desc.operation = GUA_GAME_INPUT_RELEASE;
        else if (type == "release_all_game_inputs") {
            desc.kind = GUA_GAME_INPUT_CLEANUP;
            desc.operation = GUA_GAME_INPUT_RELEASE_ALL;
            desc.target = "all";
        } else return GUA_GAME_INPUT_ERROR_UNSUPPORTED;
        if (!strings.valid) return GUA_GAME_INPUT_ERROR_INVALID_VALUE;
        desc.value_json = value.c_str();
        desc.lease_ms = field<unsigned>(request, "leaseMs");
        desc.confirmed = request["confirmed"].isTrue();
        desc.sensitive = request["sensitive"].isTrue();
        uint64_t id = 0;
        const auto code = gua_runtime_enqueue_game_input_v2(runtime, &desc, &id);
        return code == GUA_GAME_INPUT_OK ? static_cast<double>(id) : code;
    }

    void tick(double elapsed) { gua_runtime_tick_game_input_leases(runtime, elapsed); }

    val consume_input()
    {
        gua_game_input_request_v1_t input{};
        input.struct_size = sizeof(input);
        if (!gua_runtime_consume_game_input_request(runtime, &input)) return val::null();
        auto result = val::object();
        result.set("requestId", static_cast<double>(input.request_id));
        result.set("actionId", std::string(input.target));
        result.set("operation", std::string(input.operation == GUA_GAME_INPUT_PRESS ? "press" :
            input.operation == GUA_GAME_INPUT_SET ? "set" : input.operation == GUA_GAME_INPUT_RELEASE ? "release" : "releaseAll"));
        result.set("valueJson", std::string(input.value_json));
        return result;
    }

    bool complete_input(double id, bool applied)
    {
        return gua_runtime_complete_game_input_request(runtime, id, applied, applied ? 0 : GUA_GAME_INPUT_ERROR_UNSUPPORTED);
    }

    std::string poll_input(unsigned token, double id)
    {
        if (!has_input(token)) return {};
        return json([&](char* p, int n) { return gua_runtime_copy_game_input_result_json(runtime, owner, id, p, n); });
    }
#endif
};
} // namespace

EMSCRIPTEN_BINDINGS(gua_game)
{
    emscripten::function("buildInfo", +[] { return json(gua_runtime_copy_build_info_json); });
    emscripten::class_<Game>("Game")
        .constructor<>()
        .function("active", &Game::active)
        .function("publishUi", &Game::publish_ui)
        .function("publishWorld", &Game::publish_world)
        .function("abortWorld", &Game::abort_world)
        .function("ui", &Game::ui)
        .function("world", &Game::world)
        .function("find", &Game::find)
        .function("enqueue", &Game::enqueue)
        .function("consume", &Game::consume)
        .function("complete", &Game::complete)
        .function("poll", &Game::poll)
        .function("cancel", &Game::cancel)
#if GUA_COMPILED_REMOTE
        .function("configureInput", &Game::configure_input)
        .function("open", &Game::open)
        .function("close", &Game::close)
        .function("resetInput", &Game::reset_input)
        .function("hasInput", &Game::has_input)
        .function("inputs", &Game::inputs)
        .function("inputState", &Game::input_state)
        .function("enqueueInput", &Game::enqueue_input)
        .function("tick", &Game::tick)
        .function("consumeInput", &Game::consume_input)
        .function("completeInput", &Game::complete_input)
        .function("pollInput", &Game::poll_input)
#endif
        ;
}
