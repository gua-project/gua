#include "internal.hpp"
#include "../../gua-core/src/build_info.hpp"

using namespace gua::test_detail;

extern "C" {
uint32_t gua_testing_abi_version() { return GUA_TESTING_ABI_V1; }
int gua_testing_copy_build_info_json(char* output, int capacity)
{
    return gua::build_detail::copy_build_info(output, capacity);
}
uint64_t gua_testing_result_request_id(const gua_testing_result_t* result)
{
    return result ? result->request_id : 0;
}
int32_t gua_testing_result_matched(const gua_testing_result_t* result)
{
    return result ? result->matched : -1;
}
int32_t gua_testing_result_status(const gua_testing_result_t* result)
{
    return result ? result->status : GUA_TESTING_INTERNAL;
}
const char* gua_testing_result_json(const gua_testing_result_t* result)
{
    return result ? result->json.c_str() : nullptr;
}
const uint8_t* gua_testing_result_bytes(const gua_testing_result_t* result, size_t* size)
{
    if (!size) return nullptr;
    *size = result ? result->bytes.size() : 0;
    return *size ? result->bytes.data() : nullptr;
}
void gua_testing_result_destroy(gua_testing_result_t* result) { delete result; }
gua_testing_cancel_t* gua_testing_cancel_create() { return new (std::nothrow) gua_testing_cancel; }
void gua_testing_cancel_request(gua_testing_cancel_t* cancel)
{
    if (cancel) cancel->requested.store(true);
}
void gua_testing_cancel_destroy(gua_testing_cancel_t* cancel) { delete cancel; }
}
