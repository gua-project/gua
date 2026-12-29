#if canImport(SwiftUI)
import SwiftUI

// Preferences describe only the mounted controls inside this GuaScreen.
// A rebuilt view may capture a new action even if every visible field is equal.
private struct Control: Equatable {
    var node: UINode
    let identity: UUID
    let action: (@MainActor () -> Void)?
    private let update = UUID()

    static func == (lhs: Self, rhs: Self) -> Bool { lhs.update == rhs.update }
}

private struct Controls: PreferenceKey {
    static let defaultValue: [Control] = []
    static func reduce(value: inout [Control], nextValue: () -> [Control]) {
        value.append(contentsOf: nextValue())
    }
}

// A screen transition can change both values in one render. Separate onChange
// handlers can each capture the previous value of the other property.
private struct ScreenSnapshot: Equatable {
    let name: String
    let controls: [Control]

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.name.utf8.elementsEqual(rhs.name.utf8) && lhs.controls == rhs.controls
    }
}

private struct AdapterKey: EnvironmentKey {
    static let defaultValue: SwiftUIAdapter? = nil
}

private extension EnvironmentValues {
    var guaAdapter: SwiftUIAdapter? {
        get { self[AdapterKey.self] }
        set { self[AdapterKey.self] = newValue }
    }
}

/// Use one adapter per SwiftUI window and pump it on the main actor, including
/// while gameplay is paused. An absent screen publishes an empty snapshot.
@MainActor
public final class SwiftUIAdapter {
    public let runtime: GuaRuntime
    private var owner: UUID?
    private var screen = "unknown"
    private var controls: [Control] = []
    public var isMounted: Bool { owner != nil }

    public init(runtime: GuaRuntime) { self.runtime = runtime }

    fileprivate func replace(_ owner: UUID, _ screen: String, _ mounted: [Control]) {
        let previous = self.owner == owner && self.screen.utf8.elementsEqual(screen.utf8) ? controls : []
        self.owner = owner
        self.screen = screen
        controls = mounted.map { item in
            var current = item
            if let prior = previous.first(where: {
                $0.identity == item.identity && $0.node.id.utf8.elementsEqual(item.node.id.utf8)
            }) {
                current.node.lifetime = prior.node.lifetime
            } else {
                current.node.lifetime = runtime.newBindingLifetime()
            }
            return current
        }
    }

    fileprivate func remove(_ owner: UUID) {
        guard self.owner == owner else { return }
        self.owner = nil
        screen = "unknown"
        controls.removeAll()
    }

    public func pump() throws {
        try runtime.publishUI(screen, nodes: controls.map(\.node))
        try runtime.pump { click in
            guard let control = controls.first(where: { $0.node.id.utf8.elementsEqual(click.nodeId.utf8) }),
                  control.node.enabled, control.node.visible, let action = control.action else { return false }
            action()
            return true
        }
    }
}

public struct GuaScreen<Content: View>: View {
    private let name: String
    private let adapter: SwiftUIAdapter
    private let content: Content
    @State private var owner = UUID()

    public init(_ name: String, adapter: SwiftUIAdapter, @ViewBuilder content: () -> Content) {
        self.name = name
        self.adapter = adapter
        self.content = content()
    }

    public var body: some View {
        content.environment(\.guaAdapter, adapter)
            .overlayPreferenceValue(Controls.self) { controls in
                let snapshot = ScreenSnapshot(name: name, controls: controls)
                Color.clear.allowsHitTesting(false)
                    .onAppear { adapter.replace(owner, snapshot.name, snapshot.controls) }
                    .onChange(of: snapshot) { adapter.replace(owner, $0.name, $0.controls) }
                    .onDisappear { adapter.remove(owner) }
                    .id(ObjectIdentifier(adapter))
            }
    }
}

private struct Registration: ViewModifier {
    let node: UINode
    let action: (@MainActor () -> Void)?
    @State private var identity = UUID()
    @Environment(\.isEnabled) private var enabled
    @Environment(\.displayScale) private var scale

    func body(content: Content) -> some View {
        content.accessibilityIdentifier(node.id)
            .opacity(node.visible ? 1 : 0)
            .allowsHitTesting(node.visible)
            .accessibilityHidden(!node.visible)
            .background {
                GeometryReader { geometry in
                    Color.clear.preference(key: Controls.self, value: [control(geometry.frame(in: .global))])
                }
            }
    }

    private func control(_ rect: CGRect) -> Control {
        var current = node
        current.enabled = enabled
        current.bounds = Bounds(x: Float(rect.minX * scale), y: Float(rect.minY * scale),
                                w: Float(rect.width * scale), h: Float(rect.height * scale))
        return Control(node: current, identity: identity, action: action)
    }
}

public struct GuaButton: View {
    private let node: UINode
    private let action: @MainActor () -> Void
    @Environment(\.guaAdapter) private var adapter

    public init(_ label: String, id: String, visible: Bool = true, exposure: Exposure = .auto,
                allowPlayerClick: Bool = true, action: @escaping @MainActor () -> Void) {
        node = UINode(id, role: .button, label: label, visible: visible, exposure: exposure,
                      allowPlayerClick: allowPlayerClick)
        self.action = action
    }

    public var body: some View {
        Button {
            action()
            try? adapter?.runtime.observeClick(node.id)
        } label: {
            Text(verbatim: node.label)
        }
        .modifier(Registration(node: node, action: action))
        .disabled(!node.visible)
    }
}

public struct GuaText: View {
    private let node: UINode

    public init(_ text: String, id: String, visible: Bool = true, exposure: Exposure = .auto) {
        node = UINode(id, role: .text, label: text, visible: visible, exposure: exposure)
    }

    public var body: some View {
        Text(verbatim: node.label).modifier(Registration(node: node, action: nil))
    }
}
#endif
