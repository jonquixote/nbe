import NBEProtocol
import NBEShell
import SwiftUI

/// §10.8 / §17.1: the indications the operator UI must show.
enum Indication {
    static func color(forShowState s: String?) -> Color {
        switch ShowStateTint.of(s) {
        case .red: .red
        case .gray: .gray
        case .neutral: .secondary
        }
    }

    static func color(forOutput s: String?) -> Color {
        switch OutputTint.of(s) {
        case .red: .red
        case .gray: .gray
        case .yellow: .yellow
        }
    }
}

struct HeaderBar: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        HStack(spacing: 16) {
            // One source for the word and its tint. The tick first: LOADING ->
            // LOADED arrives in telemetry only (no stateChange frame).
            let showState = OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState)
            Text(showState ?? "—")
                .font(.title2.bold())
                .padding(.horizontal, 10).padding(.vertical, 4)
                .background(Indication.color(forShowState: showState).opacity(0.25), in: .rect(cornerRadius: 6))
            Text("frame \(model.telemetry.masterClockFrame.map(String.init) ?? "—")").monospacedDigit()
            Text("sv \(model.status.stateVersion.map(String.init) ?? "—")").monospacedDigit().foregroundStyle(.secondary)
            Spacer()
            Text(connectionText).foregroundStyle(.secondary)
        }
        .padding(8)
    }

    private var connectionText: String {
        switch model.connection {
        case .disconnected: "disconnected"
        case .connecting: "connecting…"
        case .connected(let role): "connected as \(role.rawValue)"
        case .lost(let since): "LOST CONTACT since \(since.formatted(date: .omitted, time: .standard))"
        case .failed(let why): "failed: \(why)"
        case .fixture: "fixture (no control plane)"
        }
    }
}

/// §5.6: Preview and View side by side, TAKE between them. The picture is a
/// placeholder: the View's surface is not wired yet (the draft's finding 3).
struct BusesPanel: View {
    @ObservedObject var model: ShellModel
    @State private var transition: ShellCommand.Transition = .cut

    var body: some View {
        HStack(alignment: .center, spacing: 12) {
            bus("PREVIEW", item: model.status.previewItem, tint: .green)
            VStack(spacing: 8) {
                Picker("", selection: $transition) {
                    ForEach(ShellCommand.Transition.allCases, id: \.self) { Text($0.rawValue) }
                }
                .frame(width: 90)
                button("TAKE", .take(transition: transition, durationFrames: transition == .cut ? nil : 15))
                    .keyboardShortcut(.space, modifiers: [])
                // Design rule 3: F puts the fallback slate on air, no mouse.
                button("SLATE (F)", .viewFallback(reason: "operator key F"))
                    .keyboardShortcut("f", modifiers: [])
            }
            bus("VIEW", item: model.status.viewItem, tint: .red)
        }
        .padding(8)
    }

    private func bus(_ title: String, item: String?, tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.caption.bold()).foregroundStyle(tint)
            ZStack {
                Rectangle().fill(.black)
                Text("picture not wired\n(the View's surface, finding 3)")
                    .font(.caption).multilineTextAlignment(.center).foregroundStyle(.gray)
            }
            .frame(width: 352, height: 198)
            .overlay(RoundedRectangle(cornerRadius: 2).stroke(tint, lineWidth: 2))
            Text(item ?? "—").font(.headline.monospaced())
        }
    }

    private func button(_ title: String, _ command: ShellCommand) -> some View {
        Button { model.run(command) } label: {
            Text(title).font(.title3.bold()).frame(width: 90, height: 36)
        }
        .buttonStyle(.borderedProminent)
        .tint(.red)
        .controlSize(.large)
        .disabled(!model.may(command))
        .help(model.why(command))
    }
}

struct ShowPanel: View {
    @ObservedObject var model: ShellModel
    @State private var packagePath = ""

    var body: some View {
        GroupBox("Show") {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    TextField("package path", text: $packagePath)
                    action("Load", .showLoad(packagePath: packagePath)).disabled(packagePath.isEmpty)
                }
                HStack {
                    action("Preflight", .showPreflight)
                    action("Start", .showStart)
                    action("Stop", .showStop(force: false))
                }
                Text("package: \(model.status.package?.path ?? "none") · preflight: \(model.status.preflightPassed.map { $0 ? "passed" : "not passed" } ?? "—")")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private func action(_ title: String, _ command: ShellCommand) -> some View {
        Button(title) { model.press(command) }.disabled(!model.may(command)).help(model.why(command))
    }
}

struct GraphicsPanel: View {
    @ObservedObject var model: ShellModel
    @State private var headlines: [String: String] = [:]
    @State private var breaking = ""

