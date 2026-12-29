#if !os(WASI)
import CGua
import Foundation

func size<T>(of value: T) -> UInt32 { UInt32(MemoryLayout<T>.stride) }

func checkName(_ value: String) throws {
    guard !value.isEmpty, !value.utf8.contains(0) else { throw GuaError.invalidString }
}

// Descriptors contain multiple simultaneous C pointers, including arrays of
// pointers. Their lifetimes must cover the entire register/query call.
final class Strings {
    private var storage: [UnsafeMutablePointer<CChar>] = []

    func add(_ value: String?) throws -> UnsafePointer<CChar>? {
        guard let value else { return nil }
        guard !value.utf8.contains(0), let copy = strdup(value) else { throw GuaError.invalidString }
        storage.append(copy)
        return UnsafePointer(copy)
    }

    func release() { for pointer in storage { free(pointer) } }
}

private extension Exposure {
    var code: Int32 { Int32(self == .never ? GUA_AGENT_EXPOSURE_PRIVATE : GUA_AGENT_EXPOSURE_AUTO) }
}

extension GuaRuntime {
    public func publishUI(_ screen: String, nodes: [UINode]) throws {
        let raw = try runtime()
        try checkName(screen)
        gua_runtime_begin_frame(raw, screen)
        // A rejected staging frame is discarded by the next begin_frame.
        for node in nodes {
            let strings = Strings()
            defer { strings.release() }
            var base = gua_node_descriptor_v2_t()
            base.struct_size = size(of: base)
            base.id = try strings.add(node.id)
            base.role = try strings.add(node.role.rawValue)
            base.label = try strings.add(node.label)
            base.text = try strings.add(node.text)
            base.parent_id = try strings.add(node.parentId)
            if node.text != nil { base.known_mask |= UInt64(GUA_NODE_KNOWN_TEXT) }
            if node.parentId != nil { base.known_mask |= UInt64(GUA_NODE_KNOWN_PARENT_ID) }
            base.visible = node.visible ? 1 : 0
            base.enabled = node.enabled ? 1 : 0
            if let bounds = node.bounds {
                base.bounds = gua_bounds_t(x: bounds.x, y: bounds.y, w: bounds.w, h: bounds.h)
            }
            var descriptor = gua_node_descriptor_v5_t()
            descriptor.struct_size = size(of: descriptor)
            descriptor.base.struct_size = size(of: descriptor.base)
            descriptor.base.base.struct_size = size(of: descriptor.base.base)
            descriptor.base.base.base = base
            descriptor.bounds_unknown = node.bounds == nil ? 1 : 0
            descriptor.action_mask = node.actions.isEmpty ? 0 : 1 << GUA_ACTION_CLICK
            descriptor.lifetime = node.lifetime
            descriptor.base.agent_policy.struct_size = size(of: descriptor.base.agent_policy)
            descriptor.base.agent_policy.exposure = node.agentExposure.code
            descriptor.base.agent_policy.has_allowed_actions = node.playerActions == nil ? 0 : 1
            guard gua_runtime_register_node_v5(raw, &descriptor) != 0 else { throw GuaError.invalidUI }
        }
        guard gua_runtime_end_frame_checked_v1(raw) != 0 else { throw GuaError.invalidUI }
    }

    public func publishWorld(_ scene: String, objects: [WorldObject]) throws {
        let raw = try runtime()
        try checkName(scene)
        guard gua_runtime_begin_world_frame(raw, scene) != 0 else { throw GuaError.invalidWorld }
        do {
            for object in objects { try object.register(in: raw) }
            guard gua_runtime_end_world_frame(raw) != 0 else { throw GuaError.invalidWorld }
        } catch {
            gua_runtime_abort_world_frame(raw)
            throw error
        }
    }
}

private extension WorldObject {
    func register(in raw: OpaquePointer) throws {
        // Decoded input can carry a space which disagrees with the coordinates.
        guard space == (position.z == nil ? "world2d" : "world3d") else { throw GuaError.invalidWorld }
        let strings = Strings()
        defer { strings.release() }
        var descriptor = gua_world_object_descriptor_v1_t()
        descriptor.struct_size = size(of: descriptor)
        descriptor.id = try strings.add(id)
        descriptor.label = try strings.add(label)
        descriptor.kind = try strings.add(kind)
        descriptor.parent_id = try strings.add(parentId)
        descriptor.agent_exposure = agentExposure.code
        descriptor.active = active ? 1 : 0
        descriptor.visible_to_player = visibleToPlayer ? 1 : 0
        descriptor.space = Int32(position.z == nil ? GUA_WORLD_SPACE_2D : GUA_WORLD_SPACE_3D)
        descriptor.position_x = position.x
        descriptor.position_y = position.y
        descriptor.position_z = position.z ?? 0

        let names = try tags.map { try strings.add($0) }
        let values = try state.map { key, value in
            var item = gua_world_state_value_v1_t()
            item.struct_size = size(of: item)
            item.key = try strings.add(key)
            switch value {
            case .string(let string):
                item.type = Int32(GUA_WORLD_VALUE_STRING)
                item.string_value = try strings.add(string)
            case .number(let number):
                guard number.isFinite, abs(number) <= 9_007_199_254_740_991 else { throw GuaError.invalidWorld }
                item.type = Int32(GUA_WORLD_VALUE_NUMBER)
                item.number_value = number
            case .boolean(let flag):
                item.type = Int32(GUA_WORLD_VALUE_BOOLEAN)
                item.bool_value = flag ? 1 : 0
            case .null:
                item.type = Int32(GUA_WORLD_VALUE_NULL)
            }
            return item
        }
        let ok = names.withUnsafeBufferPointer { tagBuffer in
            values.withUnsafeBufferPointer { stateBuffer in
                descriptor.tags = tagBuffer.baseAddress
                descriptor.tag_count = UInt32(tagBuffer.count)
                descriptor.state_values = stateBuffer.baseAddress
                descriptor.state_value_count = UInt32(stateBuffer.count)
                return gua_runtime_register_world_object_v1(raw, &descriptor)
            }
        }
        guard ok != 0 else { throw GuaError.invalidWorld }
    }
}
#endif
