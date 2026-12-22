import NBEClient
import NBEProtocol
import NBEShell
import SwiftUI

// The board (`--board`): a read-only window beside the Stream Deck XL. The
// deck is the only control; this shows what the deck did. No control here
// sends anything (`ShellModel.readOnly`), and it connects as `monitor`.
// With `--operate` the same board is the operator's (the goal of 2026-12-18:
// the operator runs the show from this window): its controls are live
// (`BoardControls.swift`), the rundown picks NEXT, and it connects as admin.
//
// The design (2026-12-04): at a glance, what is on air, what is next, and
// whether anything is wrong.
// - The View leads: the largest picture the window allows, its item and its
//   clock in large type. The Preview stacks under it (16:9 pictures stack
//   better than they sit side by side on a landscape screen).
// - The rail to the right: the rundown, then outputs, sounds and health.
// - Alerts break through as bars across the top; the fallback and NO CONTACT
//   cover the window.
// - Colour carries meaning, the deck's meanings only (`BoardRole`): red on
//   air, green next, blue fallback, amber armed, yellow warning, grey the rest.

extension Color {
    init(_ c: BoardRGB) {
        self.init(.sRGB, red: Double(c.r) / 255, green: Double(c.g) / 255, blue: Double(c.b) / 255, opacity: 1)
    }

    static func fill(_ role: BoardRole) -> Color { Color(BoardPalette.fill(role)) }
    static func ink(_ role: BoardRole) -> Color { Color(BoardPalette.ink(role)) }
}


/// The house rate the board's clocks count in (the first show's).
let boardRate = 30

/// Fixture runs (`--fixture`, `--snapshot`) draw test cards in the panes.
let boardFixture = CommandLine.arguments.contains { ["--fixture", "--snapshot", "--snapshot-all"].contains($0) }

private struct BoardSizeKey: EnvironmentKey {
    static let defaultValue = BoardSize.medium
}

extension EnvironmentValues {
    /// The component's size class (board v2 PR 5).
    var boardSize: BoardSize {
        get { self[BoardSizeKey.self] }
        set { self[BoardSizeKey.self] = newValue }
    }
}

struct BoardWindow: View {
    @ObservedObject var model: ShellModel
    /// The Preview's thumbnails (GUI PR 6), when NBE_PREVIEW_THUMBS names a port.
    @StateObject private var preview = ThumbFeed(bus: .preview)
    /// The View's (2026-12-19), when NBE_VIEW_THUMBS names a port: the View
    /// visible with no stream running.
    @StateObject private var viewFeed = ThumbFeed(bus: .view)
    /// The deck's armed stops, from the bridge (`GET /armed`).
    @StateObject private var armed = ArmedFeed()
    @AppStorage(BoardSettings.rundown) private var showRundown = true
    @AppStorage(BoardSettings.outputs) private var showOutputs = false
    @AppStorage(BoardSettings.sounds) private var showSounds = true
    @AppStorage(BoardSettings.health) private var showHealth = true
    @AppStorage(BoardSettings.previewEqual) private var previewEqual = false
    @AppStorage(BoardSettings.bannerPreset) private var bannerPreset = BannerPreset.rehearsal.rawValue
    @AppStorage(BoardSettings.size("banner")) private var bannerSize = BoardSize.medium.rawValue
    @AppStorage(BoardSettings.size("rundown")) private var rundownSize = BoardSize.medium.rawValue
    @AppStorage(BoardSettings.size("outputs")) private var outputsSize = BoardSize.medium.rawValue
    @AppStorage(BoardSettings.size("sounds")) private var soundsSize = BoardSize.medium.rawValue
    @AppStorage(BoardSettings.size("health")) private var healthSize = BoardSize.medium.rawValue

    private func sized(_ raw: String) -> BoardSize { BoardSize(rawValue: raw) ?? .medium }

    @AppStorage(BoardSettings.layoutMode) private var layoutMode = "auto"
    @AppStorage(BoardSettings.layoutGrid) private var gridJSON = ""
    @AppStorage(BoardSettings.layoutLocked) private var locked = true
    @AppStorage(BoardSettings.layoutEditing) private var editing = false
    @State private var confirmUnlock = false

    private var grid: BoardGrid {
        get { (try? JSONDecoder().decode(BoardGrid.self, from: Data(gridJSON.utf8))) ?? .standard }
    }

    private func save(_ g: BoardGrid) {
        gridJSON = (try? String(decoding: JSONEncoder().encode(g), as: UTF8.self)) ?? ""
    }

