#if os(WASI)
import Gua

// Each single-threaded WASI reactor owns one game. Publish only from Swift.
private nonisolated(unsafe) var game = Game()

@_cdecl("gua_frame")
public func frame() -> Int32 {
    do {
        try GuaWeb.publish(screen: "flight", nodes: game.nodes, scene: "orbit", objects: game.objects)
        return Int32(game.step)
    } catch { return -1 }
}

@_cdecl("gua_click")
public func click(_ requestId: UInt64) -> Int32 {
    guard requestId > 0, let id = GuaWeb.clickTarget() else { return 0 }
    return game.apply(id) ? 1 : 0
}

@_cdecl("advance")
public func advance() { _ = game.apply("advance") }

@_cdecl("reset")
public func reset() { _ = game.apply("reset") }
#endif
