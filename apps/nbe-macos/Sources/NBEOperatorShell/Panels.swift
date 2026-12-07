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
                if let line = model.telemetry.audioCompressor {
                    CompressorControls(model: model, line: line, reductionDb: model.telemetry.masterCompressorGrDb)
                }
                let spectrum = model.telemetry.masterSpectrumDb
                let analyzer: ShellCommand = .analyzerSet(active: spectrum == nil)
                HStack {
                    Button(spectrum == nil ? "Spectrum: on" : "Spectrum: off") { model.run(analyzer) }
                        .disabled(!d.known || !model.may(analyzer)).help(model.why(analyzer))
                    Text(spectrum == nil ? "analyzer off" : "analyzer on: last second, third-octave bands")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if let spectrum { SpectrumBars(levelsDb: spectrum).frame(height: 90) }
                Text("Presets are starting points: chosen, not measured or tuned on real sources.")
                    .font(.caption2).foregroundStyle(.tertiary)
            }
        }
    }
}

/// v0.4.34: the operator's compressor controls, DAW style: a preset menu,
/// a slider per parameter (sent when let go, so a drag is one command), and
/// the transfer curve the engine applies, drawn from the tick's line.
struct CompressorControls: View {
    @ObservedObject var model: ShellModel
    let line: CompressorLine
    let reductionDb: Double?
    @State private var draft: [String: Double] = [:]

    private struct Knob { let key: String; let label: String; let range: ClosedRange<Double>; let step: Double; let unit: String }
    private static let knobs = [
        Knob(key: "thresholdDbfs", label: "Threshold", range: -60...0, step: 0.5, unit: "dBFS"),
        Knob(key: "ratio", label: "Ratio", range: 1...20, step: 0.1, unit: ":1"),
        Knob(key: "kneeDb", label: "Knee", range: 0...24, step: 0.5, unit: "dB"),
        Knob(key: "attackMs", label: "Attack", range: 5...500, step: 1, unit: "ms"),
        Knob(key: "releaseMs", label: "Release", range: 10...5000, step: 10, unit: "ms"),
    ]

    private func current(_ key: String) -> Double? {
        switch key {
        case "thresholdDbfs": line.thresholdDbfs
        case "ratio": line.ratio
        case "kneeDb": line.kneeDb
        case "attackMs": line.attackMs
        case "releaseMs": line.releaseMs
        default: nil
        }
    }

    private func change(_ key: String, _ v: Double) -> ShellCommand.CompressorChange {
        var c = ShellCommand.CompressorChange()
        switch key {
        case "thresholdDbfs": c.thresholdDbfs = v
        case "ratio": c.ratio = v
        case "kneeDb": c.kneeDb = v
        case "attackMs": c.attackMs = v
        default: c.releaseMs = v
        }
        return c
    }

    var body: some View {
        let probe: ShellCommand = .compressorSet(.init(preset: line.preset))
        let allowed = model.may(probe)
        HStack(alignment: .top, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Picker("Preset", selection: Binding(get: { line.preset }, set: { model.run(.compressorSet(.init(preset: $0))) })) {
                    ForEach(ShellCommand.compressorPresets, id: \.self) { Text($0).tag($0) }
                }
                .disabled(!allowed).help(model.why(probe))
                ForEach(Self.knobs, id: \.key) { k in
                    if let now = current(k.key) {
                        HStack {
                            Text(k.label).frame(width: 64, alignment: .leading)
                            Slider(value: Binding(get: { draft[k.key] ?? now }, set: { draft[k.key] = $0 }),
                                   in: k.range, step: k.step) { editing in
                                if !editing, let v = draft[k.key] {
                                    model.run(.compressorSet(change(k.key, v)))
                                    draft[k.key] = nil
                                }
                            }
                            .disabled(!allowed || line.preset == "off")
                            Text(String(format: k.step < 1 ? "%.1f %@" : "%.0f %@", draft[k.key] ?? now, k.unit))
                                .font(.caption.monospacedDigit()).frame(width: 72, alignment: .trailing)
                        }
                    }
                }
            }
            .frame(maxWidth: 360)
            TransferCurve(line: line, reductionDb: reductionDb).frame(width: 160, height: 160)
        }
    }
}

/// The master spectrum (v0.4.35): one bar per third-octave band, −90…0 dB,
/// with the band's centre under every other bar.
struct SpectrumBars: View {
    let levelsDb: [Double]

    var body: some View {
        VStack(spacing: 2) {
            Canvas { ctx, size in
                let n = max(levelsDb.count, 1)
                let w = size.width / CGFloat(n)
                for (i, db) in levelsDb.enumerated() {
                    let h = CGFloat(max(0, min(1, (db + 90) / 90))) * size.height
                    let r = CGRect(x: CGFloat(i) * w + 1, y: size.height - h, width: w - 2, height: h)
                    ctx.fill(Path(r), with: .color(db > -6 ? .orange : .accentColor))
                }
            }
            HStack(spacing: 0) {
                ForEach(Array(SpectrumBands.centresHz.enumerated()), id: \.offset) { i, hz in
                    Text(i % 3 == 0 ? (hz >= 1000 ? "\(Int(hz / 1000))k" : "\(Int(hz))") : "")
                        .font(.system(size: 8)).frame(maxWidth: .infinity)
                }
            }
        }
        .help("Master spectrum, the last second: third-octave bands, 25 Hz–20 kHz, −90…0 dB re full scale")
    }
}

/// The compressor's static curve: input level (x) to output level (y), both
/// −60…0 dBFS, with the unity line and the threshold marked. A dashed line
/// at the live gain reduction shows where the compressor is working.
struct TransferCurve: View {
    let line: CompressorLine
    let reductionDb: Double?

    var body: some View {
        Canvas { ctx, size in
            let lo = -60.0, hi = 0.0
            func pt(_ inDb: Double, _ outDb: Double) -> CGPoint {
                CGPoint(x: (inDb - lo) / (hi - lo) * size.width, y: size.height - (outDb - lo) / (hi - lo) * size.height)
            }
            var unity = Path(); unity.move(to: pt(lo, lo)); unity.addLine(to: pt(hi, hi))
            ctx.stroke(unity, with: .color(.secondary.opacity(0.4)), style: StrokeStyle(lineWidth: 1, dash: [3, 3]))
            guard line.preset != "off", let t = line.thresholdDbfs, let r = line.ratio, let k = line.kneeDb else { return }
            var curve = Path()
            for i in 0...120 {
                let x = lo + Double(i) * (hi - lo) / 120
                let p = pt(x, CompressorCurve.output(level: x, thresholdDbfs: t, ratio: r, kneeDb: k))
                i == 0 ? curve.move(to: p) : curve.addLine(to: p)
            }
            ctx.stroke(curve, with: .color(line.bypassed == true ? .orange : .accentColor), lineWidth: 2)
            var thr = Path(); thr.move(to: pt(t, lo)); thr.addLine(to: pt(t, hi))
            ctx.stroke(thr, with: .color(.secondary.opacity(0.5)), lineWidth: 0.5)
            if let gr = reductionDb, gr > 0.05 {
                let y = size.height * gr / (hi - lo)
                var bar = Path(); bar.move(to: CGPoint(x: size.width - 4, y: 0)); bar.addLine(to: CGPoint(x: size.width - 4, y: y))
                ctx.stroke(bar, with: .color(.orange), lineWidth: 4)
            }
        }
        .background(RoundedRectangle(cornerRadius: 4).stroke(.secondary.opacity(0.3)))
        .help("Transfer curve: input to output, −60…0 dBFS; orange bar: gain reduction now")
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
