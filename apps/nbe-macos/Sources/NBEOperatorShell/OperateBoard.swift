import AppKit
import NBEClient
import NBEProtocol
import NBEShell
import SwiftUI

// Board v3: the operating window (`--operate`), laid out as the operator's
// circulation plan of 2026-12-19. Inputs come in at the left, the program
// sits in the centre, outputs go out at the right. Red is on air and green
// is next, in every zone; every module shown is a working control; nothing
// scrolls. The read-only board (`--board`) is unchanged.
//
// Decisions live in NBEShell (`OperateDesign.swift`), where tests hold them.

struct OperateBoard: View {
    @ObservedObject var model: ShellModel
    @StateObject private var preview = ThumbFeed(bus: .preview)
    @StateObject private var viewFeed = ThumbFeed(bus: .view)
    @StateObject private var deck = ArmedFeed()
    /// The Preview monitor on or off: the safety level (principle 4).
    @AppStorage("operate.previewOn") private var previewOn = true
    /// The transition the operator picked last, by its switch's id.
    @AppStorage("operate.transition") private var picked = ""
    @State private var armed = ArmedStops()
    @State private var notice: String?

    private var showState: String? { OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState) }
    private var viewItem: String? { OperatorView.pick(telemetry: model.telemetry.viewItem, status: model.status.viewItem) }
    private var previewItem: String? { OperatorView.pick(telemetry: model.telemetry.previewItem, status: model.status.previewItem) }
    private var fallback: Bool { model.status.fallbackActive == true || model.telemetry.fallbackActive == true }
    private var switches: [TransitionChoice] { TransitionSwitches.of(model.show) }
    private var transition: TransitionChoice { TransitionSwitches.resolve(selected: picked.isEmpty ? nil : picked, switches: switches) }

    var body: some View {
        GeometryReader { geo in
            let l = OperateLayout.compute(width: geo.size.width, height: geo.size.height, switches: switches.count)
            ZStack(alignment: .top) {
                Color(BoardPalette.background).ignoresSafeArea()
                VStack(spacing: 0) {
                    TopStrip(model: model)
                        .frame(height: OperateLayout.strip)
                    HStack(alignment: .top, spacing: OperateLayout.gap) {
                        InColumn(model: model)
                            .frame(width: l.side, height: l.body, alignment: .top)
                        centre(l)
                            .frame(width: l.centre, height: l.body, alignment: .top)
                        OutColumn(model: model, armed: $armed,
                                  notices: Notices.of(status: model.status, telemetry: model.telemetry, slate: fallback,
                                                      armed: boardFixture ? model.fixtureArmed : deck.keys, problem: model.lastProblem))
                            .frame(width: l.side, height: l.body, alignment: .top)
                    }
                    .padding(OperateLayout.margin)
                    Spacer(minLength: 0)
                }
                .saturation(model.noContact ? 0 : 1)
                .opacity(model.noContact ? 0.5 : 1)
                // State as light around the frame (board v2 PR 4).
                if !model.noContact {
                    let rings = BoardEdge.rings(status: model.status, telemetry: model.telemetry, fallback: fallback)
                    EdgeRingsView(rings: rings, outerWidth: 5, innerWidth: rings.outer == nil ? 5 : 3)
                        .ignoresSafeArea().allowsHitTesting(false)
                }
                if model.noContact {
                    NoContactCurtain(seconds: model.contactAgeSeconds, retryAttempt: model.retryAttempt)
                }
            }
        }
        .environment(\.colorScheme, .dark)
        .background(KeyCatcher { press($0) })
    }

    /// A key does what a click does (`BoardKey`, `KeyAction`).
    private func press(_ key: BoardKey) {
        guard !model.readOnly else { return }
        switch KeyAction.of(key, show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn,
                            transition: transition, may: { model.may($0) }) {
        case .click(let item): click(item)
        case .send(let command):
            notice = nil
            model.run(command)
        case .disarm: armed.disarm()
        case .nothing(let why): say(why)
        }
    }

    // MARK: - The centre: the View, the Preview and the bar, the scenes

    private func centre(_ l: OperateLayout) -> some View {
        VStack(spacing: OperateLayout.gap) {
            viewMonitor(width: l.viewWidth)
            HStack(alignment: .top, spacing: OperateLayout.gap) {
                previewMonitor(width: l.previewWidth)
                TransitionBar(model: model, previewOn: previewOn, switches: switches, inForce: transition,
                              spaceGoes: TransitionSwitches.spaceGoes(show: model.show, viewItem: viewItem,
                                                                      previewItem: previewItem, previewOn: previewOn),
                              hasPreview: previewItem != nil, plan: l.bar, picked: $picked, armed: $armed)
                    .frame(width: l.bar.width, height: l.barHeight)
            }
            .frame(width: l.viewWidth, alignment: .leading)
            SceneStrip(model: model, viewItem: viewItem, previewItem: previewItem, fallback: fallback, notice: notice) { item in
                click(item)
            }
            .frame(width: l.centre, height: OperateLayout.scenes)
        }
    }

    private func click(_ item: ShowStateView.Item) {
        let pair = TransitionSwitches.pair(to: item, from: viewItem, show: model.show)
        switch SceneClick.of(item: item, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn, transition: transition,
                             pair: pair) {
        case .send(let commands):
            notice = nil
            Task { await model.runSequence(commands) }
        case .nothing(let why):
            say(why)
        }
    }

    /// A word under the scenes for three seconds: why nothing happened.
    private func say(_ why: String) {
        notice = why
        Task {
            try? await Task.sleep(for: .seconds(3))
            if notice == why { notice = nil }
        }
    }

    private func tile(_ id: String?) -> SceneTile? {
        guard let id, let item = model.show?.rundown?.items.first(where: { $0.id == id }) else { return nil }
        return SceneTile.of(item, show: model.show, viewItem: viewItem, previewItem: previewItem, fallback: fallback, rate: boardRate)
    }

    private func viewMonitor(width: Double) -> some View {
        let program = ProgramMonitor.decide(
            streamState: OperatorView.pick(telemetry: model.telemetry.streamState, status: model.status.streamState),
            url: ProcessInfo.processInfo.environment["NBE_MONITOR_URL"])
        let source = ViewSource.pick(thumbsReceiving: viewFeed.receiving, thumbsOff: viewFeed.offText, program: program)
        let picture: BusPicture = {
            switch source {
            case .thumbnails: viewFeed.picture
            case .stream(let url): .web(url)
            case .off(let why): .off(why)
            }
        }()
        let running = showState == "RUNNING"
        let onAirItem = model.show?.rundown?.items.first { $0.id == viewItem }
        let clock = BoardTime.onAir(
            masterFrame: model.telemetry.masterClockFrame, startFrame: model.status.viewItemStartFrame,
            durationFrames: onAirItem?.durationFrames, plannedFrames: onAirItem?.plannedFrames, rate: boardRate)
        let start = ShellCommand.showStart
        return Monitor(
            role: fallback ? .fallback : running ? .onAir : .done,
            tag: fallback ? "VIEW · SLATE" : running ? "VIEW · ON AIR" : "VIEW",
            title: fallback ? "Slate" : tile(viewItem)?.name, detail: fallback ? nil : viewItem, clock: running ? clock : nil,
            picture: picture, fixtureItem: viewItem, width: width, prominent: true
        ) {
            EmptyView()
        } floating: {
            // Principle 3: a monitor is a switch. With the show not running,
            // the View is the way to start it.
            if !running {
                Button { model.run(start) } label: {
                    Label("START SHOW", systemImage: "play.fill")
                        .font(.system(size: 20, weight: .heavy)).tracking(1.2)
                        .padding(.horizontal, 22).padding(.vertical, 12)
                }
                .buttonStyle(BoardButtonStyle(role: .next, lit: true))
                .disabled(!model.may(start))
                .help(model.may(start) ? "Start the show: the View goes on air" : model.why(start))
            }
        }
        .contentShape(Rectangle())
        .onTapGesture { if !running, model.may(start) { model.run(start) } }
    }

    private func previewMonitor(width: Double) -> some View {
        Group {
            if previewOn {
                Monitor(
                    role: .next, tag: "PREVIEW · NEXT", title: tile(previewItem)?.name, detail: previewItem, clock: nil,
                    picture: preview.picture, fixtureItem: previewItem, width: width, prominent: false
                ) {
                    Button { previewOn = false } label: {
                        Image(systemName: "eye.slash").font(.system(size: 13, weight: .bold))
                    }
                    .buttonStyle(.plain).foregroundStyle(Color(BoardPalette.label))
                    .help("Turn the Preview off: a scene you click then goes straight to air")
                } floating: {
                    // Principle 8: a clip waits on its first frame; this runs it.
                    if let cue = PreviewCueSwitch.of(model.show) {
                        VStack {
                            Spacer()
                            HStack {
                                Button { model.run(cue.command) } label: {
                                    Label(cue.word, systemImage: cue.symbol)
                                        .font(.system(size: 13, weight: .heavy)).tracking(1)
                                        .padding(.horizontal, 10).padding(.vertical, 6)
                                }
                                .buttonStyle(BoardButtonStyle(role: .next, lit: cue.playing))
                                .disabled(!model.may(cue.command))
                                .help(model.may(cue.command) ? cue.help : model.why(cue.command))
                                Spacer()
                            }
                        }
                        .padding(8)
                    }
                }
            } else {
                PreviewOff(width: width) { previewOn = true }
            }
        }
    }
}

