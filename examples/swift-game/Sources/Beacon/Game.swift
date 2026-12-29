import Gua

struct Game {
    private(set) var step = 0
    var progress: String { "\(step) / 3" }
    var canAdvance: Bool { step < 3 }

    mutating func apply(_ id: String) -> Bool {
        switch id {
        case "advance" where canAdvance: step += 1
        case "reset": step = 0
        default: return false
        }
        return true
    }

    var nodes: [UINode] {
        [
            UINode("advance", role: .button, label: "進む", enabled: canAdvance),
            UINode("reset", role: .button, label: "リセット", exposure: .never),
            UINode("progress", role: .text, label: progress),
        ]
    }

    var objects: [WorldObject] {
        [
            WorldObject("ship", kind: "ship", label: "探査艇", position: .init(x: 40 * Double(step), y: 10),
                        visibleToPlayer: true, tags: ["blue"], state: ["step": .number(Double(step))]),
            WorldObject("route", kind: "debug", label: "経路", position: .init(x: 120, y: 10),
                        visibleToPlayer: true, exposure: .never),
        ]
    }
}
