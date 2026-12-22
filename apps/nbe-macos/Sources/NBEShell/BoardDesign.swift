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
        case .onAir, .fault: BoardRGB(0xFF6B62)
        case .next, .ready: BoardRGB(0x98EB80)
        case .fallback: BoardRGB(0x7FA9F7)
        case .armed: BoardRGB(0xFFB000)
        case .warning: BoardRGB(0xF2C94C)
        case .neutral, .preparing: BoardRGB(0xE4E5EA)
        case .muted: BoardRGB(0x9C9EA6)
        case .done: BoardRGB(0x6C6E77)
        }
    }

    /// The sheet of black glass the whole app is (the operator's words of
    /// 2026-12-21: "one unified piece of glass, divided only by those gaps").
    public static let background = BoardRGB(0x0D0F11)
    /// A gap in it: nothing there but the light that spills in.
    public static let gap = BoardRGB(0x000000)
    public static let label = BoardRGB(0x8C9296)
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
    /// item, how long it has left ("0:04 left"). A live item with a planned
    /// length counts down to it, then up past it ("+0:12 over"; v0.4.46 row
    /// 21). Nil without both frames.
    public static func onAir(masterFrame: Int?, startFrame: Int?, durationFrames: Int?, plannedFrames: Int? = nil, rate: Int) -> String? {
        guard let m = masterFrame, let start = startFrame, rate > 0, m >= start else { return nil }
        let elapsed = m - start
        if let d = durationFrames, d > 0 {
            let left = max(0, d - elapsed)
            return "\(clock((left + rate - 1) / rate)) left"
        }
        if let p = plannedFrames, p > 0 {
            return elapsed < p ? "\(clock((p - elapsed + rate - 1) / rate)) left" : "+\(clock((elapsed - p) / rate)) over"
        }
        return clock(elapsed / rate)
    }
}

/// The timing lane (v0.4.46 row 21; sheet 4 C3, sheet 3 A6): the show's
/// times, always on the board and never scrolled to. Each cell is a word
/// over a time.
public struct TimingLane: Equatable, Sendable {
    public struct Cell: Equatable, Sendable {
        public let label: String
        public let value: String
        public let role: BoardRole

        public init(label: String, value: String, role: BoardRole) {
            self.label = label
            self.value = value
            self.role = role
        }
    }

    /// The show's time on air: the master clock since START SHOW.
    public let onAir: Cell
    /// What is still to come: what the scene on air has left of its plan,
    /// and every planned scene after it in the rundown that can still play.
    public let toGo: Cell
    /// The show against its length: how long or short it runs if what is to
    /// come keeps to its plan. Nil without a length.
    public let runs: Cell?
    /// The time to the show's planned end, or how far past it; the length
    /// itself while the show is not running. Nil without a length.
    public let end: Cell?
    /// Scenes to come (the one on air included) with no planned length: the
    /// lane cannot count them, so it says how many.
    public let untimed: Int

    /// The lengths the lane offers, in minutes.
    public static let lengthChoices = [15, 30, 45, 60, 90, 120]

    /// Under this many seconds to the end, the end is a warning.
    public static let endWarningSeconds = 60

    /// An item's plan: a clip's length, else a live item's planned length.
    public static func plan(_ item: ShowStateView.Item) -> Int? {
        if let d = item.durationFrames, d > 0 { return d }
        if let p = item.plannedFrames, p > 0 { return p }
        return nil
    }

    public static func of(items: [ShowStateView.Item], viewItem: String?, viewStartFrame: Int?, masterFrame: Int?,
                          lengthFrames: Int?, running: Bool, rate: Int) -> TimingLane {
        let r = max(1, rate)
        let now = max(0, masterFrame ?? 0)
        func up(_ frames: Int) -> String { BoardTime.clock(max(0, frames) / r) }
        func down(_ frames: Int) -> String { BoardTime.clock((max(0, frames) + r - 1) / r) }

        var toGo = 0
        var untimed = 0
        let at = viewItem.flatMap { id in items.firstIndex { $0.id == id } }
        if let at {
            let item = items[at]
            if let p = plan(item) {
                let elapsed = viewStartFrame.map { max(0, now - $0) } ?? 0
                toGo += max(0, p - elapsed)
            } else {
                untimed += 1
            }
        }
        // What can still play: after the scene on air, in rundown order; a
        // played clip and a missing one will not.
        for item in items[(at.map { $0 + 1 } ?? 0)...] where item.state != "DONE" && item.state != "MISSING" {
            if let p = plan(item) { toGo += p } else { untimed += 1 }
        }

        let onAir = Cell(label: "ON AIR", value: up(now), role: running ? .onAir : .neutral)
        let toGoCell = Cell(label: untimed > 0 ? "TO GO (\(untimed) UNTIMED)" : "TO GO", value: down(toGo), role: .neutral)
        guard let length = lengthFrames, length > 0 else {
            return TimingLane(onAir: onAir, toGo: toGoCell, runs: nil, end: nil, untimed: untimed)
        }
        let delta = now + toGo - length
        let runs: Cell = abs(delta) < r
            ? Cell(label: "RUNS", value: "ON TIME", role: .ready)
            : delta > 0
                ? Cell(label: "RUNS", value: "\(down(delta)) LONG", role: .warning)
                : Cell(label: "RUNS", value: "\(down(-delta)) SHORT", role: .neutral)
        let left = length - now
        let end: Cell = !running
            ? Cell(label: "LENGTH", value: down(length), role: .neutral)
            : left > 0
                ? Cell(label: "OFF AIR IN", value: down(left), role: left <= endWarningSeconds * r ? .warning : .neutral)
                : Cell(label: "PAST THE END", value: "+\(up(-left))", role: .fault)
        return TimingLane(onAir: onAir, toGo: toGoCell, runs: runs, end: end, untimed: untimed)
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
    /// The glass round the pictures, and between them. Everything else runs to
    /// the window's edge and touches what is next to it.
    public static let margin = 16.0
    public static let gap = 14.0
    /// A pane's label row above its picture.
    public static let label = 40.0
    /// The Preview's width as a share of the View's, when smaller.
    public static let previewShare = 0.72
    /// The pictures take at most this share of the width; the rail keeps the rest.
    public static let pictureShareMax = 0.58
    /// Two rail columns from this width up.
    public static let twoColumnRail = 574.0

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
        let rail = max(0, width - 2 * margin - view)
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