// MARK: - A monitor

/// A picture with its label row: a coloured tag, the scene's own name, its
/// item id small, a clock; a corner control; a floating control on the
/// picture. The outline is the role's colour.
struct Monitor<Corner: View, Floating: View>: View {
    let role: BoardRole
    let tag: String
    let title: String?
    let detail: String?
    let clock: String?
    let picture: BusPicture
    let fixtureItem: String?
    let width: Double
    let prominent: Bool
    @ViewBuilder var corner: Corner
    @ViewBuilder var floating: Floating

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .center, spacing: 8) {
                Text(tag)
                    .font(.system(size: 11, weight: .heavy)).tracking(1.2)
                    .padding(.horizontal, 8).padding(.vertical, 3)
                    .background(Color.fill(role), in: Capsule())
                    .foregroundStyle(.white)
                Text(title ?? "—")
                    .font(.system(size: prominent ? 16 : 14, weight: .bold))
                    .foregroundStyle(Color.ink(title == nil ? .done : .neutral))
                    .lineLimit(1)
                if let detail {
                    Text(detail).font(.system(size: 11, design: .monospaced)).foregroundStyle(Color(BoardPalette.label))
                }
                Spacer(minLength: 4)
                if let clock {
                    Text(clock).font(.system(size: prominent ? 15 : 13, weight: .semibold, design: .monospaced)).monospacedDigit()
                        .foregroundStyle(Color.ink(role))
                }
                corner
            }
            .frame(height: OperateLayout.label - 4)
            ZStack {
                Rectangle().fill(Color.black)
                if boardFixture {
                    FixtureCard(item: fixtureItem, role: role)
                } else {
                    switch picture {
                    case .web(let url): WebView(url: url)
                    case .image(let image): Image(decorative: image, scale: 1).resizable().aspectRatio(contentMode: .fit)
                    case .off(let why):
                        Text(why).font(.system(size: 13)).foregroundStyle(Color(BoardPalette.label))
                            .multilineTextAlignment(.center).padding()
                    }
                }
                floating
            }
            .frame(width: width, height: width * 9 / 16)
            .clipShape(RoundedRectangle(cornerRadius: 4))
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(Color.ink(role), lineWidth: prominent ? 4 : 3))
        }
        .frame(width: width)
    }
}

