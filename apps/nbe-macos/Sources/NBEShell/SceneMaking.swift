import CoreGraphics
import Foundation
import NBEProtocol

// Scenes made and changed on the board (v0.4.46 row 37; sheet 1 A1: "one Add
// menu, plain names, device types first-class", A5: "Element list order = draw
// order; drag to reorder"). One list of what there is to show, wherever
// something is added: by the scenes' row it makes a scene of it, in the Scene
// list it goes into that scene. The views only draw it.

/// Something there is to show: a line of the Add menu.
public struct AddSource: Equatable, Sendable, Identifiable {
    public let kind: ShellCommand.SourceKind
    public let source: String
    /// By the operator's own name for it; a scene made of it is called this.
    public let name: String
    /// What the menu says.
    public let title: String
    /// A camera of this Mac that the show has not got yet (v0.4.46 row 39).
    public var device: String? = nil
    /// The show has none such yet.
    public var fresh = false

    public var id: String { device.map { "device:\($0)" } ?? "\(kind.rawValue):\(source)" }

    public var symbol: String {
        switch kind {
        case .camera: "video"
        case .guest: "person.crop.circle"
        case .browser: "globe"
        case .screen: "macwindow"
        case .media: "film"
        case .scene: "rectangle.on.rectangle"
        }
    }
}

public enum AddMenu {
    /// What the show has, a kind at a time, and one more guest, web page and
    /// screen share: a link, an address or a choice is all they take. The cameras of this Mac that the
    /// show has not got are offered by their own names (v0.4.46 row 39); where
    /// none is known, a show with no camera is offered the one macOS would
    /// give. `inputs` are the IN column's rows, for their names.
    public static func sources(show: ShowStateView?, inputs: [InputRow]) -> [[AddSource]] {
        func has(_ kind: ShellCommand.SourceKind, _ ids: [String]?, plain: String) -> [AddSource] {
            let ids = ids ?? []
            return ids.enumerated().map { n, id in
                let row = kind == .screen ? WebPages.prefix + id : "\(kind.rawValue):\(id)"
                let name = inputs.first { $0.id == row }?.name ?? (ids.count == 1 ? plain : "\(plain) \(n + 1)")
                return AddSource(kind: kind, source: id, name: name, title: name)
            }
        }
        func another(_ kind: ShellCommand.SourceKind, _ ids: [String]?, stem: String, plain: String) -> AddSource {
            let ids = ids ?? []
            let id = (1...).lazy.map { "\(stem)\($0)" }.first { !ids.contains($0) }!
            return AddSource(kind: kind, source: id, name: ids.isEmpty ? plain : "\(plain) \(ids.count + 1)", title: ids.isEmpty ? plain : "New \(plain)", fresh: true)
        }
        let cameras = has(.camera, show?.cameraIds, plain: "Camera")
        let new = another(.camera, show?.cameraIds, stem: "cam", plain: "Camera")
        let taken = Set(show?.devices?.inputs.compactMap(\.device) ?? [])
        let more = (show?.devices?.cameras ?? []).filter { !taken.contains($0.id) }
            .map { AddSource(kind: .camera, source: new.source, name: $0.name, title: $0.name, device: $0.id) }
        let pages = (show?.browsers ?? []).filter { !$0.isScreen }.map(\.browserId)
        let screens = (show?.browsers ?? []).filter(\.isScreen).map(\.browserId)
        return [
            cameras.isEmpty && more.isEmpty ? [new] : cameras + more,
            has(.guest, show?.guestIds, plain: "Guest") + [another(.guest, show?.guestIds, stem: "guest", plain: "Guest")],
            has(.browser, pages, plain: "Web page") + [another(.browser, pages, stem: "page", plain: "Web page")],
            has(.screen, screens, plain: WebPages.screenShare) + [another(.screen, screens, stem: "screen", plain: WebPages.screenShare)],
            MediaLibrary.sources(show),
        ].filter { !$0.isEmpty }
    }

