import Foundation
import NBEProtocol

// The board's look (the operator's picture and words of 2026-12-24): "dark
// glass, warm amber from within, gold active, green next, red only for
// danger". Every piece is a pane of dark glass with a rounded, lit rim. What
// it is lit with says how it is, and why it is lit is decided here, as pure
// values that tests hold; how the light is painted is the shell's
// (`Glass.swift`).

/// A light in the glass: one colour, one meaning, in every window.
public enum Lamp: Equatable, Sendable, CaseIterable {
    /// Active: the scene on air and what is in it, the tab open, a switch on.
    /// Low in the glass it is the amber of a key that acts on the show.
    case gold
    /// Next: the Preview, and what waits in it. Present and well.
    case green
    /// Danger: the View and what goes out live, what ends it, what is wrong.
    case red
    /// Look here soon.
    case orange
    /// Going out to the audience; the slate.
    case blue
    /// Twitch.
    case purple
    /// There, with nothing to say.
    case white

    /// Words and marks in its light, on dark glass.
    public var core: BoardRGB {
        switch self {
        case .gold: BoardRGB(0xF5C469)
        case .green: BoardRGB(0x7BE495)
        case .red: BoardRGB(0xFF7468)
        case .orange: BoardRGB(0xFFA25C)
        case .blue: BoardRGB(0x8FCBFF)
        case .purple: BoardRGB(0xC9A8FF)
        case .white: BoardRGB(0xF2F2F0)
        }
    }

    /// The lamp itself: a dot, a lit segment, a pane full of it.
    public var body: BoardRGB {
        switch self {
        case .gold: BoardRGB(0xF9D475)
        case .green: BoardRGB(0x5BDD7E)
        case .red: BoardRGB(0xF0504A)
        case .orange: BoardRGB(0xFF9442)
        case .blue: BoardRGB(0x54A4F1)
        case .purple: BoardRGB(0x9A62F0)
        case .white: BoardRGB(0xCFCFCD)
        }
    }

    /// Its light deep in the glass, and what gets out round it.
    public var glow: BoardRGB {
        switch self {
        case .gold: BoardRGB(0xE8A238)
        case .green: BoardRGB(0x2FB457)
        case .red: BoardRGB(0xD32B28)
        case .orange: BoardRGB(0xE26A14)
        case .blue: BoardRGB(0x2A7BE0)
        case .purple: BoardRGB(0x7440D8)
        case .white: BoardRGB(0x8C8C8A)
        }
    }

    /// Dark glass with the light low inside it.
    public var glass: BoardRGB {
        switch self {
        case .gold: BoardRGB(0x3A2A15)
        case .green: BoardRGB(0x0E3620)
        case .red: BoardRGB(0x4A171A)
        case .orange: BoardRGB(0x45250F)
        case .blue: BoardRGB(0x172E4C)
        case .purple: BoardRGB(0x2F2047)
        case .white: BoardRGB(0x242424)
        }
    }

    /// The lamp a state lights; nil for a dark one.
    public static func of(_ role: BoardRole) -> Lamp? {
        switch role {
        case .onAir: .gold
        case .next, .ready: .green
        case .live, .fault, .armed: .red
        case .fallback: .blue
        case .warning: .orange
        case .neutral, .preparing: .white
        case .muted, .done: nil
        }
    }
}

/// How a pane is lit.
public enum GlassLight: Equatable, Sendable {
    /// Dark glass: a panel, and every key that is off or waits.
    case dark
    /// The light low inside, its rim bright: amber for the keys a show is run
    /// with (the scenes, the transitions, the library), red for one that ends
    /// something, a state's own for a state.
    case within(Lamp)
    /// Full of light, its words dark on it: gold for what is active, green
    /// for what is next.
    case full(Lamp)

    /// A key's: `lit` while its state is on; `acts` for one the show is run
    /// with, so that the hand finds it.
    public static func key(_ role: BoardRole, lit: Bool, acts: Bool = false) -> GlassLight {
        switch role {
        // What ends the show, the stream or the recording looks like it before
        // it is pressed, and fills with red while it waits for the second.
        case .live: lit || acts ? .within(.red) : .dark
        case .fault: .within(.red)
        case .armed: .full(.red)
        case .fallback: lit ? .within(.blue) : .dark
        case .next, .ready: lit ? .full(.green) : acts ? .within(.gold) : .dark
        case .warning: lit ? .full(.orange) : .dark
        case .onAir, .neutral, .preparing: lit ? .full(.gold) : acts ? .within(.gold) : .dark
        case .muted, .done: .dark
        }
    }

    public var lamp: Lamp? {
        switch self {
        case .dark: nil
        case .within(let l), .full(let l): l
        }
    }

