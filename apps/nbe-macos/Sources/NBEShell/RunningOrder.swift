import CoreGraphics
import Foundation
import NBEProtocol

// The running order as the operator changes it while the show runs (v0.4.46
// row 30; sheet 1 A18, sheet 3 A4 and A5): what comes next, where a dragged
// scene lands, and what letting go of it does. The views only draw it.

/// What goes on next.
public enum RunningOrder {
    /// The scene after the one on air that can play: not one that is skipped,
    /// nor one that is known to be broken, nor a file the show does not have
    /// ready (v0.4.46 row 36). With nothing on air, the first. `passed`: those
    /// passed over to get there, the skipped ones apart.
    public static func next(after viewItem: String?, in items: [ShowStateView.Item]) -> (item: ShowStateView.Item?, passed: [ShowStateView.Item]) {
        let from = viewItem.flatMap { v in items.firstIndex { $0.id == v } }.map { $0 + 1 } ?? 0
        var passed: [ShowStateView.Item] = []
        for item in items[from...] where item.skipped != true {
            guard cannot(item) != nil else { return (item, passed) }
            passed.append(item)
        }
        return (nil, passed)
    }

    /// What a take of `item` leaves in the Preview (v0.4.46 row 75), as the
    /// control plane has it: the next one that can be shown; after the last,
    /// the one that goes off, `left`. `away`: those whose camera or guest is
    /// not there.
    static func follows(_ item: String, left: String?, in items: [ShowStateView.Item], away: Set<String>) -> String? {
        let shows = { (i: ShowStateView.Item) in i.id != item && cannot(i) == nil && !away.contains(i.id) }
        let from = (items.firstIndex { $0.id == item } ?? -1) + 1
        return items[from...].first { $0.id != left && $0.skipped != true && shows($0) }?.id
            ?? items.first { $0.id == left }.flatMap { shows($0) ? $0.id : nil }
    }

    /// Why an item cannot go on air, in a word or two; nil when it can.
    static func cannot(_ item: ShowStateView.Item) -> String? {
        switch (item.state, item.media?.state) {
        case ("MISSING", _), (_, "missing"): "missing"
        case ("ERROR", _): "broken"
        case (_, "loading"): "getting ready"
        case (_, "failed"): "cannot be shown"
        default: nil
        }
    }

    /// What to say when a file put into the show (v0.4.46 row 36), or one the
    /// show was opened without (row 44), is asked on air before it can go; nil
    /// for one that is ready, and for the show's own.
    static func notYet(_ item: ShowStateView.Item) -> String? {
        guard let m = item.media, m.state != "ready" else { return nil }
        if m.state == "missing" { return "\(m.name) is missing" }
        return m.state == "loading" ? "\(m.name) is still getting ready" : "\(m.name) cannot be shown. \(m.reason ?? "")".trimmingCharacters(in: .whitespaces)
    }

    /// An item's name: its scene's.
    public static func name(_ id: String, show: ShowStateView?) -> String? {
        show?.rundown?.items.first { $0.id == id }.map { name($0, show: show) }
    }

    static func name(_ item: ShowStateView.Item, show: ShowStateView?) -> String {
        SceneTile.of(item, show: show, viewItem: nil, previewItem: nil, fallback: false, rate: 30).name
    }

    /// Sheet 3 A5: missing media is passed over, and the board says so.
    static func note(passed: [ShowStateView.Item], show: ShowStateView?) -> String? {
        guard !passed.isEmpty else { return nil }
        return "Passed over " + passed.map { "\(name($0, show: show)) (\(cannot($0) ?? "broken"))" }.joined(separator: ", ")
    }