    /// The package's lower-third templates (§6.5 classes 1 and 2), from show.getState.
    private var lowerThirds: [ShowStateView.Template] {
        (model.show?.templates ?? []).filter { $0.kind.hasPrefix("lowerThird") }
    }

    private func onAir(_ template: String) -> Bool {
        (model.show?.graphics ?? []).contains { $0.templateId == template }
    }

    var body: some View {
        GroupBox("Graphics") {
            VStack(alignment: .leading, spacing: 6) {
                if lowerThirds.isEmpty {
                    Text("no lower-third template in this package").font(.caption).foregroundStyle(.secondary)
                }
                ForEach(lowerThirds) { t in
                    HStack {
                        Circle().fill(onAir(t.id) ? Color.red : Color.gray.opacity(0.4)).frame(width: 8, height: 8)
                        TextField(t.id, text: Binding(get: { headlines[t.id] ?? "" }, set: { headlines[t.id] = $0 }))
                        let show = ShellCommand.graphicShow(templateId: t.id, fields: ["headline": headlines[t.id] ?? ""])
                        Button("Show") { model.run(show) }
                            .disabled((headlines[t.id] ?? "").isEmpty || !model.may(show))
                        Button("Hide") { model.run(.graphicHide(templateId: t.id)) }
                            .disabled(!onAir(t.id) || !model.may(.graphicHide(templateId: t.id)))
                    }
                }
                HStack {
                    TextField("breaking headline", text: $breaking)
                    Button("Breaking") { model.run(.breakingShow(headline: breaking, subhead: nil)) }
                        .disabled(breaking.isEmpty || !model.may(.breakingShow(headline: breaking, subhead: nil)))
                    Button("Clear") { model.run(.breakingHide) }
                        .disabled(!model.may(.breakingHide))
                }
                Text("on air: \((model.status.visibleOverlays ?? []).joined(separator: ", "))\(model.show?.breakingVisible == true ? " · BREAKING" : "")")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }
}

struct SoundboardPanel: View {
    @ObservedObject var model: ShellModel
    let pads = ["stab", "sting", "bed", "whoosh"]

    var body: some View {
        GroupBox("Soundboard") {
            HStack {
                ForEach(Array(pads.enumerated()), id: \.offset) { i, pad in
                    Button(pad) { model.run(.soundboardPlay(assetId: pad)) }
                        .keyboardShortcut(KeyEquivalent(Character(String(i + 1))), modifiers: [.command])
                        .disabled(!model.may(.soundboardPlay(assetId: pad)))
                }
                Button("Stop all") { model.run(.soundboardStopAll) }.disabled(!model.may(.soundboardStopAll))
            }
        }
    }
}

/// The master dynamics (v0.4.32): what is in force, from the engine's lines,
/// and one click each to switch it. The compressor's button bypasses it and
/// brings it back with the show's settings; the auto-level's turns it on or
/// off (off by default, v0.4.31).
struct DynamicsPanel: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let d = DynamicsIndicator(compressor: model.telemetry.audioCompressor,
                                  autoLevel: model.telemetry.audioAutoLevel,
                                  reductionDb: model.telemetry.masterCompressorGrDb)
        let comp: ShellCommand = .dynamicsSet(processor: .compressor, active: d.compressorBypassed)
        let level: ShellCommand = .dynamicsSet(processor: .autoLevel, active: !d.autoLevelOn)
        GroupBox("Master dynamics") {
            VStack(alignment: .leading, spacing: 6) {
                Text(d.value).font(.caption).foregroundStyle(d.compressorBypassed ? .orange : .secondary)
                HStack {
                    Button(d.compressorBypassed ? "Compressor: restore" : "Compressor: bypass") { model.run(comp) }
                        .disabled(!d.known || !model.may(comp)).help(model.why(comp))
                    Button(d.autoLevelOn ? "Auto-level: off" : "Auto-level: on") { model.run(level) }
                        .disabled(!d.known || !model.may(level)).help(model.why(level))
                }
                Text("Presets are starting points: chosen, not measured or tuned on real sources.")
                    .font(.caption2).foregroundStyle(.tertiary)
            }
        }
    }
}

struct OutputsPanel: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        GroupBox("Outputs") {
            Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 6) {
                GridRow {
                    Text("Record")
                    state(OperatorView.pick(telemetry: model.telemetry.recordState, status: model.status.recordState),
                          failure: model.telemetry.recordFailure ?? model.status.recordFailure)
                    Button("Start") { model.run(.recordStart(outputId: nil)) }.disabled(!model.may(.recordStart(outputId: nil)))
                    Button("Stop") { model.press(.recordStop) }.disabled(!model.may(.recordStop))
                    Text(RecordSpaceText.line(freeMib: model.telemetry.recordSpaceMib, minutesLeft: model.telemetry.recordMinutesLeft)).font(.caption)
                }
                GridRow {
                    Text("Stream")
                    state(OperatorView.pick(telemetry: model.telemetry.streamState, status: model.status.streamState),
                          failure: model.telemetry.streamFailure ?? model.status.streamFailure)
                    Button("Start") { model.run(.streamStart(outputId: nil)) }.disabled(!model.may(.streamStart(outputId: nil)))
                    Button("Stop") { model.press(.streamStop) }.disabled(!model.may(.streamStop))
                    Text(model.telemetry.streamBufferMs.map { "buffer \(Int($0)) ms" } ?? "").font(.caption)
                }
            }
        }
    }

    /// The state word, and under it, when FAILED, the control plane's reason.
    private func state(_ s: String?, failure: String?) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(s?.uppercased() ?? "—").bold().foregroundStyle(Indication.color(forOutput: s))
            if s == "failed", let failure {
                Text(failure).font(.caption).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

struct HealthPanel: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        GroupBox("Health") {
            let t = model.telemetry
            VStack(alignment: .leading, spacing: 4) {
                row("dropped frames", t.droppedFramesTotal.map(String.init))
                row("audio underruns", t.audioUnderrunsTotal.map(String.init))
                row("watchdog trips / clears", zip2(t.watchdogTripsTotal, t.watchdogClearsTotal))
                row("degradation rung", t.degradationRung.map(String.init))
                row("audio device", t.audioDevice.map { "\($0.state) \($0.name ?? "")" })
                row("record tap", t.recordTapPath)
                // 2026-12-02: the engine's own words when it refused a directive.
                row("engine refused", (t.engineRefusal ?? model.status.engineRefusal).map { "\($0.command): \($0.code) \($0.reason)" })
                Divider()
                ForEach((t.busPeakDbfs ?? [:]).keys.sorted(), id: \.self) { bus in
                    Meter(bus: bus, dbfs: (t.busPeakDbfs?[bus]).flatMap { $0 })
                }
            }
            .font(.callout.monospacedDigit())
        }
    }

    private func row(_ label: String, _ value: String?) -> some View {
        HStack { Text(label).foregroundStyle(.secondary); Spacer(); Text(value ?? "—") }
    }

    private func zip2(_ a: Int?, _ b: Int?) -> String? {
        guard let a, let b else { return nil }
        return "\(a) / \(b)"
    }
}

