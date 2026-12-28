import CoreGraphics
import Foundation
import NBEProtocol

// A camera, a guest, a web page, a screen share, a video or a picture of the
// show carried over the board by hand (v0.4.46 row 64; sheet 1 A18: "drag from library into scene/rundown;
// drag-to-air"). A file from the Mac goes by the same places: what is let go
// on the middle of a monitor is a scene of its own there, in a corner it goes
// into that corner of the scene that is there, on a scene's tile into that
// scene, and between two tiles it is a scene there. The views only draw it.

/// Where a thing that is no scene yet would land.
public enum Loose {
    /// How much of a tile's width, at either end, still means the gap beside it.
    static let edge = 0.24

    public static func target(_ at: CGPoint, in layout: OperateLayout, show: ShowStateView?, viewItem: String?, previewItem: String?,
                              previewOn: Bool) -> SceneDrag.Target {
        for place in InspectedScene.Place.allCases where place == .onAir || previewOn {
            if let corner = BoxPreset.corner(at: at, in: layout.picture(place)),
               scene(on: place, show: show, viewItem: viewItem, previewItem: previewItem) != nil { return .corner(place, corner) }
        }
        let items = show?.rundown?.items ?? []
        if let i = items.indices.first(where: {
            let tile = SceneGrid.frame($0, count: items.count, in: layout.tilesFrame)
            return tile.insetBy(dx: tile.width * edge, dy: 0).contains(at)
        }), scene(tile: i, show: show, viewItem: viewItem) != nil { return .tile(i) }
        return SceneDrag(item: "", at: at).target(in: layout, count: items.count, previewOn: previewOn)
    }

    /// The scene it would go into; nil where it would be one of its own.
    public static func scene(_ target: SceneDrag.Target, show: ShowStateView?, viewItem: String?, previewItem: String?) -> InspectedScene? {
        switch target {
        case .corner(let place, _): scene(on: place, show: show, viewItem: viewItem, previewItem: previewItem)
        case .tile(let i): scene(tile: i, show: show, viewItem: viewItem)
        case .list(let scene): scene
        case .gap, .preview, .view, .missing, .part, .nowhere: nil
        }
    }

    private static func scene(on place: InspectedScene.Place, show: ShowStateView?, viewItem: String?, previewItem: String?) -> InspectedScene? {
        scene(of: place == .onAir ? viewItem : previewItem, place, show, viewItem)
    }

    private static func scene(tile i: Int, show: ShowStateView?, viewItem: String?) -> InspectedScene? {
        guard let items = show?.rundown?.items, items.indices.contains(i) else { return nil }
        return scene(of: items[i].id, items[i].id == viewItem ? .onAir : .next, show, viewItem)
    }

    /// Nil too for a scene the control plane does not say the contents of:
    /// what is in it is sent along with what goes into it. A scene that is on
    /// both monitors is on the air, by whichever it is meant.
    private static func scene(of item: String?, _ place: InspectedScene.Place, _ show: ShowStateView?, _ viewItem: String?) -> InspectedScene? {
        let items = show?.rundown?.items ?? []
        guard let item, let ref = items.first(where: { $0.id == item })?.sceneRef, let scene = show?.scenes?.first(where: { $0.id == ref }), scene.elements != nil else { return nil }
        return InspectedScene(place: place, id: ref, item: item, name: scene.name ?? SoundName.of(ref),
                              live: items.first { $0.id == viewItem }?.sceneRef == ref)
    }

    /// What it says of a scene it would go into, before the hand lets go.
    public static func words(_ target: SceneDrag.Target, into scene: InspectedScene) -> String {
        let air = scene.live ? "ON AIR, " : ""
        return if case .corner = target { "Let go: \(air)in this corner of \(scene.name)" } else { "Let go: \(air)into \(scene.name)" }
    }
}

extension BoxPreset {
    static let corners = [BoxPreset.topLeft, .topRight, .bottomLeft, .bottomRight]

    /// The corner of `picture` a hand at `at` means: over where the thing
    /// would be, or between that and the edge.
    static func corner(at: CGPoint, in picture: CGRect) -> BoxPreset? {
        guard picture.width > 0, picture.contains(at) else { return nil }
        let (x, y) = ((at.x - picture.minX) / picture.width, (at.y - picture.minY) / picture.height)
        return corners.first { corner in
            let b = corner.box
            return (b.x < 0.5 ? x <= b.x + b.w : x >= b.x) && (b.y < 0.5 ? y <= b.y + b.h : y >= b.y)
        }
    }
}

extension OperateLayout {
    /// A monitor's picture, under its label.
    public func picture(_ place: InspectedScene.Place) -> CGRect {
        let frame = place == .onAir ? viewFrame : previewFrame
        return CGRect(x: frame.minX, y: frame.minY + Self.label, width: frame.width, height: frame.height - Self.label)
    }
}

