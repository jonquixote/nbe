import CoreGraphics
import Foundation
import NBEProtocol

// Fast recall (v0.4.46 row 77; sheet 3 B9: "fast is what we want, method
// unknown"). Newsrooms do not look for things on air: the running order brings
// up nearly everything on one key, and a few keys that never move have the
// rest. So here: G is the graphic of the scene on the air, eight slots have
// what the operator put in them before the show, and C takes down every
// graphic put up by hand. What covers the whole picture goes to the Preview;
// what goes over it, or is heard, goes at once, and the same key takes it off.
// Nothing here is looked for, turned to or remembered by a number.

/// What a slot has in it.
public enum Kept: Codable, Equatable, Sendable {
    case graphic(GraphicPage)
    case media(String)
    case sound(String)
    case routine(String)
    case overlay(String)
    /// A scene of the running order, by its item.
    case scene(String)

    /// Of a camera, a guest or a page held over a slot.
    public static let onlyScenes = "Drop the scene it is in here instead"

    /// It is one of the graphics with these ids.
    func isGraphic(in ids: Set<String>) -> Bool {
        if case .graphic(let page) = self { ids.contains(page.id) } else { false }
    }
}

extension GraphicPage {
    /// What it is known by on a small key: its first words, a person's name
    /// without what they do.
    func short(_ t: ShowStateView.Template) -> String {
        GraphicControl.fields(t).first.flatMap { values[$0.name] } ?? title(t)
    }
}

/// The board as it is at a press.
public struct SlotsNow {
    public var show: ShowStateView?
    public var visible: Set<String>
    public var playing: Set<String>
    public var viewItem: String?
    /// Nil with the Preview off.
    public var previewItem: String?
    public var previewOn: Bool
    public var onAirSeconds: Double?
    /// How long a graphic put up by hand stays; nil until it is taken down.
    public var seconds: Double?

    public init(show: ShowStateView?, visible: Set<String> = [], playing: Set<String> = [], viewItem: String?, previewItem: String?,
                previewOn: Bool = true, onAirSeconds: Double? = nil, seconds: Double? = nil) {
        (self.show, self.visible, self.playing, self.viewItem) = (show, visible, playing, viewItem)
        (self.previewItem, self.previewOn, self.onAirSeconds, self.seconds) = (previewOn ? previewItem : nil, previewOn, onAirSeconds, seconds)
    }
}

/// One of the eight, as its key reads.
public struct RecallSlot: Equatable, Identifiable, Sendable {
    /// Under both hands, in two groups of four, where they are on the keyboard.
    public static let keys = ["Q", "W", "E", "R", "U", "I", "O", "P"]

    public enum Does: Equatable, Sendable {
        case send(ShellCommand)
        /// The whole picture: to the Preview, as a press on its picture in Media.
        case cue(AddSource)
        case click(ShowStateView.Item)
        /// Its file is missing: it is asked for.
        case find(String)
        case nothing(String)
    }

    public let id: Int
    public let holds: Kept?
    public let name: String
    public let symbol: String
    /// Gold on the air, green in the Preview, dark when it can do nothing.
    public let role: BoardRole
    public let does: Does
    /// What a press does, for the pointer.
    public let help: String

    public var key: String { Self.keys[id] }
    public var isLit: Bool { role == .onAir || role == .next }

    /// A press is seen by the viewers at once (row 78). A sound is heard, as
    /// every sound on its pad; a routine says for itself what it does.
    public func airs(previewOn: Bool) -> Bool {
        guard role != .onAir else { return false }
        switch (holds, does) {
        case (.graphic, .send), (.overlay, .send): return true
        case (.media, .cue), (.scene, .click): return !previewOn
        default: return false
        }
    }

    public static func all(_ holds: [Kept?], _ now: SlotsNow, rate: Int) -> [RecallSlot] {
        keys.indices.map { of($0, holds.indices.contains($0) ? holds[$0] : nil, now, rate: rate) }
    }

