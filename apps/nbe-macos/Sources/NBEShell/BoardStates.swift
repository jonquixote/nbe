import Foundation
import NBEProtocol

// Board v2 (2026-12-04, the operator's design notes): one table of states,
// each with a color (`BoardPalette`) and a second cue that is not color,
// and the status banner's tiles built from it.

/// The cue that carries a state without color: what the icon does, and the
/// word under it. Every role has one, so the board reads in grayscale.
public enum BoardCue: Equatable, Sendable {
    /// A solid tile and a ● dot: on air.
    case filled
    /// An outlined icon: ready, next.
    case outline
    /// A diagonal slash through the icon: muted.
    case slash
    /// A spinner (a static "…" under Reduce Motion): preparing.
    case spinner
    /// A slow pulse: armed, waiting for its second press.
    case pulse
    /// A ▲ beside the word: a warning.
    case triangle
    /// A ⛔ beside the word, the tile outlined rather than filled: a fault.
    case octagon
    /// The window's frame: the fallback.
    case frame
    /// A hollow icon: off, or nothing to say.
    case hollow
    /// Dimmed: over.
    case dimmed
}

/// The table: each role's cue and default word.
public enum BoardStateTable {
    public static func cue(_ role: BoardRole) -> BoardCue {
        switch role {
        case .onAir: .filled
        case .next, .ready: .outline
        case .muted: .slash
        case .preparing: .spinner
        case .armed: .pulse
        case .warning: .triangle
        case .fault: .octagon
        case .fallback: .frame
        case .neutral: .hollow
        case .done: .dimmed
        }
    }

    public static func word(_ role: BoardRole) -> String {
        switch role {
        case .onAir: "LIVE"
        case .next: "NEXT"
        case .ready: "READY"
        case .muted: "MUTED"
        case .preparing: "STARTING"
        case .armed: "CONFIRM"
        case .warning: "WARNING"
        case .fault: "FAILED"
        case .fallback: "FALLBACK"
        case .neutral: "OFF"
        case .done: "DONE"
        }
    }
}

/// The show's status at the left of the banner: its word, colored.
public enum ShowStatus {
    public static func of(_ showState: String?) -> (role: BoardRole, word: String) {
        switch showState {
        case "RUNNING": (.onAir, "RUNNING")
        case "READY", "LOADED": (.ready, showState!)
        case "LOADING": (.preparing, "LOADING")
        case "ERROR": (.fault, "ERROR")
        case "STOPPED": (.neutral, "STOPPED")
        case nil: (.neutral, "—")
        case let s?: (.neutral, s)
        }
    }
}

/// The banner's tiles.
public enum BannerTileKind: String, CaseIterable, Codable, Sendable {
    case rec, stream, sfx, clip, hostMic, guests, cameras, disk, network, dynamics, loudness

    /// The item's name where the operator picks items.
    public var title: String {
        switch self {
        case .rec: "Recording"
        case .stream: "Stream"
        case .sfx: "Sound effects"
        case .clip: "Clip audio"
        case .hostMic: "Host mic"
        case .guests: "Guests"
        case .cameras: "Cameras"
        case .disk: "Disk (when low)"
        case .network: "Network (when unwell)"
        case .dynamics: "Master dynamics (compressor, auto-level)"
        case .loudness: "Programme loudness (meter)"
        }
    }
}

/// One banner item: an icon and a one-word caption, colored by its role.
/// The name and the detail (`label`, `value`) go to the tooltip and the
/// accessibility label, not onto the banner: the banner is icons first.
public struct BannerTile: Equatable, Sendable, Identifiable {
    public let id: String
    public let kind: BannerTileKind
    /// The outline SF Symbol; `BannerTiles.glyph` picks the filled or
    /// slashed form for the role.
    public let symbol: String
    public let label: String
    public let value: String
    public let role: BoardRole
    /// The short text under the icon (the label unless set).
    public var caption: String
    /// Drawn at full strength. Off items (nothing connected, nothing
    /// playing) are dimmed; a configured output that is idle is not.
    public var lit: Bool
    /// A level bar under the icon, 0…1, and a mark on it (the loudness
    /// meter: the reading and the target); nil for items with no bar.
    public var meter: Double?
    public var meterMark: Double?

