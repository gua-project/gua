#pragma once
#include "gua/gua.h"

// Runtime can also be embedded by a host using the borrowed Core context.
// Check the exact time grant under Core's own queue lock, even if Runtime
// already checked the connection, capabilities and button policy.
namespace gua::playtest {
int enqueue_player_ui(gua_context_t*, const gua_action_request_descriptor_t*, uint64_t owner,
    uint64_t control, uint64_t epoch, uint64_t revision, uint64_t* request);
int enqueue_player_input(gua_context_t*, const gua_game_input_request_descriptor_v2_t*,
    uint64_t control, uint64_t epoch, uint64_t revision, uint64_t* request);
}