    /// The other scenes that can be put into `scene` (v0.4.46 row 60): not one
    /// that has it in it, nor a file's own, which is offered as the file.
    public static func scenes(for scene: String, show: ShowStateView?) -> [AddSource] {
        let all = show?.scenes ?? []
        func has(_ id: String, seen: Set<String> = []) -> Bool {
            if id == scene { return true }
            guard !seen.contains(id) else { return false }
            return all.first { $0.id == id }?.elements?.contains { $0.source?.kind == "scene" && has($0.source?.id ?? "", seen: seen.union([id])) } == true
        }
        let files = Set((show?.files ?? []).map(\.id))
        return all.filter { !has($0.id) && !files.contains($0.id) }.map {
            let name = $0.name ?? SoundName.of($0.id)
            return AddSource(kind: .scene, source: $0.id, name: name, title: name)
        }
    }

    /// What adds `source` by `command`: a camera the show has not got is given
    /// its device first, so that no other is opened for it, and a new screen
    /// share asks at once what to show.
    public static func adding(_ source: AddSource, _ command: ShellCommand) -> [ShellCommand] {
        (source.device.map { [.inputSet(input: "camera:\(source.source)", device: $0, mirror: false)] } ?? []) + [command]
            + (source.kind == .screen && source.fresh ? WebPages.choose(source.source, open: false) : [])
    }

    /// A new scene at the end of the show, of one thing over the whole
    /// picture, or of nothing yet.
    public static func scene(of source: AddSource?) -> ShellCommand {
        .rundownAdd(.made(name: source?.name ?? "New scene", source.map { [.source($0.kind, $0.source, box: nil)] } ?? []), before: nil)
    }

    /// `source` in a scene, over what is in it: where a hand put it (`at`), or
    /// where there is room.
    public static func put(_ source: AddSource, in scene: InspectedScene, rows: [ElementRow], at box: ShowStateView.Box? = nil) -> ShellCommand {
        put(.source(source.kind, source.source, box: box ?? place(in: rows)), in: scene, rows: rows)
    }

    /// A file of the show's media folder in a scene, over what is in it.
    public static func put(file: String, name: String, in scene: InspectedScene, rows: [ElementRow], at box: ShowStateView.Box? = nil) -> ShellCommand {
        put(.file(file, name: name, box: box ?? place(in: rows)), in: scene, rows: rows)
    }

    /// Files of the show's media folder as one slideshow (v0.4.46 row 62), in
    /// a scene, or a scene of its own.
    public static func put(slideshow files: [ShellCommand.Picture], in scene: InspectedScene, rows: [ElementRow], at box: ShowStateView.Box? = nil) -> ShellCommand {
        put(.slideshow(files, box: box ?? place(in: rows)), in: scene, rows: rows)
    }

    public static func scene(slideshow files: [ShellCommand.Picture], show: ShowStateView?, before: String?) -> ShellCommand {
        .rundownAdd(.made(name: Slideshow.name(in: show), [.slideshow(files, box: nil)]), before: before)
    }

    private static func put(_ content: ShellCommand.SceneContent, in scene: InspectedScene, rows: [ElementRow]) -> ShellCommand {
        .sceneSet(sceneId: scene.id, elements: Layers.contents(rows) + [content])
    }

    /// Where something new goes: with nothing there the whole picture, else a
    /// corner nothing is in, so that what the scene shows stays in sight. The
    /// hand takes it from there.
    static func place(in rows: [ElementRow]) -> ShowStateView.Box? {
        let there = rows.filter { $0.movable && $0.visible && !$0.isGroup }
        guard !there.isEmpty else { return nil }
        let corners = [BoxPreset.bottomRight, .topRight, .bottomLeft, .topLeft].map(\.box)
        return corners.first { c in !there.contains { !ElementGrip.isFull($0.box) && meets($0.box, c) } } ?? corners[0]
    }

    private static func meets(_ a: ShowStateView.Box, _ b: ShowStateView.Box) -> Bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }
}

