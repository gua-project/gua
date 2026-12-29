#pragma once
#include <stdint.h>

// Buffers belong to Swift for the duration of the call only.
__attribute__((import_module("gua"), import_name("publish")))
int32_t gua_web_publish(const void *bytes, int32_t length);

__attribute__((import_module("gua"), import_name("clickTarget")))
int32_t gua_web_click_target(void *bytes, int32_t capacity);
