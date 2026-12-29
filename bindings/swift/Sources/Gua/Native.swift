#if !os(WASI)
import CGua
import Foundation

public struct BuildInfo: Decodable, Sendable {
    public let schemaVersion: Int
    public let flavor, configuration, remotePermissionCeiling, sourceCommit, buildId: String
    public let remoteEnabled: Bool
    public let transports: [String]
}

public struct UITree: Decodable, Equatable, Sendable {
    public struct Node: Decodable, Equatable, Sendable {
        public let id, role, label: String
        public let text, parentId: String?
        public let visible, enabled: Bool
        public let actions: [String]
        public let bounds: [String: Float]
    }

    public let screen: String
    public let sessionEpoch, frameSequence, revision: UInt64
    public let nodes: [Node]
}

public struct WorldTree: Decodable, Equatable, Sendable {
    public let scene: String
    public let sessionEpoch, frameSequence, revision: UInt64
    public let objects: [WorldObject]
}

public struct UIMatch: Decodable, Sendable {
    public let id, role, label: String
    public let parentId: String?
}

private struct Query<T: Decodable>: Decodable {
    let valid: Bool
    let matches: [T]
}

public struct Click: Sendable {
    public let requestId: UInt64
    public let nodeId: String
    fileprivate let runtime: UUID
}

public enum Cancellation: Sendable {
    case cancelled, inFlight, notFound
}

public struct Completion: Sendable {
    public let requestId: UInt64
    public let nodeId: String
    public let succeeded: Bool
    public let errorCode: Int32
    public let sessionEpoch, frameSequence, revision: UInt64
}

// Never expose a borrowed C pointer. MainActor owns all access to the handle.
// The final owner also destroys the runtime if the host omitted close().
private final class Handle {
    var pointer = gua_runtime_create_with_ui_actions(1 << GUA_ACTION_CLICK)
    deinit { if let pointer { gua_runtime_destroy(pointer) } }
}

private func decode<T: Decodable>(_ copy: (UnsafeMutablePointer<CChar>?, Int32) -> Int32) throws -> T {
    let size = copy(nil, 0)
    guard size > 1 else { throw GuaError.invalidResponse }
    var bytes = [CChar](repeating: 0, count: Int(size))
    guard copy(&bytes, size) == size, bytes.last == 0 else { throw GuaError.invalidResponse }
    let data = bytes.withUnsafeBytes { Data($0.dropLast()) }
    do { return try JSONDecoder().decode(T.self, from: data) }
    catch { throw GuaError.invalidResponse }
}

private func target<T>(_ buffer: T) -> String {
    withUnsafeBytes(of: buffer) { String(decoding: $0.prefix(while: { $0 != 0 }), as: UTF8.self) }
}

@MainActor
public final class GuaRuntime {
    private let handle = Handle()
    private let identity = UUID()
    private var pumping = false
    private var pending = Set<UInt64>()
    private var lastBindingLifetime: UInt64 = 0

    // Queued requests belong to the Runtime and can outlive a SwiftUI adapter.
    func newBindingLifetime() -> UInt64 {
        lastBindingLifetime += 1
        return lastBindingLifetime
    }

    public init() throws {
        guard let raw = handle.pointer,
              gua_runtime_enable_composite_ui_v1(raw, UInt32(GUA_UI_FEATURE_TREE_V3)) != 0
        else { throw GuaError.initialization }
        gua_runtime_set_world_object_tree_enabled(raw, 1)
    }

    func runtime() throws -> OpaquePointer {
        guard let raw = handle.pointer else { throw GuaError.closed }
        return raw
    }

    public func close() throws {
        guard !pumping else { throw GuaError.reentrant }
        guard let raw = handle.pointer else { return }
        handle.pointer = nil
        pending.removeAll()
        gua_runtime_destroy(raw)
    }

    public static func buildInfo() throws -> BuildInfo {
        try decode(gua_runtime_copy_build_info_json)
    }

    /// Explicit loopback only. Shipping retains local reads and operations.
    public func startInspector(port: UInt16) throws {
        guard gua_runtime_start_inspector_bridge(try runtime(), Int32(port)) != 0
        else { throw GuaError.bridgeUnavailable }
    }

    public func stopInspector() throws {
        gua_runtime_stop_inspector_bridge(try runtime())
    }

    /// Record a human click separately from all queued automation requests.
    public func observeClick(_ nodeId: String) throws {
        let raw = try runtime()
        try checkName(nodeId)
        var result = gua_action_result_t()
        result.struct_size = size(of: result)
        result.action = Int32(GUA_ACTION_CLICK)
        result.status = Int32(GUA_ACTION_STATUS_SUCCEEDED)
        let emitted = nodeId.withCString {
            result.node_id = $0
            return gua_runtime_emit_action_result(raw, &result)
        }
        guard emitted != 0 else { throw GuaError.completion }
        gua_trim_observed_events_v1(gua_runtime_borrow_context(raw), 128)
    }

    /// Observable manual events and completions still waiting for a consumer.
    public func unconsumedEventCount() throws -> Int {
        var status = gua_context_status_t()
        status.struct_size = size(of: status)
        guard gua_runtime_get_context_status(try runtime(), &status) != 0 else { throw GuaError.invalidQuery }
        return Int(status.unconsumed_event_count)
    }

    public func uiTree() throws -> UITree {
        let raw = try runtime()
        return try decode { gua_runtime_copy_ui_tree_json(raw, $0, $1) }
    }

    public func worldTree() throws -> WorldTree {
        let raw = try runtime()
        return try decode { gua_runtime_copy_world_object_tree_json(raw, $0, $1) }
    }

