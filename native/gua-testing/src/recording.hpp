#pragma once

#include "internal.hpp"

namespace gua::test_detail {
bool nonblank(std::string_view value);
void validate_timed_result(const Json& envelope);
struct Input {
    int kind, operation;
    std::string target;
    double x = 0, y = 0;
    unsigned lease = 0;
    int device = 0;
};
Input input_for(const Json& step, bool live = false);
void validate_input_value(const Json& value, bool text_only);
bool recorded_check(const std::string& value);
Json recorded_action(const Json& result, const Json& args, uint64_t pre_revision, bool current_focus);
} // namespace gua::test_detail