    public init(id: String, kind: BannerTileKind, symbol: String, label: String, value: String, role: BoardRole, caption: String? = nil, lit: Bool? = nil,
                meter: Double? = nil, meterMark: Double? = nil) {
        self.meter = meter
        self.meterMark = meterMark
        self.id = id
        self.kind = kind
        self.symbol = symbol
        self.label = label
        self.value = value
        self.role = role
        self.caption = caption ?? label
        self.lit = lit ?? (role != .neutral)
    }
}

/// The slashed symbol for a muted item: every icon an item can mute has a
/// real slashed form here (SF Symbols has no slash for every icon).
public func mutedSymbol(_ symbol: String) -> String {
    switch symbol {
    case "video": "video.slash"
    case "speaker.wave.2": "speaker.slash"
    default: "mic.slash"
    }
}

/// The banner's sets (the operator picks one in the Board menu; picking and
/// cloning tiles comes with saved layouts). Safety alerts are not tiles: they
/// are the bars, always on.
public enum BannerPreset: String, CaseIterable, Sendable {
    case rehearsal, show, minimal
    /// The operator's own items and icons (board v2 PR 7).
    case custom

    public var title: String {
        switch self {
        case .rehearsal: "Rehearsal (everything)"
        case .show: "Show"
        case .minimal: "Minimal"
        case .custom: "Custom (Board Layouts window)"
        }
    }

    /// The fixed presets' items; custom's come from its saved choices.
    public var kinds: [BannerTileKind] {
        switch self {
        case .rehearsal, .custom: BannerTileKind.allCases
        case .show: [.rec, .stream, .hostMic, .guests, .cameras, .sfx, .clip, .loudness, .dynamics, .disk]
        case .minimal: [.rec, .stream, .hostMic, .guests]
        }
    }
}

/// One banner item the operator chose, and its icon (nil: the default).
public struct BannerChoice: Codable, Equatable, Sendable, Identifiable {
    public var kind: BannerTileKind
    public var icon: String?
    public var id: String { kind.rawValue }

    public init(kind: BannerTileKind, icon: String? = nil) {
        self.kind = kind
        self.icon = icon
    }
}

/// The icons an item may use (board v2 PR 7). Each has a filled form for on
/// air (`BannerTiles.filled`), so the second cue survives the choice; the
/// first is the default.
public enum BannerIcons {
    public static func options(_ kind: BannerTileKind) -> [String] {
        switch kind {
        case .rec: ["record.circle", "circle.circle"]
        case .stream: ["antenna.radiowaves.left.and.right.circle", "network"]
        case .sfx: ["speaker.wave.2", "speaker.wave.3", "bell"]
        case .clip: ["film", "play.rectangle", "tv"]
        case .hostMic: ["mic", "mic.circle", "person.crop.circle"]
        case .guests: ["person.wave.2", "mic.circle", "person.crop.circle"]
        case .cameras: ["video", "video.circle", "camera"]
        case .disk: ["internaldrive"]
        case .network: ["network"]
        case .dynamics: ["dial.low", "dial.medium", "waveform.circle"]
        case .loudness: ["gauge.with.needle", "dial.high", "chart.bar"]
        }
    }
}

public enum BannerTiles {
    /// A live input is fresh when its newest picture is younger than this.
    public static let freshMs = 500.0
    /// An item's width bounds: every item shows; the captions stay readable.
    public static let minWidth = 56.0
    public static let maxWidth = 112.0
    /// The space between items: none, they are pieces side by side.
    public static let gap = 0.0