    private var showStateNow: String? {
        OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState)
    }

    var body: some View {
        GeometryReader { geo in
            let fallback = model.status.fallbackActive == true || model.telemetry.fallbackActive == true
            let banners = BoardBanners.of(status: model.status, telemetry: model.telemetry, fallback: fallback, armed: boardFixture ? model.fixtureArmed : armed.keys)
            let bannerHeight = Double(banners.count) * BannerBar.height
            let layout = BoardLayout.compute(
                width: geo.size.width, height: geo.size.height, bannerHeight: bannerHeight, previewEqual: previewEqual,
                header: sized(bannerSize).bannerHeight)
            ZStack(alignment: .top) {
                Color(BoardPalette.background).ignoresSafeArea()
                VStack(spacing: 0) {
                    StatusBanner(model: model, preset: BannerPreset(rawValue: bannerPreset) ?? .rehearsal)
                        .environment(\.boardSize, sized(bannerSize))
                        .frame(height: sized(bannerSize).bannerHeight)
                    if !banners.isEmpty {
                        VStack(spacing: 0) { ForEach(banners) { BannerBar(banner: $0) } }
                    }
                    if layoutMode == "grid" && model.readOnly {
                        gridBoard(fallback: fallback)
                            .padding(BoardLayout.margin)
                    } else {
                        HStack(alignment: .top, spacing: 0) {
                            VStack(alignment: .leading, spacing: BoardLayout.gap) {
                                viewPane(width: layout.viewWidth, fallback: fallback)
                                previewPane(width: layout.previewWidth)
                            }
                            .frame(width: layout.viewWidth, alignment: .leading)
                            .padding(BoardLayout.margin)
                            .frame(maxHeight: .infinity, alignment: .top)
                            .background(GlassTile(line: nil))
                            rail(layout)
                        }
                    }
                }
                .saturation(model.noContact ? 0 : 1)
                .opacity(model.noContact ? 0.5 : 1)
                Button("Reconnect now") { model.retryNow() }
                    .keyboardShortcut("r", modifiers: [])
                    .opacity(0)
                    .frame(width: 0, height: 0)
                // The edge (board v2 PR 4): two rings. Outside, the window's
                // state (the fallback's FALLBACK blue, §10.8, or a fault);
                // inside, the outputs' (on air, starting). Everything stays
                // readable: what is next is what the operator needs.
                if !model.noContact {
                    EdgeRingsView(rings: BoardEdge.rings(status: model.status, telemetry: model.telemetry, fallback: fallback))
                        .ignoresSafeArea().allowsHitTesting(false)
                }
                if model.noContact {
                    NoContactCurtain(seconds: model.contactAgeSeconds, retryAttempt: model.retryAttempt)
                }
            }
        }
        .environment(\.colorScheme, .dark)
        // The lock (board v2 PR 6): editing ends when the layout locks;
        // unlocking during a RUNNING show asks first.
        .onAppear { if !boardFixture { editing = false } }
        .onChange(of: locked) { _, nowLocked in
            if nowLocked { editing = false; return }
            if LayoutLock.unlockNeedsConfirmation(showState: showStateNow) { confirmUnlock = true }
        }
        .alert("Unlock the layout during a running show?", isPresented: $confirmUnlock) {
            Button("Unlock", role: .destructive) {}
            Button("Keep locked", role: .cancel) { locked = true }
        } message: {
            Text("Panels can then be moved and resized while you are on air. The show itself is not affected.")
        }
    }

    // MARK: - The pictures

    private var viewItem: String? { OperatorView.pick(telemetry: model.telemetry.viewItem, status: model.status.viewItem) }
    private var previewItem: String? { OperatorView.pick(telemetry: model.telemetry.previewItem, status: model.status.previewItem) }

    private func item(_ id: String?) -> ShowStateView.Item? {
        guard let id else { return nil }
        return model.show?.rundown?.items.first { $0.id == id }
    }

    private func viewPane(width: Double, fallback: Bool) -> some View {
        let clock = BoardTime.onAir(
            masterFrame: model.telemetry.masterClockFrame, startFrame: model.status.viewItemStartFrame,
            durationFrames: item(viewItem)?.durationFrames, plannedFrames: item(viewItem)?.plannedFrames, rate: boardRate)
        let program = ProgramMonitor.decide(
            streamState: OperatorView.pick(telemetry: model.telemetry.streamState, status: model.status.streamState),
            url: ProcessInfo.processInfo.environment["NBE_MONITOR_URL"])
        let source = ViewSource.pick(thumbsReceiving: viewFeed.receiving, thumbsOff: viewFeed.offText, program: program)
        let picture: BusPicture = boardFixture ? .off("") : {
            switch source {
            case .thumbnails: viewFeed.picture
            case .stream(let url): .web(url)
            case .off(let why): .off(why)
            }
        }()
        return BusPane(
            role: fallback ? .fallback : .onAir, tag: fallback ? "FALLBACK" : "ON AIR",
            item: fallback ? "slate" : viewItem, clock: fallback ? nil : clock,
            empty: "Nothing on air", picture: picture, width: width, prominent: true)
    }

    private func previewPane(width: Double) -> some View {
        let length = item(previewItem)?.durationFrames.map { "\(BoardTime.clock(($0 + boardRate - 1) / boardRate)) clip" }
        return BusPane(
            role: .next, tag: "NEXT", item: previewItem, clock: length,
            empty: "Nothing in Preview: pick an item on the deck",
            picture: boardFixture ? .off("") : preview.picture, width: width, prominent: false)
    }

    // MARK: - The grid (board v2 PR 6)

    /// Every panel at its grid cell. In edit mode each panel shows its
    /// outline, moves by dragging and resizes by its corner, by whole cells.
    @ViewBuilder private func gridBoard(fallback: Bool) -> some View {
        GeometryReader { g in
            let w = g.size.width, h = g.size.height, gap = BoardLayout.gap
            let current = grid
            ZStack(alignment: .topLeading) {
                ForEach(current.cells.filter { visible($0.id) }) { c in
                    if let f = current.frame(c.id, width: w, height: h, gap: gap) {
                        panel(c.id, width: f.w, height: f.h, fallback: fallback)
                            .frame(width: f.w, height: f.h, alignment: .topLeading)
                            .clipped()
                            .overlay { if editing { GridEditHandle(id: c.id, width: w, height: h, grid: current, onChange: save) } }
                            .offset(x: f.x, y: f.y)
                    }
                }
                if editing {
                    GridEditBar(onReset: { save(.standard) }, onDone: { editing = false })
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                }
            }
        }
    }

    private func visible(_ id: String) -> Bool {
        switch id {
        case "rundown": showRundown
        case "outputs": showOutputs
        case "sounds": showSounds
        case "health": showHealth
        default: true
        }
    }

    @ViewBuilder private func panel(_ id: String, width: Double, height: Double, fallback: Bool) -> some View {
        // A picture fits its 16:9 and its label inside the cell.
        let picture = max(120, min(width, (height - 2 * BoardLayout.label) * 16 / 9))
        switch id {
        case "view": viewPane(width: picture, fallback: fallback)
        case "preview": previewPane(width: picture)
        case "rundown":
            ScrollView(.vertical, showsIndicators: false) {
                RundownSection(model: model, viewItem: viewItem, previewItem: previewItem).environment(\.boardSize, sized(rundownSize))
            }
        case "outputs": ScrollView(.vertical, showsIndicators: false) { OutputsSection(model: model).environment(\.boardSize, sized(outputsSize)) }
        case "sounds": ScrollView(.vertical, showsIndicators: false) { SoundsSection(voices: model.telemetry.soundboardVoices).environment(\.boardSize, sized(soundsSize)) }
        case "health": ScrollView(.vertical, showsIndicators: false) { HealthSection(model: model).environment(\.boardSize, sized(healthSize)) }
        default: EmptyView()
        }
    }

    // MARK: - The rail

    /// The board is read-only: operating has its own window (board v3,
    /// `OperateBoard`).
    @ViewBuilder private func rail(_ layout: BoardLayout) -> some View {
        readOnlyRail(layout)
    }

    @ViewBuilder private func readOnlyRail(_ layout: BoardLayout) -> some View {
        let info = VStack(alignment: .leading, spacing: 0) {
            if showOutputs { OutputsSection(model: model).environment(\.boardSize, sized(outputsSize)) }
            if showSounds { SoundsSection(voices: model.telemetry.soundboardVoices).environment(\.boardSize, sized(soundsSize)) }
            if showHealth { HealthSection(model: model).environment(\.boardSize, sized(healthSize)) }
        }
        if layout.railColumns == 2 {
            HStack(alignment: .top, spacing: 0) {
                if showRundown {
                    RundownSection(model: model, viewItem: viewItem, previewItem: previewItem)
                        .environment(\.boardSize, sized(rundownSize))
                        .frame(width: (layout.railWidth / 2).rounded(.down))
                }
                info.frame(maxWidth: .infinity, alignment: .topLeading)
            }
            .frame(width: layout.railWidth, alignment: .topLeading)
        } else {
            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 0) {
                    if showRundown { RundownSection(model: model, viewItem: viewItem, previewItem: previewItem).environment(\.boardSize, sized(rundownSize)) }
                    info
                }
            }
            .frame(width: layout.railWidth, alignment: .topLeading)
        }
    }
}