    /// Words on a full pane are dark, all but red's.
    public var ink: BoardRGB {
        switch self {
        case .full(.red), .full(.blue), .full(.purple), .dark, .within: BoardRGB(0xF4F3F0)
        case .full: BoardRGB(0x120D04)
        }
    }

    /// What its words stand on.
    public var ground: BoardRGB {
        switch self {
        case .dark: BoardPalette.key
        case .within(let l): l.glass
        // Red full of light still takes white words.
        case .full(.red): BoardRGB(0xC4302C)
        case .full(let l): l.body
        }
    }
}

/// What a pane shows beside its words: a light in the glass, a meter at its
/// foot, split into segments where each stands for something, or a small dot
/// in its corner.
public enum LampLine: Equatable, Sendable {
    /// One segment: what it lights in, how far along it is lit, how brightly,
    /// and its share of the line.
    public struct Segment: Equatable, Sendable {
        public var lamp: Lamp?
        public var fill: Double
        public var strength: Double
        public var weight: Double

        public init(_ lamp: Lamp?, fill: Double = 1, strength: Double = 1, weight: Double = 1) {
            self.lamp = lamp
            self.fill = max(0, min(1, fill))
            self.strength = max(0, min(1, strength))
            self.weight = max(0, weight)
        }

        public var isLit: Bool { lamp != nil && fill > 0 && strength > 0 }
    }

    /// Nothing.
    case dark
    /// Simply lit: the light is in the glass, and there is nothing to measure.
    case on(Lamp)
    case segments([Segment])
    /// A bus's level, dBFS: it moves with the sound (`LiveLevels`), and is
    /// this where nothing faster is heard.
    case sound(bus: String, dbfs: Double?)
    /// The same of a voice that arrives and nobody is given (v0.4.46 row 92):
    /// one white line, never the gold of what is on the air.
    case unheard(bus: String, dbfs: Double?)
    /// The program's spectrum, the analyzer's bands, as live as `sound`.
    case spectrum([Double])
    /// Going out, or under way: lit as `on` is.
    case running(Lamp)
    /// One small dot, in the corner.
    case bead(Lamp)

    /// The line as it is drawn: a sound's in its segments, the rest as they are.
    public var drawn: LampLine {
        switch self {
        case .sound(_, let dbfs): .level(dbfs: dbfs)
        case .unheard(_, let dbfs): .along(.white, MeterRole.fraction(dbfs), of: 1)
        case .spectrum(let bands): SoundSpectrum.line(bands)
        default: self
        }
    }

    /// Whether it moves with the sound.
    public var isLive: Bool {
        switch self {
        case .sound, .unheard, .spectrum: true
        default: false
        }
    }

    /// Lit that far, 0 to 1, over `count` equal segments.
    public static func along(_ lamp: Lamp, _ v: Double, of count: Int = 4) -> LampLine {
        let n = max(1, count)
        return .segments((0..<n).map { Segment(lamp, fill: v * Double(n) - Double($0)) })
    }

    /// One segment for each thing: the lamp it lights, or nil for a dark one.
    public static func each(_ lamps: [Lamp?]) -> LampLine {
        lamps.isEmpty ? .dark : .segments(lamps.map { Segment($0) })
    }

    /// A sound's level, split where the level starts to matter: quiet, good
    /// (from -18 dB), loud (from -6), too loud (from -1).
    public static func level(dbfs: Double?) -> LampLine {
        .segments(SoundScale.zones.map { z in
            Segment(z.lamp, fill: dbfs.map { ($0 - z.from) / (z.to - z.from) } ?? 0, weight: z.weight)
        })
    }

    public var isLit: Bool {
        switch drawn {
        case .segments(let all): all.contains(where: \.isLit)
        case .on, .running, .bead: true
        default: false
        }
    }

    /// What it lights the glass itself with.
    public var glass: GlassLight {
        switch self {
        case .on(let l), .running(let l): .within(l)
        default: .dark
        }
    }

    /// What it measures, drawn at the foot; nil for one that measures nothing.
    public var meter: [Segment]? {
        guard case .segments(let all) = drawn, !all.isEmpty else { return nil }
        return all
    }

    /// The colour the most of it is lit in.
    public var lamp: Lamp? {
        switch drawn {
        case .on(let l), .running(let l), .bead(let l): return l
        case .segments(let all):
            var shares: [(Lamp, Double)] = []
            for s in all where s.isLit {
                let share = s.weight * s.fill * s.strength
                if let i = shares.firstIndex(where: { $0.0 == s.lamp! }) { shares[i].1 += share } else { shares.append((s.lamp!, share)) }
            }
            return shares.max { $0.1 < $1.1 }?.0
        default: return nil
        }
    }
}

/// Where a level starts to matter, and how much of the line each part gets:
/// half for the quiet, the rest where a hand on a fader works.
public enum SoundScale {
    public struct Zone: Equatable, Sendable {
        public let from: Double, to: Double, weight: Double
        public let lamp: Lamp
    }

