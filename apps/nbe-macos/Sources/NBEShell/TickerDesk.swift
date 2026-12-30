import Foundation
import NBEProtocol

// The ticker's place on the board (v0.4.46 row 71; sheet 3 B6): whose lines go
// by, what each of them is, and what a press on one does. The view only draws it.

public enum TickerDesk {
    /// One line as the list has it, in the order they go by.
    public struct Row: Equatable, Sendable, Identifiable {
        public enum What: Equatable, Sendable {
            /// The operator's own, by its place among them.
            case mine(Int)
            /// A headline, by its id.
            case news(String)
        }
        public enum State: Equatable, Sendable {
            case goes
            /// Its turn does not come now: something breaking goes alone, or
            /// enough headlines go already.
            case waits
            /// The operator left it out.
            case out
        }
        public let id: String
        public let text: String
        /// Its feed's name; nil for the operator's own.
        public let from: String?
        public let breaking: Bool
        public let state: State
        public let what: What
    }

    /// What there is of the source that is chosen, what breaks first.
    public static func rows(_ t: ShowStateView.Ticker) -> [Row] {
        let mine = t.mine.enumerated().map { i, m in
            Row(id: "mine/\(i)/\(m.text)", text: m.text, from: nil, breaking: m.breaking, state: t.breaking && !m.breaking ? .waits : .goes, what: .mine(i))
        }
        let news = t.news.map { n in
            Row(id: "news/\(n.id)", text: n.text, from: n.from, breaking: false, state: n.skipped ? .out : t.breaking || !n.on ? .waits : .goes, what: .news(n.id))
        }
        return mine.filter(\.breaking) + (t.source == .rss ? [] : mine.filter { !$0.breaking }) + (t.source == .manual ? [] : news)
    }

    /// What the key at a line's end does: a line of the operator's own is taken
    /// out, a headline is left out or put back.
    public static func press(_ row: Row, _ t: ShowStateView.Ticker, now: Date = Date()) -> ShellCommand {
        switch row.what {
        case .news(let id): .tickerSkip(id: id, skipped: row.state != .out)
        case .mine(let at): .tickerOverride(items: t.mine.enumerated().filter { $0.offset != at }.map { line($0.element, now) })
        }
    }

    /// The operator's own lines but for this one are sent again: one that goes
    /// by itself still does, when it was to.
    private static func line(_ m: ShowStateView.Ticker.Mine, _ now: Date) -> TickerLine {
        TickerLine(m.text, breaking: m.breaking, ttlSec: m.endsAtMs.map { max(1, Int((($0 / 1000) - now.timeIntervalSince1970).rounded(.up))) })
    }

    /// The lines typed, or pasted, each one of its own.
    public static func typed(_ text: String) -> [String] {
        text.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
    }

    /// The most letters of a line, and the most lines of the operator's own (§16.7).
    static let letters = 120, lines = 30

    /// What is typed goes on after the lines there are; breaking, before them
    /// and alone. Nil while it cannot.
    public static func say(_ text: String, breaking: Bool = false, _ t: ShowStateView.Ticker) -> ShellCommand? {
        let new = typed(text)
        guard !new.isEmpty, problem(text, t) == nil else { return nil }
        return .tickerOverride(items: new.map { TickerLine($0, breaking: breaking) }, mode: breaking ? .prepend : .append)
    }

    /// Why what is typed cannot go on.
    public static func problem(_ text: String, _ t: ShowStateView.Ticker) -> String? {
        let new = typed(text)
        if let long = new.map(\.utf16.count).max(), long > letters { return "\(long) letters: a line has \(letters) at the most" }
        if t.mine.count + new.count > lines { return "\(lines) lines at the most: take some out" }
        return nil
    }

    /// What there is to say of it, when there is something: why nothing is seen.
    public static func words(_ t: ShowStateView.Ticker, visible: Set<String>, feeds: [ShowStateView.Feed]?) -> String? {
        if !t.overlays.isEmpty, visible.isDisjoint(with: t.overlays) { return "Off the air: press \(OverlayLabel.of(t.overlays[0])) above" }
        if t.source != .manual, let feeds {
            if feeds.isEmpty { return "The news is of the feeds you give it: press FEEDS" }
            if !feeds.contains(where: \.on) { return "No feed is on: press FEEDS" }
        }
        if t.breaking { return "What is breaking goes alone. Take it off, and the rest is back" }
        return rows(t).contains { $0.state == .goes } ? nil : "Nothing here: it says what the show gives it"
    }

    // MARK: Speed

    /// The slowest and the fastest the fader has, in pixels a frame.
    static let speeds = 1.0...16.0

    /// Where the fader stands, 0 to 1.
    public static func place(_ speed: Double) -> Double {
        (min(speeds.upperBound, max(speeds.lowerBound, speed)) - speeds.lowerBound) / (speeds.upperBound - speeds.lowerBound)
    }

    public static func speed(at place: Double) -> Int {
        Int((speeds.lowerBound + min(1, max(0, place)) * (speeds.upperBound - speeds.lowerBound)).rounded())
    }

    // MARK: Feeds

    /// The light on the feeds' key: orange while one is away.
    public static func light(_ feeds: [ShowStateView.Feed]) -> LampLine {
        let on = feeds.filter(\.on)
        if on.contains(where: { $0.state == "away" }) { return .bead(.orange) }
        if on.contains(where: { $0.state == "reading" }) { return .bead(.white) }
        return on.isEmpty ? .dark : .bead(.green)
    }

    /// How a feed is, in a few words.
    public static func words(_ f: ShowStateView.Feed, now: Date = Date()) -> String {
        guard f.on else { return "Off" }
        let has = "\(f.headlines) headline\(f.headlines == 1 ? "" : "s")"
        let ago = f.readAt.map { read in
            let minutes = Int(max(0, now.timeIntervalSince1970 - read / 1000) / 60)
            return minutes == 0 ? "just now" : minutes < 60 ? "\(minutes) min ago" : "\(minutes / 60) h ago"
        }
        switch f.state {
        case "away": return (f.why ?? "It cannot be reached").capitalizedFirst + ". It is tried again" + (f.headlines > 0 ? "; \(has) of \(ago ?? "before") stay" : "")
        case "reading": return ago == nil ? "Reading\u{2026}" : "\(has), read \(ago!)"
        default: return "\(has), read \(ago ?? "just now")"
        }
    }

    /// Why a feed could not be set, in the operator's words.
    public static func refused(_ e: ErrorBody?) -> String {
        switch e?.code {
        case "E_BAD_PAYLOAD": e?.message.capitalizedFirst ?? "Not an address"
        case "E_AUTH": "Only the operator chooses the feeds"
        default: e?.message.capitalizedFirst ?? "It could not be set"
        }
    }

    /// Nothing scrolls: as many rows as fit, from `first` on, and never past the end.
    public static func shown(_ count: Int, fit: Int, from first: Int) -> Range<Int> {
        let fit = max(1, fit), from = min(max(0, first), max(0, count - fit))
        return from..<min(count, from + fit)
    }
}

extension String {
    public var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}