    /// The width each of `count` items gets in `available` points, so the
    /// whole row shows at once (an at-a-glance banner never scrolls).
    public static func tileWidth(available: Double, count: Int, gap: Double = BannerTiles.gap) -> Double {
        guard count > 0 else { return maxWidth }
        let w = (available - gap * Double(count - 1)) / Double(count)
        return max(minWidth, min(maxWidth, w.rounded(.down)))
    }

    public static func compute(_ kinds: [BannerTileKind], status: StatusSnapshot, telemetry t: Telemetry, now: Date = Date()) -> [BannerTile] {
        all(kinds, status: status, telemetry: t, now: now)
            .filter { !([.disk, .network].contains($0.kind) && $0.role == .neutral) }
    }

    /// Every item of `kinds`, quiet ones included (the health panel's rows).
    public static func all(_ kinds: [BannerTileKind], status: StatusSnapshot, telemetry t: Telemetry, now: Date = Date()) -> [BannerTile] {
        kinds.flatMap { tiles($0, status, t, now) }
    }

    /// How long an output has been live, from its live-since clock.
    public static func liveFor(_ since: Double?, now: Date) -> String? {
        guard let since else { return nil }
        return BoardTime.clock(max(0, Int(now.timeIntervalSince1970 - since / 1000)))
    }

    /// A live source's role: muted (gray, slashed) wins; then on air when it
    /// is in the View's scene, next when in the Preview's; ready when fresh;
    /// a warning when its picture is stale.
    public static func sourceRole(_ source: String, fresh: Bool, muted: Bool, status: StatusSnapshot) -> (BoardRole, String) {
        if muted { return (.muted, "muted") }
        if !fresh { return (.warning, "stale") }
        if status.viewSources?.contains(source) == true { return (.onAir, "on air") }
        if status.previewSources?.contains(source) == true { return (.next, "next") }
        return (.ready, "connected")
    }

    /// The icon for an item's role: filled on air (the second cue beside
    /// red), slashed when muted, the outline otherwise.
    public static func glyph(_ tile: BannerTile) -> String {
        switch tile.role {
        case .muted: return mutedSymbol(tile.symbol)
        case .onAir: return filled[tile.symbol] ?? tile.symbol
        default: return tile.symbol
        }
    }

    /// Every outline symbol an item uses, and its filled form.
    public static let filled: [String: String] = [
        "record.circle": "record.circle.fill",
        "antenna.radiowaves.left.and.right.circle": "antenna.radiowaves.left.and.right.circle.fill",
        "speaker.wave.2": "speaker.wave.2.fill",
        "film": "film.fill",
        "mic": "mic.fill",
        "mic.circle": "mic.circle.fill",
        "person.wave.2": "person.wave.2.fill",
        "video": "video.fill",
        "internaldrive": "internaldrive.fill",
        "network": "network",
        "circle.circle": "circle.circle.fill",
        "speaker.wave.3": "speaker.wave.3.fill",
        "bell": "bell.fill",
        "play.rectangle": "play.rectangle.fill",
        "tv": "tv.fill",
        "person.crop.circle": "person.crop.circle.fill",
        "video.circle": "video.circle.fill",
        "camera": "camera.fill",
        "dial.low": "dial.low.fill",
        "dial.medium": "dial.medium.fill",
        "waveform.circle": "waveform.circle.fill",
        "gauge.with.needle": "gauge.with.needle.fill",
        "dial.high": "dial.high.fill",
        "chart.bar": "chart.bar.fill",
    ]

    /// The banner's items with the operator's icons: an item whose kind has
    /// a chosen icon (from its catalog) draws that icon instead.
    public static func compute(_ choices: [BannerChoice], status: StatusSnapshot, telemetry t: Telemetry, now: Date = Date()) -> [BannerTile] {
        let icons = Dictionary(choices.compactMap { c in c.icon.map { (c.kind, $0) } }, uniquingKeysWith: { a, _ in a })
        return compute(choices.map(\.kind), status: status, telemetry: t, now: now).map { tile in
            guard let icon = icons[tile.kind], BannerIcons.options(tile.kind).contains(icon) else { return tile }
            return BannerTile(id: tile.id, kind: tile.kind, symbol: icon, label: tile.label, value: tile.value, role: tile.role, caption: tile.caption, lit: tile.lit,
                              meter: tile.meter, meterMark: tile.meterMark)
        }
    }

