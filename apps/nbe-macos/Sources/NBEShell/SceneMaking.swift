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
        let files = (show?.files ?? []).filter { $0.state != "failed" }
        return [
            cameras.isEmpty && more.isEmpty ? [new] : cameras + more,
            has(.guest, show?.guestIds, plain: "Guest") + [another(.guest, show?.guestIds, stem: "guest", plain: "Guest")],
            has(.browser, pages, plain: "Web page") + [another(.browser, pages, stem: "page", plain: "Web page")],
            has(.screen, screens, plain: WebPages.screenShare) + [another(.screen, screens, stem: "screen", plain: WebPages.screenShare)],
            files.map { AddSource(kind: .media, source: $0.id, name: $0.name, title: $0.name) },
        ].filter { !$0.isEmpty }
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

    /// `source` in a scene, over what is in it.
    public static func put(_ source: AddSource, in scene: InspectedScene, rows: [ElementRow]) -> ShellCommand {
        put(.source(source.kind, source.source, box: place(in: rows)), in: scene, rows: rows)
    }

    /// A file of the show's media folder in a scene, over what is in it.
    public static func put(file: String, name: String, in scene: InspectedScene, rows: [ElementRow]) -> ShellCommand {
        put(.file(file, name: name, box: place(in: rows)), in: scene, rows: rows)
    }

    private static func put(_ content: ShellCommand.SceneContent, in scene: InspectedScene, rows: [ElementRow]) -> ShellCommand {
        .sceneSet(sceneId: scene.id, elements: Layers.contents(rows) + [content])
    }

    /// Where something new goes: with nothing there the whole picture, else a
    /// corner nothing is in, so that what the scene shows stays in sight. The
    /// hand takes it from there.
    static func place(in rows: [ElementRow]) -> ShowStateView.Box? {
        let there = rows.filter { $0.movable && $0.visible }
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

/// What is in front of what in a scene. The rows are the top first; a command
/// names the lowest first.
public enum Layers {
    static func contents(_ rows: [ElementRow]) -> [ShellCommand.SceneContent] { rows.reversed().map { .has($0.id) } }

    /// The gap a hand at `y` is at, among the rows drawn: 0 is over the first.
    public static func gap(at y: Double, rows: [CGRect]) -> Int { rows.filter { $0.midY < y }.count }

    /// `element` in front of the row at `gap`; nil where it is there already.
    public static func move(_ element: String, to gap: Int, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand? {
        guard let at = rows.firstIndex(where: { $0.id == element }), gap != at, gap != at + 1, (0...rows.count).contains(gap) else { return nil }
        var now = rows
        let row = now.remove(at: at)
        now.insert(row, at: gap > at ? gap - 1 : gap)
        return .sceneSet(sceneId: scene.id, elements: contents(now))
    }

    public static func takeOut(_ element: String, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand {
        .sceneSet(sceneId: scene.id, elements: contents(rows.filter { $0.id != element }))
    }

    /// What a right-click on a row offers.
    public static func menu(_ row: ElementRow, rows: [ElementRow], in scene: InspectedScene) -> [SceneMenu.Choice] {
        guard let at = rows.firstIndex(where: { $0.id == row.id }) else { return [] }
        let to = { (title: String, gap: Int, not: String) in
            let command = move(row.id, to: gap, rows: rows, in: scene)
            return SceneMenu.Choice(title: title, command: command ?? .sceneSet(sceneId: scene.id, elements: contents(rows)), not: command == nil ? not : nil)
        }
        return [
            to("Bring to Front", 0, "it is in front"),
            to("Bring Forward", max(0, at - 1), "it is in front"),
            to("Send Backward", min(rows.count, at + 2), "it is at the back"),
            to("Send to Back", rows.count, "it is at the back"),
            .init(title: "Take Out of the Scene", command: takeOut(row.id, rows: rows, in: scene)),
        ]
    }
}