// MARK: - The status banner

/// The top banner (board v2): at the left, the show's status in its color
/// and the show clock, ticking; the rest, a row of large icon tiles, each in
/// its state's color with its second cue (`BoardStateTable`).
struct StatusBanner: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel
    let preset: BannerPreset
    @AppStorage(BoardSettings.bannerCustom) private var customJSON = ""

    /// The operator's own items (board v2 PR 7); every item when none saved.
    private var customChoices: [BannerChoice] {
        let saved = (try? JSONDecoder().decode([BannerChoice].self, from: Data(customJSON.utf8))) ?? []
        return saved.isEmpty ? BannerTileKind.allCases.map { BannerChoice(kind: $0) } : saved
    }

    var body: some View {
        let showState = OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState)
        let status = ShowStatus.of(showState)
        let tiles = preset == .custom
            ? BannerTiles.compute(customChoices, status: model.status, telemetry: model.telemetry)
            : BannerTiles.compute(preset.kinds, status: model.status, telemetry: model.telemetry)
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 9) {
                    StateMark(role: status.role, size: 11)
                    Text(status.word)
                        .font(.system(size: size.pt(19), weight: .bold)).fontWidth(.expanded).tracking(0.6)
                        .foregroundStyle(Lamp.of(status.role).map(Color.core) ?? Color.faint).lineLimit(1).minimumScaleFactor(0.7)
                }
                TimelineView(.beat(1.0 / Double(boardRate))) { context in
                    let running = (model.telemetry.masterClockState ?? model.status.masterClockState) == "RUNNING"
                    let frame = BoardTime.liveFrame(
                        frame: model.telemetry.masterClockFrame, receivedAt: model.telemetryAt, now: context.date,
                        rate: boardRate, running: running)
                    Text(BoardTime.timecode(frame: frame, rate: boardRate))
                        .font(.system(size: size.pt(20), weight: .semibold, design: .monospaced)).monospacedDigit()
                        .foregroundStyle(Color.ink(.neutral))
                }
                Text("\(connection) · \(model.readOnly ? "READ-ONLY" : "OPERATING")").font(.system(size: size.pt(10.5), weight: .medium)).foregroundStyle(connectionInk)
                    .lineLimit(1)
            }
            .padding(.leading, 16).padding(.trailing, 10).padding(.bottom, 9)
            .frame(width: 250, alignment: .leading)
            .frame(maxHeight: .infinity)
            .background(GlassTile(line: Lamp.of(status.role).map { .on($0) } ?? .dark, foot: .bar))
            GeometryReader { g in
                let w = BannerTiles.tileWidth(available: g.size.width, count: tiles.count)
                HStack(spacing: BannerTiles.gap) {
                    ForEach(tiles) { StatusIcon(tile: $0, width: w) }
                    GlassTile(line: nil)
                }
            }
        }
    }

    private var connection: String {
        switch model.connection {
        case .disconnected: "disconnected"
        case .connecting: "connecting…"
        case .connected(let role): "connected as \(role.rawValue)"
        case .lost(let since): "LOST CONTACT since \(since.formatted(date: .omitted, time: .standard))"
        case .failed(let why): "failed: \(why)"
        case .fixture: "fixture"
        }
    }

    private var connectionInk: Color {
        switch model.connection {
        case .lost, .failed: .ink(.fault)
        default: Color(BoardPalette.label)
        }
    }
}