    public static let zones = [
        Zone(from: -60, to: -18, weight: 0.52, lamp: .green), Zone(from: -18, to: -6, weight: 0.26, lamp: .green),
        Zone(from: -6, to: -1, weight: 0.14, lamp: .orange), Zone(from: -1, to: 0, weight: 0.08, lamp: .red),
    ]

    public static func lamp(_ dbfs: Double) -> Lamp { (zones.last { dbfs >= $0.from } ?? zones[0]).lamp }
}

/// The program's sound as a flat spectrograph: ten segments, one an octave
/// (three of the analyzer's third-octave bands each), brighter as louder.
public enum SoundSpectrum {
    /// Quieter than this an octave is dark, dBFS.
    public static let floor = -72.0
    /// At this an octave is at its brightest.
    public static let full = -18.0

    public static func line(_ bandsDb: [Double]) -> LampLine {
        guard bandsDb.count >= 3 else { return .dark }
        return .segments(stride(from: 0, to: bandsDb.count, by: 3).map { i in
            let loudest = bandsDb[i..<min(i + 3, bandsDb.count)].max() ?? floor
            let v = max(0, min(1, (loudest - floor) / (full - floor)))
            return .init(.green, strength: v < 0.02 ? 0 : 0.15 + 0.85 * v)
        })
    }
}

/// The last two minutes of the engine's work, ten seconds a segment, newest
/// at the right: dark while every frame was on time, amber where one took
/// longer than its time, red where one was dropped. It says "something went
/// wrong a minute ago" to a glance that was elsewhere when it did.
public struct FrameLog: Equatable, Sendable {
    public static let slots = 12
    public static let slotSeconds = 10.0

    enum Mark: Int, Comparable, Sendable {
        case well, late, dropped
        static func < (a: Mark, b: Mark) -> Bool { a.rawValue < b.rawValue }
    }

    private(set) var marks = [Mark](repeating: .well, count: slots)
    /// The slot the newest mark stands for, in whole slots of the clock.
    private var slot: Int?
    private var droppedBefore: Int?

    public init() {}

    /// One telemetry tick: the slowest frame's work in ms, and every frame
    /// dropped since the engine started.
    public mutating func heard(workMs: Double?, droppedTotal: Int?, frameMs: Double, at now: Date) {
        advance(to: now)
        var mark = Mark.well
        if let workMs, workMs > frameMs { mark = .late }
        if let total = droppedTotal {
            // A total that went down is another engine's: nothing to compare.
            if let before = droppedBefore, total > before { mark = .dropped }
            droppedBefore = total
        }
        marks[Self.slots - 1] = max(marks[Self.slots - 1], mark)
    }

    private mutating func advance(to now: Date) {
        let s = Int((now.timeIntervalSince1970 / Self.slotSeconds).rounded(.down))
        if let slot, s > slot {
            let by = min(Self.slots, s - slot)
            marks = Array(marks.dropFirst(by)) + [Mark](repeating: .well, count: by)
        }
        slot = max(slot ?? s, s)
    }

    public var line: LampLine {
        .segments(marks.map { m in
            switch m {
            case .well: .init(nil)
            case .late: .init(.orange, strength: 0.8)
            case .dropped: .init(.red)
            }
        })
    }

    /// In words; nil with nothing to say.
    public var words: String? {
        guard let i = marks.lastIndex(where: { $0 != .well }) else { return nil }
        let ago = (Self.slots - 1 - i) * Int(Self.slotSeconds)
        return (marks[i] == .dropped ? "a frame dropped " : "a frame ran late ") + (ago == 0 ? "just now" : "\(ago) s ago")
    }
}

/// The room left to record in, as a gauge: four segments, an hour each.
public enum RecordRoom {
    public static let hours = 4

    public static func line(minutesLeft: Int?, _ lamp: Lamp) -> LampLine {
        guard let minutesLeft else { return .on(lamp) }
        return .along(lamp, Double(max(0, minutesLeft)) / Double(hours * 60), of: hours)
    }

    public static func words(minutesLeft: Int?) -> String? {
        guard let m = minutesLeft, m >= 0 else { return nil }
        if m >= hours * 60 { return "over \(hours) hours of room left" }
        return m >= 60 ? "\(m / 60) h \(m % 60) min of room left" : "\(m) min of room left"
    }

    /// The guests in files of their own beside the recording (v0.4.46 row 94).
    public static func guests(_ take: RecordTake?) -> String? {
        guard take?.state == "recording" else { return nil }
        let n = (take?.guests ?? []).filter { $0.ended == nil }.count
        return n == 0 ? nil : n == 1 ? "1 guest file" : "\(n) guest files"
    }
}

