add_library(gua-ws-bridge
    src/ws_bridge.cpp
)

option(GUA_ENABLE_BRIDGE_TLS "Enable optional TLS on development and QA Network listeners" OFF)
if(GUA_ENABLE_BRIDGE_TLS)
    find_package(OpenSSL 3 REQUIRED)
    find_path(GUA_ASIO_INCLUDE_DIR asio/ssl.hpp REQUIRED)
    target_sources(gua-ws-bridge PRIVATE src/tls_transport.cpp)
    target_include_directories(gua-ws-bridge SYSTEM PRIVATE "${GUA_ASIO_INCLUDE_DIR}")
    target_link_libraries(gua-ws-bridge PRIVATE OpenSSL::SSL OpenSSL::Crypto)
    target_compile_definitions(gua-ws-bridge PRIVATE GUA_BRIDGE_TLS=1 ASIO_STANDALONE)
endif()

if(WIN32)
    target_sources(gua-ws-bridge PRIVATE src/socket_win32.cpp)
else()
    target_sources(gua-ws-bridge PRIVATE src/socket_posix.cpp)
endif()

if(BUILD_TESTING)
    add_executable(gua-ws-bridge-tests tests/bridge_lifetime_tests.cpp)
    target_link_libraries(gua-ws-bridge-tests PRIVATE gua-ws-bridge)
    target_compile_features(gua-ws-bridge-tests PRIVATE cxx_std_20)
    target_compile_options(gua-ws-bridge-tests PRIVATE $<$<CXX_COMPILER_ID:MSVC>:/UNDEBUG> $<$<NOT:$<CXX_COMPILER_ID:MSVC>>:-UNDEBUG>)
    add_test(NAME gua-ws-bridge-tests COMMAND gua-ws-bridge-tests)
    set_tests_properties(gua-ws-bridge-tests PROPERTIES TIMEOUT 10)
    if(NOT GUA_ENABLE_BRIDGE_TLS AND GUA_DISTRIBUTION_FLAVOR MATCHES "^(development|qa)$")
        add_test(NAME gua-ws-tls-disabled COMMAND gua-ws-bridge-tests --check-tls-disabled)
    endif()
    find_package(Python3 QUIET COMPONENTS Interpreter)
    if(Python3_Interpreter_FOUND)
        add_test(NAME gua-ws-game-time-rejection
            COMMAND "${Python3_EXECUTABLE}" -B "${CMAKE_CURRENT_SOURCE_DIR}/tests/game_time_rejection.py"
                    "$<TARGET_FILE:gua-ws-bridge-tests>" "${GUA_DISTRIBUTION_FLAVOR}")
        set_tests_properties(gua-ws-game-time-rejection PROPERTIES TIMEOUT 15)
        add_test(NAME gua-ws-connection-limit
            COMMAND "${Python3_EXECUTABLE}" "${CMAKE_CURRENT_SOURCE_DIR}/tests/connection_limit.py"
                    "$<TARGET_FILE:gua-ws-bridge-tests>")
        add_test(NAME gua-ws-upgrade-deadline
            COMMAND "${Python3_EXECUTABLE}" "${CMAKE_CURRENT_SOURCE_DIR}/tests/connection_limit.py"
                    "$<TARGET_FILE:gua-ws-bridge-tests>" deadline)
        set_tests_properties(gua-ws-connection-limit gua-ws-upgrade-deadline PROPERTIES TIMEOUT 30)
        if(GUA_DISTRIBUTION_FLAVOR MATCHES "^(development|qa)$")
            if(GUA_ENABLE_BRIDGE_TLS)
                find_program(GUA_TEST_OPENSSL openssl)
                find_program(GUA_TEST_BUN bun)
                if(GUA_TEST_OPENSSL AND GUA_TEST_BUN)
                    add_test(NAME gua-ws-native-tls
                        COMMAND "${Python3_EXECUTABLE}" -B "${CMAKE_CURRENT_SOURCE_DIR}/tests/native_tls.py"
                                "$<TARGET_FILE:gua-ws-bridge-tests>" "${GUA_TEST_OPENSSL}" "${GUA_TEST_BUN}"
                                "${CMAKE_SOURCE_DIR}/packages/mcp/src/cli.ts")
                    set_tests_properties(gua-ws-native-tls PROPERTIES TIMEOUT 45)
                endif()
            endif()
            add_test(NAME gua-ws-authentication
                COMMAND "${Python3_EXECUTABLE}" -B "${CMAKE_CURRENT_SOURCE_DIR}/tests/authentication.py"
                        "$<TARGET_FILE:gua-ws-bridge-tests>")
            add_test(NAME gua-ws-message-limit
                COMMAND "${Python3_EXECUTABLE}" -B "${CMAKE_CURRENT_SOURCE_DIR}/tests/authentication.py"
                        "$<TARGET_FILE:gua-ws-bridge-tests>" limits)
            set_tests_properties(gua-ws-authentication gua-ws-message-limit PROPERTIES TIMEOUT 30)
        endif()
    endif()
    if(NOT GUA_DISTRIBUTION_FLAVOR MATCHES "^(development|qa)$")
        add_test(NAME gua-ws-network-build-policy COMMAND gua-ws-bridge-tests --check-network-disabled)
    endif()
endif()

add_library(gua::ws-bridge ALIAS gua-ws-bridge)

find_package(Threads REQUIRED)

target_include_directories(gua-ws-bridge
    PUBLIC
        include
)

target_link_libraries(gua-ws-bridge PUBLIC gua::core PRIVATE Threads::Threads)

if(WIN32)
    target_link_libraries(gua-ws-bridge PRIVATE ws2_32)
endif()

target_compile_features(gua-ws-bridge PUBLIC cxx_std_20)
set_target_properties(gua-ws-bridge PROPERTIES POSITION_INDEPENDENT_CODE ON)

if(MSVC)
    target_compile_options(gua-ws-bridge
        PRIVATE
            /W4
            /permissive-
            /Zc:__cplusplus
            /utf-8
    )
else()
    target_compile_options(gua-ws-bridge
        PRIVATE
            -Wall
            -Wextra
            -Wpedantic
    )
endif()