/// Something of the show in the hand.
public struct SourceDrag: Equatable, Sendable {
    public let source: AddSource
    /// The pointer, in the board's own coordinates.
    public var at: CGPoint

    public init(source: AddSource, at: CGPoint) {
        self.source = source
        self.at = at
    }

    /// What a row of the IN column is, to be put into a scene. The microphone
    /// is in every scene already, and a sound is played, not shown.
    public static func source(of row: InputRow) -> AddSource? {
        guard let colon = row.id.firstIndex(of: ":") else { return nil }
        let id = String(row.id[row.id.index(after: colon)...])
        let kind: ShellCommand.SourceKind
        switch row.kind {
        case .camera: kind = .camera
        case .guest: kind = .guest
        case .page: kind = .browser
        case .screen: kind = .screen
        case .microphone, .sound: return nil
        }
        return AddSource(kind: kind, source: id, name: row.name, title: row.name)
    }

    /// What letting go does.
    public enum Does: Equatable, Sendable {
        /// Into a scene that is there.
        case send([ShellCommand])
        /// The show has a scene of it alone: that one goes there.
        case take(ShowStateView.Item)
        /// A scene of its own is made, and goes there.
        case make(ShellCommand)
        case nothing(String)
    }

    public func drop(on target: SceneDrag.Target, show: ShowStateView?, viewItem: String?, previewItem: String?, running: Bool) -> Does? {
        if let scene = Loose.scene(target, show: show, viewItem: viewItem, previewItem: previewItem) {
            let corner: BoxPreset? = if case .corner(_, let corner) = target { corner } else { nil }
            return into(scene, corner, show)
        }
        let items = show?.rundown?.items ?? []
        let before = FileDrag.before(target, items: items, viewItem: viewItem)
        switch target {
        case .view where !running: return .nothing("Start the show first: then \(source.name) can go on air")
        case .view, .preview:
            if let own = own(show) { return .take(own) }
            return .make(make(before, show))
        case .gap: return .send([own(show).map { .rundownAdd(.item($0.id), before: before) } ?? make(before, show)])
        case .corner, .tile, .list, .missing, .part, .nowhere: return nil
        }
    }

    private func make(_ before: String?, _ show: ShowStateView?) -> ShellCommand {
        // A file put into the show has a scene of its own already.
        if source.kind == .media, show?.files?.contains(where: { $0.id == source.source }) == true { return .rundownAdd(.scene(source.source), before: before) }
        return .rundownAdd(.made(name: source.name, [.source(source.kind, source.source, box: nil)]), before: before)
    }

    /// Into the scene, over what is in it. What the scene has already is moved
    /// there, not shown twice.
    private func into(_ scene: InspectedScene, _ corner: BoxPreset?, _ show: ShowStateView?) -> Does {
        let rows = ElementInspector.rows(show: show, scene: scene.id, inputs: [])
        let there = show?.scenes?.first { $0.id == scene.id }?.elements?.first { isOf($0) }
        guard let there, let row = rows.first(where: { $0.id == there.id }) else {
            return .send([AddMenu.put(source, in: scene, rows: rows, at: corner?.box)])
        }
        guard let corner, row.movable else {
            return row.visible ? .nothing("\(scene.name) has \(source.name) in it") : .send([ElementInspector.eye(row, in: scene, everyScene: false)])
        }
        return .send([ElementInspector.place(corner, row, in: scene, everyScene: false, shown: true)])
    }

    private func isOf(_ e: ShowStateView.SceneElement) -> Bool {
        guard let s = e.source, s.id == source.source else { return false }
        // A screen share is a page to the show.
        return s.kind == (source.kind == .screen ? "browser" : source.kind == .media ? "asset" : source.kind.rawValue)
    }

    /// The first scene in the running order that shows it, whole, and nothing else.
    private func own(_ show: ShowStateView?) -> ShowStateView.Item? {
        show?.rundown?.items.first { item in
            guard item.skipped != true, let ref = item.sceneRef, let seen = show?.scenes?.first(where: { $0.id == ref })?.elements?.filter(\.visible) else { return false }
            return seen.count == 1 && isOf(seen[0]) && ElementGrip.isFull(seen[0].box)
        }
    }

    /// What a lit monitor or tile says, before the hand lets go.
    public func words(_ target: SceneDrag.Target, show: ShowStateView?, viewItem: String?, previewItem: String?, transition: TransitionChoice, rate: Int) -> String? {
        if let scene = Loose.scene(target, show: show, viewItem: viewItem, previewItem: previewItem) { return Loose.words(target, into: scene) }
        switch target {
        case .view:
            let own = own(show)
            return "Let go: ON AIR, " + (own.flatMap { TransitionSwitches.pair(to: $0, from: viewItem, show: show) } ?? transition).label(rate: rate)
        case .preview: return "Let go: into the Preview"
        case .part: return "Let go: \(source.name) in the story"
        case .gap, .corner, .tile, .list, .missing, .nowhere: return nil
        }
    }
}