/// The rundown as one line of light: a segment for each scene, as long as
/// its plan. What has aired is dim, the scene on air is gold as far as it has
/// run, the one waiting in the Preview is green, the rest is dark.
public enum RundownLine {
    /// A scene with no plan still gets a segment, the average of the others; a
    /// skipped one has none, unless it was put on air by hand.
    public static func line(items all: [ShowStateView.Item], viewItem: String?, previewItem: String?,
                            startFrame: Int?, masterFrame: Int?, running: Bool) -> LampLine {
        let items = all.filter { $0.skipped != true || $0.id == viewItem || $0.id == previewItem }
        guard running, !items.isEmpty else { return .dark }
        let plans = items.map { TimingLane.plan($0).map(Double.init) }
        let known = plans.compactMap { $0 }
        let usual = known.isEmpty ? 1 : known.reduce(0, +) / Double(known.count)
        let least = usual / 4
        let on = items.firstIndex { $0.id == viewItem }
        return .segments(items.enumerated().map { i, item in
            let weight = max(least, plans[i] ?? usual)
            if i == on {
                return .init(.gold, fill: SceneTile.progress(item, startFrame: startFrame, masterFrame: masterFrame) ?? 1, weight: weight)
            }
            if item.id == previewItem { return .init(.green, weight: weight) }
            if let on, i < on { return .init(.white, strength: 0.32, weight: weight) }
            return .init(nil, weight: weight)
        })
    }
}

// MARK: - The top bar

/// One piece of the top bar: a mark with a word under it, a meter at its foot,
/// and what a hand over it reads. The bar shows how things are and changes
/// nothing (v0.4.46 row 79): a press on any piece holds open what it knows,
/// until pressed again, and that says where its keys are.
public struct TopBarCell: Equatable, Sendable, Identifiable {
    public enum Kind: String, CaseIterable, Sendable {
        case host, guests, cameras, sound, chat, record, stream, engine, destination, safety
    }

    public enum Opens: Equatable, Sendable {
        /// What it knows, in the glass below.
        case details
        /// The chat, in the library.
        case chat
    }

    public struct Detail: Equatable, Sendable, Identifiable {
        public let name: String, value: String
        public var lamp: Lamp?
        public var id: String { name }
    }

    /// A small round lamp beside a mark: one for each guest, one for the host.
    public enum Dot: Equatable, Sendable {
        /// No one there.
        case dark
        /// There, and quiet: muted.
        case dim(Lamp)
        case lit(Lamp)
    }

    public let kind: Kind
    /// Under the mark: what it is, or how it is where that is the news ("LIVE 4:05").
    public var tag: String
    /// The thing's name, and how it is: "Microphone", "live".
    public let name: String
    public var words: String
    /// The mark lit in a lamp's colour; nil in plain grey.
    public var lamp: Lamp?
    /// The mark at full strength; a thing that is not there is dimmed.
    public var present = true
    /// The mark struck through: the microphone muted.
    public var struck = false
    public var dots: [Dot] = []
    /// Guests past the lamps there is room for.
    public var more = 0
    /// The sound cell's small meters, 0 to 1, one a bus.
    public var bars: [Double] = []
    /// The engine's gauge, 0 to 1.
    public var gauge: Double?
    public var line: LampLine = .dark
    /// Something is wrong or wants a look: a mark that is not a colour.
    public var alert: BoardRole?
    public var opens: Opens = .details
    /// What the piece knows, a line each: read under a hovering hand, or
    /// held open by a press.
    public var details: [Detail] = []
    /// Where the keys are that change it, in plain words.
    public var keys: String?

    public var id: String { kind.rawValue }

    init(_ kind: Kind, _ name: String, _ words: String) {
        self.kind = kind
        self.name = name
        self.words = words
        tag = switch kind {
        case .host: "MIC"
        case .guests: "GUESTS"
        case .cameras: "CAMERAS"
        case .sound: "SOUND"
        case .chat: "CHAT"
        case .record: "REC OFF"
        case .stream: "STREAM OFF"
        case .engine: "ENGINE"
        case .destination: "DESTINATION"
        case .safety: "PREVIEW"
        }
    }
}

public enum TopBar {
    /// The buses the sound cell's bars show, the program's last.
    public static let buses = ["mic", "guest", "clip", "music", "sfx", "master"]
    /// The most guests that get a lamp of their own.
    public static let maxDots = 4

