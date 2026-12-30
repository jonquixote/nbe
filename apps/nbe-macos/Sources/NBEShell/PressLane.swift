import CoreGraphics
import Foundation
import NBEProtocol

// No press is lost (v0.4.46 row 74; the operator's fresh-eyes run of
// 2026-12-28: "I found myself clicking things several times to get them
// working"). Until then a second press of the same kind was thrown away while
// the first was being answered, and a click that slid a little was a drag.

/// The presses that say what is next and what is on air, in the order of the
/// hand. One is with the show at a time; the others wait for it, and the board
/// already goes by all of them (`ahead`): the scene just clicked is next, and
/// its switches are live, before the show has said so.
public struct PressLane: Equatable, Sendable {
    /// What a press does to the two monitors.
    enum Effect: Equatable, Sendable {
        case stage(String), air(String)
        /// Next by itself, after one that goes on air (v0.4.46 row 75).
        case follow(String)
    }

    public struct Press: Equatable, Sendable, Identifiable {
        public let id: Int
        public let commands: [ShellCommand]
        let at: Date
        var effects: [Effect]
        var stage = Stage.waiting

        enum Stage: Equatable, Sendable {
            case waiting, sent
            /// Done, at that version of the show's state: it counts until the
            /// board has heard of that version.
            case done(Int)
        }
    }

    public private(set) var presses: [Press] = []
    private var count = 0
    private var last: (commands: [ShellCommand], at: Date)?
    /// Until then a scene is coming on the air, and the one in the Preview
    /// came there by itself (row 75).
    private var coming: Date?

    public init() {}

    public static func == (a: PressLane, b: PressLane) -> Bool { a.presses == b.presses }

    /// A press that has waited longer than this is not done any more: what is
    /// on the board by then may be something else.
    public static let patience: TimeInterval = 2
    /// The same press again within this is the other half of a double click.
    static let double: TimeInterval = 0.5

    /// The commands that go through here; the others each wait for their own
    /// kind only.
    public static func takes(_ command: ShellCommand) -> Bool {
        switch command {
        case .previewSet, .previewPlay, .take, .takePreset, .cut, .itemReset: true
        default: false
        }
    }

    /// What a take leaves in the Preview, by the board: the one after `item`,
    /// with `left` going off the View.
    public typealias Follows = (_ item: String, _ left: String?) -> String?

    /// A press, on a board that says `view` and `preview`. False for the
    /// second click of a double one, for the same press again while the first
    /// is not answered, and for another take while the scene of the last one
    /// is still coming (`length`): what is in the Preview by then came there
    /// by itself (row 75), and is not what a second press means. A scene the
    /// hand puts there goes at once.
    @discardableResult
    public mutating func press(_ commands: [ShellCommand], view: String?, preview: String?, now: Date, length: TimeInterval = 0,
                               follows: Follows = { _, _ in nil }) -> Bool {
        guard !commands.isEmpty else { return false }
        if let last, last.commands == commands {
            let unanswered = presses.last.map { $0.commands == commands && ($0.stage == .waiting || $0.stage == .sent) } ?? false
            if unanswered || now.timeIntervalSince(last.at) < Self.double { return false }
        }
        if let first = commands.first, Self.takesThePreview(first), let coming, now < coming { return false }
        last = (commands, now)
        switch commands.last {
        case .previewSet: coming = nil
        case .take, .takePreset, .cut: coming = now.addingTimeInterval(max(Self.double, length))
        default: break
        }
        // Another scene clicked before the first was asked for: only the last.
        if Self.stages(commands), let waiting = presses.last, waiting.stage == .waiting, Self.stages(waiting.commands) { presses.removeLast() }
        count += 1
        let ahead = ahead(view: view, preview: preview)
        presses.append(Press(id: count, commands: commands, at: now, effects: Self.effects(commands, view: ahead.view, preview: ahead.preview, follows)))
        return true
    }

    private static func takesThePreview(_ command: ShellCommand) -> Bool {
        switch command {
        case .take, .takePreset: true
        default: false
        }
    }

    /// Only what goes into the Preview.
    private static func stages(_ commands: [ShellCommand]) -> Bool {
        commands.allSatisfy {
            switch $0 {
            case .previewSet, .itemReset: true
            default: false
            }
        }
    }

    private static func effects(_ commands: [ShellCommand], view: String?, preview: String?, _ follows: Follows) -> [Effect] {
        var (view, preview) = (view, preview)
        var out: [Effect] = []
        func air(_ item: String) {
            out.append(.air(item))
            if preview == item || preview == nil {
                preview = follows(item, view)
                if let preview { out.append(.follow(preview)) }
            }
            view = item
        }
        for command in commands {
            switch command {
            case .previewSet(let item):
                out.append(.stage(item))
                preview = item
            case .take, .takePreset:
                if let item = preview { air(item) }
            case .cut(let item, _):
                air(item)
            default: break
            }
        }
        return out
    }