/// A state's mark without color alone: a filled dot (on air), a ring
/// (ready), a spinner (preparing), a slash (muted), ▲ (warning), ⛔ (fault).
struct StateMark: View {
    let role: BoardRole
    var size: Double = 12
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let ink = Color.ink(role)
        switch BoardStateTable.cue(role) {
        case .filled:
            if let lamp = Lamp.of(role) { LampDot(dot: .lit(lamp), size: size) } else { Circle().fill(ink).frame(width: size, height: size) }
        case .outline: Circle().stroke(ink, lineWidth: 2.5).frame(width: size, height: size)
        case .spinner:
            if reduceMotion { Text("…").font(.system(size: size * 1.2, weight: .heavy)).foregroundStyle(ink) }
            else { ProgressView().controlSize(.small).frame(width: size, height: size) }
        case .slash: Image(systemName: "slash.circle").font(.system(size: size, weight: .bold)).foregroundStyle(ink)
        case .triangle: Image(systemName: "exclamationmark.triangle.fill").font(.system(size: size, weight: .bold)).foregroundStyle(ink)
        case .octagon: Image(systemName: "exclamationmark.octagon.fill").font(.system(size: size, weight: .bold)).foregroundStyle(ink)
        case .pulse: Circle().fill(ink).frame(width: size, height: size).opacity(0.85)
        case .frame: Rectangle().stroke(ink, lineWidth: 2).frame(width: size, height: size)
        case .hollow, .dimmed: Circle().stroke(ink.opacity(0.5), lineWidth: 1.5).frame(width: size, height: size)
        }
    }
}

/// One banner item: a piece of glass with a large icon and a one-word
/// caption, its line lit in the state's colour (a metered item's as far as
/// its level). The icon carries the second cue (filled on air, outline ready,
/// slashed muted, a badge for a warning, a fault or a start in progress); off
/// items are dark.
/// The name and detail are in the tooltip and the accessibility label.
struct StatusIcon: View {
    @Environment(\.boardSize) private var size
    let tile: BannerTile
    var width: Double = 72
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let lamp = tile.lit ? Lamp.of(tile.role) : nil
        let line: LampLine = lamp.map { l in tile.meter.map { .along(l, $0) } ?? .on(l) } ?? .dark
        VStack(spacing: 4) {
            Image(systemName: BannerTiles.glyph(tile))
                .font(.system(size: size.pt(26), weight: .medium))
                .frame(width: size.pt(44), height: size.pt(32))
                .overlay(alignment: .topTrailing) { badge.offset(x: 8, y: -4) }
            Text(tile.caption)
                .font(.system(size: size.pt(9.5), weight: .semibold)).fontWidth(.expanded).tracking(0.5)
                .lineLimit(1).minimumScaleFactor(0.6)
        }
        .foregroundStyle(lamp.map(Color.core) ?? Color.faint.opacity(tile.lit ? 1 : 0.55))
        .padding(.horizontal, 4).padding(.bottom, 9)
        .frame(width: width)
        .frame(maxHeight: .infinity)
        .background(GlassTile(line: line, foot: .bar))
        .overlay(alignment: .bottomLeading) {
            // Where a metered item should reach.
            if tile.meter != nil, let mark = tile.meterMark {
                Rectangle().fill(.white.opacity(0.85)).frame(width: 1.5, height: 8)
                    .offset(x: Foot.bar.inset + (width - 2 * Foot.bar.inset) * mark - 0.75, y: 4 - Foot.bar.rise)
            }
        }
        .help("\(tile.label): \(tile.value)")
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(tile.label), \(tile.value)")
    }

    @ViewBuilder private var badge: some View {
        switch tile.role {
        case .warning:
            Image(systemName: "exclamationmark.triangle.fill").font(.system(size: size.pt(13), weight: .bold)).foregroundStyle(Color.ink(.warning))
        case .fault:
            Image(systemName: "xmark.octagon.fill").font(.system(size: size.pt(13), weight: .bold)).foregroundStyle(Color.ink(.fault))
        case .preparing:
            if reduceMotion { Text("…").font(.system(size: size.pt(13), weight: .heavy)) } else { ProgressView().controlSize(.mini) }
        default:
            EmptyView()
        }
    }
}

/// The window's two rings (`EdgeRings`). Each carries a second cue beside
/// its color: the fallback and on air are solid, a fault is long dashes, a
/// start in progress short dashes that march (still under Reduce Motion).
struct EdgeRingsView: View {
    let rings: EdgeRings
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var phase = 0.0

    /// A state is a hairline of light in the gap at the window's edge; a fault
    /// is wider, and broken.
    static let line = 1.0
    static let faultLine = 2.5
    static let innerInset = 5.0

    /// The state's light, leaking in from the window's edge.
    @ViewBuilder private func light(_ role: BoardRole, reach: Double) -> some View {
        if let lamp = Lamp.of(role) {
            let stops = [(0.0, 0.22), (0.15, 0.12), (0.4, 0.04), (1, 0)].map { Gradient.Stop(color: Color.glow(lamp).opacity($0.1), location: $0.0) }
            ZStack {
                LinearGradient(stops: stops, startPoint: .leading, endPoint: .trailing).frame(width: reach).frame(maxWidth: .infinity, alignment: .leading)
                LinearGradient(stops: stops, startPoint: .trailing, endPoint: .leading).frame(width: reach).frame(maxWidth: .infinity, alignment: .trailing)
                LinearGradient(stops: stops, startPoint: .bottom, endPoint: .top).frame(height: reach).frame(maxHeight: .infinity, alignment: .bottom)
            }
        }
    }