/// A row of the Scene list in the hand.
public struct RowDrag: Equatable, Sendable {
    public let element: String
    /// The pointer, in the board's own coordinates.
    public var at: CGPoint

    public init(element: String, at: CGPoint) {
        self.element = element
        self.at = at
    }
}

/// What is in front of what in a scene, and what is one group. The rows are the
/// top first, each group before what is in it; a command names the lowest first.
public enum Layers {
    static func contents(_ rows: [ElementRow]) -> [ShellCommand.SceneContent] { rows.reversed().map { .has($0.id) } }

    /// The same, of `rows` that came of `was`: a group that has something else
    /// in it now says what, and one with nothing left in it is gone.
    private static func contents(_ rows: [ElementRow], was: [ElementRow]) -> [ShellCommand.SceneContent] {
        let there = Set(rows.map(\.id))
        let inside = { (id: String, rows: [ElementRow]) in rows.reversed().filter { $0.group == id && there.contains($0.id) }.map(\.id) }
        return rows.reversed().compactMap { row in
            guard row.isGroup else { return .has(row.id) }
            let now = inside(row.id, rows)
            guard !now.isEmpty else { return nil }
            return Set(now) == Set(inside(row.id, was)) ? .has(row.id) : .holds(row.id, now)
        }
    }

    /// `element` and all that is in it, as they stand.
    static func block(of element: String, _ rows: [ElementRow]) -> [ElementRow] {
        guard let at = rows.firstIndex(where: { $0.id == element }) else { return [] }
        return [rows[at]] + rows[(at + 1)...].prefix { $0.depth > rows[at].depth }
    }

    /// The groups `element` is in, the nearest first.
    static func groups(of element: String, _ rows: [ElementRow]) -> [String] {
        guard let group = rows.first(where: { $0.id == element })?.group else { return [] }
        return [group] + groups(of: group, rows)
    }

    /// The gap a hand at `y` is at, among the rows drawn: 0 is over the first.
    public static func gap(at y: Double, rows: [CGRect]) -> Int { rows.filter { $0.midY < y }.count }

    /// How many groups deep a row put into the gap would be: it goes into the
    /// group the row under it is in.
    public static func depth(at gap: Int, rows: [ElementRow]) -> Int { rows.indices.contains(gap) ? rows[gap].depth : 0 }

