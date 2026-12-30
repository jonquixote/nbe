import CoreGraphics
import Foundation
import NBEProtocol

// A graphic and where it belongs (v0.4.46 rows 34 and 35; sheet 3 B4 and A8).
// A press puts it up over every scene, now, and the next press takes it down.
// Given to a scene it comes in with that scene and goes with it. Either way it
// may have a time. The views only draw this.

/// The scene a graphic would be given to by its key, and what is there.
public struct GraphicHome: Equatable, Sendable {
    /// The item, and its scene's name.
    public let item: String
    public let name: String
    /// It is on the air: what is given to it is seen at once.
    public let live: Bool

    /// The one waiting in the Preview, else (the Preview off, or empty) the
    /// one on the air: the monitors set the safety level (principle 4).
    public static func of(show: ShowStateView?, viewItem: String?, previewItem: String?, previewOn: Bool) -> GraphicHome? {
        let next = previewOn ? previewItem : nil
        guard let id = next ?? viewItem else { return nil }
        return of(id, show: show, viewItem: viewItem)
    }

    static func of(_ id: String, show: ShowStateView?, viewItem: String?) -> GraphicHome? {
        RunningOrder.name(id, show: show).map { GraphicHome(item: id, name: $0, live: id == viewItem) }
    }
}

extension GraphicPage {
    init(_ g: ShowStateView.Item.ItemGraphic) { self.init(templateId: g.templateId, fields: g.fields) }

    /// Words as the control plane reports them. A field that is no text is
    /// kept as what it is, so it is never taken for words that match.
    init(templateId: String, fields: [String: JSONValue]) {
        self.init(templateId: templateId, values: fields.mapValues { if case .string(let s) = $0 { s } else { "\($0)" } })
    }

    private func template(_ show: ShowStateView?) -> ShowStateView.Template? { show?.templates?.first { $0.id == templateId } }

    /// Up over every scene, with these words.
    func isOverEveryScene(_ show: ShowStateView?) -> Bool {
        guard let t = template(show) else { return false }
        if t.kind == "breakingBanner" {
            guard show?.breakingVisible == true, let b = show?.breakingFields else { return false }
            return GraphicControl.show(t, values: values) == .breakingShow(headline: b.headline, subhead: b.subhead)
        }
        return (show?.graphics ?? []).contains { g in
            g.templateId == templateId && g.fields.map { GraphicPage(templateId: templateId, fields: $0).values == values } == true
        }
    }

    /// Given to `item`, with these words.
    public func isWith(_ item: String?, _ show: ShowStateView?) -> Bool { with(item, show) != nil }

    private func with(_ item: String?, _ show: ShowStateView?) -> ShowStateView.Item.ItemGraphic? {
        show?.rundown?.items.first { $0.id == item }?.graphics?.first { GraphicPage($0) == self }
    }

    /// Where it is, for its light: on the air, over every scene or with the
    /// one on the View until its time is up; or waiting with the one in the
    /// Preview.
    public func role(show: ShowStateView?, viewItem: String?, previewItem: String?, onAirSeconds: Double?) -> BoardRole {
        if isOverEveryScene(show) || isUpWith(viewItem, show, onAirSeconds) { return .onAir }
        return isWith(previewItem, show) ? .next : .neutral
    }

    func isUpWith(_ viewItem: String?, _ show: ShowStateView?, _ onAirSeconds: Double?) -> Bool {
        guard let g = with(viewItem, show) else { return false }
        return g.seconds.map { (onAirSeconds ?? 0) < $0 } ?? true
    }

    /// A press: off the air when it is on it, however it came there; else on
    /// it now, over every scene (in place of whatever the template had up).
    /// Nil when its template has left the show.
    public func press(show: ShowStateView?, viewItem: String?, onAirSeconds: Double?, seconds: Double? = nil) -> ShellCommand? {
        guard let t = template(show) else { return nil }
        if isOverEveryScene(show) { return GraphicControl.hide(t) }
        if let viewItem, isUpWith(viewItem, show, onAirSeconds) { return .rundownGraphic(itemId: viewItem, templateId: templateId, fields: nil) }
        return GraphicControl.show(t, values: values, seconds: seconds)
    }

    /// In with `item` and out with it.
    public func give(to item: String, seconds: Double? = nil) -> ShellCommand {
        .rundownGraphic(itemId: item, templateId: templateId, fields: values, seconds: seconds)
    }
}

/// A graphic of the scene's own, as its row in the Scene list reads.
public struct GraphicRow: Equatable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let detail: String
    /// Its key: off this scene.
    public let takeOff: ShellCommand

    /// Top first, over the scene's elements, the last one given on top.
    public static func of(item: String, show: ShowStateView?) -> [GraphicRow] {
        (show?.rundown?.items.first { $0.id == item }?.graphics ?? []).reversed().compactMap { g in
            guard let t = show?.templates?.first(where: { $0.id == g.templateId }) else { return nil }
            return GraphicRow(id: "graphic/\(g.templateId)", name: GraphicPage(g).title(t),
                              detail: g.seconds.map { "goes after \($0.formatted(.number.precision(.fractionLength(0...1)))) s" } ?? "comes with the scene",
                              takeOff: .rundownGraphic(itemId: item, templateId: g.templateId, fields: nil))
        }
    }
}

/// A kept graphic in the hand.
public struct GraphicDrag: Equatable, Sendable {
    public let page: GraphicPage
    /// The pointer, in the board's own coordinates.
    public var at: CGPoint

    public init(page: GraphicPage, at: CGPoint) {
        self.page = page
        self.at = at
    }