    var body: some View {
        ZStack {
            if let outer = rings.outer {
                light(outer, reach: 30)
                Rectangle().strokeBorder(Color.ink(outer), style: style(outer))
            }
            if let inner = rings.inner {
                light(inner, reach: 22).padding(rings.outer == nil ? 0 : Self.innerInset)
                Rectangle().strokeBorder(inner == .preparing ? Color.ink(.preparing).opacity(0.8) : Color.ink(inner), style: style(inner))
                    .padding(rings.outer == nil ? 0 : Self.innerInset)
            }
        }
        .onAppear {
            guard !reduceMotion, rings.inner == .preparing else { return }
            withAnimation(.linear(duration: 1).repeatForever(autoreverses: false)) { phase = -20 }
        }
    }

    private func style(_ role: BoardRole) -> StrokeStyle {
        switch role {
        case .fault: StrokeStyle(lineWidth: Self.faultLine, dash: [28, 12])
        case .preparing: StrokeStyle(lineWidth: Self.line, dash: [12, 8], dashPhase: phase)
        default: StrokeStyle(lineWidth: Self.line)
        }
    }
}

/// A panel's edit outline (board v2 PR 6): drag the panel to move it, its
/// corner to resize it; both snap to whole cells, shown as a ghost while
/// dragging and applied on release.
struct GridEditHandle: View {
    let id: String
    let width: Double
    let height: Double
    let grid: BoardGrid
    let onChange: (BoardGrid) -> Void
    @State private var drag: CGSize = .zero
    @State private var resizing = false

    var body: some View {
        let snap = BoardGrid.cells(dx: drag.width, dy: drag.height, width: width, height: height, gap: BoardLayout.gap)
        let cw = (width + BoardLayout.gap) / Double(BoardGrid.columns)
        let ch = (height + BoardLayout.gap) / Double(BoardGrid.rows)
        ZStack(alignment: .bottomTrailing) {
            Rectangle()
                .fill(Color.white.opacity(0.06))
                .overlay(Rectangle().strokeBorder(Color.ink(.neutral), style: StrokeStyle(lineWidth: 2, dash: [8, 6])))
                .overlay {
                    Text(id.uppercased()).font(.system(size: 16, weight: .heavy)).tracking(1.6)
                        .padding(.horizontal, 12).padding(.vertical, 6)
                        .background(Color.black.opacity(0.7), in: .rect)
                }
                .offset(resizing ? .zero : CGSize(width: Double(snap.dc) * cw, height: Double(snap.dr) * ch))
                .gesture(DragGesture()
                    .onChanged { drag = $0.translation; resizing = false }
                    .onEnded { _ in
                        var g = grid
                        if let c = g.cell(id) { g.move(id, col: c.col + snap.dc, row: c.row + snap.dr) }
                        drag = .zero
                        onChange(g)
                    })
            Image(systemName: "arrow.up.left.and.arrow.down.right")
                .font(.system(size: 14, weight: .bold))
                .padding(8).background(Color.ink(.neutral), in: .circle).foregroundStyle(Color.black)
                .padding(6)
                .gesture(DragGesture()
                    .onChanged { drag = $0.translation; resizing = true }
                    .onEnded { _ in
                        var g = grid
                        if let c = g.cell(id) { g.resize(id, w: c.w + snap.dc, h: c.h + snap.dr) }
                        drag = .zero
                        resizing = false
                        onChange(g)
                    })
        }
        .accessibilityLabel("\(id) panel, editing")
    }
}

/// The bar shown while the layout is being edited.
struct GridEditBar: View {
    let onReset: () -> Void
    let onDone: () -> Void

    var body: some View {
        HStack(spacing: 14) {
            Text("EDITING LAYOUT").font(.system(size: 13, weight: .heavy)).tracking(1.2)
            Text("Drag a panel to move it, its corner to resize. Everything snaps to the grid.")
                .font(.system(size: 13)).foregroundStyle(Color(BoardPalette.label))
            Spacer(minLength: 8)
            Button("Reset to standard", action: onReset)
            Button("Done", action: onDone).keyboardShortcut(.defaultAction)
        }
        .padding(.horizontal, 16).frame(height: 48)
        .background(GlassTile(line: nil))
    }
}

struct BannerBar: View {
    static let height = 48.0
    let banner: BoardBanner

    var body: some View {
        HStack(spacing: 14) {
            Text(banner.title).font(.system(size: 20, weight: .heavy)).tracking(0.8)
            Text(banner.detail).font(.system(size: 15, weight: .medium)).lineLimit(1).truncationMode(.tail)
            Spacer(minLength: 0)
        }
        .foregroundStyle(.white)
        .padding(.horizontal, 16).padding(.bottom, 6)
        .frame(height: Self.height)
        // An alert is read from across the room: the whole piece is lit.
        .background(GlassTile(line: .on(Lamp.of(banner.role) ?? .white), foot: .panel, flood: 1))
    }
}

// MARK: - A bus