    /// `element` and what is in it in front of the row at `gap`, in the group
    /// that one is in; nil where it is there already.
    public static func move(_ element: String, to gap: Int, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand? {
        guard let at = rows.firstIndex(where: { $0.id == element }), (0...rows.count).contains(gap) else { return nil }
        guard !(at..<at + block(of: element, rows).count).contains(gap) else { return nil }
        let under = rows.indices.contains(gap) ? rows[gap] : nil
        return move(element, over: under?.id, in: under?.group, rows: rows, scene: scene)
    }

    /// In `group`, in front of `next`, or behind all that is there.
    private static func move(_ element: String, over next: String?, in group: String?, rows: [ElementRow], scene: InspectedScene) -> ShellCommand? {
        var moved = block(of: element, rows)
        guard !moved.isEmpty else { return nil }
        moved[0].group = group
        var now = rows.filter { row in !moved.contains { $0.id == row.id } }
        let end = group.flatMap { g in now.firstIndex { $0.id == g }.map { $0 + block(of: g, now).count } } ?? now.count
        now.insert(contentsOf: moved, at: next.flatMap { id in now.firstIndex { $0.id == id } } ?? end)
        guard now.map(\.id) != rows.map(\.id) || now.map(\.group) != rows.map(\.group) else { return nil }
        return .sceneSet(sceneId: scene.id, elements: contents(now, was: rows))
    }

    /// `element`, and all that is in it.
    public static func takeOut(_ element: String, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand {
        let gone = Set(block(of: element, rows).map(\.id))
        return .sceneSet(sceneId: scene.id, elements: contents(rows.filter { !gone.contains($0.id) }, was: rows))
    }

    // MARK: Groups (v0.4.46 row 60)

    /// `element` and `other` as one: into the group that one of them is, else
    /// a new one, where the upper of the two was.
    static func group(_ element: String, with other: String, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand? {
        guard let a = rows.first(where: { $0.id == element }), let b = rows.first(where: { $0.id == other }) else { return nil }
        if a.isGroup != b.isGroup {
            let (one, into) = a.isGroup ? (b, a) : (a, b)
            return move(one.id, over: rows.first { $0.group == into.id }?.id, in: into.id, rows: rows, scene: scene)
        }
        let pair = rows.filter { $0.id == a.id || $0.id == b.id }.map(\.id)
        var now = contents(rows)
        guard let at = now.firstIndex(of: .has(pair[0])) else { return nil }
        now.insert(.group(pair.reversed()), at: at + 1)
        return .sceneSet(sceneId: scene.id, elements: now)
    }

    /// What was in the group `element` is in the scene by itself again.
    static func ungroup(_ element: String, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand {
        let group = rows.first { $0.id == element }?.group
        let now = rows.filter { $0.id != element }.map { row in
            var row = row
            if row.group == element { row.group = group }
            return row
        }
        return .sceneSet(sceneId: scene.id, elements: contents(now, was: rows))
    }

    /// `element` right over the group it is in.
    static func leave(_ element: String, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand? {
        guard let group = rows.first(where: { $0.id == element })?.group else { return nil }
        return move(element, over: group, in: rows.first { $0.id == group }?.group, rows: rows, scene: scene)
    }

    /// What a right-click on a row offers beside its place: what it can be one
    /// group with, and how it is by itself again.
    public struct GroupMenu: Equatable, Sendable {
        /// "Group With": the scene's other things.
        public let with: [SceneMenu.Choice]
        public let others: [SceneMenu.Choice]
    }

    public static func groupMenu(_ row: ElementRow, rows: [ElementRow], in scene: InspectedScene) -> GroupMenu {
        let with = row.group != nil ? [] : rows.filter { $0.group == nil && $0.id != row.id }.compactMap { other in
            group(row.id, with: other.id, rows: rows, in: scene).map { SceneMenu.Choice(title: other.name, command: $0, not: nil) }
        }
        let out = leave(row.id, rows: rows, in: scene).map { SceneMenu.Choice(title: "Take Out of the Group", command: $0, not: nil) }
        let apart = row.isGroup ? SceneMenu.Choice(title: "Ungroup", command: ungroup(row.id, rows: rows, in: scene), not: nil) : nil
        return GroupMenu(with: with, others: [apart, out].compactMap { $0 })
    }

    /// What a right-click on a row offers: its place among what is beside it,
    /// in the scene or in its group.
    public static func menu(_ row: ElementRow, rows: [ElementRow], in scene: InspectedScene) -> [SceneMenu.Choice] {
        let beside = rows.filter { $0.group == row.group }.map(\.id)
        guard let at = beside.firstIndex(of: row.id) else { return [] }
        let to = { (title: String, gap: Int, not: String) in
            // In front of this one, or behind them all.
            let next = beside.indices.contains(gap) ? beside[gap] : nil
            let command = gap == at || gap == at + 1 ? nil : move(row.id, over: next, in: row.group, rows: rows, scene: scene)
            return SceneMenu.Choice(title: title, command: command ?? .sceneSet(sceneId: scene.id, elements: contents(rows)), not: command == nil ? not : nil)
        }
        return [
            to("Bring to Front", 0, "it is in front"),
            to("Bring Forward", max(0, at - 1), "it is in front"),
            to("Send Backward", min(beside.count, at + 2), "it is at the back"),
            to("Send to Back", beside.count, "it is at the back"),
            .init(title: "Take Out of the Scene", command: takeOut(row.id, rows: rows, in: scene)),
        ]
    }
}
