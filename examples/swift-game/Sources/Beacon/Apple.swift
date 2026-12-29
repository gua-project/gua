#if canImport(SwiftUI)
import Gua
import SwiftUI

#if GUA_VERIFY
private func beginVerification() {
    print("Starting the SwiftUI verification app")
    fflush(nil)
    DispatchQueue.global().asyncAfter(deadline: .now() + 60) {
        print("SwiftUI verification timed out")
        exit(1)
    }
}
#endif

#if os(macOS) && GUA_VERIFY
import AppKit

// CI has no user to open a WindowGroup. Host the same Flight view in a real
// AppKit window so its lifecycle, layout and SwiftUI preferences run normally.
@main
@MainActor
private final class VerificationApp: NSObject, NSApplicationDelegate {
    private var window: NSWindow?

    static func main() {
        beginVerification()
        let app = NSApplication.shared
        let delegate = VerificationApp()
        app.setActivationPolicy(.regular)
        app.delegate = delegate
        withExtendedLifetime(delegate) { app.run() }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let window = NSWindow(contentViewController: NSHostingController(rootView: Flight()))
        self.window = window
        window.setContentSize(NSSize(width: 420, height: 480))
        window.center()
        window.makeKeyAndOrderFront(nil)
        window.orderFrontRegardless()
        print("Opened the Flight window")
        fflush(nil)
    }
}
#else
@main
struct BeaconApp: App {
    #if GUA_VERIFY
    init() { beginVerification() }
    #endif

    var body: some Scene {
        WindowGroup { Flight() }
    }
}
#endif

private struct Flight: View {
    @State private var game = Game()
    @State private var summary = false
    @State private var adapter: SwiftUIAdapter?
    @State private var error: String?

    var body: some View {
        ZStack {
            if let error {
                Text(verbatim: error)
            } else if let adapter {
                GuaScreen(summary ? "summary" : "flight", adapter: adapter) {
                    VStack(spacing: 18) {
                        if summary {
                            GuaText("到着 \(game.progress)", id: "result").font(.title)
                            GuaButton("戻る", id: "back") { summary = false }
                        } else {
                            GuaText("Beacon", id: "title").font(.largeTitle.bold())
                            GuaText(game.progress, id: "progress").monospacedDigit()
                            GuaButton("進む", id: "advance") { _ = game.apply("advance") }
                                .buttonStyle(.borderedProminent).disabled(!game.canAdvance)
                            GuaButton("リセット", id: "reset", exposure: .never) { _ = game.apply("reset") }
                            GuaButton("結果を見る", id: "finish", visible: game.step > 0) { summary = true }
                        }
                    }
                    .padding(28)
                    .frame(minWidth: 260, minHeight: 300)
                }
            } else {
                ProgressView()
            }
        }
        .task { await run() }
    }

    @MainActor
    private func run() async {
        do {
            let runtime = try GuaRuntime()
            let controls = SwiftUIAdapter(runtime: runtime)
            adapter = controls
            defer { try? runtime.close() }
            #if GUA_VERIFY
            let arguments = CommandLine.arguments
            guard let index = arguments.firstIndex(of: "--verify"), arguments.count > index + 2
            else { throw GuaError.initialization }
            let mode = arguments[index + 1], commit = arguments[index + 2]
            print("Mounted Flight for \(mode) \(commit)")
            fflush(nil)
            try runGame()
            try verifyNative(mode: mode, commit: commit)
            fflush(nil)
            try await verifyViews(controls, player: mode == "player")
            try runtime.close()
            print("SwiftUI passed \(mode) \(commit)")
            exit(0)
            #else
            while !Task.isCancelled {
                try runtime.publishWorld("orbit", objects: game.objects)
                try controls.pump()
                try await Task.sleep(for: .milliseconds(16))
            }
            #endif
        } catch is CancellationError {
            // The window disappeared.
        } catch {
            #if GUA_VERIFY
            print("Swift verification failed \(error)")
            exit(1)
            #else
            self.error = String(describing: error)
            #endif
        }
    }

