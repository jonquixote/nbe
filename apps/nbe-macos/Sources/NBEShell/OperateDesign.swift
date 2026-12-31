import Foundation
import NBEProtocol

// Board v3: operating by intuition (the operator's goal of 2026-12-19, "make
// operating my show effortlessly intuitive"). The window's decisions live
// here, apart from the views, so tests hold them:
// - what a scene click sends, by the monitors on screen (principle 4);
// - which transition it uses (principle 5);
// - the stops that arm before they fire (principle 10);
// - the inputs at the entrance (principle 7);
// - a layout that fits one screen with nothing to scroll (principle 6).

// MARK: - Transitions

/// A transition the operator can pick: its kind and its length.
public struct TransitionChoice: Equatable, Sendable, Identifiable {
    public let kind: ShellCommand.Transition
    public let durationFrames: Int?
    /// v0.4.46 row 10: the package preset this is, when it is a scene's own
    /// or a pair's (the take is sent by the preset, which also carries a
    /// wipe's edge or a sting's clip); nil for a switch.
    public let preset: String?
    /// v0.4.46 row 61: how it goes; nil for a cut and for a scene's own.
    public let way: ShowStateView.TransitionKey?

    public init(kind: ShellCommand.Transition, durationFrames: Int?, preset: String? = nil, way: ShowStateView.TransitionKey? = nil) {
        self.kind = kind
        self.durationFrames = kind == .cut || kind == .sting ? nil : durationFrames
        self.preset = preset
        self.way = way
    }

    public static let cut = TransitionChoice(kind: .cut, durationFrames: nil)

    /// Its kind: a key picked is the same key however it is set.
    public var id: String { kind.rawValue }

    /// The switch's word.
    public var word: String { kind.rawValue.uppercased() }

    /// Its length in plain seconds, e.g. "0.5 s"; nil for a cut.
    public func length(rate: Int) -> String? {
        guard let f = durationFrames, f > 0, rate > 0 else { return nil }
        let s = Double(f) / Double(rate)
        return s < 10 ? String(format: "%.1f s", s) : String(format: "%.0f s", s)
    }

    /// The command that puts the Preview on air with this transition.
    public var take: ShellCommand {
        preset.map { .takePreset(preset: $0) } ?? .take(transition: kind, durationFrames: durationFrames)
    }

    /// Its word and length together, e.g. "WIPE 0.7 s", "STING".
    public func label(rate: Int) -> String {
        length(rate: rate).map { "\(word) \($0)" } ?? word
    }
}

public enum TransitionSwitches {
    /// Every kind there can be a key of (dve is drawn as a cut, v0.4.40 row 2).
    static let offered: [ShellCommand.Transition] = [.cut, .mix, .wipe, .move, .slide, .swipe, .dip, .sting]

    /// The kinds the hand can hold on the T-bar: every timed kind.
    static let held: Set<ShellCommand.Transition> = [.mix, .wipe, .move, .slide, .swipe, .dip]

    /// With no show open: the keys there are in every one.
    static let fallback = [
        TransitionChoice.cut, TransitionChoice(kind: .mix, durationFrames: 15),
        TransitionChoice(kind: .wipe, durationFrames: 20), TransitionChoice(kind: .move, durationFrames: 20),
        TransitionChoice(kind: .slide, durationFrames: 20), TransitionChoice(kind: .dip, durationFrames: 30),
    ]

    /// CUT, then the show's keys: the same kinds in the same places whatever
    /// the show (v0.4.46 row 61; `transitions.ts`), each as it is set to go.
    public static func of(_ show: ShowStateView?) -> [TransitionChoice] {
        guard let keys = show?.switches else { return fallback }
        return [.cut] + keys.compactMap { key in
            guard let kind = ShellCommand.Transition(rawValue: key.kind), offered.contains(kind), kind != .cut else { return nil }
            return TransitionChoice(kind: kind, durationFrames: key.durationFrames, way: key)
        }
    }

    /// The kind the show goes by until another is picked: its first preset
    /// that is not a cut.
    static func first(_ show: ShowStateView?) -> ShellCommand.Transition? {
        (show?.transitions ?? []).lazy.compactMap { $0.kind.flatMap(ShellCommand.Transition.init(rawValue:)) }.first { offered.contains($0) && $0 != .cut }
    }

    /// The one in force on the board: what the operator `picked` ("" before they have).
    public static func inForce(_ show: ShowStateView?, picked: String) -> TransitionChoice {
        resolve(selected: picked.isEmpty ? nil : picked, switches: of(show), first: first(show))
    }

    /// Principle 5: a pair's preset, else the operator's pick, else the
    /// default: the show's first transition that is not a cut, a cut without
    /// one. Pair presets are not built (the package has no pair table yet);
    /// `pair` is where one will enter.
    static func resolve(pair: TransitionChoice? = nil, selected: String?, switches: [TransitionChoice], first: ShellCommand.Transition? = nil) -> TransitionChoice {
        if let pair { return pair }
        if let selected, let pick = switches.first(where: { $0.id == selected }) { return pick }
        if let first, let own = switches.first(where: { $0.kind == first }) { return own }
        return switches.first { $0.kind != .cut } ?? .cut
    }

    /// v0.4.46 row 10: how `item` comes on air from `viewItem` when no switch
    /// is pressed for it: its pair with the item on air, else its own; nil
    /// when it has neither (the switch in force decides), or names a preset
    /// the show does not offer (preflight refuses that package).
    public static func pair(to item: ShowStateView.Item?, from viewItem: String?, show: ShowStateView?) -> TransitionChoice? {
        guard let item else { return nil }
        let id = viewItem.flatMap { item.transitionFrom?[$0] } ?? item.transitionIn
        guard let id, let p = show?.transitions?.first(where: { $0.id == id }),
              let kind = p.kind.flatMap(ShellCommand.Transition.init(rawValue:)) else { return nil }
        return TransitionChoice(kind: kind, durationFrames: p.durationFrames, preset: id)
    }

    /// What the space bar's go brings in by when that is not the switch in
    /// force: the Preview's scene's own (Preview on), or the next scene's
    /// (the View alone); nil when the switch marked SPACE decides.
    public static func spaceGoes(show: ShowStateView?, viewItem: String?, previewItem: String?, previewOn: Bool) -> TransitionChoice? {
        let items = show?.rundown?.items ?? []
        let target: ShowStateView.Item?
        if previewOn {
            target = previewItem.flatMap { p in items.first { $0.id == p } }
        } else {
            target = RunningOrder.next(after: viewItem, in: items).item
        }
        return pair(to: target, from: viewItem, show: show)
    }
}

// MARK: - A scene click

/// What one click on a scene does (principle 4: the monitors on screen set
/// the safety level).
/// - The Preview on: the scene goes to the Preview. Only a transition switch
///   puts it on air; the View is guarded.
/// - The View alone: the scene goes on air at once, with the transition in
///   force.
/// A scene that played (DONE), or failed (MISSING, ERROR), is made ready
/// again first, so the same click works on every tile.
/// Principle 8 (v0.4.46 row 4): the switch on the Preview for a clip. A
/// staged clip waits on its first frame, which is where a take starts it, so
/// the Preview shows what goes on air. PLAY runs it there to check it; STOP
/// stages it again, back on its first frame. (A pause mid-clip would show a
/// frame the take does not start from, so the board offers none until a take
/// can start a clip where its cue stands.) Only a clip has the switch: a live
/// input or a loop always runs, and a switch there would do nothing.
public struct PreviewCueSwitch: Equatable, Sendable {
    public let itemRef: String
    public let playing: Bool

    public static func of(_ show: ShowStateView?) -> PreviewCueSwitch? {
        guard let show, let id = show.previewItem,
              show.rundown?.items.first(where: { $0.id == id })?.clip == true else { return nil }
        return PreviewCueSwitch(itemRef: id, playing: show.previewPlaying == true)
    }

