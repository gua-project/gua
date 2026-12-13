#include "gua/testing.h"
#include <assert.h>
#include <string.h>

int main(void)
{
    assert(gua_testing_abi_version() == GUA_TESTING_ABI_V1);
    char core[4096], testing[4096];
    int required = gua_testing_copy_build_info_json(NULL, 0);
    assert(required > 1 && required < (int)sizeof testing);
    assert(gua_copy_build_info_json(core, sizeof core) == required);
    assert(gua_testing_copy_build_info_json(testing, sizeof testing) == required);
    assert(!strcmp(core, testing));
    assert(!gua_testing_local_v1(NULL));
    assert(!gua_testing_loopback_v1(0));
    assert(gua_testing_result_status(NULL) == GUA_TESTING_INTERNAL);
    gua_testing_result_destroy(NULL);
    gua_testing_cancel_destroy(NULL);
    gua_testing_client_destroy(NULL);

    gua_context_t* context = gua_create_context();
    gua_testing_client_t* client = gua_testing_local_v1(context);
    gua_testing_cancel_t* cancel = gua_testing_cancel_create();
    assert(context && client && cancel);
    gua_begin_frame(context, "before");
    gua_bounds_t rect = {0, 0, 1, 1};
    gua_register_node(context, "start", "button", "Start", rect, 1, 1);
    gua_end_frame(context);
    gua_testing_result_t* first = gua_testing_execute_v1(client, "{\"op\":\"tree\"}", NULL);
    assert(gua_testing_result_status(first) == GUA_TESTING_OK);
    const char* borrowed = gua_testing_result_json(first);
    assert(borrowed && strstr(borrowed, "before"));
    gua_testing_cancel_request(cancel);
    gua_testing_result_t* second = gua_testing_execute_v1(client,
        "{\"op\":\"act\",\"action\":\"click\",\"selector\":{\"id\":{\"value\":\"start\"}}}", cancel);
    assert(gua_testing_result_status(second) == GUA_TESTING_CANCELLED);
    assert(gua_testing_result_request_id(second) == 0);
    assert(!gua_consume_click_request(context, "start"));
    gua_testing_result_destroy(second);
    gua_testing_cancel_destroy(cancel);
    gua_testing_client_destroy(client);
    gua_destroy_context(context);
    assert(gua_testing_result_json(first) == borrowed && strstr(borrowed, "before"));
    gua_testing_result_destroy(first);

    assert(gua_testing_completion_v1(123, 1, "id", 9, 123, 1, "id", 9, 1, 0) == GUA_TESTING_OK);
    assert(gua_testing_completion_v1(123, 1, "id", 9, 123, 1, "id", 9, 0, -4) == GUA_TESTING_FAILED);
    assert(gua_testing_completion_v1(123, 1, "id", 9, 123, 1, "id", 8, 1, 0) == GUA_TESTING_UNCONFIRMED);
    assert(gua_testing_completion_v1(123, 1, "id", 9, 124, 1, "id", 9, 1, 0) == GUA_TESTING_UNCONFIRMED);
    assert(gua_testing_completion_v1(123, 1, "id", 9, 123, 1, "id", 9, 1, -1) == GUA_TESTING_UNCONFIRMED);
    return 0;
}
