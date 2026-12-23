add_library(gua-core
    src/gua.cpp
    src/value.cpp
    src/semantic_lint.cpp
    src/spatial.cpp
)

add_library(gua::core ALIAS gua-core)

add_library(gua SHARED
    src/gua.cpp
    src/value.cpp
    src/semantic_lint.cpp
    src/spatial.cpp
)

add_library(gua::shared ALIAS gua)

target_include_directories(gua-core
    PUBLIC
        include
)

target_include_directories(gua
    PUBLIC
        $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>
        $<INSTALL_INTERFACE:include>
)

target_compile_features(gua-core PUBLIC cxx_std_20)
target_compile_features(gua PUBLIC cxx_std_20)

# gua-core is linked into the shared gua-runtime library on desktop platforms.
set_target_properties(gua-core PROPERTIES POSITION_INDEPENDENT_CODE ON)

set_target_properties(gua
    PROPERTIES
        OUTPUT_NAME "gua"
        WINDOWS_EXPORT_ALL_SYMBOLS ON
)

if(APPLE)
    set_target_properties(gua PROPERTIES BUILD_RPATH "@loader_path" INSTALL_RPATH "@loader_path")
elseif(UNIX)
    set_target_properties(gua PROPERTIES BUILD_RPATH "$ORIGIN" INSTALL_RPATH "$ORIGIN")
endif()

if(MSVC)
    target_compile_options(gua-core
        PRIVATE
            /W4
            /permissive-
            /Zc:__cplusplus
            /utf-8
            /EHsc
    )
    target_compile_options(gua
        PRIVATE
            /W4
            /permissive-
            /Zc:__cplusplus
            /utf-8
            /EHsc
    )
else()
    target_compile_options(gua-core
        PRIVATE
            -Wall
            -Wextra
            -Wpedantic
    )
    target_compile_options(gua
        PRIVATE
            -Wall
            -Wextra
            -Wpedantic
    )
endif()

