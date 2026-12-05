import Foundation
import NBEClient
import NBEProtocol

// The board's design system (GUI design PR, 2026-12-04). Pure values, so the
// rules hold in tests: colour carries meaning, the deck's meanings only.

/// What a colour means on the board. Each matches a key colour on the deck
/// (`companion-layout.ts` COLOUR, `armed-png.ts` ARMED_RGB), so the screen
/// and the keys say the same thing.
public enum BoardRole: Equatable, Sendable, CaseIterable {
    /// On air: the View, a live record or stream (the deck's stop keys, red).
    case onAir
    /// Next: the Preview, what TAKE puts on air (the deck's TAKE, green).
    case next
    /// The fallback slate (the deck's FALLBACK, blue).
    case fallback
    /// A guarded stop armed, waiting for its second press (the deck's CONFIRM, amber).
    case armed
    /// Needs attention soon: reconnecting, low space, a warning alert.
    case warning
    /// Wrong now: a failed output, a lost device, a missing item, a critical alert.
    case fault
    /// Ready to go: connected and unmuted but not on air; an output that can
    /// start (the deck's TAKE green: "go").
    case ready
    /// Muted: gray with a slash, never red (a muted mic is not on air).
    case muted
    /// Started, not yet live: no color of its own, a spinner.
    case preparing
    /// Everything else (the deck's grey).
    case neutral
    /// Over: a played item.
    case done
}

/// An sRGB colour, 0-255.
public struct BoardRGB: Equatable, Sendable {
    public let r: Int, g: Int, b: Int
    public init(_ hex: Int) { r = (hex >> 16) & 0xff; g = (hex >> 8) & 0xff; b = hex & 0xff }
}

public enum BoardPalette {
    /// The fill: the deck's own key colour for the role.
    public static func fill(_ role: BoardRole) -> BoardRGB {
        switch role {
        case .onAir, .fault: BoardRGB(0xB00000)   // COLOUR.guarded
        case .next, .ready: BoardRGB(0x006400)    // COLOUR.take
        case .fallback: BoardRGB(0x1F4E9B)        // COLOUR.fallback
        case .armed: BoardRGB(0xFFB000)           // ARMED_RGB
        case .warning: BoardRGB(0x6B5600)
        case .neutral, .done, .muted, .preparing: BoardRGB(0x202020)  // COLOUR.normal
        }
    }

    /// Text and lines in the role's hue, bright enough to read on the dark
    /// background from a few feet away.
    public static func ink(_ role: BoardRole) -> BoardRGB {
        switch role {
        case .onAir, .fault: BoardRGB(0xFF5C5C)
        case .next, .ready: BoardRGB(0x4ED36A)
        case .fallback: BoardRGB(0x7FA6F2)
        case .armed: BoardRGB(0xFFB000)
        case .warning: BoardRGB(0xF2C94C)
        case .neutral, .preparing: BoardRGB(0xE6E6E6)
        case .muted: BoardRGB(0xA0A3A8)
        case .done: BoardRGB(0x6E7075)
        }
    }

    public static let background = BoardRGB(0x111214)
    public static let panel = BoardRGB(0x1A1B1E)
    public static let rule = BoardRGB(0x2C2E33)
    public static let label = BoardRGB(0x8A8F98)
}

/// One rundown row's meaning: its role and the word shown.
public enum RundownRole {
    /// `fallback`: the slate is on air, so the View's item is under it.
    public static func of(state: String, onView: Bool, onPreview: Bool, fallback: Bool = false) -> (role: BoardRole, word: String) {
        if state == "MISSING" || state == "ERROR" { return (.fault, state) }
        if onView || state == "LIVE" || state == "PLAYING" { return fallback ? (.fallback, "UNDER SLATE") : (.onAir, "ON AIR") }
        if onPreview || state == "ARMED" { return (.next, "NEXT") }
        if state == "DONE" { return (.done, "DONE") }
        return (.neutral, state == "READY" ? "READY" : state)
    }
}

/// Times on the board, from master-clock frames.
public enum BoardTime {
    /// m:ss (or h:mm:ss) for a count of seconds.
    public static func clock(_ seconds: Int) -> String {
        let s = max(0, seconds)
        return s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String(format: "%d:%02d", s / 60, s % 60)
    }

    /// The show's timecode, HH:MM:SS:FF.
    public static func timecode(frame: Int?, rate: Int) -> String {
        guard let frame, rate > 0 else { return "--:--:--:--" }
        let f = max(0, frame)
        let s = f / rate
        return String(format: "%02d:%02d:%02d:%02d", s / 3600, s / 60 % 60, s % 60, f % rate)
    }

    /// The View's clock: how long the item has been on air, or, for a timed
    /// item, how long it has left ("0:04 left"). Nil without both frames.
    public static func onAir(masterFrame: Int?, startFrame: Int?, durationFrames: Int?, rate: Int) -> String? {
        guard let m = masterFrame, let start = startFrame, rate > 0, m >= start else { return nil }
        let elapsed = m - start
        if let d = durationFrames, d > 0 {
            let left = max(0, d - elapsed)
            return "\(clock((left + rate - 1) / rate)) left"
        }
        return clock(elapsed / rate)
    }
}

/// An alert bar across the top of the board: what breaks through.
public struct BoardBanner: Equatable, Sendable, Identifiable {
    public let id: String
    public let role: BoardRole
    public let title: String
    public let detail: String
}

