import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

/// The operator shell. Configuration from the environment, so no token is
/// ever written into the app: `NBE_SHELL_URL` (default
/// `ws://127.0.0.1:8462/nbe/v0.3`), `NBE_SHELL_TOKEN`, `NBE_SHELL_ROLE`
/// (default `operator`; `monitor` with `--board`). `--fixture` draws the
/// spec's example with no control plane. `--board` is the read-only board
/// window beside the deck (Johnny's ruling 2026-12-04); with `--snapshot` or
/// `--snapshot-all` it draws the board instead of the full shell.
@main
struct OperatorShellApp: App {
    @StateObject private var model = ShellModel()
    /// Quitting turns the session off (`QuitGuard`, `DownOnQuit`).
    @NSApplicationDelegateAdaptor(QuitDelegate.self) private var quitDelegate
    /// `--board`: read-only, monitor role, the board layout.
    static let board = CommandLine.arguments.contains("--board")
    /// `--operate`: the board with its controls live, for the operator running
    /// the show (the goal of 2026-12-18). It connects as admin: §16.0 gives
    /// `show.start` to admin alone and `guest.connect` and `guest.link` to the
    /// producer, and the one person running this show holds every role.
    static let operate = CommandLine.arguments.contains("--operate")
    static var boardLayout: Bool { board || operate }
    @AppStorage(BoardSettings.rundown) private var showRundown = true
    @AppStorage(BoardSettings.outputs) private var showOutputs = false
    @AppStorage(BoardSettings.sounds) private var showSounds = true
    @AppStorage(BoardSettings.health) private var showHealth = true
    @AppStorage(BoardSettings.previewEqual) private var previewEqual = false
    @AppStorage(BoardSettings.bannerPreset) private var bannerPreset = BannerPreset.rehearsal.rawValue
    @AppStorage(BoardSettings.layoutMode) private var layoutMode = "auto"
    @AppStorage(BoardSettings.layoutLocked) private var layoutLocked = true
    @AppStorage(BoardSettings.layoutEditing) private var layoutEditing = false

    /// `--size WxH`: the snapshot's size (the board's default is 1440x900).
    static var snapshotSize: NSSize? {
        let args = CommandLine.arguments
        guard let i = args.firstIndex(of: "--size"), i + 1 < args.count else { return nil }
        let parts = args[i + 1].split(separator: "x").compactMap { Double($0) }
        return parts.count == 2 ? NSSize(width: parts[0], height: parts[1]) : nil
    }