/// The Preview turned off: the View alone, so a scene goes straight to air.
/// The whole tile is the switch to turn it back on.
struct PreviewOff: View {
    let width: Double
    let turnOn: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                Text("PREVIEW · OFF")
                    .font(.system(size: 11, weight: .heavy)).tracking(1.2)
                    .padding(.horizontal, 8).padding(.vertical, 3)
                    .overlay(Capsule().stroke(Color(BoardPalette.label)))
                    .foregroundStyle(Color(BoardPalette.label))
                Spacer()
            }
            .frame(height: OperateLayout.label - 4)
            Button(action: turnOn) {
                VStack(spacing: 8) {
                    Image(systemName: "eye").font(.system(size: 26, weight: .semibold))
                    Text("Preview off").font(.system(size: 16, weight: .bold))
                    Text("A scene you click goes straight to air.\nClick here to stage scenes in the Preview first.")
                        .font(.system(size: 12)).multilineTextAlignment(.center)
                }
                .foregroundStyle(Color(BoardPalette.label))
                .frame(width: width, height: width * 9 / 16)
                .background(Color.black.opacity(0.35), in: .rect(cornerRadius: 4))
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(Color(BoardPalette.rule), style: StrokeStyle(lineWidth: 2, dash: [6, 5])))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
        .frame(width: width)
    }
}

// MARK: - The transition bar

