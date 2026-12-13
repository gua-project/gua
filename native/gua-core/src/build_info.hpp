#pragma once

#include "gua/build_config.h"
#include <cstdio>

#ifndef GUA_BUILD_ID
#define GUA_BUILD_ID "development"
#endif

// Compile the identity into each library. Forwarding to a loaded dependency
// would hide a stale library when the two were built at different revisions.
namespace gua::build_detail {
static inline int copy_build_info(char* output, int capacity) noexcept
{
    constexpr char json[] = "{\"schemaVersion\":1,\"flavor\":\"" GUA_DISTRIBUTION_FLAVOR
        "\",\"configuration\":\"" GUA_BUILD_CONFIGURATION "\",\"remoteEnabled\":"
#if GUA_COMPILED_REMOTE
        "true"
#else
        "false"
#endif
        ",\"remotePermissionCeiling\":\"" GUA_REMOTE_CEILING "\",\"buildId\":\"" GUA_BUILD_ID
        "\",\"sourceCommit\":\"" GUA_SOURCE_COMMIT "\",\"transports\":" GUA_BUILD_TRANSPORTS_JSON "}";
    if (output && capacity > 0)
        std::snprintf(output, static_cast<std::size_t>(capacity), "%s", json);
    return static_cast<int>(sizeof json);
}
} // namespace gua::build_detail