    static func of(_ i: Int, _ holds: Kept?, _ now: SlotsNow, rate: Int) -> RecallSlot {
        let key = keys[i], show = now.show
        func slot(_ name: String, _ symbol: String, _ role: BoardRole, _ does: Does, _ help: String) -> RecallSlot {
            RecallSlot(id: i, holds: holds, name: name, symbol: symbol, role: role, does: does, help: help)
        }
        func gone(_ name: String, _ symbol: String) -> RecallSlot {
            slot(name, symbol, .done, .nothing("\(name) is not in this show any more"), "\(name) is not in this show any more")
        }
        switch holds {
        case nil:
            return slot("", "plus", .done, .nothing("Nothing is in \(key) yet: click it and choose"), "Choose what the \(key) key does, or drop something here")
        case .graphic(let page):
            guard let t = show?.templates?.first(where: { $0.id == page.templateId }),
                  let press = page.press(show: show, viewItem: now.viewItem, onAirSeconds: now.onAirSeconds, seconds: now.seconds) else {
                return gone(page.values.values.first ?? "The graphic", "textformat")
            }
            let role = page.role(show: show, viewItem: now.viewItem, previewItem: now.previewItem, onAirSeconds: now.onAirSeconds)
            let name = page.short(t)
            return slot(name, "textformat", role, .send(press), role == .onAir ? "Take \(name) down (\(key))" : "Put \(name) up (\(key)); the same key takes it down")
        case .media(let id):
            guard let tile = MediaLibrary.tiles(show, rate: rate).first(where: { $0.id == id }) else { return gone(SoundName.of(id), "film.fill") }
            let symbol = tile.isVideo ? "film.fill" : "photo.fill"
            if MissingFiles.of(id, show) != nil { return slot(tile.name, symbol, .done, .find(id), "\(tile.name) is missing: press to find it") }
            guard tile.isWell else {
                let why = tile.state == "missing" ? "\(tile.name) is missing" : "\(tile.name) cannot be shown"
                return slot(tile.name, symbol, .done, .nothing(why), why)
            }
            return slot(tile.name, symbol, MediaLibrary.role(tile, show: show, viewItem: now.viewItem, previewItem: now.previewItem), .cue(tile.source),
                        now.previewOn ? "\(tile.name) to the Preview (\(key))" : "\(tile.name) ON AIR (\(key)): the Preview is off")
        case .sound(let id):
            let name = SoundName.of(id)
            guard show?.sounds?.contains(id) == true else { return gone(name, "speaker.wave.2.fill") }
            if MissingFiles.of(id, show) != nil { return slot(name, "speaker.wave.2.fill", .done, .find(id), "\(name) is missing: press to find it") }
            let on = now.playing.contains(id)
            return slot(name, "speaker.wave.2.fill", on ? .onAir : .neutral, .send(on ? .soundboardStop(assetId: id) : .soundboardPlay(assetId: id)),
                        on ? "Stop \(name) (\(key))" : "Play \(name) (\(key)); the same key stops it")
        case .routine(let id):
            guard let r = show?.routines?.list.first(where: { $0.id == id }) else { return gone("Routine \(id)", "list.number") }
            if r.steps.isEmpty { return slot(r.name, "list.number", .done, .nothing("\(r.name) has no steps yet"), "\(r.name) has no steps yet") }
            return slot(r.name, "list.number", r.now == nil ? .neutral : .onAir, .send(RoutineDesk.press(r)), r.now == nil ? "Run \(r.name) (\(key))" : "Stop \(r.name) (\(key))")
        case .overlay(let id):
            let name = OverlayLabel.of(id), on = now.visible.contains(id)
            guard show?.overlays?.contains(id) == true else { return gone(name, "square.stack.3d.up.fill") }
            return slot(name, "square.stack.3d.up.fill", on ? .onAir : .neutral, .send(on ? .overlayHide(overlayId: id) : .overlayShow(overlayId: id)),
                        on ? "Take \(name) off (\(key))" : "Put \(name) on (\(key))")
        case .scene(let id):
            guard let item = show?.rundown?.items.first(where: { $0.id == id }) else { return gone("The scene", "rectangle.on.rectangle") }
            let name = RunningOrder.name(id, show: show) ?? id
            let role: BoardRole = id == now.viewItem ? .onAir : id == now.previewItem ? .next : .neutral
            return slot(name, "rectangle.on.rectangle", role, .click(item), now.previewOn ? "\(name) to the Preview (\(key))" : "\(name) ON AIR (\(key)): the Preview is off")
        }
    }