/// Snug on the Preview's right, under the View (principle 5). With the
/// Preview on, each switch puts the Preview on air with its transition (the
/// only way anything goes on air). With the View alone, a switch picks the
/// transition a clicked scene goes on air with. Below a rule: to black
/// (armed) and the slate (at once: it is the safety).
struct TransitionBar: View {
    @ObservedObject var model: ShellModel
    let previewOn: Bool
    let switches: [TransitionChoice]
    let inForce: TransitionChoice
    /// v0.4.46 row 10: the next scene's own way on air, which the space bar
    /// uses instead of the switch in force; nil when the switch decides.
    let spaceGoes: TransitionChoice?
    let hasPreview: Bool
    let plan: BarPlan
    @Binding var picked: String
    @Binding var armed: ArmedStops

    var body: some View {
        let black = model.show?.ftbActive == true
        VStack(spacing: 6) {
            Text(previewOn ? "TO AIR" : "SCENES GO WITH")
                .font(.system(size: 10, weight: .heavy)).tracking(1.2).foregroundStyle(Color(BoardPalette.label))
                .lineLimit(1).minimumScaleFactor(0.7)
            HStack(alignment: .top, spacing: 6) {
                // Principle 6: the switches always fit (`BarPlan`). Word over
                // length while there is room, then smaller, then in two
                // columns.
                if plan.columns == 1 {
                    ViewThatFits(in: .vertical) {
                        VStack(spacing: 6) { switchButtons(compact: false); spaceNote(compact: false); Spacer(minLength: 0) }
                        VStack(spacing: 4) { switchButtons(compact: true); spaceNote(compact: true); Spacer(minLength: 0) }
                    }
                } else {
                    VStack(spacing: 4) {
                        LazyVGrid(columns: [GridItem(.flexible(), spacing: 4), GridItem(.flexible(), spacing: 4)], spacing: 4) {
                            switchButtons(compact: true)
                        }
                        spaceNote(compact: true)
                        Spacer(minLength: 0)
                    }
                }
                if previewOn {
                    // v0.4.46 row 9: the T-bar, beside the switches.
                    TBarView(model: model, previewOn: previewOn, inForce: inForce)
                        .frame(width: 22)
                }
            }
            .frame(maxHeight: .infinity)
            Rectangle().fill(Color(BoardPalette.rule)).frame(height: 1)
            let stops = plan.columns == 1 ? AnyLayout(VStackLayout(spacing: 6)) : AnyLayout(HStackLayout(spacing: 6))
            stops {
                ArmedButton(model: model, armed: $armed, title: black ? "FROM BLACK" : "TO BLACK", command: .viewFtb(on: !black),
                            role: .warning, lit: black, compact: true)
                ArmedButton(model: model, armed: $armed, title: "SLATE", command: .viewFallback(reason: "operator"),
                            role: .fallback, compact: true)
            }
        }
        .padding(8)
        .background(Color(BoardPalette.panel), in: .rect(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color(BoardPalette.rule)))
    }

    @ViewBuilder private func switchButtons(compact: Bool) -> some View {
        ForEach(switches) { s in
            // What the space bar uses (`BoardKey.next`).
            let space = s == inForce && spaceGoes == nil && !model.readOnly
            Button {
                picked = s.id
                if previewOn { model.run(s.take) }
            } label: {
                Group {
                    if compact {
                        // The length and the space bar's mark share a line.
                        let tail = [s.length(rate: boardRate), space ? "SPACE" : nil].compactMap { $0 }.joined(separator: " · ")
                        VStack(spacing: 0) {
                            Text(s.word).font(.system(size: 12, weight: .heavy)).tracking(0.6)
                            if !tail.isEmpty {
                                Text(tail).font(.system(size: 8, weight: .semibold)).opacity(0.8)
                            }
                        }
                        .lineLimit(1).minimumScaleFactor(0.7)
                        .frame(maxWidth: .infinity, minHeight: plan.key, maxHeight: plan.key)
                    } else {
                        VStack(spacing: 1) {
                            Text(s.word).font(.system(size: 15, weight: .heavy)).tracking(0.8)
                            if let length = s.length(rate: boardRate) {
                                Text(length).font(.system(size: 10, weight: .semibold)).opacity(0.8)
                            }
                            if space {
                                Text("SPACE").font(.system(size: 8, weight: .heavy)).tracking(0.8).opacity(0.6)
                            }
                        }
                        .frame(maxWidth: .infinity, minHeight: 36)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(BoardButtonStyle(role: .next, lit: !previewOn && s == inForce))
            .disabled(previewOn ? !(hasPreview && model.may(s.take)) : false)
            .help(previewOn
                  ? "Put the Preview on air with a \(s.kind.rawValue)" + (s == inForce ? ". Space does the same" : "")
                  : "Scenes you click go on air with a \(s.kind.rawValue). Space puts the next scene on air")
        }
    }

    @ViewBuilder private func spaceNote(compact: Bool) -> some View {
        if let own = spaceGoes, !model.readOnly {
            // v0.4.46 row 10: the next scene comes in its own way.
            Group {
                if compact {
                    Text("SPACE: \(own.label(rate: boardRate))").font(.system(size: 9, weight: .heavy))
                } else {
                    VStack(spacing: 1) {
                        Text("SPACE").font(.system(size: 8, weight: .heavy)).tracking(0.8).opacity(0.6)
                        Text(own.label(rate: boardRate)).font(.system(size: 11, weight: .heavy))
                        Text("its own").font(.system(size: 9, weight: .semibold)).opacity(0.7)
                    }
                }
            }
            .lineLimit(1).minimumScaleFactor(0.6)
            .foregroundStyle(Color.ink(.next))
            .frame(maxWidth: .infinity)
            .padding(.vertical, 4)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.ink(.next).opacity(0.5), style: StrokeStyle(lineWidth: 1, dash: [3, 2])))
            .help("Space puts the next scene on air its own way: \(own.label(rate: boardRate).lowercased())")
        }
    }
}

/// The T-bar (v0.4.46 row 9; principle 5): drag it down to bring the
/// Preview on air by hand, as a mix (or the wipe in force). Let go part way
/// and the blend holds; take hold again and it carries on; it never moves
/// back; the bottom puts the item fully on air and the bar returns to the
/// top. The part brought in is lit red: it is on air.
struct TBarView: View {
    @ObservedObject var model: ShellModel
    let previewOn: Bool
    let inForce: TransitionChoice
    @State private var dragging: Double?
    @State private var start = 0.0
    @State private var finished = false

