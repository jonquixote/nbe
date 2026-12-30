import CoreGraphics
import Foundation
import NBEProtocol

/// The library's Media side (v0.4.46 row 64): the show's own videos and
/// pictures and charts, and the files put into it, each a small picture to press or to
/// carry. The view only draws it.
public enum MediaLibrary {
    public struct Tile: Equatable, Identifiable, Sendable {
        /// Its asset.
        public let id: String
        public let name: String
        public let kind: MediaFiles.Kind
        public var isVideo: Bool { kind == .video }
        /// Where it is on this Mac.
        public let path: String?
        public let state: String
        /// How long a video is, "0:12", or how much a chart shows, "4 lines".
        public let length: String?

        /// What goes into a scene.
        public var source: AddSource { AddSource(kind: .media, source: id, name: name, title: name) }

        /// Said in the place of its length: why it is not there to be shown.
        public var note: String? {
            switch state {
            case "loading": "GETTING READY"
            case "missing": "MISSING"
            case "failed": "CANNOT BE SHOWN"
            default: length
            }
        }

        public var isWell: Bool { state != "missing" && state != "failed" }
    }

    public static func tiles(_ show: ShowStateView?, rate: Int) -> [Tile] {
        (show?.media ?? []).map { m in
            Tile(id: m.id, name: m.name ?? SoundName.of(m.id), kind: MediaFiles.kind(m.kind), path: m.path, state: m.state,
                 length: m.chart.map { ChartLook.count($0.lines.count) } ?? m.durationFrames.map { BoardTime.clock(max(1, Int((Double($0) / Double(max(1, rate))).rounded()))) })
        }
    }

    /// What the operator can put into a scene from a list: all that is well.
    public static func sources(_ show: ShowStateView?) -> [AddSource] {
        tiles(show, rate: 1).filter(\.isWell).map(\.source)
    }

    /// The scene `item` shows has it in it, to be seen: itself, in a slideshow,
    /// or in a scene that is in that scene.
    public static func isSeen(_ id: String, in item: String?, _ show: ShowStateView?) -> Bool {
        func has(_ scene: String, _ over: Set<String>) -> Bool {
            guard !over.contains(scene), let elements = show?.scenes?.first(where: { $0.id == scene })?.elements else { return false }
            return elements.contains { e in
                guard e.visible else { return false }
                return e.source?.kind == "asset" && e.source?.id == id || e.slides?.pictures.contains { $0.id == id } == true
                    || e.source?.kind == "scene" && has(e.source?.id ?? "", over.union([scene]))
            }
        }
        guard let item, let ref = show?.rundown?.items.first(where: { $0.id == item })?.sceneRef else { return false }
        return has(ref, [])
    }

    /// A tile's light: gold on the air, green next, red for one that is not there.
    public static func role(_ tile: Tile, show: ShowStateView?, viewItem: String?, previewItem: String?) -> BoardRole {
        if !tile.isWell { return .fault }
        if isSeen(tile.id, in: viewItem, show) { return .onAir }
        return isSeen(tile.id, in: previewItem, show) ? .next : .neutral
    }

    // MARK: How many there is room for

    /// The narrowest a tile is to know a picture by, and its words' line.
    static let narrowest = 104.0
    public static let foot = 20.0
    /// The line that turns the pages.
    public static let turning = 32.0

    public struct Grid: Equatable, Sendable {
        public let columns: Int
        public let rows: Int
        public let tile: CGSize
        public var holds: Int { columns * rows }
    }

    /// Tiles in the shape of the View, over a line of words, as many as there
    /// is room for; when that is not all, less the line that turns the pages.
    public static func grid(count: Int, in size: CGSize) -> Grid {
        let columns = max(2, Int(size.width / narrowest))
        let width = size.width / Double(columns)
        let height = (width * 9 / 16 + foot).rounded()
        let rows = { (room: Double) in max(1, Int(room / height)) }
        let all = rows(size.height)
        return Grid(columns: columns, rows: count <= columns * all ? all : rows(size.height - turning), tile: CGSize(width: width, height: height))
    }
}
