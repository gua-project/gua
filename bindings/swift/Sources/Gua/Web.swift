#if os(WASI)
import CGuaWeb
import FoundationEssentials

/// Same-page port for a Swift WASI reactor. Core, Runtime and WebMCP stay in
/// the verified Gua Web module. No pointer may outlive the synchronous import.
public enum GuaWeb {
    private struct Frame: Encodable {
        let screen: String
        let nodes: [UINode]
        let scene: String
        let objects: [WorldObject]
    }

    public static func publish(screen: String, nodes: [UINode], scene: String, objects: [WorldObject]) throws {
        let frame = Frame(screen: screen, nodes: nodes, scene: scene, objects: objects)
        let bytes = try JSONEncoder().encode(frame)
        let status = bytes.withUnsafeBytes { gua_web_publish($0.baseAddress, Int32($0.count)) }
        guard status == 1 else { throw status == -2 ? GuaError.invalidWorld : GuaError.invalidUI }
    }

    /// Available only during the host's click export. The Web SDK correlates
    /// the synchronous result to the outstanding native request.
    public static func clickTarget() -> String? {
        var bytes = [UInt8](repeating: 0, count: 128)
        let count = bytes.withUnsafeMutableBytes { gua_web_click_target($0.baseAddress, Int32($0.count)) }
        guard count > 0, count < 128 else { return nil }
        return String(validating: bytes.prefix(Int(count)), as: UTF8.self)
    }
}
#endif
