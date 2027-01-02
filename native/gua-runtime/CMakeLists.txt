if(EMSCRIPTEN OR GUA_IOS_STATIC_APP)
    set(GUA_RUNTIME_LIBRARY_TYPE STATIC)
else()
    set(GUA_RUNTIME_LIBRARY_TYPE SHARED)
endif()

add_library(gua-runtime ${GUA_RUNTIME_LIBRARY_TYPE}
    src/runtime.cpp
)

add_library(gua::runtime ALIAS gua-runtime)

if(EMSCRIPTEN)
    add_executable(gua-web-build-info tests/build_info_probe.cpp)
    target_link_libraries(gua-web-build-info PRIVATE gua::runtime)
    target_link_options(gua-web-build-info PRIVATE "-sENVIRONMENT=node" "-sWASM_ASYNC_COMPILATION=0")
    add_executable(gua-web-variant-tests tests/build_variant_tests.cpp)
    target_link_libraries(gua-web-variant-tests PRIVATE gua::runtime)
    target_compile_options(gua-web-variant-tests PRIVATE -UNDEBUG)
    target_link_options(gua-web-variant-tests PRIVATE "-sENVIRONMENT=node" "-sWASM_ASYNC_COMPILATION=0")
endif()

if(GUA_BUILD_IOS_POLICY_TEST)
    add_executable(gua-ios-policy MACOSX_BUNDLE tests/build_variant_tests.cpp)
    target_link_libraries(gua-ios-policy PRIVATE gua::runtime)
    target_compile_options(gua-ios-policy PRIVATE -UNDEBUG)
    set_target_properties(gua-ios-policy PROPERTIES
        XCODE_ATTRIBUTE_PRODUCT_BUNDLE_IDENTIFIER "org.gua-project.policy-test"
        MACOSX_BUNDLE_GUI_IDENTIFIER "org.gua-project.policy-test"
        MACOSX_BUNDLE_BUNDLE_VERSION "1"
        MACOSX_BUNDLE_SHORT_VERSION_STRING "1.0")
endif()

if(GUA_DESKTOP_NATIVE AND GUA_BUILD_GODOT)
    # A distributed Godot addon contains per-platform Debug and Release
    # GDExtensions side by side. Embed the runtime so each library is
    # self-contained and does not depend on a configuration-ambiguous shared
    # runtime beside the addon binaries.
    add_library(gua-runtime-godot STATIC
        src/runtime.cpp
    )
    add_library(gua::runtime-godot ALIAS gua-runtime-godot)
    set_target_properties(gua-runtime-godot PROPERTIES POSITION_INDEPENDENT_CODE ON)
endif()

target_include_directories(gua-runtime
    PUBLIC
        include
)

target_link_libraries(gua-runtime
    PUBLIC
        gua::core
)

if(TARGET gua-ws-bridge)
    target_link_libraries(gua-runtime PUBLIC gua::ws-bridge)
    target_compile_definitions(gua-runtime PRIVATE GUA_RUNTIME_WITH_WS=1)
else()
    target_compile_definitions(gua-runtime PRIVATE GUA_RUNTIME_WITH_WS=0)
endif()

target_compile_features(gua-runtime PUBLIC cxx_std_20)

if(TARGET gua-runtime-godot)
    target_include_directories(gua-runtime-godot PUBLIC include)
    target_link_libraries(gua-runtime-godot PUBLIC gua::core)
    if(TARGET gua-ws-bridge)
        target_link_libraries(gua-runtime-godot PUBLIC gua::ws-bridge)
        target_compile_definitions(gua-runtime-godot PRIVATE GUA_RUNTIME_WITH_WS=1)
    else()
        target_compile_definitions(gua-runtime-godot PRIVATE GUA_RUNTIME_WITH_WS=0)
    endif()
    target_compile_features(gua-runtime-godot PUBLIC cxx_std_20)
endif()

set_target_properties(gua-runtime
    PROPERTIES
        OUTPUT_NAME "gua_runtime"
        WINDOWS_EXPORT_ALL_SYMBOLS ON
)

if(APPLE)
    set_target_properties(gua-runtime PROPERTIES BUILD_RPATH "@loader_path" INSTALL_RPATH "@loader_path")
elseif(UNIX AND NOT EMSCRIPTEN)
    set_target_properties(gua-runtime PROPERTIES BUILD_RPATH "$ORIGIN" INSTALL_RPATH "$ORIGIN")
endif()

if(EMSCRIPTEN)
    # Godot loads the Web GDExtension as a side module. Every static archive
    # linked into that module must use relocatable WebAssembly code.
    set_target_properties(gua-runtime PROPERTIES POSITION_INDEPENDENT_CODE ON)
endif()

if(MSVC)
    target_compile_options(gua-runtime
        PRIVATE
            /W4
            /permissive-
            /Zc:__cplusplus
            /utf-8
    )
    if(TARGET gua-runtime-godot)
        target_compile_options(gua-runtime-godot
            PRIVATE
                /W4
                /permissive-
                /Zc:__cplusplus
                /utf-8
        )
    endif()