    public var command: ShellCommand { playing ? .previewSet(itemRef: itemRef) : .previewPlay(playing: true) }
    public var word: String { playing ? "STOP" : "PLAY" }
    public var symbol: String { playing ? "stop.fill" : "play.fill" }
    public var help: String {
        playing
            ? "Stop the clip: back on its first frame, where it goes on air from"
            : "Play the clip here to check it. On air it starts from its first frame"
    }
}

public enum SceneClick: Equatable, Sendable {
    /// Send these in order, each after the one before is accepted.
    case send([ShellCommand])
    /// Nothing to send, and why.
    case nothing(String)

    /// `pair` is the scene's own way on air (`TransitionSwitches.pair`); with
    /// the View alone it wins over the switch in force.
    public static func of(
        item: ShowStateView.Item, viewItem: String?, previewItem: String?, previewOn: Bool, transition: TransitionChoice,
        pair: TransitionChoice? = nil, slate: Slate = .off
    ) -> SceneClick {
        // The scene under the slate is gone back to (v0.4.46 row 73).
        if item.id == viewItem, slate.on {
            switch slate.press {
            case .send(let off): return .send([off])
            case .nothing(let why): return .nothing(why)
            }
        }
        // Its state is as the show was read last: just after a take it still
        // has the one that went off on air (row 74).
        if item.id == viewItem || viewItem == nil && ["LIVE", "PLAYING"].contains(item.state) {
            return .nothing("\(item.id) is on air already")
        }
        // A file that is not there can wait nowhere (v0.4.46 row 44).
        if item.media?.state == "missing", let not = RunningOrder.notYet(item) { return .nothing(not) }
        let again: [ShellCommand] = ["DONE", "MISSING", "ERROR"].contains(item.state) ? [.itemReset(itemId: item.id)] : []
        if previewOn {
            if item.id == previewItem { return .nothing("\(item.id) is in the Preview. PUT ON AIR or the space bar takes it") }
            return .send(again + [.previewSet(itemRef: item.id)])
        }
        if let not = RunningOrder.notYet(item) { return .nothing(not) }
        let go = pair ?? transition
        if go.kind == .cut { return .send(again + [.cut(itemRef: item.id)]) }
        return .send(again + [.previewSet(itemRef: item.id), go.take])
    }
}

// MARK: - Keys

/// The board's keys (sheet 1 C10, sheet 3 C5: every control where the hand
/// expects it). A key does what a click does, never more (principle 10):
/// - 1 to 9, then 0: the scene on that tile (the first ten), as a click;
/// - Space: the next thing goes on air. With the Preview on, the Preview
///   goes with the transition in force, as its switch would; with the View
///   alone, the next scene that can play goes, as a click on its tile (a
///   skipped or a broken one is passed over, v0.4.46 row 30);
/// - S: the slate, on air at once and off again (v0.4.46 row 73): the one
///   key for when something has gone wrong;
/// - B: breaking news (v0.4.46 row 35): its headline is typed where the
///   scenes are;
/// - T: a story is told (row 68), in the same place;
/// - /: something is looked for by its name (row 82), for a key or for the
///   Preview;
/// - Escape: an armed stop stands down.
/// Stops have no key: they arm and fire by hand. A key held down does not
/// repeat, keys with Command, Control or Option belong to the menus, and
/// while a name is being typed every key is the name's.
public enum BoardKey: Hashable, Sendable {
    /// A scene tile, counted from 0.
    case scene(Int)
    case next
    case breaking
    /// A whole story to add (v0.4.46 row 68).
    case story
    /// The microphone's MUTE, by the same hand: tapped or held.
    case mute
    case slate
    /// Fast recall (v0.4.46 row 77): one of the eight slots, the scene's own
    /// graphic, and every graphic off.
    case slot(Int)
    case graphic
    case clear
    /// Something of the show by its name (v0.4.46 row 82).
    case find
    case escape

    public static func of(characters: String?, isRepeat: Bool, menuModifier: Bool) -> BoardKey? {
        guard !isRepeat, !menuModifier, let c = characters, c.count == 1 else { return nil }
        switch c {
        case " ": return .next
        case "b", "B": return .breaking
        case "s", "S": return .slate
        case "t", "T": return .story
        case "m", "M": return .mute
        case "g", "G": return .graphic
        case "c", "C": return .clear
        case "/": return .find
        case "\u{1b}": return .escape
        case "0": return .scene(9)
        default:
            if let slot = RecallSlot.keys.firstIndex(of: c.uppercased()) { return .slot(slot) }
            guard let d = Int(c), (1...9).contains(d) else { return nil }
            return .scene(d - 1)
        }
    }

    /// The tile's key, as shown on it: "1" to "9", then "0"; nil past ten.
    public static func label(tile index: Int) -> String? {
        switch index {
        case 0..<9: String(index + 1)
        case 9: "0"
        default: nil
        }
    }
}

/// What a key does, on the board as it stands.
public enum KeyAction: Equatable, Sendable {
    /// A click on this scene's tile (`SceneClick` decides what it sends), and
    /// what was passed over to get to it, for the board to say.
    case click(ShowStateView.Item, note: String? = nil)
    case send(ShellCommand)
    case disarm
    /// Open the place breaking news is typed.
    case breaking
    /// Open the place a story is put together.
    case story
    /// The microphone's MUTE key, while it is down.
    case mute
    case slate
    case slot(Int)
    case graphic
    case clear
    /// Open the place a name is typed.
    case find
    /// Nothing, and why, for the board to say.
    case nothing(String)

    /// Said by whatever puts the Preview on air while nothing is in it.
    public static let pickFirst = "Nothing in the Preview: click a scene or press its number"

    public static func of(_ key: BoardKey, show: ShowStateView?, viewItem: String?, previewItem: String?, previewOn: Bool,
                          transition: TransitionChoice, may: (ShellCommand) -> Bool) -> KeyAction {
        let items = show?.rundown?.items ?? []
        switch key {
        case .escape:
            return .disarm
        case .mute:
            return .mute
        case .slate:
            return .slate
        case .slot(let i):
            return .slot(i)
        case .graphic:
            return .graphic
        case .clear:
            return .clear
        case .find:
            return show == nil ? .nothing("Open a show first") : .find
        case .breaking:
            if let not = Breaking.not(show) { return .nothing(not) }
            return may(.rundownAdd(.scene(""), before: nil)) ? .breaking : .nothing("A scene cannot be added now")
        case .story:
            if let not = Story.not(show) { return .nothing(not) }
            return may(.rundownAdd(.scene(""), before: nil)) ? .story : .nothing("A scene cannot be added now")
        case .scene(let i):
            guard items.indices.contains(i) else { return .nothing("No scene \(BoardKey.label(tile: i) ?? "") on the board") }
            return .click(items[i])
        case .next:
            if previewOn {
                guard let previewItem else { return .nothing(pickFirst) }
                let waiting = items.first { $0.id == previewItem }
                if let not = waiting.flatMap(RunningOrder.notYet) { return .nothing(not) }
                // v0.4.46 row 10: the Preview's scene's own way on air, else
                // the switch in force.
                let go = TransitionSwitches.pair(to: waiting, from: viewItem, show: show) ?? transition
                guard may(go.take) else { return .nothing("The Preview cannot go on air now") }
                return .send(go.take)
            }
            let next = RunningOrder.next(after: viewItem, in: items)
            let note = RunningOrder.note(passed: next.passed, show: show)
            guard let item = next.item else {
                return .nothing(items.isEmpty ? "No scenes: open a show" : note.map { "Nothing left to play. \($0)" } ?? "The last scene is on air")
            }
            return .click(item, note: note)
        }
    }
}

// MARK: - Faders

