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
/// `--fixture` draws a sample show with no control plane. `--app`: opened as
/// nbe.app, it joins the session that runs, or starts one (`Starter`).
@main
struct OperatorShellApp: App {
    @StateObject private var model = ShellModel()
    @StateObject private var starter = Starter(home: Starting.home, hands: Starting.hands)
    @State private var started = !Starting.asApp
    /// Quitting turns the session off (`QuitGuard`, `DownOnQuit`).
    @NSApplicationDelegateAdaptor(QuitDelegate.self) private var quitDelegate

    init() {
        Snapshot.ifAsked()
        // What a click on a scene does is not left over from the last show
        // (v0.4.46 row 75): the Preview is on until it is turned off.
        UserDefaults.standard.removeObject(forKey: "operate.previewOn")
        // Run from `swift run`, with no app bundle: become a regular app with
        // a Dock icon and key windows.
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
        if let icon = AppIcon.image(512) { NSApplication.shared.applicationIconImage = NSImage(cgImage: icon, size: NSSize(width: 512, height: 512)) }
    }

    var body: some Scene {
        // Which build it is, where it was started with one (scripts/nbe).
        WindowGroup(ProcessInfo.processInfo.environment["NBE_BUILD_NAME"].map { "nbe, \($0)" } ?? "nbe") {
            Group {
                if started {
                    OperateBoard(model: model)
                        .environment(\.liveLevels, model.sound)
                        .overlay(alignment: .top) { QuitBanner(model: model) }
                } else {
                    StartView(starter: starter)
                }
            }
            .frame(minWidth: OperateLayout.minWidth, minHeight: OperateLayout.minHeight)
            .task {
                if started { return start() }
                QuitDelegate.starting = { [starter] in starter.starting }
                await starter.begin()
            }
            .onReceive(starter.$state) { state in
                guard !started, case .ready(let token) = state else { return }
                started = true
                start(token)
            }
        }
        .commands {
            // Where a Mac's hand goes for another show (v0.4.46 row 27).
            CommandGroup(replacing: .newItem) {
                Button("Open Show…") { OpenShow.choose(model) }
                    .keyboardShortcut("o")
                    .disabled(!model.mayOpenShow)
            }
            EditCommands(model: model)
            CommandGroup(before: .windowList) {
                Button("Prompter") { Prompter.toggle(model) }.keyboardShortcut("p", modifiers: [.command, .shift])
            }
        }
        // v0.4.46 row 12 (sheet 2 A10): the soundboard, a window of its own
        // over the board; the Sounds tab's SOUNDBOARD and Shift-Command-S open it.
        Window("Soundboard", id: SoundboardWindow.id) { SoundboardWindow(model: model) }
            .defaultSize(width: 660, height: 400)
            .keyboardShortcut("s", modifiers: [.command, .shift])
    }

    @MainActor private func start(_ given: String? = nil) {
        let env = ProcessInfo.processInfo.environment
        // The window closed on the air and opened again: on its session still.
        if QuitDelegate.model != nil { return }
        QuitDelegate.model = model
        if CommandLine.arguments.contains("--fixture") {
            Snapshot.fixture(model)
            return
        }
        guard let token = given ?? env["NBE_SHELL_TOKEN"], !token.isEmpty else {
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

/// nbe.app's own start: what `App/launch.m` handed this program.
@MainActor
enum Starting {
    private static let env = ProcessInfo.processInfo.environment
    static let asApp = CommandLine.arguments.contains("--app")
    static let home = URL(fileURLWithPath: env["NBE_HOME"] ?? NSHomeDirectory() + "/.nbe", isDirectory: true)
    private static let app = env["NBE_APP"] ?? ""
    private static let script = (env["NBE_REPO"] ?? "") + "/scripts/nbe"

    static let hands = Starter.Hands(
        start: {
            // By macOS, not as a child: the camera is the helper's to be given.
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/usr/bin/open")
            p.arguments = ["-g", "-n", app + "/Contents/Helpers/nbe.app"]
            // Only the helper of an app made for a test would take them.
            if env["NBE_APP_ENV"] == "kept" { p.arguments! += env.filter { $0.key.hasPrefix("NBE_") }.flatMap { ["--env", "\($0.key)=\($0.value)"] } }
            try p.run()
            p.waitUntilExit()
            guard p.terminationStatus == 0 else { throw CocoaError(.executableLoad) }
        },
        openAgain: {
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/bin/sh")
            p.arguments = ["-c", "while kill -0 \"$0\" 2>/dev/null; do sleep 0.1; done; exec open \"$1\"", "\(getpid())", app]
            try? p.run()
            exit(0)
        },
        down: {
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/bin/bash")
            p.arguments = [script, "down"]
            p.standardOutput = FileHandle.nullDevice
            p.standardError = FileHandle.nullDevice
            await withCheckedContinuation { done in
                p.terminationHandler = { _ in done.resume() }
                do { try p.run() } catch { done.resume() }
            }
        },
        alive: { kill($0, 0) == 0 },
        answers: { url in
            guard let port = url.port, let status = URL(string: "http://127.0.0.1:\(port)/nbe/v0.3/status") else { return false }
            var ask = URLRequest(url: status)
            ask.timeoutInterval = 2
            return ((try? await URLSession.shared.data(for: ask))?.1 as? HTTPURLResponse)?.statusCode == 200
        })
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
        } else if let path = value("--icon") {
            do { try AppIcon.write(URL(fileURLWithPath: path, isDirectory: true)) } catch {
                FileHandle.standardError.write(Data("icon: \(error)\n".utf8))
                exit(1)
            }
        } else if let path = value("--snapshot-start") {
            let starter = Starter(home: URL(fileURLWithPath: value("--home") ?? "/nowhere"), hands: .init(start: {}, openAgain: {}, down: {}, alive: { _ in true }, answers: { _ in false }), patience: .zero)
            Task { await starter.begin() }
            render(StartView(starter: starter), size: size, to: URL(fileURLWithPath: path))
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