    /// Where it would land.
    public enum Target: Equatable, Sendable {
        /// The View: on the air now, over every scene.
        case onAir
        /// A scene, by its tile or as the one in the Preview.
        case with(GraphicHome, tile: Int?)
    }

    /// Nil where it would do nothing.
    public func target(in layout: OperateLayout, show: ShowStateView?, viewItem: String?, previewItem: String?, previewOn: Bool) -> Target? {
        guard show?.templates?.contains(where: { $0.id == page.templateId }) == true else { return nil }
        if layout.viewFrame.contains(at) { return .onAir }
        if layout.previewFrame.contains(at) {
            guard previewOn, let previewItem else { return nil }
            return GraphicHome.of(previewItem, show: show, viewItem: viewItem).map { .with($0, tile: nil) }
        }
        let items = show?.rundown?.items ?? []
        guard let i = items.indices.first(where: { SceneGrid.frame($0, count: items.count, in: layout.tilesFrame).contains(at) }) else { return nil }
        return GraphicHome.of(items[i].id, show: show, viewItem: viewItem).map { .with($0, tile: i) }
    }

    /// What letting go does.
    public func drop(on target: Target, show: ShowStateView?, seconds: Double?) -> ShellCommand? {
        switch target {
        case .onAir:
            guard let t = show?.templates?.first(where: { $0.id == page.templateId }) else { return nil }
            return GraphicControl.show(t, values: page.values, seconds: seconds)
        case .with(let home, _): return page.give(to: home.item, seconds: seconds)
        }
    }

    /// What a lit target says, before the hand lets go.
    public static func words(_ target: Target) -> String {
        switch target {
        case .onAir: "Let go: ON AIR, over every scene"
        case .with(let home, _): home.live ? "Let go: ON AIR, with \(home.name)" : "Let go: comes in with \(home.name)"
        }
    }
}

/// Breaking news (v0.4.46 row 35; sheet 3 A8): a headline typed, and a scene
/// with its banner up is next. It is an airing like any other: it goes where a
/// click on its tile would, and Undo takes it back out.
public struct Breaking: Equatable, Sendable {
    public var headline = ""
    public var subhead = ""
    /// The scene picked by hand; nil for the one it would pick.
    public var scene: String?

    public init(headline: String = "", subhead: String = "", scene: String? = nil) {
        self.headline = headline
        self.subhead = subhead
        self.scene = scene
    }

    static func banner(_ show: ShowStateView?) -> ShowStateView.Template? { show?.templates?.first { $0.kind == "breakingBanner" } }

    /// Why there is no BREAKING in this show; nil when there is.
    public static func not(_ show: ShowStateView?) -> String? {
        guard show?.rundown != nil, !(show?.scenes ?? []).isEmpty else { return "Open a show first" }
        return banner(show) == nil ? "This show has no breaking banner" : nil
    }

    /// The scene it goes on with: the one picked, else the last one picked in
    /// this show, else the first with a camera in it (somebody reads it), else
    /// the one on the air.
    public func home(show: ShowStateView?, last: String?, viewItem: String?) -> ShowStateView.Scene? {
        let scenes = show?.scenes ?? []
        let has = { (id: String?) in scenes.first { $0.id == id } }
        return has(scene) ?? has(last)
            ?? scenes.first { $0.elements?.contains { $0.source?.kind == "camera" && $0.visible } == true }
            ?? has(show?.rundown?.items.first { $0.id == viewItem }?.sceneRef) ?? scenes.first
    }

    /// The scene, its banner up, straight after the one on the air; nil until
    /// there is a headline.
    public func add(show: ShowStateView?, last: String?, viewItem: String?) -> ShellCommand? {
        guard let t = Self.banner(show), let first = GraphicControl.fields(t).first,
              let home = home(show: show, last: last, viewItem: viewItem) else { return nil }
        // The first field is the headline, whatever the template calls it.
        guard let words = GraphicControl.words(t, ["subhead": subhead].merging([first.name: headline]) { _, b in b }) else { return nil }
        let items = show?.rundown?.items ?? []
        let after = items.firstIndex { $0.id == viewItem }.map { $0 + 1 } ?? 0
        return .rundownAdd(.scene(home.id), before: items.indices.contains(after) ? items[after].id : nil,
                           graphic: .init(templateId: t.id, fields: words))
    }
}

/// How the Graphics side of the library uses its height (v0.4.46 row 77): the
/// words to be typed whole, and as many kept graphics as there is room for, one
/// at the least.
public struct GraphicsPlan: Equatable, Sendable {
    public static let row = 30.0
    /// The kept graphics shown at once.
    public let rows: Int
    /// The fields side by side.
    public let beside: Bool
    public let gap: Double

    /// The templates' keys, a field, SHOW and its row, and WITH's.
    static let line = 28.5

    static func form(fields: Int, gap: Double) -> Double { Double(3 + fields) * line + Double(2 + fields) * gap }

    public static func of(kept: Int, fields: Int, height: Double) -> GraphicsPlan {
        func rows(_ fields: Int, _ gap: Double) -> Int { Int((height - form(fields: fields, gap: gap) - gap - 2) / row) }
        let tall = rows(fields, 7)
        if tall >= min(kept, 3) { return GraphicsPlan(rows: max(1, tall), beside: false, gap: 7) }
        let low = rows(1, 4)
        return low > tall ? GraphicsPlan(rows: max(1, low), beside: true, gap: 4) : GraphicsPlan(rows: max(1, tall), beside: false, gap: 7)
    }
}