/// A level fader (sheet 2 A1): where its knob sits, 0 to 1, and the level
/// that is, -60 to +12 dB (the bounds `audio.bus.set` takes). The top three
/// quarters run -30 to +12 dB, where levels are set; the bottom quarter
/// runs on down to -60. 0 dB sits a little under four fifths of the way
/// up, and holds the knob within 0.75 dB of it, so unity is easy to find.
public enum Fader {
    public static let minDb = -60.0
    public static let maxDb = 12.0
    static let kneeDb = -30.0
    static let knee = 0.25

    public static func position(dB: Double) -> Double {
        let d = min(max(dB, minDb), maxDb)
        return d >= kneeDb
            ? knee + (d - kneeDb) / (maxDb - kneeDb) * (1 - knee)
            : (d - minDb) / (kneeDb - minDb) * knee
    }

    /// The level at `position`, in half decibels, held at 0 dB near it.
    public static func dB(position: Double) -> Double {
        let p = min(max(position, 0), 1)
        let raw = p >= knee
            ? kneeDb + (p - knee) / (1 - knee) * (maxDb - kneeDb)
            : minDb + p / knee * (kneeDb - minDb)
        let half = (raw * 2).rounded() / 2
        return abs(half) < 0.75 ? 0 : min(max(half, minDb), maxDb)
    }

    /// A drag moves the knob from where it was by the distance dragged, so
    /// a click without a drag changes nothing (no jump on air).
    public static func dragged(from startDb: Double, by dx: Double, width: Double) -> Double {
        guard width > 0 else { return startDb }
        return dB(position: position(dB: startDb) + dx / width)
    }

    /// "0 dB", "+3 dB", "-6.5 dB".
    public static func readout(_ dB: Double) -> String {
        let whole = dB == dB.rounded()
        let n = whole ? String(format: "%.0f", abs(dB)) : String(format: "%.1f", abs(dB))
        return dB == 0 ? "0 dB" : "\(dB > 0 ? "+" : "-")\(n) dB"
    }
}

/// What a hand moves, on its way to the control plane: one send in flight per
/// key, the latest value waiting.
public struct LatestQueue<Value: Equatable & Sendable>: Equatable, Sendable {
    private var waiting: [String: Value] = [:]
    private var sending: Set<String> = []

    public init() {}

    /// The control `key` moved to `value`: what to send now, or nil while one
    /// is on its way (this one is kept, replacing any kept before).
    public mutating func want(_ key: String, _ value: Value) -> Value? {
        if sending.contains(key) {
            waiting[key] = value
            return nil
        }
        sending.insert(key)
        return value
    }

    /// The send on `key` was answered: what to send next, if the hand moved
    /// meanwhile, else nil and the key is free.
    public mutating func answered(_ key: String) -> Value? {
        if let next = waiting.removeValue(forKey: key) { return next }
        sending.remove(key)
        return nil
    }
}

/// Sends what a hand holds and moves: a fader, the T-bar, an element. A drag
/// asks far more often than a picture is drawn, so each control sends at most
/// one value a frame, the latest, and never one while another is unanswered.
/// The value the hand stops on always goes (v0.4.46 row 32).
@MainActor
final class HandSender {
    /// A frame at 30 a second, the house rate; the control plane takes twice
    /// that from a control before it refuses one (`HAND_HELD`).
    static let pace: Duration = .milliseconds(33)
    private var queue = LatestQueue<ShellCommand>()

    /// `send` returns when the command is answered.
    func move(_ key: String, _ command: ShellCommand, by send: @escaping @MainActor (ShellCommand) async -> Void) {
        guard let first = queue.want(key, command) else { return }
        Task {
            var next: ShellCommand? = first
            while let command = next {
                let began = ContinuousClock.now
                await send(command)
                try? await Task.sleep(until: began + Self.pace, clock: .continuous)
                next = queue.answered(key)
            }
        }
    }
}

// MARK: - The library's level in each scene

/// The library's level in each scene (v0.4.46 row 17; sheet 1 A9). The
/// library's fader always moves what is heard: the level of the scene on
/// the air when it has its own, every scene's level otherwise. THIS SCENE
/// ONLY, lit when the scene on the air has its own level, gives it one (the
/// level heard, so nothing jumps) or takes it away (back to every scene's).
public enum LibraryLevel {
    /// The item whose own level the fader moves, or nil: every scene's.
    public static func ownItem(viewItem: String?, levels: [String: Double]?) -> String? {
        guard let item = viewItem, levels?[item] != nil else { return nil }
        return item
    }

    /// The level heard: the scene's own, else every scene's.
    public static func heard(everyScene: Double, viewItem: String?, levels: [String: Double]?) -> Double {
        viewItem.flatMap { levels?[$0] } ?? everyScene
    }

    /// THIS SCENE ONLY pressed: give the scene on the air its own level (the
    /// one heard), or take it away. Nil with nothing on the air.
    public static func toggle(everyScene: Double, viewItem: String?, levels: [String: Double]?) -> ShellCommand? {
        guard let item = viewItem else { return nil }
        if levels?[item] != nil { return .audioSceneLevel(itemId: item, gainDb: nil) }
        return .audioSceneLevel(itemId: item, gainDb: everyScene)
    }
}

// MARK: - Talkback

/// A TALK key (v0.4.46 row 11; sheet 2 B6: both hold-to-talk and toggle):
/// one key per guest, and TALK ALL on the microphone. Held, it talks while
/// the hand is on it; tapped, it stays talking (the latch), and a tap on a
/// lit key ends it. Pressing a guest's key while talking to another moves
/// the talk to them. The talk ends too when the board's connection does
/// (the control plane ends it), so a board that goes away cannot leave the
/// mic off the air.
public enum TalkKey {
    /// A press longer than this is a hold: its release ends the talk.
    public static let holdSeconds = 0.35

    /// Whether the key for `guestId` (every guest for nil) is lit: the mic
    /// is talking to just that.
    public static func lit(_ talkback: StatusSnapshot.Talkback?, guestId: String?) -> Bool {
        guard let talkback else { return false }
        return talkback.guestId == guestId
    }

    /// A press: talk to the key's guest, unless the key is lit already
    /// (its release then decides).
    public static func press(guestId: String?, lit: Bool) -> ShellCommand? {
        lit ? nil : .audioTalkback(on: true, guestId: guestId)
    }

    /// The release, `held` seconds after the press: a hold ends the talk; a
    /// tap leaves a key that was not lit talking, and ends a lit one.
    public static func release(wasLit: Bool, held: Double) -> ShellCommand? {
        wasLit || held >= holdSeconds ? .audioTalkback(on: false, guestId: nil) : nil
    }

    /// The microphone's line while it talks: to whom, and that it is off
    /// the air. `rows` names the guests as the IN column does.
    public static func micLine(_ talkback: StatusSnapshot.Talkback, rows: [InputRow]) -> String {
        guard let g = talkback.guestId else { return "talking to every guest, off the air" }
        let name = rows.first { $0.id == "guest:\(g)" }?.name ?? "a guest"
        return "talking to \(name), off the air"
    }
}

/// Talkback's sends, one at a time: the latest press or release waits for
/// the one in flight and then goes, so a release never overtakes its press
/// and is never dropped (the board's other commands are not sent twice
/// while one is pending, which would lose a quick hold's release).
public struct TalkQueue: Equatable, Sendable {
    private var waiting: ShellCommand?
    private var sending = false
    /// The latest wanted.
    public private(set) var last: ShellCommand?

    public init() {}

    /// `command` wanted: it, to send now, or nil while one is on its way (it
    /// is kept, replacing any kept before).
    public mutating func want(_ command: ShellCommand) -> ShellCommand? {
        last = command
        if sending {
            waiting = command
            return nil
        }
        sending = true
        return command
    }

    /// The send was answered: the one to send next, else nil and the queue
    /// is free.
    public mutating func answered() -> ShellCommand? {
        if let next = waiting {
            waiting = nil
            return next
        }
        sending = false
        return nil
    }
}

// MARK: - The T-bar