    #if GUA_VERIFY
    @MainActor
    private func verifyViews(_ initial: SwiftUIAdapter, player: Bool) async throws {
        let runtime = initial.runtime
        var controls = initial
        func wait(_ condition: (UITree) -> Bool, line: Int = #line) async throws -> UITree {
            for _ in 0..<300 {
                try await Task.sleep(for: .milliseconds(20))
                try controls.pump()
                let tree = try runtime.uiTree()
                if condition(tree) { return tree }
            }
            print("Timed out at line \(line): \(try runtime.uiTree())")
            throw GuaError.invalidUI
        }
        func click(_ id: String) throws -> Completion {
            let ticket = try runtime.click(id)
            try check(runtime.poll(ticket) == nil)
            try controls.pump()
            guard let result = try runtime.poll(ticket), result.succeeded, result.nodeId == id,
                  result.requestId == ticket.requestId, result.errorCode == 0 else { throw GuaError.completion }
            return result
        }
        let first = try await wait { tree in
            tree.screen == "flight" && tree.nodes.count == (player ? 3 : 5) &&
                tree.nodes.allSatisfy { ($0.bounds["w"] ?? 0) > 0 && ($0.bounds["h"] ?? 0) > 0 }
        }
        try check(first.nodes.filter { $0.id == "progress" }.map(\.text) == ["0 / 3"])
        try check(first.nodes.filter { $0.id == "advance" }.map(\.actions) == [["click"]])
        try check(runtime.findNodes(id: "reset").count == (player ? 0 : 1))
        if player { try expect(.actionRejected(-2)) { try runtime.click("reset") } }
        try check(runtime.findNodes(id: "finish", visible: false).count == (player ? 0 : 1))
        try expect(.actionRejected(player ? -2 : -3)) { try runtime.click("finish") }

        // Replace the adapter without publishing an empty frame in between.
        let pending = try runtime.click("advance")
        controls = SwiftUIAdapter(runtime: runtime)
        adapter = controls
        for _ in 0..<300 {
            if controls.isMounted { break }
            try await Task.sleep(for: .milliseconds(20))
        }
        try check(controls.isMounted)
        try controls.pump()
        let replaced = try runtime.uiTree()
        try check(replaced.frameSequence == first.frameSequence + 1 && replaced.nodes.map(\.id) == first.nodes.map(\.id))
        let expired = try runtime.poll(pending)
        try check(expired?.requestId == pending.requestId && expired?.succeeded == false &&
                  expired?.errorCode == -2 && game.step == 0)
        print("Replaced adapter rejected stale request \(pending.requestId) without advancing")

        for step in 1...3 {
            let result = try click("advance")
            let next = try await wait { tree in
                tree.nodes.filter { $0.id == "progress" }.map(\.text) == ["\(step) / 3"] &&
                    tree.nodes.contains { $0.id == "finish" && $0.visible && $0.enabled }
            }
            try check(next.frameSequence > result.frameSequence && next.revision > result.revision)
            try check(next.nodes.filter { $0.id == "advance" }.map(\.enabled) == [step < 3])
        }
        try expect(.actionRejected(-4)) { try runtime.click("advance") }
        _ = try click("finish")
        let last = try await wait { tree in tree.screen == "summary" && tree.nodes.count == 2 }
        try check(Set(last.nodes.map(\.id)) == ["result", "back"])
        try check(runtime.findNodes(id: "advance").isEmpty)
        try expect(.actionRejected(-2)) { try runtime.click("advance") }
        _ = try click("back")
        _ = try await wait { tree in tree.screen == "flight" && tree.nodes.contains { $0.id == "advance" } }
        try check(runtime.findNodes(id: "back").isEmpty)
        print("SwiftUI transition passed: flight -> summary -> flight")
        if !player {
            _ = try click("reset")
            _ = try await wait { tree in tree.nodes.contains { $0.id == "progress" && $0.text == "0 / 3" } }
        }
    }
    #endif
}
#endif
