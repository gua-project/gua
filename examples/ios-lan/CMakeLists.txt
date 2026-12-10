add_executable(gua-ios-lan MACOSX_BUNDLE main.mm)
target_compile_options(gua-ios-lan PRIVATE -fobjc-arc)
target_link_libraries(gua-ios-lan PRIVATE gua::runtime "-framework UIKit" "-framework QuartzCore" "-framework Foundation")
set_target_properties(gua-ios-lan PROPERTIES
    OBJCXX_STANDARD 20
    OBJCXX_STANDARD_REQUIRED YES
    MACOSX_BUNDLE_INFO_PLIST "${CMAKE_CURRENT_SOURCE_DIR}/Info.plist.in"
    XCODE_ATTRIBUTE_PRODUCT_BUNDLE_IDENTIFIER "org.gua-project.lan-development"
    XCODE_ATTRIBUTE_TARGETED_DEVICE_FAMILY "1,2")