    /// The Edit menu's words for a change, e.g. "Undo Move Guest"; plain
    /// "Undo" where there is none. An element goes by its name in the Scene
    /// list, which `inputs` give it.
    public static func title(_ verb: String, _ edit: ShowStateView.Rundown.Edit?, show: ShowStateView?, inputs: [InputRow] = [],
                             names: [String: String] = [:], package: String? = nil) -> String {
        guard let edit else { return verb }
        let what: String = switch edit.did {
        case "move": "Move"
        case "skip": "Skip"
        case "unskip": "Put Back"
        case "add": "Add"
        case "story": "Add Story"
        case "remove": "Remove"
        case "graphic": "Graphic on"
        case "graphicOff": "Graphic off"
        case "place": "Move"
        case "crop": "Crop"
        case "entrance": "Entrance of"
        case "atEnd": "End of"
        case "wall": "Background of"
        case "effects": "Look of"
        case "frame": "Frame of"
        case "chart": "Look of"
        case "sound": "Sound of"
        case "opacity": "Fade"
        case "show": "Show"
        case "hide": "Hide"
        case "element": "Change"
        case "putIn": "Add"
        case "takeOut": "Take Out"
        case "layers": "Rearrange"
        case "slides": "Change of"
        case "rename": "Rename"
        case "scene": "Change"
        case "group": "Group in"
        case "find": "Find Missing Files"
        case "transition": "Change of Transition"
        case "routine": "Change of Routine"
        case "routineOff": "Removal of Routine"
        default: "Put the Show Back"
        }
        let element = edit.elementId.map { id in
            // One that was taken out has its name from another scene.
            let homes = [edit.sceneId].compactMap { $0 } + (show?.scenes ?? []).map(\.id)
            return homes.lazy.compactMap { ElementInspector.rows(show: show, scene: $0, inputs: inputs, names: names, package: package).first { $0.id == id }?.name }.first ?? SoundName.of(id)
        }
        // A change of the scene itself is said of the scene.
        let scene = element == nil && edit.itemId == nil ? edit.sceneId.map { id in show?.scenes?.first { $0.id == id }?.name ?? SoundName.of(id) } : nil
        // A story is all of its scenes, not the first.
        let item = edit.did == "story" ? nil : edit.itemId.flatMap { name($0, show: show) }
        return ([verb, what] + [item, element, scene].compactMap { $0 }).joined(separator: " ")
    }
}

/// A scene's tile in the hand.
public struct SceneDrag: Equatable, Sendable {
    public let item: String
    /// The pointer, in the board's own coordinates.
    public var at: CGPoint

    public init(item: String, at: CGPoint) {
        self.item = item
        self.at = at
    }

    /// Where it would land.
    public enum Target: Equatable, Sendable {
        /// Among the scenes: in front of tile `gap` (as many as there are: after the last).
        case gap(Int)
        case preview
        case view
        /// On the tile of a scene whose file is missing: a file is for it.
        case missing(Int)
        /// In that corner of the scene a monitor shows, into the scene of a
        /// tile, and into the one the Scene list has: for what is no scene
        /// itself (v0.4.46 row 64; `Loose`).
        case corner(InspectedScene.Place, BoxPreset)
        case tile(Int)
        case list(InspectedScene)
        /// On that part of the story being put together (row 68).
        case part(Int)
        case nowhere
    }

    public func target(in layout: OperateLayout, count: Int, previewOn: Bool) -> Target {
        if layout.viewFrame.contains(at) { return .view }
        if previewOn, layout.previewFrame.contains(at) { return .preview }
        let tiles = layout.tilesFrame
        let shape = SceneGrid.shape(count: count, width: tiles.width)
        // A hand that strays a little off the row still means the row.
        guard shape.columns > 0, tiles.insetBy(dx: 0, dy: -Self.stray).contains(at) else { return .nowhere }
        // A few scenes do not fill the row: beyond the last is after the last.
        let column = min(shape.columns, Int(((at.x - tiles.minX) / SceneGrid.frame(0, count: count, in: tiles).width).rounded()))
        let row = min(shape.rows - 1, max(0, Int((at.y - tiles.minY) / (tiles.height / Double(shape.rows)))))
        return .gap(min(count, row * shape.columns + column))
    }