    // MARK: What can go in one

    public struct Choice: Equatable, Identifiable, Sendable {
        public let holds: Kept
        public let name: String
        public var id: String { "\(holds)" }
    }

    public struct Group: Equatable, Identifiable, Sendable {
        public let title: String
        public let symbol: String
        public let choices: [Choice]
        public var id: String { title }
    }

    /// All that has a name and that one press does something with.
    public static func choices(show: ShowStateView?, pages: [GraphicPage], rate: Int) -> [Group] {
        let graphics = pages.compactMap { p in show?.templates?.first { $0.id == p.templateId }.map { Choice(holds: .graphic(p), name: p.title($0)) } }
        let media = MediaLibrary.tiles(show, rate: rate).map { Choice(holds: .media($0.id), name: $0.name) }
        let sounds = (show?.sounds ?? []).map { Choice(holds: .sound($0), name: SoundName.of($0)) }
        let routines = (show?.routines?.list ?? []).map { Choice(holds: .routine($0.id), name: $0.name) }
        let overlays = (show?.overlays ?? []).map { Choice(holds: .overlay($0), name: OverlayLabel.of($0)) }
        let scenes = (show?.rundown?.items ?? []).map { Choice(holds: .scene($0.id), name: RunningOrder.name($0.id, show: show) ?? $0.id) }
        return [Group(title: "Graphics", symbol: "textformat", choices: graphics), Group(title: "Media", symbol: "film.fill", choices: media),
                Group(title: "Sounds", symbol: "speaker.wave.2.fill", choices: sounds), Group(title: "Routines", symbol: "list.number", choices: routines),
                Group(title: "Overlays", symbol: "square.stack.3d.up.fill", choices: overlays), Group(title: "Scenes", symbol: "rectangle.on.rectangle", choices: scenes)]
            .filter { !$0.choices.isEmpty }
    }
}

/// What is in the slots of a show: on this Mac, by its package, so another
/// show begins with all of them empty. Only the operator's hand fills one, and
/// nothing moves what is in it.
public enum SlotStore {
    static func key(_ packagePath: String?) -> String? { packagePath.map { "nbe.slots." + $0 } }

    public static func load(packagePath: String?, from defaults: UserDefaults = .standard) -> [Kept?] {
        let none = [Kept?](repeating: nil, count: RecallSlot.keys.count)
        guard let key = key(packagePath), let data = defaults.data(forKey: key), let kept = try? JSONDecoder().decode([Kept?].self, from: data) else { return none }
        return Array((kept + none).prefix(none.count))
    }

    public static func save(_ slots: [Kept?], packagePath: String?, to defaults: UserDefaults = .standard) {
        guard let key = key(packagePath), let data = try? JSONEncoder().encode(slots) else { return }
        defaults.set(data, forKey: key)
    }
}

// MARK: - G, the scene's graphic

/// The graphic of the scene on the air, on one key: up, and down again. It is
/// the first the scene was given; with none, the name of the guest in it. What
/// it puts up goes with its scene: a name never stands over the next face.
public struct SceneGraphic: Equatable, Sendable {
    /// What G and C did, so that the next press can take it back.
    public struct Memory: Equatable, Sendable {
        /// Put up for its few seconds, over every scene.
        var timed: GraphicPage?
        /// Put up with a scene, and taken off one, by its item.
        var given: [String: GraphicPage] = [:]
        var taken: [String: Taken] = [:]