/// One bus: its tag (ON AIR / NEXT, in its role's colour), the item in large
/// type, its clock, and the picture framed in the role's colour.
struct BusPane: View {
    let role: BoardRole
    let tag: String
    let item: String?
    let clock: String?
    let empty: String
    let picture: BusPicture
    let width: Double
    let prominent: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .center, spacing: 12) {
                HStack(spacing: 9) {
                    LampDot(dot: Lamp.of(role).map { .lit($0) } ?? .dark, size: prominent ? 12 : 10)
                    Text(tag)
                        .font(.system(size: prominent ? 16 : 14, weight: .bold)).fontWidth(.expanded).tracking(1)
                        .foregroundStyle(Lamp.of(role).map(Color.core) ?? Color.faint)
                }
                Text(item ?? "—")
                    .font(.system(size: prominent ? 30 : 24, weight: .bold, design: .monospaced))
                    .foregroundStyle(Color.ink(item == nil ? .done : .neutral))
                Spacer(minLength: 8)
                if let clock {
                    Text(clock)
                        .font(.system(size: prominent ? 26 : 18, weight: .semibold, design: .monospaced)).monospacedDigit()
                        .foregroundStyle(Color.ink(role))
                }
            }
            .frame(height: BoardLayout.label - 6)
            ZStack {
                Rectangle().fill(Color.black)
                if boardFixture {
                    FixtureCard(item: item, role: role)
                } else {
                    switch picture {
                    case .web(let url):
                        WebView(url: url)
                    case .image(let image):
                        Image(decorative: image, scale: 1).resizable().aspectRatio(contentMode: .fit)
                    case .off(let why):
                        Text(item == nil ? empty : why)
                            .font(.system(size: 14)).foregroundStyle(Color(BoardPalette.label))
                            .multilineTextAlignment(.center).padding()
                    }
                }
            }
            .frame(width: width, height: width * 9 / 16)
            .clipped()
            .background {
                if let lamp = Lamp.of(role) { LampFrame(lamp: lamp, width: 3) }
            }
        }
        .frame(width: width)
    }
}

/// What the panes draw in a fixture run: a test card naming the item.
struct FixtureCard: View {
    let item: String?
    let role: BoardRole

    var body: some View {
        ZStack {
            LinearGradient(colors: [Color(BoardRGB(0x2B3A55)), Color(BoardRGB(0x101622))], startPoint: .topLeading, endPoint: .bottomTrailing)
            HStack(spacing: 0) {
                ForEach([0xC0C0C0, 0xC0C000, 0x00C0C0, 0x00C000, 0xC000C0, 0xC00000, 0x0000C0], id: \.self) {
                    Rectangle().fill(Color(BoardRGB($0))).opacity(0.22)
                }
            }
            Text(item.map { "\($0) · test card" } ?? "")
                .font(.system(size: 22, weight: .semibold)).foregroundStyle(.white.opacity(0.75))
        }
    }
}

// MARK: - Rail sections

struct BoardSection<Content: View>: View {
    @Environment(\.boardSize) private var size
    let title: String
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Plate(title, size: size.pt(11))
            content
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .background(GlassTile(line: nil))
    }
}

/// The rundown, read-only: each item's role in words and colour, the View's
/// and the Preview's rows tinted.
struct RundownSection: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel
    let viewItem: String?
    let previewItem: String?
    var fallback: Bool { model.status.fallbackActive == true || model.telemetry.fallbackActive == true }

    var body: some View {
        BoardSection(title: "RUNDOWN") {
            if let items = model.show?.rundown?.items, !items.isEmpty {
                VStack(spacing: 0) { ForEach(size.rundown(items, viewItem: viewItem, previewItem: previewItem)) { row($0) } }
            } else {
                Text(model.showNote ?? "No show loaded").font(.system(size: size.pt(15))).foregroundStyle(Color(BoardPalette.label))
            }
        }
    }

    private func row(_ item: ShowStateView.Item) -> some View {
        let r = RundownRole.of(state: item.state, onView: item.id == viewItem, onPreview: item.id == previewItem, fallback: fallback)
        let tinted = r.role == .onAir || r.role == .next || r.role == .fallback
        let lamp = tinted || r.role == .fault ? Lamp.of(r.role) : nil
        let ink = r.role == .done ? Color.faint.opacity(0.6) : lamp.map(Color.core) ?? Color.etched
        return HStack(spacing: 10) {
            Text(item.id).font(.system(size: size.pt(20), weight: .semibold, design: .monospaced))
                .foregroundStyle(r.role == .done ? ink : .white)
            Text(meta(item)).font(.system(size: size.pt(13))).foregroundStyle(Color.faint).lineLimit(1)
            Spacer(minLength: 4)
            Text(r.word).font(.system(size: size.pt(11), weight: .bold)).fontWidth(.expanded).tracking(0.6).foregroundStyle(ink)
        }
        .padding(.horizontal, 12).padding(.bottom, 5)
        .frame(height: size.pt(44))
        .background(GlassTile(line: tinted ? lamp.map { .on($0) } ?? .dark : .dark, foot: Foot(inset: 7, rise: 5.5, thickness: 2)))
        .contentShape(Rectangle())
        // Operating: a click makes the item NEXT (`preview.set`); a double
        // click cuts it to air (`view.cut`). Read-only, neither is sent.
        .onTapGesture(count: 2) { if !model.readOnly { model.press(.cut(itemRef: item.id)) } }
        .onTapGesture { if !model.readOnly { model.press(.previewSet(itemRef: item.id)) } }
        .help(model.readOnly ? "" : "Click: make \(item.id) NEXT. Double click: cut \(item.id) to air.")
    }

    private func meta(_ item: ShowStateView.Item) -> String {
        let length = item.durationFrames.map { BoardTime.clock(($0 + boardRate - 1) / boardRate) }
        return [item.kind, length].compactMap { $0 }.joined(separator: " · ")
    }
}