    var body: some View {
        let held = model.status.tbar
        let usable = !model.readOnly
            && TBar.usable(previewOn: previewOn, previewItem: model.status.previewItem, held: held)
            && model.may(.viewTbar(position: 1, transition: nil, durationFrames: nil))
        let shown = TBar.shown(dragging: dragging, status: model.status)
        GeometryReader { g in
            let h = g.size.height
            ZStack(alignment: .top) {
                RoundedRectangle(cornerRadius: 5).fill(Color.white.opacity(0.06))
                RoundedRectangle(cornerRadius: 5).fill(Color.ink(.onAir).opacity(0.6)).frame(height: h * shown)
                RoundedRectangle(cornerRadius: 3)
                    .fill(Color.white.opacity(usable || held != nil ? 0.95 : 0.3))
                    .frame(height: 12)
                    .offset(y: max(0, min(h - 12, h * shown - 6)))
            }
            .overlay(RoundedRectangle(cornerRadius: 5).stroke(Color(BoardPalette.rule)))
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 1)
                    .onChanged { v in
                        if dragging == nil {
                            start = held?.position ?? 0
                            finished = false
                        }
                        guard usable, !finished else { return }
                        let floor = max(held?.position ?? 0, dragging ?? 0)
                        let p = TBar.position(start: start, dy: v.translation.height, height: h, held: floor)
                        guard p > floor || dragging == nil else { return }
                        dragging = p
                        if p > 0 { model.setTbar(p, inForce: inForce) }
                        if p >= 1 { finished = true }
                    }
                    .onEnded { _ in dragging = nil }
            )
        }
        .help(held != nil
              ? "A take is in your hand: drag down to carry it on; the bottom puts it fully on air"
              : "Drag down to bring the Preview on air by hand; let go to hold it part way")
    }
}

/// A button whose command may arm first (`ArmedStops`): the first press
/// arms it, amber, counting down; a second, deliberate press fires. Any
/// other command fires at once. No dialog.
struct ArmedButton: View {
    @ObservedObject var model: ShellModel
    @Binding var armed: ArmedStops
    let title: String
    let command: ShellCommand
    var role: BoardRole = .neutral
    var lit = false
    var enabled = true
    var compact = false

    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.25)) { context in
            let left = armed.secondsLeft(command.name, now: context.date)
            Button {
                if ArmedStops.needsArming(command) {
                    if armed.press(command.name, now: Date()) { model.run(command) }
                } else {
                    model.run(command)
                }
            } label: {
                Text(left.map { "CONFIRM \(title) · \($0)" } ?? title)
                    .font(.system(size: compact ? 12 : 14, weight: .heavy)).tracking(0.6)
                    .lineLimit(1).minimumScaleFactor(0.55)
                    .frame(maxWidth: .infinity, minHeight: compact ? 28 : 36)
                    .contentShape(Rectangle())
            }
            .buttonStyle(BoardButtonStyle(role: left != nil ? .armed : role, lit: left != nil || lit))
            .disabled(!enabled || !model.may(command))
            .help(ArmedStops.needsArming(command) ? "Press twice: the first press arms, the second within 3 s acts" : model.why(command))
        }
    }
}