    /// An idle output with a show loaded and the engine reporting. Not
    /// "ready": nothing has proven it can start until the encoder probe
    /// exists (the operator's ruling of 2026-12-05).
    public static let configured = "configured"

    /// An output (REC or STREAM): on air while on, preparing while starting,
    /// a fault when failed; "configured" (gray, lit, never green) when a show
    /// is loaded and the engine reports, off otherwise.
    public static func output(_ state: String?, showState: String?, engineConnected: Bool?) -> (BoardRole, String) {
        switch state {
        case "recording": return (.onAir, "RECORDING")
        case "live": return (.onAir, "LIVE")
        case "starting": return (.preparing, "STARTING")
        case "stopping": return (.preparing, "STOPPING")
        case "reconnecting", "held": return (.warning, state!.uppercased())
        case "failed", "error": return (.fault, "FAILED")
        default:
            let loaded = ["READY", "LOADED", "RUNNING"].contains(showState ?? "")
            return loaded && engineConnected != false ? (.neutral, configured) : (.neutral, "OFF")
        }
    }

    private static func tiles(_ kind: BannerTileKind, _ s: StatusSnapshot, _ t: Telemetry, _ now: Date) -> [BannerTile] {
        let show = OperatorView.pick(telemetry: t.showState, status: s.showState)
        let peaks = t.busPeakDbfs ?? [:]
        func peak(_ bus: String) -> Double? { peaks[bus].flatMap { $0 } }
        func level(_ db: Double?) -> String { db.map { $0 > -60 ? String(format: "%.0f dB", $0) : "quiet" } ?? "—" }
        switch kind {
        case .rec:
            let (role, word) = output(OperatorView.pick(telemetry: t.recordState, status: s.recordState), showState: show, engineConnected: t.engineConnected)
            let since = role == .onAir ? liveFor(t.recordLiveSince, now: now) : nil
            return [BannerTile(
                id: "rec", kind: kind, symbol: "record.circle", label: "REC", value: since.map { "\(word) \($0)" } ?? word, role: role,
                caption: since.map { "REC \($0)" }, lit: role != .neutral || word == configured)]
        case .stream:
            let (role, word) = output(OperatorView.pick(telemetry: t.streamState, status: s.streamState), showState: show, engineConnected: t.engineConnected)
            let since = role == .onAir ? liveFor(t.streamLiveSince, now: now) : nil
            return [BannerTile(
                id: "stream", kind: kind, symbol: "antenna.radiowaves.left.and.right.circle", label: "STREAM",
                value: since.map { "\(word) \($0)" } ?? word, role: role,
                caption: since.map { "LIVE \($0)" }, lit: role != .neutral || word == configured)]
        case .sfx:
            let playing = t.soundboardVoices ?? []
            return [BannerTile(
                id: "sfx", kind: kind, symbol: "speaker.wave.2", label: "SFX",
                value: playing.isEmpty ? "quiet" : playing.map(\.assetId).joined(separator: ", "),
                role: playing.isEmpty ? .neutral : .onAir)]
        case .clip:
            let db = peak("clip")
            return [BannerTile(id: "clip", kind: kind, symbol: "film", label: "CLIP", value: level(db), role: (db ?? -120) > -60 ? .onAir : .neutral)]
        case .hostMic:
            // The host mic is the program's mic bus. Muted: gray, slashed. Open:
            // on air (an open mic is live whatever it hears). With a control
            // plane too old to report mutes, audible on the program is on air.
            let db = peak("mic")
            // v0.4.46 row 11: talking to the guests, the mic is off the air.
            if let talk = s.talkback {
                return [BannerTile(id: "hostMic", kind: kind, symbol: "mic", label: "HOST",
                                   value: talk.guestId == nil ? "talking to every guest, off the air" : "talking to a guest, off the air",
                                   role: .warning, caption: "TALK")]
            }
            if let bus = s.audioBuses?["mic"] {
                return [BannerTile(
                    id: "hostMic", kind: kind, symbol: "mic", label: "HOST",
                    value: bus.muted ? "muted" : "open · \(level(db))", role: bus.muted ? .muted : .onAir)]
            }
            if s.audioBuses != nil {
                return [BannerTile(id: "hostMic", kind: kind, symbol: "mic", label: "HOST", value: "open · \(level(db))", role: .onAir)]
            }
            return [BannerTile(id: "hostMic", kind: kind, symbol: "mic", label: "HOST", value: level(db), role: (db ?? -120) > -60 ? .onAir : .neutral)]
        case .guests:
            let lines = (t.liveInputs ?? []).filter { $0.source.hasPrefix("guest:") }
            // Every guest the control plane knows, connected or not, then any
            // live line it does not (an older control plane).
            var ids = (s.guests ?? []).map(\.guestId)
            for l in lines { let id = String(l.source.dropFirst("guest:".count)); if !ids.contains(id) { ids.append(id) } }
            if ids.isEmpty {
                return [BannerTile(id: "guests", kind: kind, symbol: "person.wave.2", label: "GUESTS", value: "none", role: .neutral)]
            }
            return ids.map { id in
                let g = lines.first { $0.source == "guest:\(id)" }
                let known = s.guests?.first { $0.guestId == id }
                let name = known?.displayName?.uppercased() ?? "GUEST \(id.uppercased())"
                guard let g else {
                    return BannerTile(id: "guest.\(id)", kind: kind, symbol: "person.wave.2", label: name, value: "not connected", role: .neutral)
                }
                let fresh = (g.ageMs ?? .infinity) < freshMs
                var (role, word) = sourceRole("guest:\(id)", fresh: fresh, muted: known?.muted == true, status: s)
                if role == .warning { word = "stale \(Int((g.ageMs ?? 0) / 1000)) s" }
                return BannerTile(id: "guest.\(id)", kind: kind, symbol: g.mic == true ? "mic.circle" : "person.wave.2", label: name, value: word, role: role)
            }
        case .cameras:
            let cams = (t.liveInputs ?? []).filter { !$0.source.hasPrefix("guest:") }
            if cams.isEmpty {
                return [BannerTile(id: "cameras", kind: kind, symbol: "video", label: "CAMERAS", value: "none", role: .neutral)]
            }
            return cams.map { c in
                let name = c.source.split(separator: ":").last.map(String.init) ?? c.source
                let fresh = (c.ageMs ?? .infinity) < freshMs
                var (role, word) = sourceRole(c.source, fresh: fresh, muted: false, status: s)
                if role == .warning { word = "stale \(Int((c.ageMs ?? 0) / 1000)) s" }
                return BannerTile(id: "cam.\(c.source)", kind: kind, symbol: "video", label: name.uppercased(), value: word, role: role)
            }
        case .disk:
            let mib = t.recordSpaceMib ?? 0
            let role: BoardRole = mib <= 0 ? .neutral : mib < 256 ? .fault : mib < 1024 ? .warning : .neutral
            return [BannerTile(
                id: "disk", kind: kind, symbol: "internaldrive", label: "DISK",
                value: mib <= 0 ? "—" : RecordSpaceText.line(freeMib: mib, minutesLeft: t.recordMinutesLeft), role: role)]
        case .network:
            let transport = t.streamTransportState ?? "none"
            let (role, value): (BoardRole, String) = switch transport {
            case "live": (.neutral, t.streamBufferMs.flatMap { $0 >= 0 ? "buffer \(Int($0)) ms" : nil } ?? "live")
            case "reconnecting": (.warning, "reconnecting")
            case "closed": (.neutral, "closed")
            default: (.neutral, "—")
            }
            return [BannerTile(id: "network", kind: kind, symbol: "network", label: "NETWORK", value: value, role: role)]
        case .dynamics:
            let d = DynamicsIndicator(compressor: t.audioCompressor, autoLevel: t.audioAutoLevel, reductionDb: t.masterCompressorGrDb)
            return [BannerTile(id: "dynamics", kind: kind, symbol: "dial.low", label: "DYNAMICS", value: d.value, role: d.role, caption: d.caption, lit: d.role != .neutral)]
        case .loudness:
            let m = LoudnessMeter(t)
            return [BannerTile(id: "loudness", kind: kind, symbol: "gauge.with.needle", label: "LOUDNESS", value: m.value, role: m.role,
                               caption: m.caption, lit: m.lit, meter: m.level, meterMark: m.mark)]
        }
    }
}

