// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "Beacon",
    platforms: [.macOS("13.3"), .iOS("16.3")],
    dependencies: [.package(path: "../Gua")],
    targets: [
        .executableTarget(name: "Beacon", dependencies: ["Gua"], linkerSettings: [
            .unsafeFlags(["-Xclang-linker", "-mexec-model=reactor", "-Xlinker", "--strip-all",
                          "-Xlinker", "--export=gua_frame", "-Xlinker", "--export=gua_click",
                          "-Xlinker", "--export=advance", "-Xlinker", "--export=reset"],
                         .when(platforms: [.wasi])),
        ]),
    ]
)
