#if !os(WASI)
import Foundation
import Gua

extension Game {
    @MainActor
    func publish(to runtime: GuaRuntime) throws {
        try runtime.publishUI("flight", nodes: nodes)
        try runtime.publishWorld("orbit", objects: objects)
    }
}

// The same package-only scenario runs on macOS, iOS Simulator and Linux.
@MainActor
func runGame() throws {
    let runtime = try GuaRuntime()
    var game = Game()
    try game.publish(to: runtime)
    let buttons = try runtime.findNodes(role: "button", text: "進む", enabled: true)
    let ships = try runtime.findWorldObjects(kind: "ship", tag: "blue")
    precondition(buttons.map(\.id) == ["advance"] && ships.map(\.id) == ["ship"])
    precondition(ships[0].position.x == 0)
    let click = try runtime.click(buttons[0].id)
    let before = try runtime.poll(click)
    precondition(before == nil)
    try runtime.pump { game.apply($0.nodeId) }
    guard let result = try runtime.poll(click), result.succeeded,
          result.requestId == click.requestId, result.nodeId == buttons[0].id,
          result.frameSequence == 1, result.errorCode == 0 else { throw GuaError.completion }
    try game.publish(to: runtime)
    let ui = try runtime.uiTree()
    let moved = try runtime.findWorldObjects(id: "ship")
    precondition(ui.frameSequence > result.frameSequence && ui.revision > result.revision)
    precondition(ui.nodes.filter { $0.id == "progress" }.map(\.text) == ["1 / 3"])
    precondition(moved.count == 1 && moved[0].position.x == 40 && moved[0].state["step"] == .number(1))
    try runtime.close()
    print("Native Swift passed: click \(result.requestId), frame \(ui.frameSequence), ship \(moved[0].position.x)")
}

#if !canImport(SwiftUI)
@main
struct Beacon {
    @MainActor
    static func main() throws {
        try runGame()
        #if GUA_VERIFY
        try verifyNative(mode: CommandLine.arguments[1], commit: CommandLine.arguments[2])
        #endif
    }
}
#endif
#endif