extension BoardTime {
    /// The show clock between ticks: the last tick's frame advanced by the
    /// wall time since it arrived, at the house rate, while the clock runs;
    /// held at most 2 s past the tick (a lost engine does not run on).
    public static func liveFrame(frame: Int?, receivedAt: Date?, now: Date, rate: Int, running: Bool) -> Int? {
        guard let frame else { return nil }
        guard running, let receivedAt, rate > 0 else { return frame }
        let elapsed = min(2.0, max(0, now.timeIntervalSince(receivedAt)))
        return frame + Int(elapsed * Double(rate))
    }
}

/// Color vision (the color-blind check): sRGB to linear, relative
/// luminance, and Machado 2009's simulation matrices at full severity.
public enum BoardVision {
    public enum Deficiency: CaseIterable, Sendable { case protanopia, deuteranopia, tritanopia }

    static func linear(_ c: Int) -> Double {
        let v = Double(c) / 255
        return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4)
    }

    public static func luminance(_ c: BoardRGB) -> Double {
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    /// WCAG contrast ratio of two colors.
    public static func contrast(_ a: BoardRGB, _ b: BoardRGB) -> Double {
        let (la, lb) = (luminance(a), luminance(b))
        return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)
    }

    /// The luminance a viewer with `d` sees (Machado, Oliveira and Fernandes
    /// 2009, severity 1.0, applied in linear RGB).
    public static func simulatedLuminance(_ c: BoardRGB, _ d: Deficiency) -> Double {
        let m: [[Double]] = switch d {
        case .protanopia: [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]]
        case .deuteranopia: [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]]
        case .tritanopia: [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]]
        }
        let v = [linear(c.r), linear(c.g), linear(c.b)]
        let s = m.map { row in max(0, min(1, row[0] * v[0] + row[1] * v[1] + row[2] * v[2])) }
        return 0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2]
    }
}

