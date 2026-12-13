#include <gua/testing.h>
#include <stdlib.h>

uint32_t gua_testing_abi_version(void) { return 2; }
gua_testing_cancel_t* gua_testing_cancel_create(void) { abort(); }
void gua_testing_cancel_destroy(gua_testing_cancel_t* token) { (void)token; abort(); }