    /// The bar, left to right.
    /// - rows: the IN column's rows, so one thing has one name everywhere.
    /// - previewOn: the Preview monitor, which sets the safety (principle 4).
    /// - frames: the engine's last two minutes, as this board heard them.
    public static func cells(status s: StatusSnapshot, telemetry t: Telemetry, show: ShowStateView?, rows: [InputRow],
                             previewOn: Bool, slate: Slate = .off, frames: FrameLog = FrameLog(), rate: Int = 30,
                             chat: ChatGlance = ChatGlance(), mutedTalk: Bool = false, now: Date = Date()) -> [TopBarCell] {
        [host(s, rows, mutedTalk), guests(rows), cameras(rows), sound(t), self.chat(chat), record(s, t, now),
         stream(s, t, now), engine(t, frames, rate), destination(s, t, show), safety(previewOn: previewOn, slate: slate)]
    }

    static func host(_ s: StatusSnapshot, _ rows: [InputRow], _ mutedTalk: Bool = false) -> TopBarCell {
        guard let mic = rows.first(where: { $0.kind == .microphone }), mic.role != .done else {
            var c = TopBarCell(.host, "Microphone", "none")
            c.present = false
            return c
        }
        var c = TopBarCell(.host, mic.name, mic.detail)
        if s.talkback != nil {
            c.dots = [.lit(.orange)]
            c.line = .along(.orange, MeterRole.fraction(mic.level))
        } else if mic.role == .warning || mic.role == .preparing {
            // It has no device to hear with.
            c.dots = [.lit(.orange)]
        } else if mic.role == .muted {
            c.struck = true
            c.tag = "MIC OFF"
            c.dots = [.dark]
            if mutedTalk {
                c.words = MutedTalk.words
                c.alert = .warning
                c.dots = [.lit(.orange)]
                c.line = .on(.orange)
            }
        } else {
            c.dots = [.lit(.green)]
            c.line = .sound(bus: "mic", dbfs: mic.level)
        }
        c.keys = "\(mic.muted ? "UNMUTE" : "MUTE") is on its row, at the left, and on the key M"
        return c
    }

    static func guests(_ rows: [InputRow]) -> TopBarCell {
        let guests = rows.filter { $0.kind == .guest }
        guard !guests.isEmpty else {
            var c = TopBarCell(.guests, "Guests", "none in this show")
            c.present = false
            return c
        }
        let words = guests.map { "\($0.name) \($0.detail)" }.joined(separator: ", ")
        var c = TopBarCell(.guests, guests.count == 1 ? "Guest" : "Guests", words)
        c.dots = guests.prefix(maxDots).map { g in
            switch g.role {
            case .done: .dark
            case .muted: .dim(.green)
            case .warning: .lit(.orange)
            default: .lit(.green)
            }
        }
        c.more = max(0, guests.count - maxDots)
        c.present = guests.contains { $0.role != .done }
        c.line = tally(guests)
        c.details = guests.map { .init(name: $0.name, value: $0.detail, lamp: tallyLamp($0)) }
        // A guest called over and not arriving: the lamp says it, and so does a mark.
        if guests.contains(where: { $0.role == .warning }) { c.alert = .warning }
        c.keys = "TALK and MUTE are on each guest's row, at the left"
        return c
    }

    static func cameras(_ rows: [InputRow]) -> TopBarCell {
        let cams = rows.filter { $0.kind == .camera }
        guard !cams.isEmpty else {
            var c = TopBarCell(.cameras, "Cameras", "none")
            c.present = false
            return c
        }
        var c = TopBarCell(.cameras, cams.count == 1 ? cams[0].name : "Cameras",
                           cams.count == 1 ? cams[0].detail : cams.map { "\($0.name) \($0.detail)" }.joined(separator: ", "))
        c.line = tally(cams)
        c.details = cams.map { .init(name: $0.name, value: $0.detail, lamp: tallyLamp($0)) }
        c.keys = "Each camera is chosen on its row, at the left"
        if cams.contains(where: { $0.role == .warning }) { c.alert = .warning }
        return c
    }

    /// The tally, a segment for each: gold on air, green next, orange in
    /// trouble, dark otherwise.
    static func tally(_ rows: [InputRow]) -> LampLine { .segments(rows.map { .init(tallyLamp($0), strength: 0.75) }) }

    static func tallyLamp(_ row: InputRow) -> Lamp? {
        switch row.role {
        case .onAir: .gold
        case .next: .green
        case .warning: .orange
        default: nil
        }
    }