/// The master dynamics indicator (the operator's rule of 2026-12-07: new audio
/// processing ships off, "with a visible indicator and one-click bypass").
/// Read from the engine's own lines, so it shows what is in force, not what
/// was asked for.
/// The board's loudness meter (v0.4.37; the operator's order of 2026-12-07):
/// the program's short-term loudness against the show's target, from U7's
/// meter on the tick. The caption is the distance from the target in LU;
/// amber past the alerts' lines (more than 3 LU over, more than 6 under),
/// shown at once, before an alert's sustain; silence (at or under −70 LUFS:
/// the engine's meter clamps silence to exactly −70) and no reading are dim.
/// The bar spans −60…0 LUFS with the target marked. v0.4.39: the value
/// starts with the target in force and where it came from.
public struct LoudnessMeter: Equatable, Sendable {
    public static let overLu = 3.0
    public static let underLu = 6.0
    public static let silenceLufs = -70.0
    public let caption: String
    public let value: String
    public let role: BoardRole
    public let lit: Bool
    public let level: Double?
    public let mark: Double?
    /// v0.4.39: the target in force, e.g. "target -16 LUFS (streaming-16,
    /// default, not measured)"; nil with no target or from an older engine.
    public let targetLine: String?

    static func bar(_ lufs: Double) -> Double { min(1, max(0, (lufs + 60) / 60)) }