public enum BoardBanners {
    /// What breaks through, most urgent first: the lane's alerts (critical,
    /// then warnings, then news), and a lost audio device even before a show
    /// is loaded (the control plane raises `audio.device` only with one).
    /// The fallback and NO CONTACT are full-screen curtains, not banners.
    public static func of(status: StatusSnapshot, telemetry: Telemetry, fallback: Bool = false, armed: [ArmedKey] = []) -> [BoardBanner] {
        var out: [BoardBanner] = []
        // A stop armed on the deck, first: the operator is in the middle of
        // it, and the window closes in seconds (the deck's amber CONFIRM).
        for a in armed {
            let name = stopName(a.command)
            out.append(BoardBanner(
                id: "armed.\(a.key)", role: .armed, title: "\(name) ARMED",
                detail: "Press \(name) again within \(String(format: "%.1f", max(0, a.remainingMs) / 1000)) s to confirm. One press alone sends nothing."))
        }
        if fallback {
            out.append(BoardBanner(
                id: "fallback", role: .fallback, title: "FALLBACK ON AIR",
                detail: "The slate is on air. Pick an item, then TAKE, to leave it."))
        }
        let alerts = AlertFeed.current(status: status, telemetry: telemetry)
        let rank = ["critical": 0, "warning": 1, "info": 2]
        for a in alerts.sorted(by: { (rank[$0.severity] ?? 3) < (rank[$1.severity] ?? 3) }) {
            let m = AlertMeaning.of(a.id)
            let role: BoardRole = a.severity == "critical" ? .fault : a.severity == "warning" ? .warning : .neutral
            out.append(BoardBanner(id: a.id, role: role, title: m.title.uppercased(), detail: a.reason))
        }
        if telemetry.audioDevice?.state == "lost", !alerts.contains(where: { $0.id == "audio.device" }) {
            out.insert(BoardBanner(
                id: "audio.device", role: .fault, title: "AUDIO LOST",
                detail: "Speakers silent. Record and stream keep the mix. The engine is retrying the device."),
                at: fallback ? 1 : 0)
        }
        return out
    }
}

/// The deck's name for a guarded command.
public func stopName(_ command: String) -> String {
    switch command {
    case "record.stop": "STOP REC"
    case "stream.stop": "STOP STREAM"
    default: command.uppercased()
    }
}

/// Which panels the board shows (the rehearsal's customisation: the window
/// size is the window's; this is the rest).
public struct BoardPanels: Equatable, Sendable {
    public var rundown = true
    public var outputs = true
    public var sounds = true
    public var health = true
    /// The Preview beside the View: smaller (the View leads) or the same size.
    public var previewEqual = false

    public init() {}
}

/// Where everything goes, from the window's size alone. The View leads: it
/// is the largest picture the height allows, with the Preview stacked under
/// it (16:9 pictures stack better than they sit side by side on a landscape
/// screen); the rail to the right takes the rest, in two columns when wide.
public struct BoardLayout: Equatable, Sendable {
    /// The status banner: the show's status and clock, and the tiles.
    public static let header = 104.0
    public static let margin = 16.0
    public static let gap = 14.0
    /// A pane's label row above its picture.
    public static let label = 40.0
    /// The Preview's width as a share of the View's, when smaller.
    public static let previewShare = 0.72
    /// The pictures take at most this share of the width; the rail keeps the rest.
    public static let pictureShareMax = 0.58
    /// Two rail columns from this width up.
    public static let twoColumnRail = 560.0

    public let viewWidth: Double
    public let previewWidth: Double
    public let railWidth: Double
    public let railColumns: Int

    public var viewHeight: Double { viewWidth * 9 / 16 }
    public var previewHeight: Double { previewWidth * 9 / 16 }
    /// The two panes with their labels, top to bottom.
    public var picturesHeight: Double { 2 * Self.label + viewHeight + Self.gap + previewHeight }

    public static func compute(width: Double, height: Double, bannerHeight: Double = 0, previewEqual: Bool = false, header: Double = BoardLayout.header) -> BoardLayout {
        let share = previewEqual ? 1.0 : previewShare
        let available = height - header - bannerHeight - 2 * margin
        let byHeight = (available - 2 * label - gap) / (9.0 / 16.0 * (1 + share))
        let byWidth = (width - 2 * margin) * pictureShareMax
        let view = max(320, min(byHeight, byWidth)).rounded(.down)
        let rail = max(0, width - 2 * margin - view - gap)
        return BoardLayout(
            viewWidth: view,
            previewWidth: (view * share).rounded(.down),
            railWidth: rail,
            railColumns: rail >= twoColumnRail ? 2 : 1)
    }
}

/// An output's meaning: on (red, as the deck's stop keys), off, or in trouble.
public enum OutputRole {
    public static func of(_ state: String?) -> (role: BoardRole, word: String) {
        switch state {
        case "live": (.onAir, "LIVE")
        case "recording": (.onAir, "RECORDING")
        case "starting": (.neutral, "STARTING")
        case "stopping": (.neutral, "STOPPING")
        case "reconnecting": (.warning, "RECONNECTING")
        case "held": (.warning, "HELD")
        case "failed", "error": (.fault, "FAILED")
        case nil, "idle", "none": (.done, "OFF")
        case let s?: (.neutral, s.uppercased())
        }
    }
}

/// A meter's colour: neutral at working levels, a warning within 6 dB of
/// full scale, a fault within 1 dB. Its length: -60 to 0 dBFS.
public enum MeterRole {
    public static func of(_ dbfs: Double?) -> BoardRole {
        guard let d = dbfs else { return .done }
        if d >= -1 { return .fault }
        if d >= -6 { return .warning }
        return d <= -60 ? .done : .neutral
    }

    public static func fraction(_ dbfs: Double?) -> Double {
        max(0, min(1, ((dbfs ?? -60) + 60) / 60))
    }
}