/// REC and STREAM: a solid red block while on, as the deck's stop keys are red.
struct OutputsSection: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel

    var body: some View {
        let t = model.telemetry, s = model.status
        BoardSection(title: "OUTPUTS") {
            HStack(spacing: 0) {
                block("REC", OperatorView.pick(telemetry: t.recordState, status: s.recordState), t.recordFailure ?? s.recordFailure,
                      RecordSpaceText.line(freeMib: t.recordSpaceMib, minutesLeft: t.recordMinutesLeft))
                block("STREAM", OperatorView.pick(telemetry: t.streamState, status: s.streamState), t.streamFailure ?? s.streamFailure,
                      t.streamBufferMs.flatMap { $0 >= 0 ? "buffer \(Int($0)) ms" : nil } ?? "")
            }
        }
    }

    private func block(_ name: String, _ state: String?, _ failure: String?, _ extra: String) -> some View {
        let o = OutputRole.of(state)
        let lamp = Lamp.of(o.role)
        return VStack(alignment: .leading, spacing: 3) {
            Plate(name, size: size.pt(10))
            Text(o.word).font(.system(size: size.pt(14), weight: .bold)).fontWidth(.expanded).lineLimit(1).minimumScaleFactor(0.7)
                .foregroundStyle(lamp.map(Color.core) ?? Color.faint)
            Text(state == "failed" ? (failure ?? "") : extra)
                .font(.system(size: size.pt(12))).foregroundStyle(Color.etched).lineLimit(2)
        }
        .padding(.horizontal, 12).padding(.top, 10).padding(.bottom, 16)
        .frame(maxWidth: .infinity, minHeight: 74, alignment: .topLeading)
        .background(GlassTile(line: lamp.map { .on($0) } ?? .dark))
    }
}

/// What the soundboard plays, each with how far in it is.
struct SoundsSection: View {
    @Environment(\.boardSize) private var size
    let voices: [SoundboardVoice]?

    var body: some View {
        BoardSection(title: "SOUNDS") {
            if let voices, !voices.isEmpty {
                VStack(spacing: 6) {
                    ForEach(voices, id: \.playbackId) { v in
                        VStack(alignment: .leading, spacing: 3) {
                            HStack {
                                Text(v.assetId).font(.system(size: size.pt(16), weight: .semibold, design: .monospaced))
                                Spacer()
                                Text("\(BoardTime.clock(v.elapsedMs / 1000)) / \(BoardTime.clock(v.durationMs / 1000))")
                                    .font(.system(size: size.pt(14), design: .monospaced)).monospacedDigit()
                                    .foregroundStyle(Color(BoardPalette.label))
                            }
                            LightLine(line: .segments([.init(.red, fill: Double(v.elapsedMs) / Double(max(1, v.durationMs)))]), thickness: 2).frame(height: 8)
                        }
                        .foregroundStyle(Color.ink(.neutral))
                    }
                }
            } else {
                Text(voices == nil ? "Not reported" : "Nothing playing")
                    .font(.system(size: size.pt(15))).foregroundStyle(Color(BoardPalette.label))
            }
        }
    }
}

/// The whole Mac's CPU, sampled once a second for the health panel. A
/// fixture run shows a fixed 22 %.
@MainActor
final class MachineLoad: ObservableObject {
    @Published var percent: Double?
    /// Every GPU's busy %, sampled with the CPU (the engine's GPU is picked
    /// out by the tick's GPU line).
    @Published var gpus: [GpuBusy.Reading] = []
    private let cpu = MachineCPU()
    private var timer: Timer?

    init() {
        guard !boardFixture else {
            percent = 22
            gpus = [GpuBusy.Reading(accelerator: "AMDRadeonX4000_AMDBaffinGraphicsAccelerator", percent: 31), GpuBusy.Reading(accelerator: "IntelAccelerator", percent: 6)]
            return
        }
        _ = cpu.sample()
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            Task { @MainActor in
                self?.percent = self?.cpu.sample() ?? self?.percent
                self?.gpus = GpuBusy.read()
            }
        }
    }

    deinit { timer?.invalidate() }
}