/// The T-bar (v0.4.46 row 9; principle 5): a vertical bar beside the
/// transition switches. Dragged down from the top it brings the Preview on
/// air as a take the hand holds, on and back as the hand goes; the bottom
/// completes it. 0 is the top, 1 the bottom. Let go before half, it goes back
/// by itself, and from half on it is finished (row 80): no half of a picture
/// stays on the air.
public enum TBar {
    /// Where a drag puts the bar: `start` (where the hand took hold) moved
    /// by `dy` points down a track `height` points tall, 0 to 1.
    public static func position(start: Double, dy: Double, height: Double) -> Double {
        guard height > 0 else { return start }
        return min(1, max(0, start + dy / height))
    }

    /// What happens if the hand leaves the bar where it is.
    public enum LetGo: Equatable, Sendable {
        case back, onAir

        public static func at(_ position: Double) -> LetGo { position < 0.5 ? .back : .onAir }

        public var words: String { self == .back ? "LET GO: BACK" : "LET GO: ON AIR" }
        /// Where the bar goes by itself.
        public var end: Double { self == .back ? 0 : 1 }
    }

    /// How long it goes there by itself, in seconds, as the control plane has
    /// it (`tbarFrames`): its switch's length for the way left, a second at most.
    public static func seconds(from position: Double, inForce: TransitionChoice, rate: Double = 30) -> Double {
        let way = abs(LetGo.at(position).end - position)
        let frames = TransitionSwitches.held.contains(inForce.kind) ? inForce.durationFrames ?? 15 : 15
        return max(1, min(rate, (Double(frames) * way).rounded())) / rate
    }

    /// Where the bar shows: the hand while it drags, else the take the
    /// control plane says is held, else the top.
    public static func shown(dragging: Double?, status: StatusSnapshot) -> Double {
        dragging ?? status.tbar?.position ?? 0
    }

    /// The command for `position`, carrying the switch in force: a timed
    /// switch (a mix, a wipe, a move, a slide, a swipe or a dip) brings the
    /// Preview in as itself, with its length (its sound's); any other switch
    /// (a cut cannot be held) brings it in as a mix.
    public static func command(position: Double, inForce: TransitionChoice, letGo: Bool = false) -> ShellCommand {
        if TransitionSwitches.held.contains(inForce.kind) {
            return .viewTbar(position: position, transition: inForce.kind, durationFrames: inForce.durationFrames, letGo: letGo)
        }
        return .viewTbar(position: position, transition: .mix, durationFrames: nil, letGo: letGo)
    }

    /// The bar can be taken hold of: the Preview is on, and either a take
    /// is already in the hand or there is an item on the Preview to bring in,
    /// with a picture on the View to bring it in over: under the slate there
    /// is none (row 80).
    public static func usable(previewOn: Bool, previewItem: String?, held: StatusSnapshot.HandTake?, slateUp: Bool = false) -> Bool {
        previewOn && !slateUp && (held != nil || previewItem != nil)
    }
}

// MARK: - Armed stops

/// The actions that arm before they fire (principle 10: dangerous actions
/// are separated and armed; no dialog while live). The first press arms,
/// the second fires inside the window; a second press quicker than a
/// deliberate one (a double click) does not count, and the stop stays armed.
public struct ArmedStops: Equatable, Sendable {
    public static let window: TimeInterval = 3
    public static let deliberate: TimeInterval = 0.35

    public private(set) var armed: String?
    public private(set) var armedAt: Date?

    public init() {}

    /// Ending the show, the stream or the recording, and fading to black:
    /// what the audience sees or what is kept. Going live (row 79). And
    /// starting a show that is not all there (v0.4.46 row 44).
    public static func needsArming(_ c: ShellCommand) -> Bool {
        switch c {
        case .showStop, .streamStart, .streamStop, .recordStop, .showStartAnyway: true
        case .viewFtb(let on): on
        default: false
        }
    }

    /// One press of `key` (a command's name): true when it fires now.
    public mutating func press(_ key: String, now: Date) -> Bool {
        if armed == key, let at = armedAt {
            let since = now.timeIntervalSince(at)
            if since < Self.deliberate { return false }
            if since <= Self.window {
                disarm()
                return true
            }
        }
        armed = key
        armedAt = now
        return false
    }

    public func isArmed(_ key: String, now: Date) -> Bool {
        guard armed == key, let at = armedAt else { return false }
        return now.timeIntervalSince(at) <= Self.window
    }

    /// The moments `key`'s button looks different: a quarter of a second
    /// apart from the press that armed it until its time has run out. At
    /// rest, none to come.
    public func ticks(_ key: String) -> [Date] {
        guard armed == key, let at = armedAt else { return [.distantPast] }
        return stride(from: 0, through: Self.window + 0.25, by: 0.25).map { at.addingTimeInterval($0) }
    }

    /// Whole seconds left to confirm, for the button's words.
    public func secondsLeft(_ key: String, now: Date) -> Int? {
        guard isArmed(key, now: now), let at = armedAt else { return nil }
        return max(1, Int((Self.window - now.timeIntervalSince(at)).rounded(.up)))
    }

    public mutating func disarm() {
        armed = nil
        armedAt = nil
    }
}

// MARK: - The inputs at the entrance

/// One row of the IN column: a thing that brings picture or sound into the
/// show (principle 7: physical devices are elements; the operator names
/// them). Its colour says where it is: red on air, green in the Preview.
public struct InputRow: Equatable, Sendable, Identifiable {
    public enum Kind: Equatable, Sendable { case microphone, camera, guest, page, screen, sound }
    public let id: String
    public let kind: Kind
    public let name: String
    public let detail: String
    public let role: BoardRole
    /// A level, dBFS, for the meter; nil for none.
    public let level: Double?
    public let muted: Bool
    /// A guest who is invited and has not been here yet (v0.4.46 row 79). One
    /// who was, and whose picture stopped, keeps the keys that a hand is on.
    public var waits = false
    /// A guest whom only the operator can hear (v0.4.46 row 92).
    public var backstage = false
    /// A playing sound's asset, for its STOP.
    public var asset: String? = nil
    /// How much of a playing sound has played, 0 to 1.
    public var played: Double? = nil
    /// The name it has when the operator has given it none (principle 7);
    /// nil for a row that cannot be renamed (a sound, while it plays).
    public var defaultName: String? = nil
    /// The level its fader sets (sheet 2 A1), by the key the control plane
    /// keeps it under; nil for no fader. The microphone's is `mic`; a
    /// connected guest's is their own level, `guest:g1` (v0.4.46 row 8),
    /// which moves that guest alone. A guest not connected has none: the
    /// engine has no level for them until they connect, and starts it at
    /// 0 dB when they do.
    public var fader: String? = nil

    /// v0.4.46 row 39: which of this Mac's devices a camera or the microphone
    /// has; nil for any other row, and where the control plane does not say.
    public var device: Devices.Input? = nil

    /// Its line: a voice's level as it moves, and a page's while viewers have
    /// its sound; a playing sound's progress (as a scene's tile shows its
    /// own); a camera's or a page's tally.
    public var line: LampLine {
        if backstage { return .unheard(bus: Self.arriving(id), dbfs: level) }
        if muted { return .dark }
        switch kind {
        case .microphone, .guest: return .sound(bus: id, dbfs: level)
        case .page where level != nil, .screen where level != nil: return .sound(bus: id, dbfs: level)
        case .camera, .page, .screen:
            // Lit while it is seen, is next, or wants a look.
            return [.onAir, .next, .warning, .fault].contains(role) ? .on(Lamp.of(role)!) : .dark
        case .sound: return played.map { .along(.gold, $0, of: 1) } ?? .dark
        }
    }

    /// The bus a guest's voice is measured on while nobody hears it.
    static func arriving(_ source: String) -> String { "guestIn:" + source.dropFirst("guest:".count) }