    init() {
        // `--snapshot <path.png>`: render the fixture state to a PNG and exit,
        // with no window and no control plane (a look at the layout).
        let args = CommandLine.arguments
        // `--snapshot-layouts <path.png>`: the Board Layouts window (PR 7).
        if let i = args.firstIndex(of: "--snapshot-layouts"), i + 1 < args.count {
            Snapshot.render(BoardLayoutsWindow(), size: NSSize(width: 860, height: 600), to: URL(fileURLWithPath: args[i + 1]))
            exit(0)
        }
        // `--snapshot-soundboard <path.png>`: the soundboard window, the
        // fixture's sounds with one playing (v0.4.46 row 12).
        if let i = args.firstIndex(of: "--snapshot-soundboard"), i + 1 < args.count {
            let m = ShellModel()
            m.loadFixture()
            Snapshot.render(SoundboardWindow(model: m), size: NSSize(width: 660, height: 400), to: URL(fileURLWithPath: args[i + 1]))
            exit(0)
        }
        // `--snapshot-all <dir>`: every fixture state, one PNG each, for review.
        if let i = args.firstIndex(of: "--snapshot-all"), i + 1 < args.count {
            let dir = URL(fileURLWithPath: args[i + 1], isDirectory: true)
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            for state in FixtureState.allCases {
                Snapshot.write(to: dir.appendingPathComponent("\(state.rawValue).png"), board: Self.boardLayout, operate: Self.operate) { $0.loadFixture(state: state) }
            }
            exit(0)
        }
        if let i = args.firstIndex(of: "--snapshot"), i + 1 < args.count {
            // `--stale N`: the fixture as last heard N seconds ago.
            let stale = args.firstIndex(of: "--stale").flatMap { j in
                j + 1 < args.count ? Double(args[j + 1]) : nil
            }
            // `--alerts`: the fixture carries three sample alerts.
            Snapshot.write(to: URL(fileURLWithPath: args[i + 1]), board: Self.boardLayout, operate: Self.operate) {
                $0.loadFixture(staleSeconds: stale, alerts: args.contains("--alerts"))
            }
            exit(0)
        }
        // Run from `swift run`, with no app bundle: become a regular app with
        // a Dock icon and key windows.
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    var body: some Scene {
        WindowGroup(Self.board ? "nbe — board (read-only)" : Self.operate ? "nbe — operating" : "nbe — operator") {
            Group {
                // Board v3 (2026-12-19): operating has its own window; the
                // read-only board keeps Board v2's.
                if Self.operate {
                    OperateBoard(model: model)
                        .frame(minWidth: OperateLayout.minWidth, minHeight: OperateLayout.minHeight)
                } else if Self.boardLayout {
                    BoardWindow(model: model).frame(minWidth: 1100, minHeight: 720)
                } else {
                    ShellWindow(model: model).frame(minWidth: 1100, minHeight: 720)
                }
            }
            .environment(\.liveLevels, model.sound)
            .overlay(alignment: .top) { QuitBanner(model: model) }
            .task { start() }
        }
        .commands {
            // The board's customisation: which panels show, and the Preview's
            // size. Kept between runs. Window size is the window's own.
            if Self.boardLayout && !Self.operate {
                CommandMenu("Board") {
                    Toggle("Rundown", isOn: $showRundown).keyboardShortcut("1")
                    Toggle("Outputs", isOn: $showOutputs).keyboardShortcut("2")
                    Toggle("Sounds", isOn: $showSounds).keyboardShortcut("3")
                    Toggle("Health", isOn: $showHealth).keyboardShortcut("4")
                    Divider()
                    Toggle("Preview as large as the View", isOn: $previewEqual).keyboardShortcut("e")
                    Divider()
                    Picker("Status banner", selection: $bannerPreset) {
                        ForEach(BannerPreset.allCases, id: \.rawValue) { Text($0.title).tag($0.rawValue) }
                    }
                    Divider()
                    Picker("Layout", selection: $layoutMode) {
                        Text("Automatic").tag("auto")
                        Text("Grid").tag("grid")
                    }
                    Toggle("Lock layout", isOn: $layoutLocked)
                    Button(layoutEditing ? "Stop editing layout" : "Edit layout") { layoutEditing.toggle() }
                        .keyboardShortcut("l")
                        .disabled(layoutMode != "grid" || !LayoutLock.canEdit(locked: layoutLocked))
                    OpenLayoutsButton()
                    Menu("Sizes") {
                        ForEach(BoardSettings.sizes, id: \.self) { component in
                            SizePicker(component: component)
                        }
                        Divider()
                        Button("Reset sizes to medium") {
                            for c in BoardSettings.sizes { UserDefaults.standard.set(BoardSize.medium.rawValue, forKey: BoardSettings.size(c)) }
                        }
                    }
                }
            }
        }
        // Board v2 PR 7: the presets, the saved layouts, the banner's items.
        Window("Board Layouts", id: "board-layouts") { BoardLayoutsWindow() }
            .defaultSize(width: 820, height: 560)
        // v0.4.46 row 12 (sheet 2 A10): the soundboard, a window of its own
        // over the board; the Sounds tab's SOUNDBOARD and Shift-Command-S open it.
        Window("Soundboard", id: SoundboardWindow.id) { SoundboardWindow(model: model) }
            .defaultSize(width: 660, height: 400)
            .keyboardShortcut("s", modifiers: [.command, .shift])
    }

    @MainActor private func start() {
        let env = ProcessInfo.processInfo.environment
        QuitDelegate.model = model
        model.readOnly = Self.board
        if CommandLine.arguments.contains("--fixture") {
            let args = CommandLine.arguments
            // `--state <name>`: one of the fixture's states (FixtureState).
            if let j = args.firstIndex(of: "--state"), j + 1 < args.count, let state = FixtureState(rawValue: args[j + 1]) {
                model.loadFixture(state: state)
            } else {
                model.loadFixture(alerts: args.contains("--alerts"))
            }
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
        let fallbackRole: Role = Self.board ? .monitor : Self.operate ? .admin : .operator
        let role = env["NBE_SHELL_ROLE"].flatMap(Role.init(rawValue:)) ?? fallbackRole
        model.connect(url: url, token: token, role: role)
    }
}

struct ShellWindow: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        // Top-aligned: a curtain coming up must not move what is beneath it.
        ZStack(alignment: .top) {
            VStack(spacing: 0) {
                HeaderBar(model: model)
                AlertsBanner(model: model)
                HStack(alignment: .top, spacing: 0) {
                    VStack(spacing: 0) {
                        BusesPanel(model: model)
                        HStack(alignment: .top, spacing: 0) {
                            GraphicsPanel(model: model)
                            SoundboardPanel(model: model)
                        }
                        DynamicsPanel(model: model)
                        RundownPanel(model: model)
                    }
                    VStack(spacing: 0) {
                        MonitorPanel()
                        ShowPanel(model: model)
                        OutputsPanel(model: model)
                        HealthPanel(model: model)
                    }
                    .frame(width: 380)
                }
                if !model.log.isEmpty {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 3) {
                            ForEach(Array(model.log.enumerated()), id: \.offset) { Text($0.element).font(.caption.monospaced()).foregroundStyle(Color.faint) }
                        }
                        .padding(10)
                    }
                    .frame(height: 110)
                    .background(GlassTile(line: nil))
                }
            }
            .groupBoxStyle(GlassGroup())
            .buttonStyle(GlassWordStyle())
            // Rule 1: a stale value is never shown as live.
            .saturation(model.noContact ? 0 : 1)
            .opacity(model.noContact ? 0.55 : 1)
            // `R`: reconnect now (rule 3: the curtain names one key). Acts
            // only while the shell window is key.
            Button("Reconnect now") { model.retryNow() }
                .keyboardShortcut("r", modifiers: [])
                .opacity(0)
                .frame(width: 0, height: 0)
            // Rule 4: one curtain at a time, by rank; NO CONTACT first.
            if model.noContact {
                NoContactCurtain(seconds: model.contactAgeSeconds, retryAttempt: model.retryAttempt)
            } else if model.status.fallbackActive == true || model.telemetry.fallbackActive == true {
                FallbackCurtain()
            }
        }
        .background(GlassBody().ignoresSafeArea())
        .environment(\.colorScheme, .dark)
        // A costly stop asks first (ShellModel.confirmation(for:)).
        .confirmationDialog(
            model.awaitingConfirmation.flatMap { model.confirmation(for: $0) } ?? "",
            isPresented: Binding(
                get: { model.awaitingConfirmation != nil },
                set: { if !$0 { model.awaitingConfirmation = nil } }),
            titleVisibility: .visible
        ) {
            Button("Confirm", role: .destructive) {
                if let c = model.awaitingConfirmation {
                    model.awaitingConfirmation = nil
                    model.run(c)
                }
            }
            Button("Cancel", role: .cancel) { model.awaitingConfirmation = nil }
        }
    }
}

