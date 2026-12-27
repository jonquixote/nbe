import Foundation
import NBEProtocol

// The inspector (v0.4.46 row 23; sheet 1 A17: "inline, non-modal element
// editing; no Properties dialog ... inspector beside the stack, never over
// it"). It is the library panel's Scene side: a scene's elements, top first,
// each with its eye; the one picked opens in place, under its own row, with
// what can be changed about it. Every press lands at once, in that scene
// alone or in every scene.

/// Which scene the inspector holds.
public struct InspectedScene: Equatable, Sendable, Identifiable {
    /// Where it is asked for: the monitor it is on.
    public enum Place: String, Sendable, CaseIterable {
        case next, onAir
    }

    public let place: Place
    public let id: String
    /// The item that plays it there: its own graphics come with it.
    public let item: String
    public let name: String
    /// The scene is on the air, whichever monitor it was picked by: a change
    /// here is seen by the viewers at once.
    public let live: Bool

    /// The key's word, in the monitors' own words.
    public var word: String { live ? "ON AIR" : "NEXT" }
}

/// One element of the scene, as its row reads.
public struct ElementRow: Equatable, Sendable, Identifiable {
    public let id: String
    /// Where it comes from, by the operator's own name for it ("Camera 1",
    /// "Ana"); without a source, the element's plain name, or the operator's.
    public let name: String
    /// Whose name that is, among `InputNames`, and what it is called without
    /// one: of a camera, its input's (one thing has one name everywhere). Nil
    /// for a guest who brought their own.
    public internal(set) var naming: Naming? = nil
    public struct Naming: Equatable, Sendable {
        public let key: String
        public let plain: String
    }
    /// What it is.
    public let detail: String
    public let symbol: String
    public let visible: Bool
    public let opacity: Double
    public internal(set) var box: ShowStateView.Box
    /// Its box can be moved.
    public let movable: Bool
    /// It airs otherwise than the show's own plan for it in this scene.
    public let changed: Bool
    let declared: ShowStateView.SceneElement.Declared

    /// The same element with its picture at `box`: where the hand put it,
    /// until the control plane says so too.
    public func at(_ box: ShowStateView.Box) -> ElementRow {
        var row = self
        row.box = box
        return row
    }
}

/// A place for a picture, one press each. Each keeps the frame's shape (its
/// width and height are the same part of the frame), so a picture is never
/// stretched; the halves sit high, clear of a lower third.
public enum BoxPreset: String, CaseIterable, Sendable, Identifiable {
    case full, left, right, topLeft, topRight, bottomLeft, bottomRight

    public var id: String { rawValue }

    public var box: ShowStateView.Box {
        switch self {
        case .full: .full
        case .left: .init(x: 0.03, y: 0.2, w: 0.46, h: 0.46)
        case .right: .init(x: 0.51, y: 0.2, w: 0.46, h: 0.46)
        case .topLeft: .init(x: 0.03, y: 0.04, w: 0.28, h: 0.28)
        case .topRight: .init(x: 0.69, y: 0.04, w: 0.28, h: 0.28)
        case .bottomLeft: .init(x: 0.03, y: 0.68, w: 0.28, h: 0.28)
        case .bottomRight: .init(x: 0.69, y: 0.68, w: 0.28, h: 0.28)
        }
    }

    public var words: String {
        switch self {
        case .full: "Full screen"
        case .left: "Left half"
        case .right: "Right half"
        case .topLeft: "Top left corner"
        case .topRight: "Top right corner"
        case .bottomLeft: "Bottom left corner"
        case .bottomRight: "Bottom right corner"
        }
    }

    /// The preset a box is on, to a hair; nil when it is none of them.
    public static func of(_ box: ShowStateView.Box) -> BoxPreset? {
        allCases.first { p in
            let b = p.box
            return abs(b.x - box.x) < 0.004 && abs(b.y - box.y) < 0.004 && abs(b.w - box.w) < 0.004 && abs(b.h - box.h) < 0.004
        }
    }
}

public enum ElementInspector {
    // MARK: Which scene

    /// The scenes the inspector offers: the Preview's (with the Preview on),
    /// then the View's; one of them when both play the same scene. A clip
    /// played by itself has no scene, and offers none.
    public static func scenes(show: ShowStateView?, viewItem: String?, previewItem: String?, previewOn: Bool) -> [InspectedScene] {
        let onAir = scene(of: viewItem, show)
        var out: [InspectedScene] = []
        if previewOn, let previewItem, let next = scene(of: previewItem, show), next.id != onAir?.id {
            out.append(InspectedScene(place: .next, id: next.id, item: previewItem, name: next.name ?? SoundName.of(next.id), live: false))
        }
        if let viewItem, let onAir {
            out.append(InspectedScene(place: .onAir, id: onAir.id, item: viewItem, name: onAir.name ?? SoundName.of(onAir.id), live: true))
        }
        return out
    }

    /// The one held: the place picked, else whichever there is.
    public static func held(_ scenes: [InspectedScene], picked: InspectedScene.Place) -> InspectedScene? {
        scenes.first { $0.place == picked } ?? scenes.first
    }

    private static func scene(of itemId: String?, _ show: ShowStateView?) -> ShowStateView.Scene? {
        guard let itemId, let ref = show?.rundown?.items.first(where: { $0.id == itemId })?.sceneRef else { return nil }
        return show?.scenes?.first { $0.id == ref }
    }

    // MARK: Its stack

