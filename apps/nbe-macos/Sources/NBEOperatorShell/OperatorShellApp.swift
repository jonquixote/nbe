import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

/// The operating board: the one window this app has, and its soundboard.
/// Configuration from the environment, so no token is ever written into the
/// app: `NBE_SHELL_URL` (default `ws://127.0.0.1:8462/nbe/v0.3`),
/// `NBE_SHELL_TOKEN`, `NBE_SHELL_ROLE` (default `admin`: §16.0 gives
/// `show.start` to admin alone and `guest.connect` and `guest.link` to the
/// producer, and the one person running this show holds every role).
/// `--fixture` draws a sample show with no control plane.
@main
struct OperatorShellApp: App {
    @StateObject private var model = ShellModel()
    /// Quitting turns the session off (`QuitGuard`, `DownOnQuit`).
    @NSApplicationDelegateAdaptor(QuitDelegate.self) private var quitDelegate

    init() {
        Snapshot.ifAsked()
        // Run from `swift run`, with no app bundle: become a regular app with
        // a Dock icon and key windows.
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup("nbe") {
            OperateBoard(model: model)
                .frame(minWidth: OperateLayout.minWidth, minHeight: OperateLayout.minHeight)
                .environment(\.liveLevels, model.sound)
                .overlay(alignment: .top) { QuitBanner(model: model) }
                .task { start() }
        }
        .commands {
            // Where a Mac's hand goes for another show (v0.4.46 row 27).
            CommandGroup(replacing: .newItem) {
                Button("Open Show…") { OpenShow.choose(model) }
                    .keyboardShortcut("o")
                    .disabled(!model.mayOpenShow)
            }
            EditCommands(model: model)
        }
        // v0.4.46 row 12 (sheet 2 A10): the soundboard, a window of its own
        // over the board; the Sounds tab's SOUNDBOARD and Shift-Command-S open it.
        Window("Soundboard", id: SoundboardWindow.id) { SoundboardWindow(model: model) }
            .defaultSize(width: 660, height: 400)
            .keyboardShortcut("s", modifiers: [.command, .shift])
    }

    @MainActor private func start() {
        let env = ProcessInfo.processInfo.environment
        QuitDelegate.model = model
        if CommandLine.arguments.contains("--fixture") {
            Snapshot.fixture(model)
            return
        }
        guard let token = env["NBE_SHELL_TOKEN"], !token.isEmpty else {
            model.connection = .failed("NBE_SHELL_TOKEN is not set (or run with --fixture)")
            return
        }
        guard let url = ShellModel.connectionURL(env["NBE_SHELL_URL"]) else {
            model.connection = .failed("NBE_SHELL_URL is not a valid URL: \(env["NBE_SHELL_URL"] ?? "")")
            return
        }
        model.connect(url: url, token: token, role: env["NBE_SHELL_ROLE"].flatMap(Role.init(rawValue:)) ?? .admin)
    }
}

/// Choosing a show package (v0.4.46 row 27): the folder that holds its
/// manifest.
@MainActor
enum OpenShow {
    static func choose(_ model: ShellModel) {
        let panel = NSOpenPanel()
        panel.message = "Choose a show: the folder with its manifest.json"
        panel.prompt = "Open Show"
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        if let now = model.status.package?.path { panel.directoryURL = URL(fileURLWithPath: now).deletingLastPathComponent() }
        guard panel.runModal() == .OK, let folder = panel.url else { return }
        // The show may have started while the panel was open.
        guard model.mayOpenShow else { return }
        model.run(model.openShow(path: folder.path))
    }
}

/// The board drawn offscreen into a real AppKit view hierarchy
/// (`cacheDisplay`), so controls draw as they do in a window: a look at it
/// with no window and no control plane. `--snapshot <path.png>`: the sample
/// show (with `--stale N`, as last heard N seconds ago; `--alerts`; `--state
/// <name>`); `--snapshot-soundboard <path.png>`; `--snapshot-stream-keys
/// <path.png>`; `--snapshot-all <dir>`:
/// every sample state, one picture each. `--size WxH`, `--scale 2`.
@MainActor
enum Snapshot {
    private static func value(_ flag: String) -> String? {
        let args = CommandLine.arguments
        guard let i = args.firstIndex(of: flag), i + 1 < args.count else { return nil }
        return args[i + 1]
    }

    private static var size: NSSize {
        let parts = (value("--size") ?? "").split(separator: "x").compactMap { Double($0) }
        return parts.count == 2 ? NSSize(width: parts[0], height: parts[1]) : NSSize(width: 1440, height: 900)
    }

    /// The sample show as the arguments ask for it.
    static func fixture(_ model: ShellModel) {
        if let state = value("--state").flatMap(FixtureState.init(rawValue:)) {
            model.loadFixture(state: state)
        } else {
            model.loadFixture(staleSeconds: value("--stale").flatMap(Double.init), alerts: CommandLine.arguments.contains("--alerts"))
        }
    }

    /// Draws what the arguments ask for and exits; returns when they ask for none.
    static func ifAsked() {
        if let path = value("--snapshot-soundboard") {
            let model = ShellModel()
            fixture(model)
            render(SoundboardWindow(model: model), size: NSSize(width: 660, height: 400), to: URL(fileURLWithPath: path))
        } else if let path = value("--snapshot-stream-keys") {
            let model = ShellModel()
            fixture(model)
            let lines = StreamPlaces.lines(model.show?.streamPlaces, model.telemetry.streamPlaces, stream: model.telemetry.streamState) ?? []
            render(StreamKeyFields(model: model, lines: lines, streaming: true), size: NSSize(width: 340, height: 420), to: URL(fileURLWithPath: path))
        } else if let path = value("--snapshot-all") {
            let dir = URL(fileURLWithPath: path, isDirectory: true)
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            for state in FixtureState.allCases {
                let model = ShellModel()
                model.loadFixture(state: state)
                render(OperateBoard(model: model), size: size, to: dir.appendingPathComponent("\(state.rawValue).png"))
            }
        } else if let path = value("--snapshot") {
            let model = ShellModel()
            fixture(model)
            render(OperateBoard(model: model), size: size, to: URL(fileURLWithPath: path))
        } else {
            return
        }
        exit(0)
    }

    private static func render<V: View>(_ view: V, size: NSSize, to url: URL) {
        _ = NSApplication.shared
        let root = view
            .frame(width: size.width, height: size.height, alignment: .top)
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(\.colorScheme, .dark)
        let hosting = NSHostingView(rootView: root)
        hosting.appearance = NSAppearance(named: .darkAqua)
        hosting.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: hosting.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = hosting
        hosting.layoutSubtreeIfNeeded()
        // One turn of the run loop so SwiftUI commits its first layout.
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        // `--scale 2`: at a Retina screen's own pixels.
        let scale = value("--scale").flatMap(Int.init) ?? 1
        let sharp = scale > 1 ? NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: Int(size.width) * scale, pixelsHigh: Int(size.height) * scale, bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) : nil
        sharp?.size = size
        guard let rep = sharp ?? hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds) else {
            FileHandle.standardError.write(Data("snapshot: no bitmap\n".utf8))
            exit(1)
        }
        hosting.cacheDisplay(in: hosting.bounds, to: rep)
        guard let png = rep.representation(using: .png, properties: [:]) else { exit(1) }
        do { try png.write(to: url) } catch {
            FileHandle.standardError.write(Data("snapshot: \(error)\n".utf8))
            exit(1)
        }
    }
}
