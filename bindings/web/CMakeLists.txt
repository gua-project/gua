# Standalone, single-threaded browser host. Do not link this binding into
# Godot side modules or Unity archives.
add_executable(gua-web-game EXCLUDE_FROM_ALL game.cpp)
target_link_libraries(gua-web-game PRIVATE gua::runtime)
set_target_properties(gua-web-game PROPERTIES SUFFIX ".mjs")
target_link_options(gua-web-game PRIVATE
    -lembind --no-entry -sMODULARIZE=1 -sEXPORT_ES6=1 -sENVIRONMENT=web
    -sDYNAMIC_EXECUTION=0 -sALLOW_MEMORY_GROWTH=1 -sFILESYSTEM=0
    -sINCOMING_MODULE_JS_API=wasmBinary,locateFile)
