add_library(gua-testing INTERFACE)
add_library(gua::testing ALIAS gua-testing)

target_include_directories(gua-testing
    INTERFACE
        include
)

if(GUA_DESKTOP_NATIVE AND NOT EMSCRIPTEN AND GUA_DISTRIBUTION_FLAVOR STREQUAL "development")
    option(GUA_BUILD_TESTING_SDK "Build the separate desktop Testing C ABI and SDK." ON)
    set(gua_build_testing ${GUA_BUILD_TESTING_SDK})
else()
    # Ignore a stale cache entry when switching to a game distribution build.
    set(gua_build_testing OFF)
endif()

if(gua_build_testing)
    add_library(gua-testing-native SHARED
        src/testing.cpp
        src/locator.cpp
        src/client.cpp
        src/stream.cpp
        src/snapshot.cpp
        src/visual.cpp
        src/redaction.cpp
        src/trace.cpp
        src/recording.cpp
        src/diagnostics.cpp
        src/timed.cpp
        src/replay.cpp
    )
    option(GUA_TESTING_PNG "Include PNG decoding and diff encoding in the Testing SDK." OFF)
    if(GUA_TESTING_PNG)
        include(FetchContent)
        if(POLICY CMP0135)
            cmake_policy(SET CMP0135 NEW)
        endif()
        FetchContent_Declare(gua_lodepng
            URL https://codeload.github.com/lvandeve/lodepng/tar.gz/95678a980e3f3d5633fa4a58a8d3e7b3854d64ee
            URL_HASH SHA256=3a02f2598876d9e668f3db08dd053eb7f98a1811d72fb9aac39537079d423d33)
        FetchContent_MakeAvailable(gua_lodepng)
        target_sources(gua-testing-native PRIVATE "${gua_lodepng_SOURCE_DIR}/lodepng.cpp")
        target_include_directories(gua-testing-native PRIVATE "${gua_lodepng_SOURCE_DIR}")
        target_compile_definitions(gua-testing-native PRIVATE
            GUA_TESTING_PNG LODEPNG_NO_COMPILE_DISK LODEPNG_NO_COMPILE_ANCILLARY_CHUNKS)
        install(FILES "${gua_lodepng_SOURCE_DIR}/LICENSE" DESTINATION licenses RENAME LodePNG.txt COMPONENT Testing)
    endif()
    target_compile_definitions(gua-testing-native PRIVATE GUA_TESTING_BUILD)
    target_compile_features(gua-testing-native PUBLIC cxx_std_20)
    target_compile_options(gua-testing-native PRIVATE
        $<$<CXX_COMPILER_ID:MSVC>:/W4;/permissive-;/utf-8;/EHsc>
        $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-Wall;-Wextra;-Wpedantic>)
    target_include_directories(gua-testing-native PUBLIC
        $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>
        $<INSTALL_INTERFACE:include>)
    find_package(Threads REQUIRED)
    target_link_libraries(gua-testing-native PUBLIC gua::shared PRIVATE Threads::Threads)
    if(GUA_BUILD_WS_BRIDGE)
        target_sources(gua-testing-native PRIVATE src/loopback.cpp)
        if(WIN32)
            target_link_libraries(gua-testing-native PRIVATE ws2_32)
        endif()
    endif()
    target_link_libraries(gua-testing INTERFACE gua-testing-native)
    set_target_properties(gua-testing-native PROPERTIES
        OUTPUT_NAME gua_testing EXPORT_NAME testing
        CXX_VISIBILITY_PRESET hidden VISIBILITY_INLINES_HIDDEN YES
        LIBRARY_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/native/gua-core"
        RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/native/gua-core")
    if(APPLE)
        set_target_properties(gua-testing-native PROPERTIES INSTALL_RPATH "@loader_path")
    elseif(UNIX)
        set_target_properties(gua-testing-native PROPERTIES INSTALL_RPATH "$ORIGIN")
    endif()
    set_target_properties(gua PROPERTIES EXPORT_NAME core)
    install(TARGETS gua gua-testing-native EXPORT GuaTestingTargets
        RUNTIME DESTINATION bin COMPONENT Testing
        LIBRARY DESTINATION lib COMPONENT Testing
        ARCHIVE DESTINATION lib COMPONENT Testing)
    install(DIRECTORY include/ ../gua-core/include/ DESTINATION include COMPONENT Testing)
    install(DIRECTORY "${PROJECT_SOURCE_DIR}/protocol/schema/" DESTINATION schema COMPONENT Testing
        FILES_MATCHING PATTERN "*.schema.json" PATTERN "*.mjs")
    install(EXPORT GuaTestingTargets FILE GuaTestingConfig.cmake NAMESPACE gua::
        DESTINATION lib/cmake/GuaTesting COMPONENT Testing)
    install(FILES "${PROJECT_SOURCE_DIR}/LICENSE" "${PROJECT_SOURCE_DIR}/protocol/specs/testing-abi-v1.md"
        DESTINATION . COMPONENT Testing)
else()
    target_link_libraries(gua-testing INTERFACE gua::core)
endif()

if(BUILD_TESTING)
    add_executable(gua-core-selector-tests ../gua-core/tests/selector_tests.cpp)
    target_link_libraries(gua-core-selector-tests PRIVATE gua-testing)
    target_compile_features(gua-core-selector-tests PRIVATE cxx_std_20)
    target_compile_options(gua-core-selector-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-core-selector-tests COMMAND gua-core-selector-tests)
    if(TARGET gua-testing-native)
        function(gua_testing_test name source)
            add_executable(${name} ${source})
            target_link_libraries(${name} PRIVATE gua-testing)
            target_compile_options(${name} PRIVATE
                $<$<C_COMPILER_ID:MSVC>:/UNDEBUG;/utf-8>
                $<$<AND:$<COMPILE_LANGUAGE:CXX>,$<CXX_COMPILER_ID:MSVC>>:/EHsc>
                $<$<NOT:$<C_COMPILER_ID:MSVC>>:-UNDEBUG>)
            add_test(NAME ${name} COMMAND ${name})
            set_tests_properties(${name} PROPERTIES TIMEOUT 20)
        endfunction()
        gua_testing_test(gua-testing-abi tests/abi.c)
        gua_testing_test(gua-testing-client tests/client_tests.cpp)
        gua_testing_test(gua-testing-artifacts tests/artifacts.cpp)
        gua_testing_test(gua-testing-trace tests/trace_tests.cpp)
        gua_testing_test(gua-testing-replay tests/replay_tests.cpp)
        target_compile_definitions(gua-testing-replay PRIVATE
            GUA_FIXTURE="${PROJECT_SOURCE_DIR}/protocol/fixtures/testing-v1.json")
        target_compile_definitions(gua-testing-artifacts PRIVATE
            GUA_FIXTURE="${PROJECT_SOURCE_DIR}/protocol/fixtures/testing-v1.json"
            $<$<BOOL:${GUA_TESTING_PNG}>:GUA_TESTING_PNG>)
        if(GUA_BUILD_WS_BRIDGE)
            add_executable(gua-testing-host tests/testing_host.cpp)
            target_link_libraries(gua-testing-host PRIVATE gua-runtime)
            add_executable(gua-testing-consumer ../../tests/testing-consumer/consumer.cpp)
            target_link_libraries(gua-testing-consumer PRIVATE gua-testing)
            find_package(Python3 QUIET COMPONENTS Interpreter)
            if(Python3_Interpreter_FOUND)
                add_test(NAME gua-testing-remote COMMAND "${Python3_EXECUTABLE}" -B
                    "${CMAKE_CURRENT_SOURCE_DIR}/tests/remote.py"
                    --composite-ui --host "$<TARGET_FILE:gua-testing-host>" "$<TARGET_FILE:gua-testing-consumer>")
                set_tests_properties(gua-testing-remote PROPERTIES TIMEOUT 120)
            endif()
        endif()
        if(WIN32)
            get_property(testing_tests DIRECTORY PROPERTY TESTS)
            if(CMAKE_VERSION VERSION_GREATER_EQUAL "3.22")
                set_tests_properties(${testing_tests} PROPERTIES ENVIRONMENT_MODIFICATION
                    "PATH=path_list_prepend:$<TARGET_FILE_DIR:gua>;PATH=path_list_prepend:$<TARGET_FILE_DIR:gua-runtime>")
            else()
                string(REPLACE ";" "\\;" testing_path "$ENV{PATH}")
                set_tests_properties(${testing_tests} PROPERTIES ENVIRONMENT
                    "PATH=$<TARGET_FILE_DIR:gua>\\;$<TARGET_FILE_DIR:gua-runtime>\\;${testing_path}")
            endif()
        endif()
    endif()
endif()
