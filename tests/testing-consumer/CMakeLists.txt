cmake_minimum_required(VERSION 3.20)
project(GuaTestingConsumer LANGUAGES C CXX)
find_package(GuaTesting CONFIG REQUIRED)
add_executable(testing-consumer consumer.cpp)
target_link_libraries(testing-consumer PRIVATE gua::testing)
target_compile_options(testing-consumer PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/EHsc;/utf-8>)

# A separate process loads a deliberately incompatible library from this directory.
add_library(incompatible SHARED incompatible.c)
target_compile_definitions(incompatible PRIVATE GUA_TESTING_BUILD)
target_include_directories(incompatible PUBLIC $<TARGET_PROPERTY:gua::testing,INTERFACE_INCLUDE_DIRECTORIES>)
set_target_properties(incompatible PROPERTIES OUTPUT_NAME gua_testing
    LIBRARY_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/wrong"
    RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/wrong")
add_executable(version-check incompatible.cpp)
target_compile_features(version-check PRIVATE cxx_std_20)
target_compile_options(version-check PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/EHsc;/utf-8>)
target_link_libraries(version-check PRIVATE incompatible)
set_target_properties(version-check PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/wrong")