    public func findNodes(id: String? = nil, role: String? = nil, text: String? = nil,
                          visible: Bool? = nil, enabled: Bool? = nil) throws -> [UIMatch] {
        let raw = try runtime()
        let strings = Strings()
        defer { strings.release() }
        var query = gua_selector_v1_t()
        query.struct_size = size(of: query)
        query.id = try strings.add(id)
        query.role = try strings.add(role)
        query.text = try strings.add(text)
        query.visible = filter(visible)
        query.enabled = filter(enabled)
        let result: Query<UIMatch> = try decode { gua_runtime_query_nodes_json(raw, &query, $0, $1) }
        guard result.valid else { throw GuaError.invalidQuery }
        return result.matches
    }

    public func findWorldObjects(id: String? = nil, kind: String? = nil, tag: String? = nil,
                                 active: Bool? = nil) throws -> [WorldObject] {
        let raw = try runtime()
        let strings = Strings()
        defer { strings.release() }
        var query = gua_world_selector_v1_t()
        query.struct_size = size(of: query)
        query.id = try strings.add(id)
        query.kind = try strings.add(kind)
        query.tag = try strings.add(tag)
        query.active = filter(active)
        let result: Query<WorldObject> = try decode { gua_runtime_query_world_objects_json(raw, &query, $0, $1) }
        guard result.valid else { throw GuaError.invalidQuery }
        return result.matches
    }

    /// Queues a request. Only poll(_:) proves that the host completed it.
    public func click(_ nodeId: String) throws -> Click {
        let raw = try runtime()
        var request = gua_action_request_descriptor_t()
        request.struct_size = size(of: request)
        request.action = Int32(GUA_ACTION_CLICK)
        var id: UInt64 = 0
        try checkName(nodeId)
        let code = nodeId.withCString {
            request.node_id = $0
            return gua_runtime_enqueue_action(raw, &request, &id)
        }
        guard code == GUA_ACTION_ACCEPTED else { throw GuaError.actionRejected(code) }
        guard id != 0, pending.insert(id).inserted else { throw GuaError.invalidResponse }
        return Click(requestId: id, nodeId: nodeId, runtime: identity)
    }

    /// Consume at most one request, including requests from the Inspector.
    /// Use the same synchronous action as a physical click. Throwing also
    /// reports a failed completion, without copying host details to clients.
    @discardableResult
    public func pump(_ apply: (Click) throws -> Bool) throws -> Bool {
        let raw = try runtime()
        guard !pumping else { throw GuaError.reentrant }
        pumping = true
        defer { pumping = false }
        var request = gua_action_request_t()
        request.struct_size = size(of: request)
        guard gua_runtime_consume_next_action_request_v1(raw, &request) != 0 else { return false }
        let click = Click(requestId: request.request_id, nodeId: target(request.node_id), runtime: identity)
        let applied = Result { try apply(click) }
        let ok = (try? applied.get()) == true
        var result = gua_action_result_t()
        result.struct_size = size(of: result)
        result.action = request.action
        result.request_id = request.request_id
        result.status = Int32(ok ? GUA_ACTION_STATUS_SUCCEEDED : GUA_ACTION_STATUS_FAILED)
        result.error_code = ok ? 0 : Int32(GUA_ACTION_ERROR_UNSUPPORTED)
        let emitted = click.nodeId.withCString {
            result.node_id = $0
            return gua_runtime_emit_action_result(raw, &result)
        }
        guard emitted != 0 else { throw GuaError.completion }
        _ = try applied.get()
        return true
    }

    /// Only a queued local click can be cancelled. A finished click can
    /// already have a completion waiting for poll(_:) even after notFound.
    public func cancel(_ click: Click) throws -> Cancellation {
        let raw = try runtime()
        guard click.runtime == identity, pending.contains(click.requestId) else { throw GuaError.invalidRequest }
        switch Int(gua_runtime_cancel_action_request(raw, click.requestId)) {
        case GUA_ACTION_CANCELLED:
            pending.remove(click.requestId)
            return .cancelled
        case GUA_ACTION_CANCEL_IN_FLIGHT: return .inFlight
        case GUA_ACTION_CANCEL_NOT_FOUND: return .notFound
        default: throw GuaError.invalidResponse
        }
    }

    public func poll(_ click: Click) throws -> Completion? {
        let raw = try runtime()
        guard click.runtime == identity, pending.contains(click.requestId) else { throw GuaError.invalidRequest }
        var event = gua_event_v3_t()
        event.struct_size = size(of: event)
        guard gua_runtime_poll_event_v3_for_request(raw, click.requestId, &event) != 0 else {
            // A context reset or a second reader may have discarded the result.
            if gua_runtime_get_action_request_observation_profile(raw, click.requestId) >= 0 { return nil }
            pending.remove(click.requestId)
            throw GuaError.invalidRequest
        }
        pending.remove(click.requestId)
        let nodeId = target(event.base.node_id)
        guard event.base.request_id == click.requestId, event.base.action == GUA_ACTION_CLICK,
              nodeId.utf8.elementsEqual(click.nodeId.utf8),
              event.base.status == GUA_ACTION_STATUS_SUCCEEDED || event.base.status == GUA_ACTION_STATUS_FAILED
        else { throw GuaError.invalidResponse }
        return Completion(requestId: event.base.request_id, nodeId: nodeId,
                          succeeded: event.base.status == GUA_ACTION_STATUS_SUCCEEDED,
                          errorCode: event.base.error_code, sessionEpoch: event.session_epoch,
                          frameSequence: event.frame_sequence, revision: event.revision)
    }
}

private func filter(_ value: Bool?) -> Int32 {
    guard let value else { return Int32(GUA_FILTER_ANY) }
    return Int32(value ? GUA_FILTER_TRUE : GUA_FILTER_FALSE)
}
#endif