if(BUILD_TESTING)
    add_executable(gua-composite-ui-tests tests/composite_ui_tests.cpp)
    target_link_libraries(gua-composite-ui-tests PRIVATE gua-core)
    target_compile_definitions(gua-composite-ui-tests PRIVATE GUA_TEST_PLAYER_ONLY=${GUA_COMPILED_PLAYER_ONLY})
    target_compile_options(gua-composite-ui-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-composite-ui-tests COMMAND gua-composite-ui-tests)
    add_executable(gua-composite-ui-c-tests tests/composite_ui_c_tests.c)
    target_link_libraries(gua-composite-ui-c-tests PRIVATE gua)
    target_compile_options(gua-composite-ui-c-tests PRIVATE $<$<C_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<C_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-composite-ui-c-tests COMMAND gua-composite-ui-c-tests)
    add_executable(gua-guarded-dispatch-tests tests/guarded_dispatch_tests.cpp)
    target_link_libraries(gua-guarded-dispatch-tests PRIVATE gua-core)
    target_compile_options(gua-guarded-dispatch-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-guarded-dispatch-tests COMMAND gua-guarded-dispatch-tests)
    add_executable(gua-spatial-host-tests tests/spatial_host_tests.cpp)
    target_link_libraries(gua-spatial-host-tests PRIVATE gua-core)
    target_compile_definitions(gua-spatial-host-tests PRIVATE GUA_SPATIAL_HOST_FIXTURE="${PROJECT_SOURCE_DIR}/protocol/fixtures/spatial-host-r1.json")
    target_compile_options(gua-spatial-host-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<CXX_COMPILER_ID:MSVC>:/EHsc> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-spatial-host-tests COMMAND gua-spatial-host-tests)
    add_executable(gua-spatial-host-c-tests tests/spatial_host_c_tests.c)
    target_link_libraries(gua-spatial-host-c-tests PRIVATE gua)
    target_compile_options(gua-spatial-host-c-tests PRIVATE $<$<C_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<C_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-spatial-host-c-tests COMMAND gua-spatial-host-c-tests)
    add_executable(gua-spatial-tests tests/spatial_tests.cpp)
    target_link_libraries(gua-spatial-tests PRIVATE gua-core)
    target_compile_definitions(gua-spatial-tests PRIVATE GUA_SPATIAL_FIXTURE="${PROJECT_SOURCE_DIR}/protocol/fixtures/spatial-r1.json")
    target_compile_options(gua-spatial-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<CXX_COMPILER_ID:MSVC>:/EHsc> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-spatial-tests COMMAND gua-spatial-tests)
    add_executable(gua-spatial-c-tests tests/spatial_c_tests.c)
    target_link_libraries(gua-spatial-c-tests PRIVATE gua)
    target_compile_options(gua-spatial-c-tests PRIVATE $<$<C_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<C_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-spatial-c-tests COMMAND gua-spatial-c-tests)
    add_executable(gua-input-metadata-tests tests/input_metadata_tests.cpp)
    target_link_libraries(gua-input-metadata-tests PRIVATE gua-core)
    target_compile_options(gua-input-metadata-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<CXX_COMPILER_ID:MSVC>:/utf-8> $<$<CXX_COMPILER_ID:MSVC>:/EHsc> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-input-metadata-tests COMMAND gua-input-metadata-tests)
    add_executable(gua-semantic-lint-tests tests/semantic_lint_tests.cpp)
    target_link_libraries(gua-semantic-lint-tests PRIVATE gua-core)
    target_compile_definitions(gua-semantic-lint-tests PRIVATE GUA_LINT_FIXTURE="${PROJECT_SOURCE_DIR}/protocol/fixtures/semantic-lint-v1.json")
    target_compile_options(gua-semantic-lint-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-semantic-lint-tests COMMAND gua-semantic-lint-tests)
    add_executable(gua-semantic-lint-c-tests tests/semantic_lint_c_tests.c)
    target_link_libraries(gua-semantic-lint-c-tests PRIVATE gua)
    target_compile_options(gua-semantic-lint-c-tests PRIVATE $<$<C_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<C_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-semantic-lint-c-tests COMMAND gua-semantic-lint-c-tests)
    add_executable(gua-value-c-tests tests/value_c_tests.c)
    target_link_libraries(gua-value-c-tests PRIVATE gua)
    target_compile_options(gua-value-c-tests PRIVATE $<$<C_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<C_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-value-c-tests COMMAND gua-value-c-tests)
    add_executable(gua-value-tests tests/value_tests.cpp)
    target_link_libraries(gua-value-tests PRIVATE gua-core)
    target_compile_definitions(gua-value-tests PRIVATE GUA_VALUE_FIXTURE="${PROJECT_SOURCE_DIR}/protocol/fixtures/value-v1.json")
    target_compile_options(gua-value-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<CXX_COMPILER_ID:MSVC>:/utf-8> $<$<CXX_COMPILER_ID:MSVC>:/EHsc> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-value-tests COMMAND gua-value-tests)
    add_executable(gua-core-state-tests tests/state_model_tests.cpp)
    target_link_libraries(gua-core-state-tests PRIVATE gua-core)
    target_compile_features(gua-core-state-tests PRIVATE cxx_std_20)
    target_compile_options(gua-core-state-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-core-state-tests COMMAND gua-core-state-tests)

endif()

if(BUILD_TESTING)
    add_executable(gua-observe-tests tests/observe_tests.cpp)
    target_link_libraries(gua-observe-tests PRIVATE gua-core)
    target_compile_definitions(gua-observe-tests PRIVATE GUA_OBSERVE_FIXTURE="${PROJECT_SOURCE_DIR}/protocol/fixtures/observe-v1.json")
    target_compile_options(gua-observe-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<CXX_COMPILER_ID:MSVC>:/EHsc> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-observe-tests COMMAND gua-observe-tests)
    add_executable(gua-observe-c-tests tests/observe_c_tests.c)
    target_link_libraries(gua-observe-c-tests PRIVATE gua)
    target_compile_options(gua-observe-c-tests PRIVATE $<$<C_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<C_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-observe-c-tests COMMAND gua-observe-c-tests)
endif()
