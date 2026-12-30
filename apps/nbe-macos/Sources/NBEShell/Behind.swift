import Foundation
import NBEProtocol

// What is behind somebody whose wall is taken out (v0.4.46 row 86; the
// operator, 2026-12-27: "Background: when the camera is chroma-keyed, the
// layer behind it displaying images, videos, loops"). One key beside the
// colours: it covers the whole View, whatever its shape, and a video goes
// round without a sound. One more press on it puts another in its place.

public enum Behind {
    /// A line of the key's menu.
    public struct Choice: Equatable, Sendable, Identifiable {
        /// The show's name for it; "" for nothing.
        public let id: String
        public let title: String
        public let symbol: String
        /// It is what is there.
        public let on: Bool
        public let command: ShellCommand
    }

    /// Nothing, then every picture and video the show has.
    public static func choices(_ row: ElementRow, rows: [ElementRow], in scene: InspectedScene, show: ShowStateView?) -> [Choice] {
        let now = now(row, rows: rows)
        let nothing = Choice(id: "", title: "Nothing", symbol: "rectangle.dashed", on: now == nil, command: set(nil, behind: row, rows: rows, in: scene))
        return [nothing] + MediaLibrary.tiles(show, rate: 1).filter { $0.isWell && $0.kind != .chart }.map { t in
            Choice(id: t.id, title: t.name, symbol: t.isVideo ? "film" : "photo", on: now?.asset == t.id,
                   command: set(.behind(.source(.media, t.id, box: nil), video: t.isVideo), behind: row, rows: rows, in: scene))
        }
    }

    /// A file of the show's media folder; nil where `element` is in the scene no more.
    public static func put(file: String, name: String, video: Bool, behind element: String, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand? {
        rows.first { $0.id == element }.map { set(.behind(.file(file, name: name, box: nil), video: video), behind: $0, rows: rows, in: scene) }
    }

    /// The video, the picture or the slideshow that is behind `row`.
    public static func now(_ row: ElementRow, rows: [ElementRow]) -> ElementRow? {
        covers(row, rows).flatMap { $0.asset != nil || $0.slides != nil ? $0 : nil }
    }

    /// The first thing under `row` that covers the View. Somebody else whose
    /// wall is taken out does not: the two have one thing behind them.
    private static func covers(_ row: ElementRow, _ rows: [ElementRow]) -> ElementRow? {
        let outer = Layers.groups(of: row.id, rows).last ?? row.id
        guard let last = Layers.block(of: outer, rows).last, let at = rows.firstIndex(where: { $0.id == last.id }) else { return nil }
        return rows[(at + 1)...].first { $0.group == nil && $0.visible && $0.wall == nil && ElementGrip.isFull($0.box) }
    }

    /// In the place of what is there, else in front of what covers the View,
    /// else behind all there is.
    private static func set(_ content: ShellCommand.SceneContent?, behind row: ElementRow, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand {
        var elements = Layers.contents(rows)
        var at = covers(row, rows).flatMap { elements.firstIndex(of: .has($0.id)) }.map { $0 + 1 } ?? 0
        if now(row, rows: rows) != nil {
            at -= 1
            elements.remove(at: at)
        }
        if let content { elements.insert(content, at: at) }
        return .sceneSet(sceneId: scene.id, elements: elements)
    }
}