/// A bus meter from `busPeakDbfs` (−60 to 0 dBFS). At 1 Hz this strobes
/// (finding R2); the shell asks for 100 ms ticks.
struct Meter: View {
    let bus: String
    let dbfs: Double?

    var body: some View {
        HStack {
            Text(bus).frame(width: 90, alignment: .leading)
            GeometryReader { g in
                let level = max(0, min(1, ((dbfs ?? -60) + 60) / 60))
                ZStack(alignment: .leading) {
                    Rectangle().fill(.quaternary)
                    Rectangle().fill(level > 0.9 ? Color.red : level > 0.75 ? .yellow : .green)
                        .frame(width: g.size.width * level)
                }
            }
            .frame(height: 10)
            Text(dbfs.map { String(format: "%.1f", $0) } ?? "—").frame(width: 50, alignment: .trailing)
        }
    }
}

/// §10.8: ERROR is a red banner, FALLBACK a full-screen warning.
struct AlertsBanner: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        // Row A3: the tick's list, fresh every tick (AlertFeed).
        let alerts = AlertFeed.current(status: model.status, telemetry: model.telemetry)
        VStack(spacing: 2) {
            ForEach(alerts) { a in
                let m = AlertMeaning.of(a.id)
                VStack(alignment: .leading, spacing: 1) {
                    Text("\(a.severity.uppercased()): \(m.title), \(a.reason)")
                    Text("\(m.meaning) \(m.action)").font(.caption)
                }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(6)
                    // Info (the restart note) is news, not a fault: grey (blue is the
                    // deck's FALLBACK, 2026-12-04). A warning is yellow, not orange:
                    // amber is the deck's CONFIRM only (2026-12-02).
                    .background(a.severity == "critical" ? Color.red : a.severity == "info" ? Color.gray : .yellow)
                    .foregroundStyle(a.severity == "critical" || a.severity == "info" ? .white : .black)
            }
            if let p = model.lastProblem {
                Text(p).frame(maxWidth: .infinity, alignment: .leading).padding(6)
                    .background(Color.red.opacity(0.8)).foregroundStyle(.white)
                    .onTapGesture { model.lastProblem = nil }
            }
        }
    }
}