    /// The press to send now, if none is with the show; and whether some have
    /// waited too long, which are gone.
    public mutating func next(now: Date) -> (press: Press?, late: Bool) {
        guard !presses.contains(where: { $0.stage == .sent }) else { return (nil, false) }
        let before = presses.count
        presses.removeAll { $0.stage == .waiting && now.timeIntervalSince($0.at) > Self.patience }
        let late = presses.count < before
        // What was pressed after them was meant for the board they would have made.
        if late { presses.removeAll { $0.stage == .waiting } }
        guard let i = presses.firstIndex(where: { $0.stage == .waiting }) else { return (nil, late) }
        presses[i].stage = .sent
        return (presses[i], late)
    }

    /// The show answered. Refused, those behind it are not sent either: a
    /// switch pressed after a scene was meant for that scene, and what is in
    /// the Preview is another.
    public mutating func answered(_ id: Int, ok: Bool, version: Int?) {
        guard let i = presses.firstIndex(where: { $0.id == id }) else { return }
        if ok, let version {
            presses[i].stage = .done(version)
        } else {
            presses.removeAll { $0.id == id || $0.stage == .waiting }
            coming = nil
        }
    }

    /// The board has heard of `version`.
    public mutating func heard(_ version: Int?) {
        guard let version else { return }
        presses.removeAll { if case .done(let made) = $0.stage { made <= version } else { false } }
    }

    /// Those not yet sent are not to be (SLATE: what was wanted before it is
    /// not wanted over it).
    public mutating func drop() { presses.removeAll { $0.stage == .waiting } }

    /// What will be on the View and in the Preview once every press is done.
    public func ahead(view: String?, preview: String?) -> (view: String?, preview: String?) {
        var (view, preview) = (view, preview)
        for effect in presses.flatMap(\.effects) {
            switch effect {
            case .stage(let item), .follow(let item): preview = item
            case .air(let item):
                view = item
                if preview == item { preview = nil }
            }
        }
        return (view, preview)
    }

    /// The scene the hand has said is next: into the Preview, or on its way on
    /// the air; nil when no press says so.
    public var meant: String? {
        presses.flatMap(\.effects).reduce(nil) { was, effect in
            switch effect {
            case .stage(let item), .air(let item): item
            case .follow: was
            }
        }
    }
}

/// Whether the hand has pressed or carried (v0.4.46 row 74): a press that
/// slides is a press still, on the thing it began on.
public enum Slip {
    /// A press shorter than this carries nothing `far`.
    static let quick: TimeInterval = 0.3
    static let far = 44.0
    /// How far past its edge a thing is still itself.
    static let edge = 6.0

    /// `frame`: the thing's own place. `left`: it has been carried before.
    public static func carries(from start: CGPoint, to at: CGPoint, frame: CGRect, seconds: TimeInterval, left: Bool) -> Bool {
        if left { return true }
        if frame.insetBy(dx: -edge, dy: -edge).contains(at) { return false }
        return seconds >= quick || hypot(at.x - start.x, at.y - start.y) >= far
    }
}

extension ShellCommand {
    /// Each press of it does more: a second one is a press of its own, though
    /// the first is not answered.
    var counts: Bool {
        switch self {
        case .soundboardPlay, .slidesStep, .browserControl, .editUndo, .editRedo, .elementToggle(_, _, visible: nil): true
        default: false
        }
    }
}

/// A refusal in the operator's words: the show's own names for its scenes, not
/// their numbers in the file.
public enum Refusal {
    /// About the scenes, the View or the Preview: said over the scenes, where
    /// the hand is (v0.4.46 row 74).
    public static func isOfScenes(_ command: String) -> Bool {
        ["preview.", "view.", "item.", "rundown.", "scene."].contains { command.hasPrefix($0) }
    }

    public static func words(_ message: String, show: ShowStateView?) -> String {
        var out = ""
        var word = ""
        let items = show?.rundown?.items ?? []
        func end() {
            if let item = items.first(where: { $0.id == word }) {
                // "item B1 is LIVE"
                if out.lowercased().hasSuffix("item ") { out.removeLast(5) }
                out += RunningOrder.name(item, show: show)
            } else { out += word }
            word = ""
        }
        for c in message {
            if c.isLetter || c.isNumber || c == "_" || c == "-" { word.append(c) } else {
                end()
                out.append(c)
            }
        }
        end()
        return out.prefix(1).uppercased() + out.dropFirst()
    }
}