        /// Without the graphics that `gone` names, by their id.
        func without(_ gone: Set<String>) -> Memory {
            var m = self
            if let t = timed, gone.contains(t.id) { m.timed = nil }
            m.given = given.filter { !gone.contains($0.value.id) }
            m.taken = taken.filter { !gone.contains($0.value.page.id) }
            return m
        }
        public init() {}
    }

    struct Taken: Equatable, Sendable {
        let page: GraphicPage
        let seconds: Double?
    }

    /// Its words; nil where there is none.
    public let title: String?
    public let isUp: Bool
    public let press: ShellCommand?
    public let after: Memory
    /// Why it does nothing, where it does nothing.
    public let why: String

    init(title: String? = nil, isUp: Bool = false, press: ShellCommand? = nil, after: Memory, why: String = "") {
        (self.title, self.isUp, self.press, self.after, self.why) = (title, isUp, press, after, why)
    }

    public static func of(_ memory: Memory, _ now: SlotsNow, inputs: [InputRow]) -> SceneGraphic {
        let show = now.show
        var after = memory
        func template(_ p: GraphicPage) -> ShowStateView.Template? { show?.templates?.first { $0.id == p.templateId } }
        func timed(_ page: GraphicPage, _ t: ShowStateView.Template, _ seconds: Double) -> SceneGraphic {
            after.timed = page
            return SceneGraphic(title: page.short(t), press: GraphicControl.show(t, values: page.values, seconds: seconds), after: after)
        }
        if let page = memory.timed, page.isOverEveryScene(show), let t = template(page) {
            after.timed = nil
            return SceneGraphic(title: page.short(t), isUp: true, press: GraphicControl.hide(t), after: after)
        }
        guard let item = show?.rundown?.items.first(where: { $0.id == now.viewItem }) else { return SceneGraphic(after: memory, why: "Nothing is on air yet") }
        if let g = item.graphics?.first(where: { template(GraphicPage($0)) != nil }) {
            let page = GraphicPage(g), t = template(page)!
            guard page.isUpWith(item.id, show, now.onAirSeconds) else { return timed(page, t, g.seconds ?? now.seconds ?? 6) }
            after.taken[item.id] = Taken(page: page, seconds: g.seconds)
            after.given[item.id] = nil
            return SceneGraphic(title: page.short(t), isUp: true, press: .rundownGraphic(itemId: item.id, templateId: page.templateId, fields: nil), after: after)
        }
        /// With the scene; or for its seconds from now, since the scene's own
        /// time counts from when it came on.
        func up(_ page: GraphicPage, _ t: ShowStateView.Template, _ seconds: Double?) -> SceneGraphic {
            // One name at a time: with another already up by hand, that one goes.
            if GraphicControl.onAir(t, show: show) {
                return SceneGraphic(title: page.short(t), isUp: true, press: GraphicControl.hide(t), after: memory)
            }
            if let seconds { return timed(page, t, seconds) }
            after.given[item.id] = page
            return SceneGraphic(title: page.short(t), press: page.give(to: item.id), after: after)
        }
        if let was = memory.taken[item.id], let t = template(was.page) { return up(was.page, t, was.seconds) }
        switch guest(in: item, show, inputs) {
        case .named(let name):
            guard let g = Story.nameGraphic(name, show, nil) else { return SceneGraphic(after: memory, why: "This show has no graphic for a name") }
            let page = GraphicPage(templateId: g.templateId, values: g.fields)
            return up(page, template(page)!, now.seconds)
        case .unnamed: return SceneGraphic(after: memory, why: "The guest has no name yet: click it in INPUTS and type it")
        case .none: return SceneGraphic(after: memory, why: "No graphic comes with this scene: Graphics, at the right, gives it one")
        }
    }

    private enum Guest { case named(String), unnamed, none }