// MARK: - The scenes

/// The show's scenes, as tiles in the rundown's order: the scene's own
/// name, its item small. Red on air, green in the Preview. One click: the
/// same gesture everywhere (`SceneClick`).
struct SceneStrip: View {
    @ObservedObject var model: ShellModel
    let viewItem: String?
    let previewItem: String?
    let fallback: Bool
    let notice: String?
    let click: (ShowStateView.Item) -> Void

    var body: some View {
        GeometryReader { g in
            let items = model.show?.rundown?.items ?? []
            let shape = SceneGrid.shape(count: items.count, width: g.size.width)
            let s = SceneGrid.spacing
            let w = shape.columns > 0 ? (g.size.width - Double(shape.columns - 1) * s) / Double(shape.columns) : 0
            let h = shape.rows > 0 ? (g.size.height - Double(shape.rows - 1) * s) / Double(shape.rows) : 0
            ZStack(alignment: .topTrailing) {
                if items.isEmpty {
                    Text("No scenes: load a show").font(.system(size: 14)).foregroundStyle(Color(BoardPalette.label))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                ForEach(Array(items.enumerated()), id: \.element.id) { i, item in
                    let t = SceneTile.of(item, show: model.show, viewItem: viewItem, previewItem: previewItem, fallback: fallback, rate: boardRate)
                    SceneTileView(tile: t, compact: shape.rows > 1, key: model.readOnly ? nil : BoardKey.label(tile: i)) { click(item) }
                        .frame(width: w, height: h)
                        .offset(x: Double(i % max(1, shape.columns)) * (w + s), y: Double(i / max(1, shape.columns)) * (h + s))
                        .disabled(model.readOnly)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                if let notice {
                    Text(notice).font(.system(size: 12, weight: .semibold))
                        .padding(.horizontal, 10).padding(.vertical, 4)
                        .background(Color.black.opacity(0.85), in: Capsule())
                        .foregroundStyle(Color.ink(.warning))
                        .offset(y: -26)
                }
            }
        }
    }
}

struct SceneTileView: View {
    let tile: SceneTile
    let compact: Bool
    /// The key that clicks it ("1"), shown quietly in its corner.
    var key: String? = nil
    let action: () -> Void

    var body: some View {
        let strong = tile.role == .onAir || tile.role == .next || tile.role == .fallback
        Button(action: action) {
            VStack(alignment: .leading, spacing: 2) {
                Text(tile.name).font(.system(size: compact ? 13 : 15, weight: .bold)).lineLimit(1).minimumScaleFactor(0.7)
                    .padding(.trailing, key == nil ? 0 : 8)
                HStack(spacing: 6) {
                    Text(tile.detail).font(.system(size: 10, design: .monospaced))
                    if strong || tile.role == .fault || tile.role == .done {
                        Text(tile.word).font(.system(size: 9, weight: .heavy)).tracking(0.6)
                    } else if let comesIn = tile.comesIn {
                        // v0.4.46 row 10: the scene's own way on air.
                        Text(comesIn).font(.system(size: 9, weight: .heavy)).tracking(0.6)
                    }
                }
                .opacity(0.85)
                .lineLimit(1)
                // A scene's own way rides on this line: it shrinks to fit
                // rather than cutting the length short.
                .minimumScaleFactor(0.7)
            }
            .padding(.horizontal, 8)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            .foregroundStyle(strong ? Color.white : Color.ink(tile.role))
            .background(strong ? Color.fill(tile.role) : Color(BoardPalette.panel), in: .rect(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.ink(tile.role).opacity(strong ? 0 : 0.6), lineWidth: 1.5))
            .overlay(alignment: .topTrailing) {
                if let key {
                    Text(key).font(.system(size: 10, weight: .semibold, design: .monospaced))
                        .foregroundStyle(strong ? Color.white : Color.ink(tile.role)).opacity(0.55)
                        .padding(.top, 3).padding(.trailing, 6)
                }
            }
            .opacity(tile.role == .done ? 0.7 : 1)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help("\(tile.name) (\(tile.id)): \(tile.word.lowercased())"
              + (tile.comesIn.map { ". Comes on air with its own \($0.lowercased())" } ?? "")
              + (key.map { ". Key \($0)" } ?? ""))
    }
}

// MARK: - The timing lane

/// The timing lane's cells (v0.4.46 row 21), a word over a time each. The
/// end cell is a menu: the show's length, set as the show runs. On a narrow
/// board the lane keeps what it can: its time on air and its end first.
struct TimingLaneView: View {
    @ObservedObject var model: ShellModel
    let lane: TimingLane
    @State private var choosing = false

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 16) {
                cell(lane.onAir)
                cell(lane.toGo)
                    .help(lane.untimed > 0
                          ? "Still to come: \(lane.untimed) scene\(lane.untimed == 1 ? " has" : "s have") no planned length, so this counts only the rest"
                          : "Still to come: what the scene on air has left of its plan, and every scene after it")
                if let runs = lane.runs {
                    cell(runs).help("If everything to come keeps to its plan, the show ends this far from its length")
                }
                endCell
            }
            HStack(spacing: 16) { cell(lane.onAir); endCell }
            cell(lane.onAir)
        }
    }