/// Board v2's health panel: the audio device and its counts, the load (the
/// engine's frame work against the budget, its CPU, the whole Mac's), the
/// active scene, every source, and the meters. Each load row says what it
/// measures.
struct HealthSection: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel
    @StateObject private var machine = MachineLoad()

    var body: some View {
        let t = model.telemetry
        let audio = BoardIndication.audio(t.audioDevice)
        let audioRole: BoardRole = audio.tint == .red ? .fault : audio.tint == .yellow ? .warning : .neutral
        BoardSection(title: "HEALTH") {
            HStack(alignment: .firstTextBaseline) {
                Text(audio.word).font(.system(size: size.pt(15), weight: .heavy)).foregroundStyle(Color.ink(audioRole))
                Text(audioRole == .neutral ? audio.detail : "").font(.system(size: size.pt(13))).foregroundStyle(Color(BoardPalette.label)).lineLimit(1)
            }
            HStack(spacing: 16) {
                count("DROPPED", t.droppedFramesTotal)
                count("UNDERRUNS", t.audioUnderrunsTotal)
                count("WATCHDOG", t.watchdogTripsTotal)
            }
            VStack(alignment: .leading, spacing: 6) {
                load(BoardHealth.frameWork(t, rate: Double(boardRate)))
                load(BoardHealth.engineCPU(t))
                load(BoardHealth.machineCPU(machine.percent))
                load(BoardHealth.gpu(t, busy: machine.gpus))
                load(BoardHealth.disk(t))
                load(BoardHealth.network(t))
            }
            if let scene = BoardHealth.activeScene(status: model.status, show: model.show), size.showsDetail {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text("SCENE").font(.system(size: size.pt(10), weight: .heavy)).tracking(1.2).foregroundStyle(Color(BoardPalette.label))
                    Text(scene).font(.system(size: size.pt(15), weight: .bold)).foregroundStyle(Color.ink(.onAir)).lineLimit(1)
                }
            }
            if size.showsDetail { VStack(alignment: .leading, spacing: 3) {
                ForEach(BoardHealth.sources(status: model.status, telemetry: t)) { s in
                    HStack(spacing: 8) {
                        Image(systemName: s.role == .muted ? mutedSymbol(s.symbol) : s.symbol)
                            .frame(width: 18)
                        Text(s.label).font(.system(size: size.pt(12), weight: .heavy)).lineLimit(1)
                        Spacer(minLength: 4)
                        Text(s.value).font(.system(size: size.pt(12))).lineLimit(1)
                    }
                    .foregroundStyle(Color.ink(s.role))
                }
            } }
            let peaks = size.showsDetail ? (t.busPeakDbfs ?? [:]) : [:]
            VStack(spacing: 4) {
                ForEach(BoardHealth.meters.filter { peaks[$0.bus] != nil }, id: \.bus) { m in
                    BoardMeter(bus: m.bus, label: m.label, dbfs: peaks[m.bus].flatMap { $0 })
                }
            }
            .font(.system(size: size.pt(12), design: .monospaced))
            .foregroundStyle(Color(BoardPalette.label))
        }
    }

    private func load(_ l: BoardHealth.Load) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(l.label).font(.system(size: size.pt(10), weight: .heavy)).tracking(1.2).foregroundStyle(Color(BoardPalette.label))
                    .frame(width: size.pt(86), alignment: .leading)
                Text(l.value).font(.system(size: size.pt(13), weight: .bold, design: .monospaced)).monospacedDigit()
                    .foregroundStyle(Color.ink(l.role)).lineLimit(1).truncationMode(.tail).layoutPriority(1)
            }
            if let f = l.fraction {
                LightLine(line: .along(Lamp.of(l.role) ?? .white, f), thickness: 2).frame(height: 6)
            }
            if size.showsDetail { Text(l.means).font(.system(size: size.pt(10))).foregroundStyle(Color(BoardPalette.label)) }
        }
    }

    private func count(_ label: String, _ value: Int?) -> some View {
        let n = value ?? 0
        return VStack(alignment: .leading, spacing: 0) {
            Text(value.map(String.init) ?? "—")
                .font(.system(size: size.pt(20), weight: .bold, design: .monospaced)).monospacedDigit()
                .foregroundStyle(n > 0 ? Color.ink(.warning) : Color.ink(.neutral))
            Text(label).font(.system(size: size.pt(10), weight: .heavy)).tracking(1.2).foregroundStyle(Color(BoardPalette.label))
        }
    }
}

/// A bus's level: the line every level on the board is read on
/// (`LampLine.level`), its colours changing where the level starts to matter.
struct BoardMeter: View {
    @Environment(\.boardSize) private var size
    let bus: String
    let label: String
    let dbfs: Double?

    var body: some View {
        HStack(spacing: 8) {
            Text(label).frame(width: size.pt(64), alignment: .leading)
            Live(line: .sound(bus: bus, dbfs: dbfs)) { LightLine(line: $0, thickness: 2) }.frame(height: 8)
            Text(dbfs.map { String(format: "%.1f", $0) } ?? "—").frame(width: size.pt(54), alignment: .trailing)
        }
    }
}

// MARK: - The deck's armed stops

/// The stops armed on the deck, polled from the bridge four times a second
/// (`NBE_BRIDGE_ARMED_URL`, default http://127.0.0.1:8470/armed). Empty while
/// no bridge answers. A fixture run shows `FixtureState.armed`'s.
@MainActor
final class ArmedFeed: ObservableObject {
    @Published var keys: [ArmedKey] = []
    private var poller: ArmedPoller?

    init() {
        guard !boardFixture else { return }
        poller = ArmedPoller(url: ProcessInfo.processInfo.environment["NBE_BRIDGE_ARMED_URL"]) { [weak self] answer in
            Task { @MainActor in self?.keys = answer ?? [] }
        }
        poller?.start()
    }

    deinit { poller?.stop() }
}

// MARK: - The thumbnail feeds

/// A bus's thumbnail feed for the board: the Preview's (GUI PR 6,
/// `NBE_PREVIEW_THUMBS`) or the View's (2026-12-19, `NBE_VIEW_THUMBS`); the
/// engine's loopback port, the newest frame as an image.
@MainActor
final class ThumbFeed: ObservableObject {
    @Published private(set) var picture: BusPicture
    /// A frame is arriving (the last word from the client was a frame).
    @Published private(set) var receiving = false
    private var client: PreviewThumbsClient?
    private let port: UInt16?
    private let bus: ThumbBus

    /// The feed's words while it has no frame; nil when the board was given
    /// no port for it.
    var offText: String? {
        guard port != nil, !receiving, case .off(let why) = picture else { return nil }
        return why
    }

    init(bus: ThumbBus) {
        self.bus = bus
        port = PreviewThumbsClient.port(fromEnvironment: ProcessInfo.processInfo.environment[bus.environmentKey])
        picture = .off(PreviewPicture.offText(port: port, status: nil, bus: bus))
        guard let port, !boardFixture else { return }
        client = PreviewThumbsClient(
            port: port, bus: bus,
            onFrame: { [weak self] frame in
                guard let image = PreviewPicture.image(frame) else { return }
                Task { @MainActor in
                    self?.picture = .image(image)
                    self?.receiving = true
                }
            },
            onStatus: { [weak self] status in
                guard status != .receiving else { return }
                Task { @MainActor in
                    self?.receiving = false
                    self?.picture = .off(PreviewPicture.offText(port: port, status: status, bus: bus))
                }
            })
        client?.start()
    }

    deinit { client?.stop() }
}