else()
    target_compile_options(gua-runtime
        PRIVATE
            -Wall
            -Wextra
            -Wpedantic
    )
    if(TARGET gua-runtime-godot)
        target_compile_options(gua-runtime-godot PRIVATE -Wall -Wextra -Wpedantic)
    endif()
endif()

if(BUILD_TESTING)
    add_executable(gua-runtime-game-time-tests tests/game_time_tests.cpp)
    target_link_libraries(gua-runtime-game-time-tests PRIVATE gua-runtime)
    target_compile_definitions(gua-runtime-game-time-tests PRIVATE GUA_TEST_FLAVOR="${GUA_DISTRIBUTION_FLAVOR}")
    target_compile_options(gua-runtime-game-time-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-runtime-game-time-tests COMMAND gua-runtime-game-time-tests)
    if(GUA_DESKTOP_NATIVE AND TARGET gua-ws-bridge AND GUA_DISTRIBUTION_FLAVOR MATCHES "^(development|qa)$")
        find_package(Python3 QUIET COMPONENTS Interpreter)
        if(Python3_Interpreter_FOUND)
            add_test(NAME gua-runtime-local-playtest
                COMMAND "${Python3_EXECUTABLE}" -B "${CMAKE_CURRENT_SOURCE_DIR}/tests/local_playtest.py"
                        "$<TARGET_FILE:gua-runtime>")
            add_test(NAME gua-runtime-network-playtest
                COMMAND "${Python3_EXECUTABLE}" -B "${CMAKE_CURRENT_SOURCE_DIR}/tests/local_playtest.py"
                        "$<TARGET_FILE:gua-runtime>" network)
            set_tests_properties(gua-runtime-local-playtest gua-runtime-network-playtest PROPERTIES TIMEOUT 20)
            if(GUA_ENABLE_BRIDGE_TLS AND GUA_TEST_OPENSSL)
                add_test(NAME gua-runtime-network-playtest-tls
                    COMMAND "${Python3_EXECUTABLE}" -B "${CMAKE_CURRENT_SOURCE_DIR}/tests/local_playtest.py"
                            "$<TARGET_FILE:gua-runtime>" tls "${GUA_TEST_OPENSSL}")
                set_tests_properties(gua-runtime-network-playtest-tls PROPERTIES TIMEOUT 30)
            endif()
        endif()
    endif()
    add_executable(gua-build-variant-tests tests/build_variant_tests.cpp)
    target_link_libraries(gua-build-variant-tests PRIVATE gua-runtime)
    target_compile_options(gua-build-variant-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    set(GUA_TEST_REMOTE off)
    if(GUA_ENABLE_REMOTE_AUTOMATION)
        set(GUA_TEST_REMOTE on)
    endif()
    add_test(NAME gua-build-variant-tests COMMAND gua-build-variant-tests ${GUA_DISTRIBUTION_FLAVOR} ${GUA_TEST_REMOTE} ${GUA_REMOTE_CEILING})
    set_tests_properties(gua-build-variant-tests PROPERTIES TIMEOUT 20 RUN_SERIAL TRUE)
    add_executable(gua-runtime-guarded-profile-tests tests/guarded_profile_tests.cpp)
    target_link_libraries(gua-runtime-guarded-profile-tests PRIVATE gua-runtime)
    target_compile_definitions(gua-runtime-guarded-profile-tests PRIVATE GUA_TEST_PLAYER_ONLY=${GUA_COMPILED_PLAYER_ONLY})
    target_compile_options(gua-runtime-guarded-profile-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-runtime-guarded-profile-tests COMMAND gua-runtime-guarded-profile-tests)
    add_executable(gua-runtime-spatial-tests tests/spatial_client_tests.cpp)
    target_link_libraries(gua-runtime-spatial-tests PRIVATE gua-runtime)
    target_compile_features(gua-runtime-spatial-tests PRIVATE cxx_std_20)
    target_compile_definitions(gua-runtime-spatial-tests PRIVATE GUA_SPATIAL_HOST_FIXTURE="${CMAKE_SOURCE_DIR}/protocol/fixtures/spatial-host-r1.json")
    target_compile_options(gua-runtime-spatial-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<CXX_COMPILER_ID:MSVC>:/EHsc> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-runtime-spatial-tests COMMAND gua-runtime-spatial-tests)
    add_executable(gua-runtime-screenshot-tests tests/screenshot_request_tests.cpp)
    target_link_libraries(gua-runtime-screenshot-tests PRIVATE gua-runtime)
    target_compile_features(gua-runtime-screenshot-tests PRIVATE cxx_std_20)
    target_compile_options(gua-runtime-screenshot-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-runtime-screenshot-tests COMMAND gua-runtime-screenshot-tests)
endif()

if(WIN32)
    add_custom_command(TARGET gua-runtime POST_BUILD
        COMMAND ${CMAKE_COMMAND} -E make_directory
            "${GUA_DOTNET_ADDON_DIRECTORY}/bin"
        COMMAND ${CMAKE_COMMAND} -E copy_if_different
            "$<TARGET_FILE:gua-runtime>"
            "${GUA_DOTNET_ADDON_DIRECTORY}/bin/$<TARGET_FILE_NAME:gua-runtime>"
    )
endif()