    static func sound(_ t: Telemetry) -> TopBarCell {
        let peaks = t.busPeakDbfs ?? [:]
        let master = peaks["master"] ?? nil
        let loud = LoudnessMeter(t)
        if t.audioDevice?.state == "lost" {
            var c = TopBarCell(.sound, "Sound", "the speakers are lost; record and stream keep the mix")
            c.bars = buses.map { MeterRole.fraction(peaks[$0] ?? nil) }
            c.line = .on(.red)
            c.alert = .fault
            return c
        }
        let level = master.map { $0 > -60 ? String(format: "peak %.0f dB", $0) : "silent" } ?? "no reading"
        var c = TopBarCell(.sound, "Sound", loud.lit ? "\(level), \(loud.caption)" : level)
        c.bars = buses.map { MeterRole.fraction(peaks[$0] ?? nil) }
        // The engine's analyzer costs a little, so it is asked for.
        c.line = t.masterSpectrumDb.map(LampLine.spectrum) ?? .sound(bus: "master", dbfs: master)
        c.details = [.init(name: "Peak", value: level.replacingOccurrences(of: "peak ", with: "")), .init(name: "Loudness", value: loud.lit ? loud.caption : "nothing to measure", lamp: Lamp.of(loud.role))]
        c.keys = "Its keys are under SOUND, at the right. Held open, the line is its spectrum, low notes at the left"
        c.present = master != nil
        if loud.role == .warning { c.alert = .warning }
        return c
    }

    /// The viewers' chat (v0.4.46 row 48): lit while something is written
    /// that was not read yet.
    static func chat(_ g: ChatGlance) -> TopBarCell {
        var c = TopBarCell(.chat, "Chat", "not connected")
        c.opens = .chat
        c.present = g.rooms.contains { $0.state == "open" }
        c.keys = g.rooms.isEmpty ? "Press to choose whose chat to read" : "Press to read it"
        guard !g.rooms.isEmpty else { return c }
        let telling = ChatPlaces.telling(g.rooms)
        if let room = telling, room.state != "joining" {
            c.words = room.why ?? "away"
            c.alert = .warning
        } else if c.present {
            c.words = g.new ? "new messages" : "open, nothing new"
        } else {
            c.words = telling?.why ?? "joining"
        }
        if c.present { c.line = g.new ? .on(.gold) : .bead(.green) }
        return c
    }

    static func record(_ s: StatusSnapshot, _ t: Telemetry, _ now: Date) -> TopBarCell {
        let state = OperatorView.pick(telemetry: t.recordState, status: s.recordState)
        let on = ["recording", "starting", "held"].contains(state ?? "")
        let out = BoardSignals.output(state, showState: OperatorView.pick(telemetry: t.showState, status: s.showState), engineConnected: t.engineConnected)
        var c = TopBarCell(.record, "Recording", words(out, since: BoardSignals.liveFor(t.recordLiveSince, now: now),
                                                       on: "recording", why: OperatorView.pick(telemetry: t.recordFailure, status: s.recordFailure)))
        light(&c, out.0, on: .red, line: RecordRoom.line(minutesLeft: t.recordMinutesLeft, .red))
        if on, let room = RecordRoom.words(minutesLeft: t.recordMinutesLeft) { c.words += ", " + room }
        c.tag = tag(out.0, on: "REC", off: "REC OFF", since: BoardSignals.liveFor(t.recordLiveSince, now: now))
        c.keys = keys(on ? "STOP REC" : "START REC", on: on, s, t)
        if c.keys == ShowStep.outputsWait { c.present = c.alert != nil }
        return c
    }

    static func stream(_ s: StatusSnapshot, _ t: Telemetry, _ now: Date) -> TopBarCell {
        let state = OperatorView.pick(telemetry: t.streamState, status: s.streamState)
        let on = ["live", "starting", "reconnecting"].contains(state ?? "")
        if !on, let finishing = StreamDelay.finishing(t.streamDrainLeftMs) {
            // v0.4.46 row 15: still going out, and nothing to press until it ends.
            var c = TopBarCell(.stream, "Stream", finishing)
            c.lamp = .blue
            c.line = .running(.blue)
            c.tag = "ENDING"
            return c
        }
        let out = BoardSignals.output(state, showState: OperatorView.pick(telemetry: t.showState, status: s.showState), engineConnected: t.engineConnected)
        let base = words(out, since: BoardSignals.liveFor(t.streamLiveSince, now: now), on: "live",
                         why: OperatorView.pick(telemetry: t.streamFailure, status: s.streamFailure))
        var c = TopBarCell(.stream, "Stream", [base, on ? StreamDelay.behind(s.streamDelaySeconds) : nil].compactMap { $0 }.joined(separator: ", "))
        light(&c, out.0, on: .blue, line: .running(.blue))
        // v0.4.46 row 42: live, and not everywhere it should be.
        if out.0 == .live, let trouble = StreamPlaces.trouble(t.streamPlaces) {
            c.words += ", " + trouble
            light(&c, .warning, on: .blue, line: .running(.orange))
        }
        c.tag = tag(out.0, on: "LIVE", off: "STREAM OFF", since: BoardSignals.liveFor(t.streamLiveSince, now: now))
        c.keys = keys(on ? "END STREAM" : "START STREAM", on: on, s, t)
        if c.keys == ShowStep.outputsWait { c.present = c.alert != nil }
        return c
    }