    /// v0.4.39: the target line, from the engine's auto-level line.
    public static func targetLine(_ a: AutoLevelLine?) -> String? {
        guard let a, let source = a.targetSource, source != "none" else { return nil }
        let lufs = String(format: "%g", a.targetLufs)
        let why = source == "default" ? "default, not measured" : source
        let detail = a.profile.map { "\($0), \(why)" } ?? why
        return "target \(lufs) LUFS (\(detail))"
    }

    public init(_ t: Telemetry) {
        let target = t.audioAutoLevel?.targetLufs
        mark = target.map(Self.bar)
        let tl = Self.targetLine(t.audioAutoLevel)
        targetLine = tl
        let head = tl.map { [$0] } ?? []
        guard let st = t.programShortTermLufs, st != -1 else {
            caption = "—"; value = (head + ["no reading yet"]).joined(separator: " · "); role = .neutral; lit = false; level = nil
            return
        }
        func f(_ v: Double?, _ unit: String) -> String? {
            guard let v, v != -1 else { return nil }
            return String(format: "%.1f %@", v, unit)
        }
        let extra = [f(t.programMomentaryLufs, "LUFS").map { "momentary \($0)" },
                     f(t.programIntegratedLufs, "LUFS").map { "integrated \($0)" },
                     f(t.programTruePeakDbtp, "dBTP").map { "true peak \($0)" }].compactMap { $0 }
        if st <= Self.silenceLufs {
            caption = "SILENT"; role = .neutral; lit = false; level = 0
            value = (head + ["silence (short-term at or under −70 LUFS)"] + extra).joined(separator: " · ")
            return
        }
        level = Self.bar(st)
        lit = true
        guard let target else {
            caption = String(format: "%.0f LUFS", st); role = .neutral
            value = ([String(format: "short-term %.1f LUFS (no target)", st)] + extra).joined(separator: " · ")
            return
        }
        let d = st - target
        caption = String(format: "%+.0f LU", d)
        role = (d > Self.overLu || -d > Self.underLu) ? .warning : .ready
        value = (head + [String(format: "short-term %.1f LUFS, %+.1f LU from the %.0f LUFS target", st, d, target)] + extra).joined(separator: " · ")
    }
}

public struct DynamicsIndicator: Equatable, Sendable {
    public let compressorActive: Bool
    public let compressorBypassed: Bool
    public let autoLevelOn: Bool
    /// No show loaded, or no fresh engine report: nothing to say.
    public let known: Bool
    public let value: String
    public let caption: String
    public let role: BoardRole

    public init(compressor c: CompressorLine?, autoLevel a: AutoLevelLine?, reductionDb: Double?) {
        let loaded = (c.map { $0.source != "none" } ?? false) || (a.map { $0.source != "none" } ?? false)
        known = loaded
        compressorBypassed = c?.bypassed == true
        compressorActive = loaded && c != nil && c!.preset != "off" && !compressorBypassed
        autoLevelOn = loaded && a?.enabled == true
        guard loaded else {
            value = "—"; caption = "DYN"; role = .neutral
            return
        }
        let comp: String
        if compressorBypassed {
            comp = "compressor BYPASSED (\(c!.preset))"
        } else if compressorActive {
            let gr = reductionDb.flatMap { $0 > 0.05 ? String(format: " −%.1f dB", $0) : nil } ?? ""
            comp = "compressor \(c!.preset)\(gr)"
        } else {
            comp = "compressor off"
        }
        let level = autoLevelOn ? String(format: "auto-level %+.1f dB", a!.gainDb) : "auto-level off"
        value = "\(comp) · \(level)"
        if compressorBypassed {
            // A deliberate departure from the show's settings: amber until restored.
            caption = "BYPASS"; role = .warning
        } else if compressorActive || autoLevelOn {
            caption = compressorActive && autoLevelOn ? "COMP+LVL" : (compressorActive ? "COMP" : "LEVEL")
            role = .ready
        } else {
            caption = "DRY"; role = .neutral
        }
    }
}
