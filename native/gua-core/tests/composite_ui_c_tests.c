#include "gua/gua.h"
#include <assert.h>
#include <stdlib.h>
#include <string.h>

int main(void) {
#ifdef _MSC_VER
    _set_error_mode(_OUT_TO_STDERR);
    _set_abort_behavior(0, _WRITE_ABORT_MSG | _CALL_REPORTFAULT);
#endif
    gua_context_t* ctx = gua_create_context();
    const int actions[] = {GUA_ACTION_SELECT, GUA_ACTION_EXPAND, GUA_ACTION_COLLAPSE};
    const int duplicate[] = {GUA_ACTION_SELECT, GUA_ACTION_SELECT};
    const int unknown[] = {64};
    uint64_t mask = 0;
    assert(GUA_ACTION_PRESS_KEY == 7 && GUA_ACTION_EXPAND == 8 && GUA_ACTION_COLLAPSE == 9);
    assert(gua_compose_ui_actions_v1("treeitem", GUA_NODE_KNOWN_EXPANDED, actions, 3, &mask));
    assert(mask == gua_ui_action_preset_v1("treeitem", GUA_NODE_KNOWN_EXPANDED));
    assert(!gua_compose_ui_actions_v1("button", 0, actions, 1, &mask));
    assert(!gua_compose_ui_actions_v1("treeitem", 0, actions, 3, &mask));
    assert(!gua_compose_ui_actions_v1("treeitem", 0, duplicate, 2, &mask));
    assert(!gua_compose_ui_actions_v1("treeitem", 0, unknown, 1, &mask));
    assert(!gua_compose_ui_actions_v1("unknown", 0, NULL, 0, &mask));
    assert(gua_compose_ui_actions_v1("button", 0, NULL, 0, &mask) && !mask);

    gua_node_descriptor_v5_t d = {0};
    d.struct_size = sizeof(d);
    d.base.struct_size = sizeof(d.base);
    d.base.agent_policy.struct_size = sizeof(d.base.agent_policy);
    d.base.base.struct_size = sizeof(d.base.base);
    d.base.base.base.struct_size = sizeof(d.base.base.base);
    d.base.base.base.id = "dialog";
    d.base.base.base.role = "dialog";
    d.base.base.base.known_mask = GUA_NODE_KNOWN_MODAL;
    d.base.base.base.visible = d.base.base.base.enabled = 1;
    d.lifetime = 1;
    d.bounds_unknown = 1;
    gua_begin_frame(ctx, "test");
    assert(gua_register_node_v5(ctx, &d));
    assert(gua_end_frame_checked_v1(ctx));
    char json[1024];
    assert(gua_copy_ui_tree_v3_json(ctx, json, sizeof(json)) > 0);
    assert(strstr(json, "\"modal\":false") && strstr(json, "\"bounds\":{}"));
    assert(gua_copy_ui_tree_json(ctx, json, sizeof(json)) > 0);
    assert(strstr(json, "\"schemaVersion\":2") && !strstr(json, "\"modal\""));
    gua_begin_frame(ctx, "duplicate");
    assert(gua_register_node_v5(ctx, &d) && gua_register_node_v5(ctx, &d));
    assert(!gua_end_frame_checked_v1(ctx));
    gua_begin_frame(ctx, "invalid");
    d.action_mask = 1ULL << GUA_ACTION_CLICK;
    assert(!gua_register_node_v5(ctx, &d));
    assert(!gua_end_frame_checked_v1(ctx));
    gua_begin_frame(ctx, "unknown");
    d.action_mask = 0;
    d.base.base.base.known_mask = 0;
    d.base.base.base.role = "custom-unsupported";
    assert(!gua_register_node_v5(ctx, &d));
    assert(!gua_end_frame_checked_v1(ctx));
    d.base.base.base.role = "dialog";
    d.base.base.base.known_mask = GUA_NODE_KNOWN_MODAL;
    gua_begin_frame(ctx, "short");
    d.struct_size--;
    assert(!gua_register_node_v5(ctx, &d));
    assert(!gua_end_frame_checked_v1(ctx));
    assert(gua_copy_ui_tree_v3_json(ctx, json, sizeof(json)) > 0 && strstr(json, "\"frameSequence\":1"));
    gua_destroy_context(ctx);
    return 0;
}