    /// Where an output's key is, or what it waits for: the show it would carry.
    private static func keys(_ key: String, on: Bool, _ s: StatusSnapshot, _ t: Telemetry) -> String {
        on || ShowStep.outputsMayStart(OperatorView.pick(telemetry: t.showState, status: s.showState)) ? "\(key) is at the right" : ShowStep.outputsWait
    }

    /// An output's word under its mark: the news, with how long it has gone on.
    private static func tag(_ role: BoardRole, on: String, off: String, since: String?) -> String {
        switch role {
        case .live: since.map { "\(on) \($0)" } ?? on
        case .preparing: "STARTING"
        case .warning: "TROUBLE"
        case .fault: "FAILED"
        default: off
        }
    }

    private static func words(_ out: (BoardRole, String), since: String?, on: String, why: String?) -> String {
        switch out.0 {
        case .live: since.map { "\(on) \($0)" } ?? on
        case .fault: why ?? "failed"
        default: out.1 == BoardSignals.configured ? "off" : out.1.lowercased()
        }
    }

    private static func light(_ c: inout TopBarCell, _ role: BoardRole, on lamp: Lamp, line: LampLine) {
        switch role {
        case .live:
            c.lamp = lamp
            c.line = line
        case .preparing: c.line = .bead(.white)
        case .warning:
            c.lamp = .orange
            c.line = .running(.orange)
            c.alert = .warning
        case .fault:
            c.lamp = .red
            c.alert = .fault
        default: break
        }
    }

    /// The engine: how much of each frame's time its slowest frame took, and
    /// the room left to record in.
    static func engine(_ t: Telemetry, _ frames: FrameLog, _ rate: Int) -> TopBarCell {
        guard t.engineConnected != false, let work = t.frameWorkMsMax, work >= 0 else {
            var c = TopBarCell(.engine, "Engine", t.engineConnected == false ? "not answering" : "no reading yet")
            c.present = false
            if t.engineConnected == false { c.alert = .fault }
            return c
        }
        let share = work * Double(max(1, rate)) / 1000
        let free = t.recordSpaceMib.map { String(format: "%.0f GB free", $0 / 1024) }
        let dropped = t.droppedFramesTotal ?? 0
        var c = TopBarCell(.engine, "Engine", ["busy \(Int((share * 100).rounded()))% of each frame",
                                               dropped > 0 ? "\(dropped) dropped" : nil, free].compactMap { $0 }.joined(separator: ", "))
        c.gauge = max(0, min(1, share))
        c.line = frames.line
        c.details = [.init(name: "Slowest frame", value: String(format: "%.1f of %.1f ms", work, 1000 / Double(max(1, rate))),
                           lamp: share >= 1 ? .red : share > 0.8 ? .orange : .green),
                     .init(name: "Dropped", value: dropped == 0 ? "none" : "\(dropped) since it started", lamp: dropped == 0 ? nil : .red),
                     .init(name: "Last two minutes", value: frames.words ?? "every frame on time", lamp: frames.words == nil ? nil : .orange)]
        if let free { c.details.append(.init(name: "Disk", value: free)) }
        if let cpu = t.engineCpuPercent, cpu >= 0 { c.details.append(.init(name: "Processor", value: "\(Int(cpu.rounded()))% of one core")) }
        // Which of the Mac's two graphics chips draws the show.
        if let gpu = t.gpu, gpu.adapter != "none" { c.details.append(.init(name: "Graphics", value: gpu.adapter)) }
        if let low = BoardSignals.lowDisk(t) {
            c.alert = low.role
            c.line = .on(low.role == .fault ? .red : .orange)
            c.words = "nearly out of room to record: \(low.words)"
        } else if share >= 1 {
            c.alert = .warning
        }
        return c
    }

    /// Where the stream goes. Set is not the same as proven: the words say so.
    static func destination(_ s: StatusSnapshot, _ t: Telemetry, _ show: ShowStateView? = nil) -> TopBarCell {
        let state = OperatorView.pick(telemetry: t.streamState, status: s.streamState)
        let out = BoardSignals.output(state, showState: OperatorView.pick(telemetry: t.showState, status: s.showState), engineConnected: t.engineConnected)
        var c = TopBarCell(.destination, "Destination", "none until a show is loaded")
        if let places = StreamPlaces.lines(show?.streamPlaces, t.streamPlaces, stream: state) {
            c.details = places.map { .init(name: $0.title, value: $0.word, lamp: Lamp.of($0.role)) }
            c.keys = "Each has its key at the right, under the stream"
        }
        switch out.0 {
        case .live:
            c.words = "receiving the stream"
            c.line = .bead(.green)
        case .preparing: c.words = "connecting"
        case .warning:
            c.words = "reconnecting"
            c.line = .bead(.orange)
            c.alert = .warning
        case .fault:
            c.words = "refused or lost"
            c.line = .bead(.red)
            c.alert = .fault
        default:
            if out.1 == BoardSignals.configured {
                c.words = "set, and tried when the stream starts"
                c.line = .bead(.green)
            } else {
                c.present = false
            }
        }
        return c
    }