    /// The first guest seen in the scene that anyone gave a name.
    private static func guest(in item: ShowStateView.Item, _ show: ShowStateView?, _ inputs: [InputRow]) -> Guest {
        let seen = show?.scenes?.first { $0.id == item.sceneRef }?.elements?.filter { $0.visible && $0.source?.kind == "guest" } ?? []
        let named = seen.lazy.compactMap { e in inputs.first { $0.id == "guest:\(e.source!.id)" }?.name }
            .first { $0.range(of: #"^Guest( \d+)?$"#, options: .regularExpression) == nil }
        return named.map(Guest.named) ?? (seen.isEmpty ? .none : .unnamed)
    }
}

/// C: every graphic put up by hand comes down. The logo, the clock, the ticker
/// and what the scene came with stay.
public enum ClearGraphics {
    public static let none = "No graphic is up by hand"

    public static func of(_ memory: SceneGraphic.Memory, _ now: SlotsNow) -> (commands: [ShellCommand], after: SceneGraphic.Memory) {
        var (commands, after) = ((now.show?.templates ?? []).filter { GraphicControl.onAir($0, show: now.show) }.map(GraphicControl.hide), memory)
        after.timed = nil
        if let item = now.viewItem, let page = memory.given[item], page.isUpWith(item, now.show, now.onAirSeconds) {
            commands.append(.rundownGraphic(itemId: item, templateId: page.templateId, fields: nil))
            after.given[item] = nil
            after.taken[item] = .init(page: page, seconds: nil)
        }
        return (commands, after)
    }
}

// MARK: - Where they are

/// The strip under the scenes, left to right as the keys lie under the hands.
public enum SlotStrip {
    public static func height(_ window: Double) -> Double { min(46, max(34, (window * 0.046).rounded(.down))) }

    public struct Frames: Equatable, Sendable {
        public let slots: [CGRect]
        public let graphic: CGRect
        public let clear: CGRect

        /// The slot under the hand.
        public func slot(at p: CGPoint) -> Int? { slots.firstIndex { $0.contains(p) } }
    }

    public static func frames(in frame: CGRect) -> Frames {
        // A slot is one share; G has words to say and C is a word.
        let shares = [1, 1, 1, 1, 1.5, 0.6, 1, 1, 1, 1], one = frame.width / shares.reduce(0, +)
        var x = frame.minX
        let cells = shares.map { share in
            defer { x += share * one }
            return CGRect(x: x, y: frame.minY, width: share * one, height: frame.height)
        }
        return Frames(slots: Array(cells[0..<4] + cells[6..<10]), graphic: cells[4], clear: cells[5])
    }
}

extension OperateLayout {
    public var slots: SlotStrip.Frames { SlotStrip.frames(in: slotsFrame) }
}

// MARK: - Typing is not pressing

/// Twenty letters do something on the air. Words typed where no field takes
/// them are no presses: neither what comes on straight after a field was typed
/// in, nor a letter on the heels of another.
public struct TypingGuard: Equatable, Sendable {
    /// Closer than two presses that are meant.
    static let burst = 0.15
    /// After a field: the rest of the word.
    static let tail = 0.7

    private var typed: TimeInterval?
    private var letter: TimeInterval?

    public init() {}

    /// A key that went into a field. Return and Escape end the typing.
    public mutating func field(ends: Bool, at now: TimeInterval) { typed = ends ? nil : now }

    /// Whether a key outside every field is a press.
    public mutating func isPress(_ key: BoardKey, at now: TimeInterval) -> Bool {
        if key == .escape { return true }
        if let typed, now - typed < Self.tail {
            self.typed = now
            return false
        }
        guard key.isLetter else {
            // What comes after it is a name, from the first letter on: its
            // field may not have the keyboard yet.
            if key == .find { typed = now }
            return true
        }
        defer { letter = now }
        return letter.map { now - $0 >= Self.burst } ?? true
    }
}

extension BoardKey {
    var isLetter: Bool {
        switch self {
        case .scene, .next, .find, .escape: false
        case .breaking, .story, .mute, .slate, .slot, .graphic, .clear: true
        }
    }
}