    private func cell(_ c: TimingLane.Cell) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(c.label).font(.system(size: 9, weight: .heavy)).tracking(0.8).foregroundStyle(Color(BoardPalette.label))
            Text(c.value).font(.system(size: 15, weight: .semibold, design: .monospaced)).monospacedDigit()
                .foregroundStyle(Color.ink(c.role))
        }
        .lineLimit(1).fixedSize()
    }

    /// The show's end, and the way to set its length: a click opens the
    /// lengths beside it (a popover, never a dialog).
    private var endCell: some View {
        Button { choosing = true } label: {
            cell(lane.end ?? TimingLane.Cell(label: "LENGTH", value: "SET", role: .neutral))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(model.readOnly || !model.may(.showLength(frames: nil)))
        .help("The show's length: the lane counts back to it. Click to set it")
        .popover(isPresented: $choosing, arrowEdge: .bottom) { lengths }
    }

    private var lengths: some View {
        let minute = 60 * boardRate
        let length = model.show?.rundown?.lengthFrames
        return VStack(alignment: .leading, spacing: 4) {
            Text("SHOW LENGTH").font(.system(size: 10, weight: .heavy)).tracking(1).foregroundStyle(Color(BoardPalette.label))
            LazyVGrid(columns: Array(repeating: GridItem(.fixed(64), spacing: 4), count: 3), spacing: 4) {
                ForEach(TimingLane.lengthChoices, id: \.self) { m in
                    lengthButton("\(m) min", frames: m * minute, lit: length == m * minute)
                }
            }
            if let length {
                HStack(spacing: 4) {
                    lengthButton("+1 min", frames: length + minute, lit: false)
                    if length > minute { lengthButton("−1 min", frames: length - minute, lit: false) }
                }
            }
            lengthButton("The show's own", frames: nil, lit: false)
        }
        .padding(10)
    }

    private func lengthButton(_ title: String, frames: Int?, lit: Bool) -> some View {
        Button {
            model.run(.showLength(frames: frames))
            choosing = false
        } label: {
            Text(title).font(.system(size: 12, weight: .bold)).frame(maxWidth: .infinity, minHeight: 26).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: lit))
    }
}

// MARK: - The top strip

/// The NBE wordmark, the show's state and clock, then a quiet row of icons,
/// each underlined in its state's colour.
struct TopStrip: View {
    @ObservedObject var model: ShellModel
    @AppStorage(InputNames.storageKey) private var namesJSON = "{}"