    /// The light in its glass: gold while viewers see it, green while it is
    /// next, orange or red when something is wrong with it. What is only heard
    /// has its meter.
    public var light: GlassLight {
        guard kind != .microphone, kind != .sound, [.onAir, .next, .warning, .fault].contains(role), let lamp = Lamp.of(role) else { return .dark }
        return .within(lamp)
    }
}

/// Principle 7: a device is an element with a plain name the operator can
/// change. Cameras are numbered in their sources' order ("Camera 1"), a
/// guest is the name they gave the portal, else numbered in the show's order
/// ("Guest 1"), the microphone is "Microphone". A name the operator gives
/// wins over all of these; clearing it brings the default back. Names live
/// on this Mac, by source (`camera:main`), so they hold across shows.
public enum InputNames {
    public static let storageKey = "operate.names"

    /// Where the name of an element that is no input is kept (v0.4.46 row 54):
    /// by its show, since two shows may each have a `title`.
    public static func element(_ id: String, show: String?) -> String { "element:\(show ?? "")/\(id)" }

    public static func decode(_ json: String) -> [String: String] {
        (try? JSONDecoder().decode([String: String].self, from: Data(json.utf8))) ?? [:]
    }

    public static func encode(_ names: [String: String]) -> String {
        let e = JSONEncoder()
        e.outputFormatting = .sortedKeys
        return (try? e.encode(names)).map { String(decoding: $0, as: UTF8.self) } ?? "{}"
    }

    /// `names` with `id` called `name`; an empty name (or the default's own
    /// words) drops the operator's name, so the default shows again.
    public static func renamed(_ names: [String: String], id: String, to name: String, defaultName: String?) -> [String: String] {
        var out = names
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty || trimmed == defaultName {
            out[id] = nil
        } else {
            out[id] = String(trimmed.prefix(40))
        }
        return out
    }

    /// What the show is to know when names change here (v0.4.46 row 90): the
    /// viewers read a guest's name where a picture of them would be.
    public static func told(was: [String: String], now: [String: String], guests: [StatusSnapshot.Guest]) -> [ShellCommand] {
        guests.compactMap { g in
            let name = now["guest:\(g.guestId)"]
            return name == was["guest:\(g.guestId)"] ? nil : .guestName(guestId: g.guestId, name: name ?? "")
        }
    }
}

public enum Inputs {
    /// The microphone, each camera, each guest and web page the show names,
    /// and each sound playing (a temporary element while it plays, principle 9).
    public static func rows(status: StatusSnapshot, telemetry t: Telemetry, show: ShowStateView?,
                            names: [String: String] = [:]) -> [InputRow] {
        var rows: [InputRow] = []
        let peak = t.busPeakDbfs ?? [:]
        // The microphone is the program's mic bus, as the banner reads it: an
        // open mic is live whatever it hears. (`LiveInput.mic` says an input
        // carries sound; a guest's does too, so it never names the mic.)
        let micMuted = status.audioBuses?["mic"]?.muted == true
        // v0.4.46 row 38: it is live in every scene but one written without it.
        let closed = t.micClosed == true
        let device = { (id: String) in show?.devices?.inputs.first { $0.input == id } }
        if status.audioBuses?["mic"] != nil || peak.keys.contains("mic") {
            let (word, role) = InputDevices.silent(device("mic")) ?? (micMuted ? "muted" : closed ? "off in this scene" : "live", micMuted || closed ? .muted : .onAir)
            rows.append(InputRow(id: "mic", kind: .microphone, name: names["mic"] ?? "Microphone", detail: word,
                                 role: role, level: peak["mic"] ?? nil, muted: micMuted,
                                 defaultName: "Microphone", fader: "mic", device: device("mic")))
        }
        let cameras = (t.liveInputs ?? []).filter { $0.source.hasPrefix("camera:") }.sorted { $0.source < $1.source }
        for (n, input) in cameras.enumerated() {
            let fresh = input.isFresh
            let (role, word) = BoardSignals.sourceRole(input.source, fresh: fresh, muted: false, status: status)
            let plain = "Camera \(n + 1)"
            rows.append(InputRow(id: input.source, kind: .camera, name: names[input.source] ?? plain, detail: word, role: role,
                                 level: nil, muted: false, defaultName: plain, device: device(input.source)))
        }
        for (n, g) in (show?.guestIds ?? []).enumerated() {
            let source = "guest:\(g)"
            let state = status.guests?.first { $0.guestId == g }
            let input = t.liveInputs?.first { $0.source == source }
            let fresh = input?.isFresh == true
            let muted = state?.muted == true
            // The show may have their name from here: it is not the plain one.
            let given = state?.displayName.flatMap { $0.isEmpty || $0 == names[source] ? nil : $0 }
            let plain = given ?? "Guest \(n + 1)"
            let name = names[source] ?? plain
            // Only where the engine says so: one it says nothing of may be
            // heard, and keeps its MUTE.
            let waits = state != nil && t.liveInputs != nil && input?.isEmpty != false
            var (role, word): (BoardRole, String) = if state == nil {
                (.done, "not here")
            } else if fresh {
                BoardSignals.sourceRole(source, fresh: true, muted: muted, status: status)
            } else {
                (muted ? .muted : .warning,
                 waits ? "waiting for \(name)" : input == nil ? "no word from the engine" : input?.framesIn == 0 ? "no picture" : "\(name) is gone: waiting")
            }
            let backstage = state?.letIn == false && !waits
            if word == "connected" { word = state?.letIn == true ? "in the show" : backstage ? "backstage" : "here" }
            if backstage, muted { word = "backstage, muted" }
            // What is left on their screen is seen from here too.
            if let reads = state?.message, !waits { word += ", reads \u{201C}\(reads)\u{201D}" }
            rows.append(InputRow(id: source, kind: .guest, name: name, detail: word, role: role,
                                 level: peak[backstage ? InputRow.arriving(source) : source] ?? nil, muted: muted, waits: waits, backstage: backstage, defaultName: plain,
                                 fader: state == nil || waits ? nil : source))
        }
        rows += WebPages.rows(status: status, telemetry: t, show: show, names: names)
        // v0.4.46 row 11: talking, the mic is off the air and says to whom.
        if let talk = status.talkback, let i = rows.firstIndex(where: { $0.id == "mic" }) {
            let m = rows[i]
            rows[i] = InputRow(id: m.id, kind: m.kind, name: m.name, detail: TalkKey.micLine(talk, rows: rows), role: .warning,
                               level: m.level, muted: m.muted, defaultName: m.defaultName, fader: m.fader, device: m.device)
        }
        for v in t.soundboardVoices ?? [] {
            let left = max(0, v.durationMs - v.elapsedMs) / 1000
            rows.append(InputRow(id: "sound:\(v.playbackId)", kind: .sound, name: SoundName.of(v.assetId),
                                 detail: "playing, \(BoardTime.clock(left)) left", role: .onAir, level: nil, muted: false, asset: v.assetId,
                                 played: v.durationMs > 0 ? min(1, max(0, Double(v.elapsedMs) / Double(v.durationMs))) : nil))
        }
        return rows
    }
}

/// The IN column with more in it than there is room for (v0.4.46 row 59):
/// each input is a line then, its MUTE still there, and one is open at a time,
/// as in the Scene list. All of them are, or none: a column that folds a
/// little more with each guest never has a key where it was.
public enum InputFold {
    /// How a row stands: with all it has, as a line, or as the one that is open.
    public enum Row: Sendable { case whole, line, open }

    static let head = 24.0, line = 51.0
    /// A line where there are many.
    static let thin = 36.0