    static let stray = OperateLayout.air - 1

    /// What letting go does; nil where it changes nothing. In the row it moves
    /// the scene there. On a monitor it does what a click does with that
    /// monitor as the one in charge: into the Preview, or straight on air with
    /// the scene's own way or the transition in force. What waited in the
    /// Preview goes on waiting there.
    public static func drop(
        _ item: ShowStateView.Item, on target: Target, show: ShowStateView?, viewItem: String?, previewItem: String?,
        previewOn: Bool, running: Bool, transition: TransitionChoice
    ) -> SceneClick? {
        let items = show?.rundown?.items ?? []
        switch target {
        case .nowhere, .missing, .corner, .tile, .list, .part: return nil
        case .gap(let gap):
            guard let at = items.firstIndex(where: { $0.id == item.id }), gap != at, gap != at + 1 else { return nil }
            return .send([.rundownMove(itemId: item.id, before: items.indices.contains(gap) ? items[gap].id : nil)])
        case .preview:
            return SceneClick.of(item: item, viewItem: viewItem, previewItem: previewItem, previewOn: true, transition: transition)
        case .view:
            guard running else { return .nothing("Start the show first: then a scene can go on air") }
            let pair = TransitionSwitches.pair(to: item, from: viewItem, show: show)
            if previewOn, item.id == previewItem { return .send([(pair ?? transition).take]) }
            let go = SceneClick.of(item: item, viewItem: viewItem, previewItem: previewItem, previewOn: false, transition: transition, pair: pair)
            guard case .send(let commands) = go, previewOn, let previewItem, previewItem != item.id,
                  commands.contains(where: { $0.name == "preview.set" }) else { return go }
            return .send(commands + [.previewSet(itemRef: previewItem)])
        }
    }

    /// What a lit target says, before the hand lets go.
    public static func words(_ target: Target, item: ShowStateView.Item, show: ShowStateView?, viewItem: String?,
                             transition: TransitionChoice, rate: Int) -> String? {
        switch target {
        case .view:
            "Let go: ON AIR, " + (TransitionSwitches.pair(to: item, from: viewItem, show: show) ?? transition).label(rate: rate)
        case .preview: "Let go: into the Preview"
        case .gap, .missing, .corner, .tile, .list, .part, .nowhere: nil
        }
    }
}

/// What a right-click on a scene offers, in order.
public enum SceneMenu {
    public struct Choice: Equatable, Sendable, Identifiable {
        public let title: String
        public let command: ShellCommand
        /// Why it cannot be done now; nil when it can.
        public var not: String?
        public var id: String { title }
    }

    public static func of(_ item: ShowStateView.Item, show: ShowStateView?, viewItem: String?, previewItem: String?) -> [Choice] {
        let items = show?.rundown?.items ?? []
        guard let at = items.firstIndex(where: { $0.id == item.id }) else { return [] }
        let after = { (i: Int) -> String? in items.indices.contains(i) ? items[i].id : nil }
        var out = [
            item.skipped == true
                ? Choice(title: "Put Back in the Show", command: .rundownSkip(itemId: item.id, skip: false))
                : Choice(title: "Skip", command: .rundownSkip(itemId: item.id, skip: true)),
            Choice(title: "Add Again After This", command: .rundownAdd(.item(item.id), before: after(at + 1))),
        ]
        if item.added == true {
            let busy = item.id == viewItem ? "it is on air" : item.id == previewItem ? "it is in the Preview" : nil
            out.append(Choice(title: "Remove", command: .rundownRemove(itemId: item.id), not: busy))
        }
        out.append(Choice(title: "Move Earlier", command: .rundownMove(itemId: item.id, before: after(at - 1)), not: at == 0 ? "it is the first" : nil))
        out.append(Choice(title: "Move Later", command: .rundownMove(itemId: item.id, before: after(at + 2)), not: at == items.count - 1 ? "it is the last" : nil))
        return out
    }
}
