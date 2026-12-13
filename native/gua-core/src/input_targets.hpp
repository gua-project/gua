#pragma once

#include <algorithm>
#include <initializer_list>
#include <regex>
#include <string>
#include <string_view>
#include <unordered_set>

// Static input constraints shared by Core dispatch and recording preflight.
// The live host alone checks registration, authorization and capabilities.
namespace gua_input_detail {
inline bool valid_game_input_id(std::string_view value)
{
    if (value.empty() || value.size() >= 128 || value.front() < 'a' || value.front() > 'z') return false;
    return std::all_of(value.begin(), value.end(), [](char ch) {
        return (ch >= 'a' && ch <= 'z') || (ch >= '0' && ch <= '9') || ch == '_' || ch == '.' || ch == '-';
    });
}

inline bool valid_keyboard_code(std::string_view code)
{
    static const std::unordered_set<std::string> named {
        "Backquote", "Backslash", "Backspace", "BracketLeft", "BracketRight", "CapsLock", "Comma",
        "ContextMenu", "Delete", "End", "Enter", "Equal", "Escape", "Home", "Insert", "MetaLeft",
        "MetaRight", "Minus", "NumLock", "PageDown", "PageUp", "Pause", "Period", "Quote",
        "ScrollLock", "Semicolon", "ShiftLeft", "ShiftRight", "Slash", "Space", "Tab", "ControlLeft",
        "ControlRight", "AltLeft", "AltRight", "ArrowDown", "ArrowLeft", "ArrowRight", "ArrowUp",
        "PrintScreen", "NumpadAdd", "NumpadDecimal", "NumpadDivide", "NumpadEnter",
        "NumpadMultiply", "NumpadSubtract"
    };
    if (named.contains(std::string(code))) return true;
    return std::regex_match(code.begin(), code.end(), std::regex("(?:Key[A-Z]|Digit[0-9]|F(?:[1-9]|1[0-9]|2[0-4])|Numpad[0-9])"));
}

inline bool one_of(std::string_view value, std::initializer_list<std::string_view> allowed)
{
    return std::find(allowed.begin(), allowed.end(), value) != allowed.end();
}

inline bool valid_pointer_button(std::string_view target)
{
    return one_of(target, { "primary", "secondary", "auxiliary", "back", "forward" });
}

inline bool valid_gamepad_button(std::string_view target)
{
    return one_of(target, { "south", "east", "west", "north", "left_shoulder", "right_shoulder", "left_trigger",
        "right_trigger", "back", "start", "left_stick", "right_stick", "dpad_up", "dpad_down", "dpad_left", "dpad_right" });
}

inline bool valid_gamepad_axis(std::string_view target)
{
    return one_of(target, { "left_stick_x", "left_stick_y", "right_stick_x", "right_stick_y" });
}
} // namespace gua_input_detail