    /// The height of a row with all it has, in a column `width` wide.
    public static func height(_ row: InputRow, width: Double, link: Bool = false) -> Double {
        let note = row.device.flatMap(InputDevices.note) == nil ? 0 : 19.0
        // Where the keys do not fit beside the name they go under it.
        let narrow = width < 300
        switch row.kind {
        case .microphone: return (narrow ? 85 : line) + 22 + (row.device == nil ? 0 : 30) + note
        case .camera: return line + note
        case .guest where row.waits: return (narrow ? 82 : line) + (link ? 21 : 0)
        // Beside the name there is room for every key, the longest too, from here.
        case .guest: return line + (row.fader == nil ? 0 : width < 390 ? 86 : 54)
        // Nothing open has no sound, and one key.
        case .page: return line + 33 + (row.role == .done ? 0 : narrow ? 64 : 33)
        case .screen: return line + (row.role == .done ? 0 : 33)
        case .sound: return line
        }
    }

    /// Whether a line of it leaves anything out: a camera or a sound has all
    /// it has on its line.
    public static func hasMore(_ row: InputRow) -> Bool { height(row, width: .infinity) > line }

    /// A sound that begins folds nothing: there is always room kept for one.
    public static func isTight(_ rows: [InputRow], links: Set<String> = [], width: Double, height: Double) -> Bool {
        let all = rows.reduce(0) { $0 + Self.height($1, width: width, link: links.contains($1.id)) }
        return head + all + (rows.contains { $0.kind == .sound } ? 0 : line) > height
    }

    /// How a row stands. The microphone always has all it has: the one input
    /// that is live from the first second to the last (v0.4.46 row 76).
    public static func row(_ row: InputRow, tight: Bool, open: String?) -> Row {
        !tight || row.kind == .microphone ? .whole : open == row.id ? .open : .line
    }

    /// How high a line is, so that all of them are in sight beside the
    /// microphone and the one that is open.
    public static func lines(_ rows: [InputRow], links: Set<String> = [], open: String?, width: Double, height: Double) -> Double {
        let whole = rows.filter { $0.kind == .microphone || $0.id == open }.reduce(0) { $0 + Self.height($1, width: width, link: links.contains($1.id)) }
        let count = rows.filter { $0.kind != .microphone && $0.id != open }.count
        return min(line, max(thin, (height - head - whole) / Double(max(1, count))))
    }
}

/// A sound's plain name: `bed_news` reads "Bed news".
public enum SoundName {
    public static func of(_ assetId: String) -> String {
        let words = assetId.split(whereSeparator: { $0 == "_" || $0 == "-" }).map(String.init)
        guard let first = words.first else { return assetId }
        return ([first.prefix(1).uppercased() + first.dropFirst()] + words.dropFirst()).joined(separator: " ")
    }
}

// MARK: - The soundboard

/// One pad of the soundboard window (v0.4.46 row 12; sheet 2 A10: the
/// soundboard is a window of its own, its pads a view of the show's
/// sounds). A pad is a sound in the show, in the show's order. A click
/// plays it, as the Sounds tab's pad does, again over itself if it is
/// playing (principle 10: same gesture, same result). While it plays it
/// says how long its newest start has left, the one the ear follows, and
/// how many starts are playing; its STOP stops them all, as the IN row's
/// STOP does.
public struct SoundPad: Equatable, Sendable, Identifiable {
    public let assetId: String
    public let name: String
    /// How many starts of it are playing (0: it is not).
    public let playing: Int
    /// The newest start's time left, whole seconds; nil while not playing.
    public let leftSeconds: Int?
    /// How far the newest start is through, 0 to 1; nil while not playing.
    public let progress: Double?
    /// v0.4.46 row 44: the show was opened without its file, and nothing good
    /// was found in its place: what is wrong.
    public var missing: String?

    public var id: String { assetId }

    public static func pads(sounds: [String], voices: [SoundboardVoice], show: ShowStateView? = nil) -> [SoundPad] {
        pads(sounds: sounds, voices: voices).map { pad in
            var pad = pad
            pad.missing = MissingFiles.of(pad.assetId, show).map { MissingFiles.words($0) }
            return pad
        }
    }

    private static func pads(sounds: [String], voices: [SoundboardVoice]) -> [SoundPad] {
        sounds.map { a in
            let mine = voices.filter { $0.assetId == a }
            guard let newest = mine.max(by: { $0.playbackId < $1.playbackId }) else {
                return SoundPad(assetId: a, name: SoundName.of(a), playing: 0, leftSeconds: nil, progress: nil)
            }
            let left = max(0, newest.durationMs - newest.elapsedMs)
            let through = newest.durationMs > 0 ? min(1, max(0, Double(newest.elapsedMs) / Double(newest.durationMs))) : 1
            // Whole seconds down, as the IN row's "playing, 0:47 left" counts
            // them: one sound reads one time wherever it shows.
            return SoundPad(assetId: a, name: SoundName.of(a), playing: mine.count,
                            leftSeconds: left / 1000, progress: through)
        }
    }

    /// The pad's second line: "0:47 left", "0:47 left · 2 playing", or
    /// nothing while it is not playing.
    public var line: String? {
        guard let leftSeconds else { return nil }
        let left = "\(BoardTime.clock(leftSeconds)) left"
        return playing > 1 ? "\(left) · \(playing) playing" : left
    }
}

// MARK: - A scene tile

/// A scene tile's words and colour: the scene's own name, and small what it is
/// and how long (principle 1: plain words). Its item's id is in its help.
public struct SceneTile: Equatable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let detail: String
    public let role: BoardRole
    public let word: String
    /// v0.4.46 row 10: the scene's own way on air from the item on air,
    /// e.g. "WIPE 0.7 s"; nil when the switch in force decides.
    public var comesIn: String? = nil
    /// v0.4.46 row 30: left out of the show for now.
    public var skipped = false
    /// v0.4.46 row 34: the words of the graphics that come in with it.
    public var graphics: [String] = []
    /// v0.4.46 row 36: a file that is still getting ready.
    public var waits = false
    /// Why it cannot be shown.
    public var reason: String? = nil
    /// v0.4.46 row 73: the camera or the guest that is its picture is not there.
    public var away = false

    public static func of(_ item: ShowStateView.Item, show: ShowStateView?, viewItem: String?, previewItem: String?,
                          fallback: Bool, notThere: [String] = [], rate: Int) -> SceneTile {
        let scene = item.sceneRef.flatMap { ref in show?.scenes?.first { $0.id == ref } }
        let name = scene?.name ?? item.sceneRef.map(SoundName.of) ?? item.id
        let length = item.durationFrames.map { BoardTime.clock(($0 + rate - 1) / max(1, rate)) }
        var (role, word) = RundownRole.of(state: item.state, onView: item.id == viewItem, onPreview: item.id == previewItem, fallback: fallback)
        // A skipped scene can still be played by hand; until it is, that it
        // will not come on by itself is what there is to know about it.
        let skipped = item.skipped == true && ![.onAir, .next, .fallback].contains(role)
        if skipped { (role, word) = (.done, "SKIPPED") }
        let waits = item.media?.state == "loading"
        if waits { word = "GETTING READY" }
        if item.media?.state == "failed" { (role, word) = (.fault, "CANNOT BE SHOWN") }
        if item.media?.state == "missing" { (role, word) = (.fault, "MISSING") }
        let away = item.id != viewItem && !skipped && role != .fault ? Slate.word(notThere) : nil
        if let away { (role, word) = role == .next ? (.next, "NEXT · \(away)") : (.warning, away) }
        // A file is said to be one; the show's own scenes go by their names.
        let own = item.media == nil || show?.missing?.contains { $0.id == item.media?.id } == true
        let what = own ? nil : item.clip == true ? "VIDEO" : "PICTURE"
        // That its file is missing is all there is to say of it (row 44).
        let missing = MissingFiles.of(item.media?.id, show)
        var tile = SceneTile(id: item.id, name: name, detail: missing == nil ? [what, length].compactMap { $0 }.joined(separator: " · ") : "", role: role, word: word)
        tile.waits = waits
        tile.reason = missing.map { MissingFiles.words($0) } ?? item.media?.reason ?? (away == nil ? nil : "On air it is the slate")
        tile.away = away != nil
        if item.id != viewItem {
            tile.comesIn = TransitionSwitches.pair(to: item, from: viewItem, show: show)?.label(rate: rate)
        }
        tile.skipped = skipped
        tile.graphics = GraphicRow.of(item: item.id, show: show).map(\.name)
        return tile
    }
}

