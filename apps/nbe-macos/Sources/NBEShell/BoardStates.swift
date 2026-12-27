import Foundation
import NBEProtocol

// One table of states (2026-12-04, the operator's design notes), each with a
// color (`BoardPalette`) and a second cue that is not color, and what the
// signals say in it.

/// The cue that carries a state without color: what the icon does, and the
/// word under it. Every role has one, so the board reads in grayscale.
public enum BoardCue: Equatable, Sendable {
    /// A ● dot: on air, live, ready.
    case filled
    /// An outlined icon: next.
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
        case .onAir, .live, .ready: .filled
        case .next: .outline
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
        case .onAir: "ON AIR"
        case .live: "LIVE"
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
        case "RUNNING": (.ready, "RUNNING")
        case "READY", "LOADED": (.ready, showState!)
        case "LOADING": (.preparing, "LOADING")
        case "ERROR": (.fault, "ERROR")
        case "STOPPED": (.neutral, "STOPPED")
        case "UNLOADED": (.neutral, "NO SHOW")
        case nil: (.neutral, "—")
        case let s?: (.neutral, s)
        }
    }
}

/// What can be done with the show next (v0.4.46 row 27): the one key under
/// SHOW, and the one on the View until the show runs.
public enum ShowStep: Equatable, Sendable {
    case open, start, stop

    public static func of(_ showState: String?) -> ShowStep {
        switch showState {
        case "RUNNING": .stop
        case "UNLOADED": .open
        default: .start
        }
    }

    public var title: String {
        switch self {
        case .open: "OPEN SHOW"
        case .start: "START SHOW"
        case .stop: "STOP SHOW"
        }
    }

    /// While the engine still loads the show a start is refused (§16.1): the
    /// key waits, dark, and lights when it can go.
    public static func isWaiting(_ showState: String?) -> Bool { showState == "LOADING" }

    /// A stream or a recording carries the show, so neither starts before it
    /// runs (§16.14 refuses it): its key waits, and says for what.
    public static func outputsMayStart(_ showState: String?) -> Bool { of(showState) == .stop }
    public static let outputsWait = "Start the show first"
}

/// What the signals say, for every piece that shows them: an output's state,
/// a live source's, how long something has been live, the room to record.
public enum BoardSignals {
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

    /// An idle output with a show loaded and the engine reporting. Not
    /// "ready": nothing has proven it can start until the encoder probe
    /// exists (the operator's ruling of 2026-12-05).
    public static let configured = "configured"

    /// An output (REC or STREAM): live while on, preparing while starting,
    /// a fault when failed; "configured" (gray, lit, never green) when a show
    /// is loaded and the engine reports, off otherwise.
    public static func output(_ state: String?, showState: String?, engineConnected: Bool?) -> (BoardRole, String) {
        switch state {
        case "recording": return (.live, "RECORDING")
        case "live": return (.live, "LIVE")
        case "starting": return (.preparing, "STARTING")
        case "stopping": return (.preparing, "STOPPING")
        case "reconnecting", "held": return (.warning, state!.uppercased())
        case "failed", "error": return (.fault, "FAILED")
        default:
            let loaded = ["READY", "LOADED", "RUNNING"].contains(showState ?? "")
            return loaded && engineConnected != false ? (.neutral, configured) : (.neutral, "OFF")
        }
    }

    /// The room to record in: a warning under 1 GiB, a fault under 256 MiB;
    /// nil while there is plenty, or no reading.
    public static func lowDisk(_ t: Telemetry) -> (role: BoardRole, words: String)? {
        guard let mib = t.recordSpaceMib, mib > 0, mib < 1024 else { return nil }
        return (mib < 256 ? .fault : .warning, RecordSpaceText.line(freeMib: mib, minutesLeft: t.recordMinutesLeft))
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
