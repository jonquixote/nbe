import Foundation
import NBEProtocol

// SPEC v0.4.46 row 73: the slate, as the operator meets it. The board says
// why it is up and what takes it off; one press of its key, or of the scene
// under it, goes back; and a scene that would bring it says so before it goes
// on air.

public struct Slate: Equatable, Sendable {
    public let on: Bool
    /// Who holds it, as the engine says (`fallbackBy`).
    let by: [String]
    /// What the operator calls the inputs in `by`.
    var names: [String: String] = [:]
    /// What was on air cannot be shown any more.
    var broken = false

    public static let off = Slate(on: false, by: [])

    /// `name` is what the board calls an input.
    public static func of(status: StatusSnapshot, telemetry t: Telemetry, show: ShowStateView?, name: (String) -> String) -> Slate {
        guard status.fallbackActive == true || t.fallbackActive == true else { return .off }
        let by = t.fallbackBy ?? []
        let sources = by.compactMap(Self.source)
        let onAir = show?.rundown?.items.first { $0.id == OperatorView.pick(telemetry: t.viewItem, status: status.viewItem) }
        return Slate(on: true, by: by, names: Dictionary(sources.map { ($0, name($0)) }) { a, _ in a },
                     broken: onAir.map { ["MISSING", "ERROR"].contains($0.state) } ?? false)
    }

    private static func source(_ by: String) -> String? { by.hasPrefix("live:") ? String(by.dropFirst(5)) : nil }

    /// What brought it, and not a hand.
    private var cause: String? { by.first { $0 != "held" } }

    /// A press takes it off: what is under it can be shown, and nothing else
    /// holds it there.
    public var comesOff: Bool { on && !broken && (cause == nil || cause == "draw") }

    /// Why it is up, in the operator's words.
    public var why: String {
        if broken { return "What was on air cannot be shown any more" }
        switch cause {
        case nil: return "It was put up by hand"
        case "late": return "This Mac fell behind"
        case "draw": return "The picture could not be drawn"
        case let by?: return Self.source(by).map { Self.away($0, names[$0] ?? $0) } ?? "It is up"
        }
    }

    /// What takes it off.
    public var ends: String {
        if broken { return "Put another scene on" }
        switch cause {
        case nil: return "Press SLATE OFF, or the scene under it, to go back"
        case "late": return "It goes by itself when the Mac keeps up again"
        case "draw": return "It is tried again by itself"
        default: return "It goes by itself when the picture is back, or put another scene on"
        }
    }

    /// Not a full stop between them: it is read at a glance.
    public var words: String { "\(why). \(ends)" }

    /// What a press of its key does.
    public enum Press: Equatable, Sendable {
        case send(ShellCommand)
        case nothing(String)
    }

    public var press: Press {
        if !on { return .send(.viewFallback(reason: "operator")) }
        return comesOff ? .send(.viewFallback(on: false)) : .nothing(words)
    }

    // MARK: A scene that would bring it

    static func away(_ source: String, _ name: String) -> String {
        source.hasPrefix("guest:") ? "\(name) is not connected" : "\(name) gives no picture"
    }

    /// The cameras and guests that are all of the picture of `item` and are
    /// not there.
    public static func notThere(_ item: String?, _ t: Telemetry) -> [String] {
        t.notThere?.first { $0.itemId == item }?.sources ?? []
    }

    /// On its tile.
    static func word(_ notThere: [String]) -> String? {
        notThere.first.map { $0.hasPrefix("guest:") ? "NO GUEST" : "NO CAMERA" }
    }

    /// What `commands` put on air: an item, or nothing.
    public static func airing(_ commands: [ShellCommand], previewItem: String?) -> String? {
        var (next, on): (String?, String?) = (previewItem, nil)
        for c in commands {
            switch c {
            case .previewSet(let item): next = item
            case .cut(let item, _): on = item
            case .take, .takePreset: on = next
            default: break
            }
        }
        return on
    }

    /// Said at the first press.
    public static func asks(_ source: String, _ name: String) -> String {
        "\(away(source, name)): viewers would see the slate. Press again if you mean it"
    }
}

/// Two presses, the second within a few seconds and not the same movement of
/// the hand (`ArmedStops.deliberate`): what may well be meant, and shows the
/// viewers the slate.
public struct SecondPress: Equatable, Sendable {
    public static let window: TimeInterval = 5

    private var item: String?
    private var at: Date?

    public init() {}

    /// A press for `item`: true when it is the second.
    public mutating func press(_ item: String, now: Date) -> Bool {
        if self.item == item, let at {
            let since = now.timeIntervalSince(at)
            if since < ArmedStops.deliberate { return false }
            if since <= Self.window {
                (self.item, self.at) = (nil, nil)
                return true
            }
        }
        (self.item, self.at) = (item, now)
        return false
    }
}

/// A key that goes back and forth: a double click is one press of it.
public struct OnePress: Equatable, Sendable {
    static let same: TimeInterval = 0.7
    private var at: Date?

    public init() {}

    public mutating func counts(now: Date) -> Bool {
        if let at, now.timeIntervalSince(at) < Self.same { return false }
        at = now
        return true
    }
}