/// The scenes' row: as many tiles across as fit at a readable width, in up
/// to three rows; past that the tiles narrow rather than scroll.
public enum SceneGrid {
    /// Wide enough for a small picture beside the key's number.
    public static let minTile = 120.0
    /// Three scenes do not stretch over the whole board.
    public static let maxTile = 230.0
    /// The tiles touch: the gap between them is theirs.
    public static let spacing = 0.0
    public static let maxRows = 3
    /// The keys at the row's end: a scene added, and breaking news.
    public static let add = 84.0
    /// A tile this high shows its scene's picture.
    public static let pictured = 72.0

    public static func shape(count: Int, width: Double) -> (columns: Int, rows: Int) {
        guard count > 0 else { return (0, 0) }
        let fit = max(1, Int((width + spacing) / (minTile + spacing)))
        let rows = min(maxRows, (count + fit - 1) / fit)
        // Shared evenly: seven are four and three, never six and one.
        return ((count + rows - 1) / rows, rows)
    }

    /// Tile `i` of `count`, laid in `frame`.
    public static func frame(_ i: Int, count: Int, in frame: CGRect) -> CGRect {
        let (columns, rows) = shape(count: count, width: frame.width)
        guard columns > 0 else { return .zero }
        let w = min(maxTile, (frame.width - Double(columns - 1) * spacing) / Double(columns))
        let h = (frame.height - Double(rows - 1) * spacing) / Double(rows)
        return CGRect(x: frame.minX + Double(i % columns) * (w + spacing), y: frame.minY + Double(i / columns) * (h + spacing), width: w, height: h)
    }
}

// MARK: - The layout

/// The board's one screen (v0.4.46 row 76), by when a hand needs a thing: the
/// scenes along the foot over the whole width, the only place that loads one;
/// over them the View, the smaller Preview and the transition bar; at the left
/// what comes in, and under it what the scene in hand is made of; at the right
/// what goes out, the one line for what needs the operator, and the library.
/// Every piece has its own share and keeps it: nothing that begins or ends
/// moves another out from under a hand. Nothing scrolls (principle 6).
/// The transition bar's shape. One column of switches over TO BLACK and
/// SLATE while the Preview beside it is tall enough; else a wider bar, two
/// columns, the two stops side by side. The bar never grows past the
/// Preview, so nothing ever lies over SLATE.
public struct BarPlan: Equatable, Sendable {
    public let width: Double
    public let columns: Int
    /// One switch's height.
    public let key: Double

    /// Its pieces, top to bottom, each touching the next: its name, the
    /// keys, what the space bar does; then, apart, the two that end the
    /// picture.
    public static let title = 22.0
    public static let note = 28.0
    public static let split = 8.0
    public static let stop = 30.0
    static let fullKey = 28.0
    /// The most a key grows to where there is room.
    public static let mostKey = 46.0
    /// The least a hand can hit.
    static let leastKey = 18.0

    static func rows(_ switches: Int, columns: Int) -> Int { max(1, (switches + columns - 1) / columns) }

    /// The height it takes. The next scene's own way ("SPACE: WIPE 0.7 s")
    /// always has its room, so the bar does not change shape as it comes and
    /// goes.
    static func height(switches: Int, columns: Int, key: Double) -> Double {
        let r = Double(rows(switches, columns: columns))
        // The two stops, apart (row 73): one ends the picture, one is the safety.
        return title + r * key + note + split + (columns == 1 ? 2 * stop + split : stop)
    }

    static let narrow = BarPlan(width: 134, columns: 1, key: fullKey)

    static func wide(switches: Int, room: Double) -> BarPlan {
        let r = Double(rows(switches, columns: 2))
        let spare = room - height(switches: switches, columns: 2, key: 0)
        return BarPlan(width: 184, columns: 2, key: min(fullKey, max(leastKey, (spare / r).rounded(.down))))
    }
}

/// The outputs' pieces, top to bottom, each as high as it ever is: STOP REC is
/// where it was when the stream has begun.
public enum OutPlan {
    /// The show, and the recording: how it is, and its key beside it.
    public static let row = 52.0
    /// The stream: how it is, where it goes, its delay and its key.
    public static let stream = 124.0
    /// What is set up before a show, folded: the sound out, the camera for Zoom.
    public static let more = 40.0
    /// What needs the operator, most urgent first, or that nothing does: in a
    /// low window its title alone.
    public static func notices(_ window: Double) -> Double { isLow(window) ? 34 : 58 }
    public static func isLow(_ window: Double) -> Bool { window < 840 }
    public static func height(_ window: Double) -> Double { 2 * row + stream + more + notices(window) }

    /// The library's keys: in two rows in a column narrower than this.
    public static let narrow = 330.0
    public static func libraryKeys(_ width: Double) -> Double { width < narrow ? 60 : 40 }
}

public struct OperateLayout: Equatable, Sendable {
    // One sheet, edge to edge: the pieces touch, and only the pictures stand
    // in from the gaps round them, by `air`.
    /// The top bar.
    public static let strip = 58.0
    /// The timing lane, at the head of the centre column.
    public static let lane = 36.0
    /// The glass round a picture.
    public static let air = 9.0
    /// A picture's label row.
    public static let label = 26.0
    public static let sideMin = 250.0
    public static let sideMax = 480.0
    /// The smallest window the board is laid out for.
    /// The smallest Mac's screen has room for it.
    public static let minWidth = 1180.0
    public static let minHeight = 760.0

    public let width: Double
    public let height: Double
    /// Each side column's width.
    public let side: Double
    /// The centre column's width.
    public let centre: Double
    public let viewWidth: Double
    public let bar: BarPlan

    /// The transition bar takes the View's right end and the glass beyond it.
    public var previewWidth: Double { max(0, viewWidth - bar.width) }
    /// The transition bar's height: from under the View to the scenes.
    public var barHeight: Double { Self.label + previewHeight + Self.air }
    public var viewHeight: Double { viewWidth * 9 / 16 }
    public var previewHeight: Double { previewWidth * 9 / 16 }
    /// The columns' height, between the top bar and the scenes.
    public var body: Double { max(0, height - Self.strip - scenes - slotsHeight) }
    /// The eight slots, G and C, under the scenes as on the keyboard (row 77).
    public var slotsHeight: Double { SlotStrip.height(height) }
    public var slotsFrame: CGRect { CGRect(x: 0, y: height - slotsHeight, width: width, height: slotsHeight) }
    /// The scenes' height: as much larger as the window is.
    public var scenes: Double { Self.scenes(height) }
    static func scenes(_ height: Double) -> Double { min(124, max(78, (height * 0.12).rounded(.down))) }

    /// The inputs' share of the left column: the microphone whole, and the
    /// others at least as lines.
    public var inputs: Double { max(312, (body * 0.54).rounded(.down)) }
    /// The library's share of the right one: what is left under the outputs.
    public var library: Double { max(0, body - out) }
    public var out: Double { OutPlan.height(height) }
    /// The View, the Preview, their labels and the glass under each.
    public var picturesHeight: Double { viewHeight + previewHeight + 2 * (Self.label + Self.air) }