    /// Principle 4: the monitors showing set the safety.
    static func safety(previewOn: Bool, slate: Slate) -> TopBarCell {
        if slate.on {
            // While it is up this is about it (v0.4.46 row 73).
            var c = TopBarCell(.safety, "Slate", "on air. \(slate.why)")
            c.tag = "SLATE"
            c.lamp = .blue
            c.line = .on(.blue)
            c.keys = slate.comesOff ? "SLATE OFF is beside the Preview, and on the key S" : slate.ends
            return c
        }
        var c = TopBarCell(.safety, "Safety", previewOn ? "on: scenes wait in the Preview first" : "off: a scene you click goes straight to air")
        c.line = previewOn ? .bead(.green) : .on(.red)
        if !previewOn { c.tag = "NO PREVIEW" }
        c.keys = previewOn ? "The eye on the Preview turns it off" : "The eye where the Preview was turns it on"
        return c
    }

    // MARK: The globe

    /// The bar's far right: this board's line to the show.
    public struct Link: Equatable, Sendable {
        /// How it is, in full: read under a hovering hand.
        public let words: String
        /// Said beside the globe at all times, in a word or two; nil while
        /// there is nothing to say.
        public let said: String?
        public let lamp: Lamp?
        public let alert: BoardRole?
        public var loud: Bool { said != nil }
    }

    public static func link(_ c: ShellModel.Connection) -> Link {
        switch c {
        case .connected: Link(words: "connected to the show", said: nil, lamp: nil, alert: nil)
        case .fixture: Link(words: "a drawing, not a show", said: nil, lamp: nil, alert: nil)
        case .connecting: Link(words: "connecting to the show", said: "connecting…", lamp: .white, alert: nil)
        case .disconnected: Link(words: "not connected to the show", said: "not connected", lamp: .orange, alert: .warning)
        case .lost: Link(words: "lost contact with the show; it may still be running", said: "LOST CONTACT", lamp: .red, alert: .fault)
        case .failed(let why): Link(words: "failed: \(why)", said: "FAILED", lamp: .red, alert: .fault)
        }
    }

    // MARK: Where the pieces go

    /// Each piece's width at the picture's size. They touch: the gap between
    /// two is theirs, half each.
    public static func width(_ c: TopBarCell) -> Double {
        switch c.kind {
        case .host: 122
        case .guests: 76 + 17 * Double(max(1, c.dots.count)) + (c.more > 0 ? 20 : 0)
        case .cameras: 90
        case .sound: 134
        case .chat: 100
        case .record: 97
        case .stream: 101
        case .engine: 97
        case .destination, .safety: 90
        }
    }

    /// The bar's pieces, left to right: the name's blank piece, the marks,
    /// the globe's blank piece. The marks take their own widths where they
    /// fit (larger on a wide screen), and are narrowed by one factor where
    /// they do not; the blanks share what is left, the name's a little the
    /// wider. The bar never scrolls and drops no piece.
    public struct Plan: Equatable, Sendable {
        public let scale: Double
        public let name: Double
        public let widths: [Double]
        public let globe: Double
        public var whole: Double { name + widths.reduce(0, +) + globe }
        public func x(_ i: Int) -> Double { name + widths.prefix(i).reduce(0, +) }
    }

    public static func plan(_ cells: [TopBarCell], width: Double, nameLeast: Double, globeLeast: Double) -> Plan {
        let natural = cells.map(Self.width).reduce(0, +)
        guard natural > 0 else { return Plan(scale: 1, name: width - globeLeast, widths: [], globe: globeLeast) }
        let scale = max(0.4, min(1.25, (width - nameLeast - globeLeast) / natural))
        let widths = cells.map { (Self.width($0) * scale).rounded(.down) }
        let spare = max(0, width - nameLeast - globeLeast - widths.reduce(0, +))
        // The marks sit in the middle of the window where there is room.
        let name = nameLeast + max(0, min(spare, spare / 2 + (globeLeast - nameLeast) / 2)).rounded(.down)
        return Plan(scale: scale, name: name, widths: widths, globe: width - name - widths.reduce(0, +))
    }
}

extension SceneTile {
    /// How far through its time the scene on air is, 0 to 1: a clip's length,
    /// a live scene's plan; nil without either (its light is simply on).
    public static func progress(_ item: ShowStateView.Item, startFrame: Int?, masterFrame: Int?) -> Double? {
        guard let plan = TimingLane.plan(item), let start = startFrame, let now = masterFrame, now >= start else { return nil }
        return min(1, Double(now - start) / Double(plan))
    }
}
