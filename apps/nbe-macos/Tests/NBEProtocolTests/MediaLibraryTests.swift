import CoreGraphics
import NBEProtocol
import XCTest
@testable import NBEShell

/// The library's Media side (v0.4.46 row 64): what is on it, what a tile says
/// and wears, and how many there is room for.
final class MediaLibraryTests: XCTestCase {
    private func element(_ id: String, _ kind: String, _ source: String, visible: Bool = true) -> ShowStateView.SceneElement {
        .init(id: id, kind: "clip", source: .init(kind: kind, id: source), visible: visible, opacity: 1, box: .full, boxFixed: false,
              declared: .init(visible: visible, opacity: 1, box: .full))
    }

    /// Storm on the View; the map, and through a scene in it the tower, in the
    /// Preview, where the sky is hidden.
    private var show: ShowStateView {
        var show = ShowStateView()
        show.media = [
            .init(id: "storm_clip", kind: "video", path: "/show/storm.mp4", durationFrames: 375), .init(id: "sky", kind: "video"),
            .init(id: "map", kind: "image"), .init(id: "tower", kind: "image"), .init(id: "lost", kind: "video", state: "missing", durationFrames: 90),
            .init(id: "media-fire", name: "Fire", kind: "video", state: "loading"), .init(id: "media-bad", name: "Bad", kind: "image", state: "failed"),
        ]
        show.scenes = [
            .init(id: "STORM", name: "Storm", elements: [element("s", "asset", "storm_clip")]),
            .init(id: "NEXT", name: "Next", elements: [element("m", "asset", "map"), element("k", "asset", "sky", visible: false), element("t", "scene", "TOWER")]),
            .init(id: "TOWER", name: "Tower", elements: [element("t", "asset", "tower"), element("n", "scene", "NEXT")]),
        ]
        show.rundown = .init(id: "r", items: [.init(id: "A", state: "LIVE", sceneRef: "STORM"), .init(id: "B", state: "ARMED", sceneRef: "NEXT")])
        return show
    }

    func testATileSaysWhatItIsAndHowLongOrWhyItIsNotThere() {
        let tiles = MediaLibrary.tiles(show, rate: 30)
        XCTAssertEqual(tiles.map(\.name), ["Storm clip", "Sky", "Map", "Tower", "Lost", "Fire", "Bad"])
        XCTAssertEqual(tiles.map(\.note), ["0:13", nil, nil, nil, "MISSING", "GETTING READY", "CANNOT BE SHOWN"])
        XCTAssertEqual(tiles.map(\.isVideo), [true, true, false, false, true, true, false])
        XCTAssertEqual(tiles[0].source, AddSource(kind: .media, source: "storm_clip", name: "Storm clip", title: "Storm clip"))
        XCTAssertEqual(MediaLibrary.sources(show).map(\.source), ["storm_clip", "sky", "map", "tower", "media-fire"], "what is not there is not offered")
        XCTAssertEqual(MediaLibrary.tiles(nil, rate: 30), [])
    }

    /// Row 70: a chart says how many lines it has, once it is read.
    func testAChartIsATileOfItsOwnKind() {
        var show = show
        let facts = ShowStateView.ChartFacts(title: "Rain and heat", lines: [.init(id: "rain", name: "Rain"), .init(id: "heat", name: "Heat")], cases: ["Rain"])
        show.media = [.init(id: "world", kind: "chart", chart: facts), .init(id: "media-rain", name: "Rain", kind: "chart", state: "loading")]
        let tiles = MediaLibrary.tiles(show, rate: 30)
        XCTAssertEqual(tiles.map(\.kind), [.chart, .chart])
        XCTAssertEqual(tiles.map(\.note), ["2 lines", "GETTING READY"])
        XCTAssertEqual(tiles.map(\.isVideo), [false, false])
        XCTAssertEqual(ChartLook.count(1), "1 line")
    }

    func testATileIsGoldOnTheAirAndGreenWhenItIsNext() {
        let roles = MediaLibrary.tiles(show, rate: 30).map { MediaLibrary.role($0, show: show, viewItem: "A", previewItem: "B") }
        XCTAssertEqual(roles, [.onAir, .neutral, .next, .next, .fault, .neutral, .fault], "what is hidden is not next, and a scene in itself ends")
        XCTAssertEqual(MediaLibrary.role(MediaLibrary.tiles(show, rate: 30)[2], show: show, viewItem: "B", previewItem: "B"), .onAir)
        XCTAssertEqual(MediaLibrary.role(MediaLibrary.tiles(show, rate: 30)[2], show: show, viewItem: nil, previewItem: nil), .neutral)
    }

    func testAPictureOfASlideshowIsSeenWithIt() {
        var e = element("trip", "none", "none")
        e.slides = .init([.init(id: "map", name: "Map")])
        var show = show
        show.scenes = [.init(id: "STORM", name: "Storm", elements: [e])]
        XCTAssertTrue(MediaLibrary.isSeen("map", in: "A", show))
        XCTAssertFalse(MediaLibrary.isSeen("tower", in: "A", show))
    }

    func testAsManyTilesAsThereIsRoomForAndALineToTurnThePagesWhenThatIsNotAll() {
        let wide = MediaLibrary.grid(count: 9, in: CGSize(width: 360, height: 300))
        XCTAssertEqual([wide.columns, wide.rows], [3, 3])
        XCTAssertEqual(wide.tile, CGSize(width: 120, height: 88))
        let more = MediaLibrary.grid(count: 10, in: CGSize(width: 360, height: 290))
        XCTAssertEqual(more.rows, 2, "the third row gives way to the pages")
        XCTAssertLessThanOrEqual(Double(more.rows) * more.tile.height + MediaLibrary.turning, 290)
        XCTAssertEqual(MediaLibrary.grid(count: 5, in: CGSize(width: 200, height: 20)).holds, 2, "one row at the least")
    }

    func testAVideoIsKnownByAPictureOfIt() async throws {
        let media = URL(fileURLWithPath: #filePath).appendingPathComponent("../../../../../tests/fixtures/media").standardizedFileURL
        let read = await MediaFiles.small(video: media.appendingPathComponent("vfr.mp4"), pixels: 64)
        let small = try XCTUnwrap(read)
        XCTAssertEqual(max(small.width, small.height), 64)
        let again = await SmallPictures.of(video: media.appendingPathComponent("vfr.mp4").path)
        XCTAssertNotNil(again)
        let none = await MediaFiles.small(video: URL(fileURLWithPath: #filePath), pixels: 64)
        XCTAssertNil(none, "no video")
        let gone = await SmallPictures.of(video: "/nowhere/storm.mp4")
        XCTAssertNil(gone)
    }
}