    /// The scene's elements, top first, as the control plane sends them.
    /// `inputs` are the IN column's rows: a camera and a guest are called
    /// here what they are called there (principle 10). `names` are the
    /// operator's (`InputNames`), and `package` is the show they are of.
    public static func rows(show: ShowStateView?, scene: String, inputs: [InputRow], names: [String: String] = [:], package: String? = nil) -> [ElementRow] {
        (show?.scenes?.first { $0.id == scene }?.elements ?? []).map { e in
            // v0.4.46 row 36: a file put into the show goes by its own name.
            let file = show?.files?.first { e.source?.kind == "asset" && $0.id == e.source?.id }
            let (name, detail, symbol) = file.map { ($0.name, $0.kind == "video" ? "video" : "picture", $0.kind == "video" ? "film.fill" : "photo.fill") }
                ?? words(e, inputs: inputs)
            let input = e.source.flatMap { s in inputs.first { $0.id == "\(s.kind):\(s.id ?? "")" } }
            let key = InputNames.element(e.id, show: package)
            let naming = input.map { i in i.defaultName.map { ElementRow.Naming(key: i.id, plain: $0) } } ?? ElementRow.Naming(key: key, plain: name)
            return ElementRow(
                id: e.id, name: input == nil ? names[key] ?? name : name, naming: naming, detail: detail, symbol: symbol, visible: e.visible, opacity: e.opacity, box: e.box,
                movable: !e.boxFixed,
                changed: e.visible != e.declared.visible || abs(e.opacity - e.declared.opacity) > 0.0005 || e.box != e.declared.box,
                declared: e.declared)
        }
    }

    private static func words(_ e: ShowStateView.SceneElement, inputs: [InputRow]) -> (String, String, String) {
        let own = SoundName.of(e.id)
        switch (e.source?.kind, e.source?.id) {
        case ("camera", let id?):
            return (inputs.first { $0.id == "camera:\(id)" }?.name ?? "Camera", "camera", "video.fill")
        case ("guest", let id?):
            return (inputs.first { $0.id == "guest:\(id)" }?.name ?? "Guest", "guest", "person.crop.circle.fill")
        case ("browser", let id?):
            let row = inputs.first { $0.id == "browser:\(id)" }
            if row?.kind == .screen { return (row?.name ?? WebPages.screenShare, "screen share", "macwindow") }
            return (row?.name ?? "Web page", "web page", "globe")
        case ("asset", let id?):
            return (SoundName.of(id), e.kind == "videoLoop" ? "video, looping" : "clip", "film.fill")
        case ("template", _):
            return (own, e.kind == "ticker" ? "ticker" : "graphic", e.kind == "ticker" ? "text.line.first.and.arrowtriangle.forward" : "textformat")
        default:
            return (own, e.kind == "clock" ? "clock" : e.kind, e.kind == "clock" ? "clock.fill" : "square.on.square")
        }
    }

    // MARK: What a press sends

    /// `everyScene`: every scene's element with the id; else the scene's own
    /// (row 22). The value is always the one the hand asked for, never "the
    /// other one", so a press that arrives twice does the same thing.
    private static func scope(_ scene: InspectedScene, _ everyScene: Bool) -> String? { everyScene ? nil : scene.id }

    public static func eye(_ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scope(scene, everyScene), visible: !row.visible)
    }

    public static func opacity(_ value: Double, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scope(scene, everyScene), opacity: (min(1, max(0, value)) * 100).rounded() / 100)
    }

    public static func place(_ preset: BoxPreset, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        put(preset.box, row, in: scene, everyScene: everyScene)
    }

    public static func put(_ box: ShowStateView.Box, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scope(scene, everyScene), box: box)
    }

    /// The scene a hand on a monitor's own picture changes (v0.4.46 row 33;
    /// principle 4, the monitors set the safety level): the Preview's while
    /// it is on, and the View's only with the Preview off, when every click
    /// goes to air. A scene on both monitors is on the air: not to be had by
    /// its picture in the Preview.
    public static func underHand(_ place: InspectedScene.Place, show: ShowStateView?, viewItem: String?, previewItem: String?, previewOn: Bool) -> InspectedScene? {
        guard previewOn == (place == .next) else { return nil }
        return scenes(show: show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn).first { $0.place == place }
    }

    /// Back to the show's own plan for it, in this scene; nil when it is on
    /// it. Always this scene alone: another scene plans it otherwise.
    public static func asPlanned(_ row: ElementRow, in scene: InspectedScene) -> ShellCommand? {
        guard row.changed else { return nil }
        return .elementSet(elementId: row.id, scope: scene.id, visible: row.declared.visible, opacity: row.declared.opacity,
                           box: row.movable ? row.declared.box : nil)
    }

    // MARK: The room it has

    /// A page of the stack (principle 6: nothing in a main window scrolls).
    /// `capacity` rows fit; the picked row's page shows first.
    public struct Page: Equatable, Sendable {
        public let range: Range<Int>
        public let number: Int
        public let of: Int
    }

    public static func page(count: Int, capacity: Int, asked: Int) -> Page {
        let size = max(1, capacity)
        let pages = max(1, (count + size - 1) / size)
        let n = min(max(0, asked), pages - 1)
        return Page(range: min(count, n * size)..<min(count, (n + 1) * size), number: n, of: pages)
    }

    public static let rowHeight = 30.0
    public static let gap = 4.0
    /// The open row's controls: opacity, places, and the plan.
    public static let openHeight = 98.0

    /// How many rows fit in `height`, with one open (its controls stand in
    /// the room whether or not a row is open, so opening one never moves the
    /// page). The page's own keys take a row when there is more than a page.
    public static func capacity(height: Double, count: Int) -> Int {
        let fit = { (h: Double) in Int((h + gap) / (rowHeight + gap)) }
        let all = fit(height - openHeight - gap)
        return max(1, count <= all ? all : fit(height - openHeight - gap - rowHeight - gap))
    }
}
