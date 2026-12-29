/// Host declarations shared by the native runtime and the browser binding.
/// IDs are compared as UTF-8 bytes by Core. A new binding needs a new lifetime.
public enum Exposure: String, Codable, Sendable {
    case auto
    case never = "private"
}

public struct Bounds: Codable, Equatable, Sendable {
    public var x, y, w, h: Float

    public init(x: Float, y: Float, w: Float, h: Float) {
        self.x = x
        self.y = y
        self.w = w
        self.h = h
    }
}

public struct UINode: Encodable, Equatable, Sendable {
    public enum Role: String, Encodable, Sendable { case button, text, panel }
    public let id: String
    public let role: Role
    public var label: String
    public var text: String?
    public var parentId: String?
    public var bounds: Bounds?
    public var visible, enabled: Bool
    public var lifetime: UInt64
    public var agentExposure: Exposure
    let actions: [String]
    let playerActions: [String]?

    public init(_ id: String, role: Role, label: String, parentId: String? = nil,
                bounds: Bounds? = nil, visible: Bool = true, enabled: Bool = true,
                lifetime: UInt64 = 1, exposure: Exposure = .auto, allowPlayerClick: Bool = true) {
        self.id = id
        self.role = role
        self.label = label
        self.text = label
        self.parentId = parentId
        self.bounds = bounds
        self.visible = visible
        self.enabled = enabled
        self.lifetime = lifetime
        self.agentExposure = exposure
        actions = role == .button ? ["click"] : []
        playerActions = allowPlayerClick ? nil : []
    }
}

public enum WorldValue: Codable, Equatable, Sendable {
    case string(String), number(Double), boolean(Bool), null

    public init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() { self = .null }
        else if let flag = try? value.decode(Bool.self) { self = .boolean(flag) }
        else if let number = try? value.decode(Double.self) { self = .number(number) }
        else { self = .string(try value.decode(String.self)) }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .null: try container.encodeNil()
        case .boolean(let flag): try container.encode(flag)
        case .number(let number): try container.encode(number)
        case .string(let string): try container.encode(string)
        }
    }
}

public struct WorldObject: Codable, Equatable, Sendable {
    public struct Position: Codable, Equatable, Sendable {
        public var x, y: Double
        public let z: Double?

        public init(x: Double, y: Double, z: Double? = nil) {
            self.x = x
            self.y = y
            self.z = z
        }
    }

    public let id, kind: String
    public var parentId: String?
    public var label: String
    public let space: String
    public private(set) var position: Position
    public var visibleToPlayer, active: Bool
    public var agentExposure: Exposure
    public var tags: [String]
    public var state: [String: WorldValue]

    public init(_ id: String, kind: String, label: String, position: Position,
                visibleToPlayer: Bool, active: Bool = true, parentId: String? = nil,
                exposure: Exposure = .auto, tags: [String] = [], state: [String: WorldValue] = [:]) {
        self.id = id
        self.kind = kind
        self.parentId = parentId
        self.label = label
        self.space = position.z == nil ? "world2d" : "world3d"
        self.position = position
        self.visibleToPlayer = visibleToPlayer
        self.active = active
        self.agentExposure = exposure
        self.tags = tags
        self.state = state
    }
}

public enum GuaError: Error, Equatable {
    case initialization, closed, reentrant, invalidString, invalidUI, invalidWorld
    case invalidQuery, invalidResponse, bridgeUnavailable, invalidRequest, completion
    case actionRejected(Int32)
}
