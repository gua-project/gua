#pragma once

#include "gua/gua.h"
#include <string_view>

namespace gua_ui {
constexpr uint64_t bit(int action) {
    return action >= GUA_ACTION_CLICK && action <= GUA_ACTION_COLLAPSE ? 1ULL << action : 0;
}

constexpr const char* name(int action) {
    constexpr const char* names[] = {"", "click", "focus", "set_value", "set_checked", "select",
        "scroll", "press_key", "expand", "collapse"};
    return bit(action) ? names[action] : "";
}

// Presets are an upper bound. Adapter bindings may provide any subset. The
// Player allowlist and live actionability are evaluated separately.
constexpr uint64_t preset(std::string_view role, uint64_t known) {
    constexpr auto click = bit(GUA_ACTION_CLICK), focus = bit(GUA_ACTION_FOCUS);
    constexpr auto select = bit(GUA_ACTION_SELECT), scroll = bit(GUA_ACTION_SCROLL);
    if (role == "button") return click | focus;
    if (role == "checkbox" || role == "radio") return click | focus | bit(GUA_ACTION_SET_CHECKED);
    if (role == "textbox") return focus | bit(GUA_ACTION_SET_VALUE) | bit(GUA_ACTION_PRESS_KEY);
    if (role == "slider") return focus | bit(GUA_ACTION_SET_VALUE);
    if (role == "combobox") return focus | select;
    if (role == "list") return focus | select | scroll;
    if (role == "listitem" || role == "tablist") return select;
    if (role == "tab") return click | focus | select;
    if (role == "scrollarea" || role == "tree") return scroll;
    if (role == "menuitem") return click;
    if (role == "treeitem") return select | ((known & GUA_NODE_KNOWN_EXPANDED)
        ? bit(GUA_ACTION_EXPAND) | bit(GUA_ACTION_COLLAPSE) : 0);
    return 0;
}

constexpr bool known_role(std::string_view role) {
    return preset(role, 0) != 0 || role == "text" || role == "image" || role == "panel" ||
        role == "screen" || role == "dialog" || role == "menu";
}

constexpr bool tree_role(std::string_view role) {
    return role == "tree" || role == "treeitem";
}

constexpr uint64_t legacy(std::string_view role) {
    return tree_role(role) || role == "menuitem" ? 0 : preset(role, 0);
}
} // namespace gua_ui