    // Where the pieces a dragged scene can land on are, in the board's own
    // coordinates: the pictures with their labels, and the scenes' tiles.
    public var viewFrame: CGRect {
        CGRect(x: side + (centre - viewWidth) / 2, y: Self.strip + Self.lane, width: viewWidth, height: Self.label + viewHeight)
    }
    public var previewFrame: CGRect {
        CGRect(x: viewFrame.minX, y: viewFrame.maxY + Self.air, width: previewWidth, height: Self.label + previewHeight)
    }
    public var tilesFrame: CGRect {
        CGRect(x: 0, y: height - slotsHeight - scenes, width: max(0, width - SceneGrid.add), height: scenes)
    }
    /// What the scene in hand is made of, and where a story is put together.
    public var contentsFrame: CGRect { CGRect(x: 0, y: Self.strip + inputs, width: side, height: body - inputs) }
    public var libraryFrame: CGRect { CGRect(x: width - side, y: Self.strip + out, width: side, height: library) }
    /// `switches`: how many transitions the show offers.
    public static func compute(width: Double, height: Double, switches: Int) -> OperateLayout {
        let narrow = compute(width: width, height: height, bar: .narrow)
        if BarPlan.height(switches: switches, columns: 1, key: BarPlan.fullKey) <= narrow.barHeight { return narrow }
        // The Preview's height hangs on the bar's width, not on its keys'.
        let wide = compute(width: width, height: height, bar: .wide(switches: switches, room: 0))
        return compute(width: width, height: height, bar: .wide(switches: switches, room: wide.barHeight))
    }

    private static func compute(width rawWidth: Double, height rawHeight: Double, bar: BarPlan) -> OperateLayout {
        let width = max(minWidth, rawWidth), height = max(minHeight, rawHeight)
        let pictures = max(0, height - strip) - lane - scenes(height) - SlotStrip.height(height)
        // viewW·9/16 + (viewW − bar)·9/16 + 2·(label + air) ≤ pictures
        let byHeight = (pictures - 2 * (label + air) + bar.width * 9 / 16) / (9.0 / 8.0)
        let byWidth = width - 2 * sideMin - 2 * air
        let view = max(0, min(byHeight, byWidth)).rounded(.down)
        let side = min(sideMax, (width - 2 * air - view) / 2).rounded(.down)
        return OperateLayout(width: width, height: height, side: side, centre: width - 2 * side, viewWidth: view, bar: bar)
    }

    /// Everything inside the window: three columns across; the timing
    /// lane, the pictures and the scenes down; the transition bar beside the Preview.
    public func fits(switches: Int) -> Bool {
        BarPlan.height(switches: switches, columns: bar.columns, key: bar.key) <= barHeight + 0.5
            && 2 * side + centre <= width + 0.5
            && Self.lane + picturesHeight <= body + 0.5
            && side >= Self.sideMin - 0.5 && viewWidth + 2 * Self.air <= centre + 0.5
    }
}

// MARK: - Stream delay (v0.4.46 row 14)

/// The stream's delay, chosen before it goes live (sheet 4 A8: "seconds up
/// to the user, coder picks a reasonable maximum, not always on"), and the
/// words the STREAM panel says about it.
public enum StreamDelay {
    /// The choices: off, a news delay, and up to the engine's most, a minute.
    public static let choices = [0, 5, 10, 30, 60]

    public static func label(_ seconds: Int) -> String { seconds == 0 ? "Off" : "\(seconds) s" }

    /// The live line's words while the audience is behind; nil when live.
    public static func behind(_ seconds: Int?) -> String? {
        guard let seconds, seconds > 0 else { return nil }
        return "audience \(seconds) s behind"
    }

    /// DUMP's label: what it takes away.
    public static func dumpTitle(_ seconds: Int) -> String { "DUMP LAST \(seconds) s" }

    /// What a press does, in the operator's words.
    public static func dumpHelp(_ seconds: Int) -> String {
        "The audience never sees the last \(seconds) s: they see the picture before it, still, in silence, "
            + "then the show goes on, still \(seconds) s behind, so DUMP is ready again at once."
    }

    /// What END STREAM does while the audience is behind (v0.4.46 row 15).
    public static func endHelp(_ seconds: Int?) -> String? {
        guard let seconds, seconds > 0 else { return nil }
        return "The audience is \(seconds) s behind: they see everything up to your press, then the stream ends \(seconds) s later."
    }

    /// After END STREAM on a delayed stream: the audience is still being
    /// sent the end. Whole seconds left, rounded up; nil when it is over.
    public static func finishing(_ leftMs: Double?) -> String? {
        guard let leftMs, leftMs > 0 else { return nil }
        return "audience seeing the end · \(Int((leftMs / 1000).rounded(.up))) s"
    }
}

// MARK: - Quitting

/// Quitting the board (the operator's word of 2026-12-21: "make it turn off
/// when the app closes"). The board `scripts/nbe up` opened turns the whole
/// session off when it quits (the engine, so the camera and the microphone,
/// the control plane, MediaMTX, the deck bridge). Off the air, the first
/// Command-Q does it. On the air (the stream or the recording running or
/// on its way), Command-Q arms instead and the board says so; a second
/// Command-Q within `armSeconds` quits, and the turn-off stops the show as
/// STOP SHOW does (the outputs end cleanly) before stopping anything. No
/// dialog: the same armed press as every other stop. Closing the window
/// while on the air leaves the show running and the app open (the Dock icon
/// brings the window back); off the air it quits.
public enum QuitGuard {
    /// How long the first Command-Q stays armed.
    public static let armSeconds = 3.0

    /// Whether the stream or the recording is running or on its way, as the
    /// board last heard.
    public static func isLive(streamState: String?, recordState: String?) -> Bool {
        let streamOn: Set<String> = ["live", "starting", "reconnecting", "held"]
        let recordOn: Set<String> = ["recording", "starting"]
        return streamState.map(streamOn.contains) == true || recordState.map(recordOn.contains) == true
    }

    public enum Decision: Equatable, Sendable {
        /// Quit now: nothing is on the air.
        case quit
        /// On the air and not armed: arm, and stay.
        case arm
        /// On the air and armed: quit; the turn-off stops the show first.
        case stopThenQuit
    }

    public static func decide(live: Bool, armedUntil: Date?, now: Date) -> Decision {
        guard live else { return .quit }
        if let until = armedUntil, now < until { return .stopThenQuit }
        return .arm
    }

    /// What the board says while the quit is armed.
    public static let warning = "On the air: press ⌘Q again to stop the show and turn everything off"
}

/// Runs `scripts/nbe down` for the session that opened this board, detached,
/// so it outlives the board (its first act is to stop the board). `nbe up`
/// hands the board `NBE_DOWN_ON_QUIT` (the script) and `NBE_DOWN_ON_QUIT_LOG`;
/// a board started any other way turns nothing off.
public enum DownOnQuit {
    public enum Outcome: Equatable, Sendable {
        case started
        /// No session to turn off: the board was not opened by `nbe up`.
        case notAsked
        case failed(String)
    }

    /// The shell's arguments: the script and the log are `$0` and `$1`,
    /// never spliced into the command text.
    public static func arguments(script: String, log: String) -> [String] {
        ["-c", "nohup \"$0\" down >>\"$1\" 2>&1 </dev/null &", script, log]
    }

    @discardableResult
    public static func run(environment env: [String: String]) -> Outcome {
        guard let script = env["NBE_DOWN_ON_QUIT"], !script.isEmpty else { return .notAsked }
        guard FileManager.default.isExecutableFile(atPath: script) else { return .failed("\(script) is not executable") }
        let log = env["NBE_DOWN_ON_QUIT_LOG"].flatMap { $0.isEmpty ? nil : $0 } ?? "/dev/null"
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/bin/sh")
        p.arguments = arguments(script: script, log: log)
        do {
            try p.run()
            p.waitUntilExit()
            return p.terminationStatus == 0 ? .started : .failed("sh exited \(p.terminationStatus)")
        } catch {
            return .failed("\(error)")
        }
    }
}

/// The library's sounds, two in a row, whole ones only.
public enum SoundTiles {
    public static let height = 38.0

    /// How many of `count` are shown in `room`: when not all fit, the last
    /// place says how many more there are.
    public static func shown(_ count: Int, in room: Double) -> Int {
        let places = max(1, Int(room / height)) * 2
        return count <= places ? count : places - 1
    }
}