/// The fixture state drawn offscreen into a real AppKit view hierarchy
/// (`cacheDisplay`), so controls draw as they do in a window. No server.
@MainActor
enum Snapshot {
    static func write(to url: URL, board: Bool = false, operate: Bool = false, configure: (ShellModel) -> Void) {
        _ = NSApplication.shared
        let model = ShellModel()
        model.readOnly = board && !operate
        configure(model)
        let size = board ? (OperatorShellApp.snapshotSize ?? NSSize(width: 1440, height: 900)) : NSSize(width: 1280, height: 820)
        let root = Group {
            if board && operate {
                AnyView(OperateBoard(model: model))
            } else if board {
                AnyView(BoardWindow(model: model))
            } else {
                AnyView(ShellWindow(model: model))
            }
        }
        render(root, size: size, to: url)
    }

    /// Any view to a PNG (`--snapshot-layouts`: the Board Layouts window).
    static func render<V: View>(_ view: V, size: NSSize, to url: URL) {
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
        let args = CommandLine.arguments
        let scale = args.firstIndex(of: "--scale").flatMap { $0 + 1 < args.count ? Int(args[$0 + 1]) : nil } ?? 1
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

/// One component's size class in the Board menu (board v2 PR 5).
struct SizePicker: View {
    let component: String
    @AppStorage private var size: String

    init(component: String) {
        self.component = component
        _size = AppStorage(wrappedValue: BoardSize.medium.rawValue, BoardSettings.size(component))
    }

    var body: some View {
        Picker(component.capitalized, selection: $size) {
            ForEach(BoardSize.allCases) { Text($0.title).tag($0.rawValue) }
        }
    }
}

/// Board > Board Layouts… (board v2 PR 7).
struct OpenLayoutsButton: View {
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button("Board Layouts…") { openWindow(id: "board-layouts") }
            .keyboardShortcut("l", modifiers: [.command, .shift])
    }
}
