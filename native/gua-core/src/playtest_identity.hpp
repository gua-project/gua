#pragma once
#include <string_view>

namespace gua::playtest {
inline bool valid_device(std::string_view id)
{
    if (id.size() != 36 || id == "00000000-0000-0000-0000-000000000000") return false;
    for (std::size_t i = 0; i < id.size(); ++i) {
        if (i == 8 || i == 13 || i == 18 || i == 23) {
            if (id[i] != '-') return false;
        } else if (!((id[i] >= '0' && id[i] <= '9') || (id[i] >= 'a' && id[i] <= 'f'))) return false;
    }
    return true;
}

inline bool valid_instance(std::string_view id)
{
    return id.size() == 32 && id.find_first_not_of("0123456789abcdef") == id.npos &&
        id.find_first_not_of('0') != id.npos;
}
} // namespace gua::playtest