/// Rule 1 and build step 2: nothing received for 2 s. Ranked above every
/// other curtain; the last values stay visible beneath it, greyed.
struct NoContactCurtain: View {
    let seconds: Int
    /// The next reconnect attempt, when the session is retrying (step 3).
    var retryAttempt: Int?

    var body: some View {
        ZStack {
            Color.gray.opacity(0.82)
            VStack(spacing: 10) {
                Text("NO CONTACT, \(seconds) s").font(.system(size: 64, weight: .black)).foregroundStyle(.white)
                Text("This screen is blind. The show may still be running.")
                    .font(.title2.bold()).foregroundStyle(.white)
                Text("Values beneath are from \(seconds) s ago. No command can be sent.")
                    .font(.title3).foregroundStyle(.white.opacity(0.9))
                Text(retryAttempt.map { "Reconnecting by itself (attempt \($0)). R: try now." } ?? "R: reconnect now.")
                    .font(.title3.bold()).foregroundStyle(.white)
            }
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }
}

struct FallbackCurtain: View {
    var body: some View {
        ZStack {
            // The deck's FALLBACK blue (decision 2, 2026-11-29), not red.
            Color(red: 0x1F / 255, green: 0x4E / 255, blue: 0x9B / 255).opacity(0.9)
            Text("FALLBACK ON AIR").font(.system(size: 64, weight: .black)).foregroundStyle(.white)
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }
}

/// The rundown from `show.getState` (finding 1's proposal), each item in
/// §17.1's colour. A click arms it to Preview (`preview.set`); a double
/// click cuts it to View (`view.cut`).
struct RundownPanel: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        GroupBox("Rundown") {
            VStack(alignment: .leading, spacing: 4) {
                if let items = model.show?.rundown?.items, !items.isEmpty {
                    ForEach(items) { item in row(item) }
                } else {
                    Text(model.showNote ?? "no package loaded").font(.caption).foregroundStyle(.secondary)
                }
                if model.show == nil, model.showNote == nil {
                    Text("Waiting on show.getState (a proposal: SPEC v0.4 §16 has no command that returns the rundown).")
                        .font(.caption2).foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func row(_ item: ShowStateView.Item) -> some View {
        let c = Self.color(item.state)
        return HStack(spacing: 8) {
            RoundedRectangle(cornerRadius: 3).fill(c).frame(width: 10, height: 20)
                .overlay(RoundedRectangle(cornerRadius: 3).stroke(item.state == "PLAYING" ? Color.red : .clear, lineWidth: 2))
            Text(item.id).font(.body.monospaced())
            Text(item.kind).font(.caption).foregroundStyle(.secondary)
            if let f = item.durationFrames { Text("\(f) fr").font(.caption.monospacedDigit()).foregroundStyle(.secondary) }
            if item.autoFollow == true { Image(systemName: "arrow.turn.down.right").font(.caption) }
            Spacer()
            Text(item.stateLabel).font(.caption.bold()).foregroundStyle(c)
        }
        .padding(.vertical, 2)
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { model.run(.cut(itemRef: item.id)) }
        .onTapGesture { model.run(.previewSet(itemRef: item.id)) }
        .opacity(item.state == "DONE" ? 0.6 : 1)
    }

    /// SPEC §17.1's UI indications.
    static func color(_ state: String) -> Color {
        switch state {
        case "ARMED": .yellow
        case "LIVE": .red
        case "PLAYING", "DONE": .green
        case "MISSING", "ERROR": .red
        default: .gray
        }
    }
}
