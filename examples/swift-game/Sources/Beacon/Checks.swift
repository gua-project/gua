#if GUA_VERIFY && !os(WASI)
import Foundation
import Gua

struct Failure: Error {
    let file: String
    let line: Int
}

func check(_ passed: Bool, file: String = #fileID, line: Int = #line) throws {
    if !passed { throw Failure(file: file, line: line) }
}

@MainActor
func expect<T>(_ expected: GuaError, file: String = #fileID, line: Int = #line,
               _ operation: () throws -> T) throws {
    do { _ = try operation() }
    catch let error as GuaError where error == expected { return }
    throw Failure(file: file, line: line)
}

@MainActor
func verifyNative(mode: String, commit: String) throws {
    let player = mode == "player"
    let remote = mode != "off"
    let info = try GuaRuntime.buildInfo()
    try check(info.schemaVersion == 1 && info.configuration == "Release")
    try check(info.sourceCommit == commit && info.buildId == commit)
    try check(info.flavor == ["player": "ai-player", "testing": "qa", "off": "shipping"][mode])
    try check(info.remoteEnabled == remote && info.transports == (remote ? ["websocket"] : []))
    try check(info.remotePermissionCeiling == (player ? "player" : remote ? "debug" : "none"))
    let runtime = try GuaRuntime()
    let game = Game()
    let extra = [
        UINode("private", role: .panel, label: "Internal", exposure: .never),
        UINode("child", role: .button, label: "Child", parentId: "private"),
        UINode("locked", role: .button, label: "Locked", allowPlayerClick: false),
        UINode("hidden", role: .button, label: "Hidden", visible: false),
        UINode("disabled", role: .button, label: "Disabled", enabled: false),
    ]
    let nodes = game.nodes + extra
    let objects = game.objects + [
        WorldObject("waypoint", kind: "point", label: "Private child", position: .init(x: 4, y: 5),
                    visibleToPlayer: true, parentId: "route"),
        WorldObject("camera", kind: "camera", label: "📷", position: .init(x: 1, y: -2, z: 3),
                    visibleToPlayer: true, state: ["flag": .boolean(false), "title": .string("夜"), "value": .null]),
    ]
    try runtime.publishUI("flight", nodes: nodes)
    try runtime.publishWorld("orbit", objects: objects)
    let ui = try runtime.uiTree()
    let world = try runtime.worldTree()
    try check(ui.nodes.map(\.id) == (player ? ["advance", "progress", "locked", "disabled"] : nodes.map(\.id)))
    try check(world.objects == (player ? [objects[0], objects[3]] : objects))
    try check(runtime.findNodes(id: "child").count == (player ? 0 : 1))
    try check(runtime.findWorldObjects(id: "waypoint").count == (player ? 0 : 1))
    try check(runtime.findNodes(enabled: false).map(\.id) == ["disabled"])
    try check(runtime.findNodes(visible: false).count == (player ? 0 : 1))
    try expect(.actionRejected(-4)) { try runtime.click("disabled") }
    try expect(.actionRejected(player ? -2 : -3)) { try runtime.click("hidden") }
    try expect(.actionRejected(-2)) { try runtime.click("unknown") }
    try expect(.invalidString) { try runtime.click("advance\0suffix") }
    if player {
        try expect(.actionRejected(-2)) { try runtime.click("reset") }
        try expect(.actionRejected(-2)) { try runtime.click("child") }
        try expect(.actionRejected(-5)) { try runtime.click("locked") }
    }
    let port = UInt16.random(in: 32000...48000)
    if remote {
        try runtime.startInspector(port: port)
        try runtime.stopInspector()
    } else {
        try expect(.bridgeUnavailable) { try runtime.startInspector(port: port) }
    }

    // A conversion or native registration failure must not publish a prefix.
    try expect(.invalidUI) { try runtime.publishUI("bad", nodes: [nodes[0], nodes[0]]) }
    try expect(.invalidString) {
        try runtime.publishUI("bad", nodes: [nodes[0], UINode("x", role: .text, label: "bad\0label")])
    }
    let longest = String(repeating: "探", count: 42) + "x"
    try expect(.invalidUI) {
        try runtime.publishUI("bad", nodes: [UINode(longest + "x", role: .button, label: "128 bytes")])
    }
    try expect(.invalidWorld) { try runtime.publishWorld("bad", objects: [objects[0], objects[0]]) }
    let inconsistent = try JSONDecoder().decode(WorldObject.self, from: Data(
        String(decoding: try JSONEncoder().encode(objects[3]), as: UTF8.self)
            .replacingOccurrences(of: "world3d", with: "world2d").utf8))
    try expect(.invalidWorld) { try runtime.publishWorld("bad", objects: [inconsistent]) }
    var bad = objects[3]
    bad.state["value"] = .number(9_007_199_254_740_992)
    try expect(.invalidWorld) { try runtime.publishWorld("bad", objects: [objects[0], bad]) }
    try check(runtime.uiTree() == ui && runtime.worldTree() == world)
    try game.publish(to: runtime)
    try check(runtime.uiTree().frameSequence == 2 && runtime.worldTree().frameSequence == 2)

    let first = try runtime.click("advance")
    let second = try runtime.click("advance")
    try check(first.requestId == 1 && second.requestId == 2)
    try check(runtime.poll(first) == nil && runtime.poll(second) == nil)
    let other = try GuaRuntime()
    try game.publish(to: other)
    let unrelated = try other.click("advance")
    try expect(.invalidRequest) { try runtime.poll(unrelated) }
    try expect(.invalidRequest) { try runtime.cancel(unrelated) }
    try check(other.pump { $0.nodeId == "advance" })
    try check(other.poll(unrelated)?.succeeded == true)
    try other.publishUI("boundary", nodes: [UINode(longest, role: .button, label: "127 bytes")])
    let boundary = try other.click(longest)
    try check(other.pump { $0.nodeId.utf8.elementsEqual(longest.utf8) })
    try check(other.poll(boundary)?.succeeded == true)
    try other.close()
    var applied: [UInt64] = []
    try runtime.observeClick("advance")
    try runtime.pump { request in
        try expect(.reentrant) { try runtime.close() }
        try expect(.reentrant) { try runtime.pump { _ in true } }
        try check(runtime.cancel(first) == .inFlight)
        applied.append(request.requestId)
        return true
    }
    try check(applied == [first.requestId] && runtime.poll(second) == nil)
    try check(runtime.cancel(first) == .notFound)
    try expect(.invalidQuery) { try runtime.pump { _ in throw GuaError.invalidQuery } }
    // Keep the latest 128 human observations and both exact completions.
    for _ in 0..<256 { try runtime.observeClick("advance") }
    try check(runtime.unconsumedEventCount() == 130)
    let failure = try runtime.poll(second)
    try check(failure?.requestId == second.requestId && failure?.succeeded == false && failure?.errorCode == -5)
    let success = try runtime.poll(first)
    try check(success?.requestId == first.requestId && success?.succeeded == true && success?.frameSequence == 2)
    try check(runtime.unconsumedEventCount() == 128)
    try expect(.invalidRequest) { try runtime.poll(first) }

    let cancelled = try runtime.click("advance")
    try check(runtime.cancel(cancelled) == .cancelled)
    try expect(.invalidRequest) { try runtime.poll(cancelled) }
    try check(!runtime.pump { _ in applied.append(98); return true })

    // Delay dispatch across a rebind, removal, or loss of Player authorization.
    let stale = try runtime.click("advance")
    var replacement = nodes[0]
    replacement.lifetime = 2
    try runtime.publishUI("flight", nodes: [replacement])
    try check(!runtime.pump { _ in applied.append(99); return true })
    let rejected = try runtime.poll(stale)
    try check(rejected?.requestId == stale.requestId && rejected?.succeeded == false && rejected?.errorCode == -2)
    if player {
        let revoked = try runtime.click("advance")
        replacement.agentExposure = .never
        try runtime.publishUI("flight", nodes: [replacement])
        try check(runtime.uiTree().nodes.isEmpty)
        try check(!runtime.pump { _ in applied.append(99); return true })
        // The target's manual observations are now hidden, but the rejected
        // Player request still has one readable, correlated completion.
        try check(runtime.unconsumedEventCount() == 1)
        let lost = try runtime.poll(revoked)
        try check(lost?.requestId == revoked.requestId && lost?.succeeded == false && lost?.errorCode == -2)
        try check(runtime.unconsumedEventCount() == 0)
    }
    try check(applied == [first.requestId])
    try runtime.close()
    try runtime.close()
    try expect(.closed) { try runtime.uiTree() }
    try expect(.closed) { try runtime.click("advance") }
    print("Swift contracts passed \(mode) \(info.sourceCommit)")
}
#endif