    var body: some View {
        let status = ShowStatus.of(OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState))
        let rows = Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show, names: InputNames.decode(namesJSON))
        let tiles = InputNames.relabel(
            BannerTiles.compute([.stream, .rec, .hostMic, .guests, .cameras, .sfx, .loudness, .disk, .network],
                                status: model.status, telemetry: model.telemetry),
            rows: rows)
        HStack(spacing: 16) {
            Text("NBE").font(.system(size: 22, weight: .black)).tracking(3).foregroundStyle(Color.ink(.neutral))
            Rectangle().fill(Color(BoardPalette.rule)).frame(width: 1, height: 28)
            HStack(spacing: 8) {
                StateMark(role: status.role, size: 11)
                Text(status.word).font(.system(size: 15, weight: .heavy)).tracking(0.8).foregroundStyle(Color.ink(status.role))
                    .lineLimit(1).fixedSize()
            }
            // v0.4.46 row 21: the timing lane, in the clock's place.
            TimelineView(.periodic(from: .now, by: 0.25)) { context in
                let running = (model.telemetry.masterClockState ?? model.status.masterClockState) == "RUNNING"
                let frame = BoardTime.liveFrame(frame: model.telemetry.masterClockFrame, receivedAt: model.telemetryAt,
                                                now: context.date, rate: boardRate, running: running)
                let lane = TimingLane.of(
                    items: model.show?.rundown?.items ?? [],
                    viewItem: OperatorView.pick(telemetry: model.telemetry.viewItem, status: model.status.viewItem),
                    viewStartFrame: model.status.viewItemStartFrame, masterFrame: frame,
                    lengthFrames: model.show?.rundown?.lengthFrames,
                    running: OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState) == "RUNNING",
                    rate: boardRate)
                TimingLaneView(model: model, lane: lane)
            }
            Spacer(minLength: 8)
            ForEach(tiles) { t in
                VStack(spacing: 3) {
                    Image(systemName: BannerTiles.glyph(t)).font(.system(size: 15, weight: .semibold))
                    Text(t.caption).font(.system(size: 10, weight: .semibold)).lineLimit(1)
                    Rectangle().fill(Color.ink(t.role)).frame(width: 30, height: 3).opacity(t.lit ? 1 : 0.25)
                }
                .foregroundStyle(t.lit ? Color.ink(t.role) : Color(BoardPalette.label))
                .frame(minWidth: 52)
                .help("\(t.label): \(t.value)")
            }
            Rectangle().fill(Color(BoardPalette.rule)).frame(width: 1, height: 28)
            Text(connection).font(.system(size: 10, weight: .semibold)).foregroundStyle(connectionInk).lineLimit(1)
                .frame(maxWidth: 140, alignment: .trailing)
        }
        .padding(.horizontal, OperateLayout.margin + 4)
        .frame(maxHeight: .infinity)
        .background(Color(BoardPalette.panel))
        .overlay(alignment: .bottom) { Rectangle().fill(Color(BoardPalette.rule)).frame(height: 1) }
    }

    private var connection: String {
        switch model.connection {
        case .disconnected: "disconnected"
        case .connecting: "connecting…"
        case .connected: "operating"
        case .lost: "LOST CONTACT"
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

// MARK: - The panels' frame

struct ZonePanel<Content: View>: View {
    let title: String
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.system(size: 11, weight: .heavy)).tracking(1.6).foregroundStyle(Color(BoardPalette.label))
            content
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .background(Color(BoardPalette.panel), in: .rect(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color(BoardPalette.rule)))
    }
}

/// A small control button for rows (MUTE, STOP, CONNECT).
struct RowButton: View {
    @ObservedObject var model: ShellModel
    let title: String
    let command: ShellCommand
    var role: BoardRole = .neutral
    var lit = false
    var enabled = true

    var body: some View {
        Button { model.run(command) } label: {
            Text(title).font(.system(size: 11, weight: .heavy)).tracking(0.5).lineLimit(1).fixedSize()
                .padding(.horizontal, 6).frame(minWidth: 52, minHeight: 24).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: role, lit: lit))
        .disabled(!enabled || !model.may(command))
        .help(model.why(command))
    }
}


// MARK: - Keys

/// Hears the board's keys (`BoardKey`) while its window is in front, and
/// leaves every other key where it was going: a key typed into a field (a
/// name being changed), a key with Command, Control or Option (the menus'),
/// a key held down (it does not repeat).
struct KeyCatcher: NSViewRepresentable {
    let handle: (BoardKey) -> Void

    func makeNSView(context: Context) -> CatcherView {
        let v = CatcherView()
        v.handle = handle
        return v
    }

    func updateNSView(_ v: CatcherView, context: Context) { v.handle = handle }

    final class CatcherView: NSView {
        var handle: ((BoardKey) -> Void)?
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                let menu = !event.modifierFlags.intersection([.command, .control, .option]).isEmpty
                guard let key = BoardKey.of(characters: event.charactersIgnoringModifiers, isRepeat: event.isARepeat,
                                            menuModifier: menu) else { return event }
                let from = event.window.map(ObjectIdentifier.init)
                let heard = MainActor.assumeIsolated { () -> Bool in
                    guard let self, let window = self.window, from == ObjectIdentifier(window),
                          !(window.firstResponder is NSText) else { return false }
                    self.handle?(key)
                    return true
                }
                return heard ? nil : event
            }
        }

        override func removeFromSuperview() {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
            super.removeFromSuperview()
        }
    }
}
