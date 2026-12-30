import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// What is behind somebody whose wall is taken out (v0.4.46 row 86).
final class BehindTests: XCTestCase {
    typealias Element = ShowStateView.SceneElement
    private let scene = InspectedScene(place: .next, id: "SCN", item: "B2", name: "Desk", live: false)
    private let corner = ShowStateView.Box(x: 0.6, y: 0.1, w: 0.3, h: 0.3)

    private func camera(_ id: String, keyed: Bool = true, group: String? = nil) -> Element {
        .init(id: id, kind: "camera", source: .init(kind: "camera", id: id), group: group, visible: true, opacity: 1, box: .full, wall: keyed ? .init(color: "green", tolerance: 0.3) : nil, boxFixed: false,
              declared: .init(visible: true, opacity: 1, box: .full))
    }

    private func file(_ id: String, at box: ShowStateView.Box = .full, visible: Bool = true) -> Element {
        .init(id: "asset-\(id)", kind: "clip", source: .init(kind: "asset", id: id), visible: visible, opacity: 1, box: box, boxFixed: false, declared: .init(visible: true, opacity: 1, box: box))
    }

    /// `elements`, the top first, as the board is told them.
    private func show(_ elements: [Element]) -> ShowStateView {
        var show = ShowStateView()
        show.scenes = [.init(id: "SCN", name: "Desk", elements: elements)]
        show.media = [.init(id: "city", kind: "video"), .init(id: "media-wall", name: "The Wall", kind: "image"), .init(id: "world", kind: "chart"), .init(id: "lost", kind: "image", state: "missing")]
        return show
    }

    private func choices(_ elements: [Element], behind id: String = "cam") throws -> [Behind.Choice] {
        let show = show(elements), rows = ElementInspector.rows(show: show, scene: "SCN", inputs: [])
        return Behind.choices(try XCTUnwrap(rows.first { $0.id == id }), rows: rows, in: scene, show: show)
    }

    private func elements(_ c: Behind.Choice) -> [ShellCommand.SceneContent]? {
        guard case .sceneSet("SCN", nil, let elements) = c.command else { return nil }
        return elements
    }

    private let city = ShellCommand.SceneContent.behind(.source(.media, "city", box: nil), video: true)
    private let wall = ShellCommand.SceneContent.behind(.source(.media, "media-wall", box: nil), video: false)

    func testEveryPictureAndVideoOfTheShowCanBeThere() throws {
        let all = try choices([camera("cam")])
        XCTAssertEqual(all.map(\.title), ["Nothing", SoundName.of("city"), "The Wall"], "no chart, and nothing that is lost")
        XCTAssertEqual(all.map(\.on), [true, false, false])
        XCTAssertEqual(all.map(elements), [[.has("cam")], [city, .has("cam")], [wall, .has("cam")]])
    }

    func testAVideoGoesRoundWithoutASound() {
        XCTAssertEqual(city.payload, .object(["source": .object(["kind": .string("media"), "id": .string("city")]), "fill": .bool(true), "atEnd": .string("again"), "audio": .object(["muted": .bool(true)])]))
        XCTAssertEqual(wall.payload, .object(["source": .object(["kind": .string("media"), "id": .string("media-wall")]), "fill": .bool(true)]))
    }

    func testAnotherTakesThePlaceOfWhatIsThere() throws {
        // A logo between the two stays where it is.
        let all = try choices([camera("cam"), file("logo", at: corner), file("city")])
        XCTAssertEqual(all.map(\.on), [false, true, false])
        XCTAssertEqual(all.map(elements), [[.has("asset-logo"), .has("cam")], [city, .has("asset-logo"), .has("cam")], [wall, .has("asset-logo"), .has("cam")]])
    }

    func testItIsInFrontOfWhateverElseCoversTheView() throws {
        let all = try choices([camera("cam"), file("logo", at: corner), camera("far", keyed: false), file("city")])
        XCTAssertEqual(all.map(\.on), [true, false, false], "the other camera is behind it, and nobody sees the city")
        XCTAssertEqual(elements(all[2]), [.has("asset-city"), .has("far"), wall, .has("asset-logo"), .has("cam")])
        // One that is hidden covers nothing.
        XCTAssertEqual(elements(try choices([camera("cam"), file("city", visible: false)])[2]), [wall, .has("asset-city"), .has("cam")])
    }

    func testTwoWhoseWallsAreOutHaveOneThingBehindThem() throws {
        let two = [camera("cam"), camera("guest")]
        XCTAssertEqual(elements(try choices(two)[2]), [wall, .has("guest"), .has("cam")])
        for id in ["cam", "guest"] { XCTAssertEqual(try choices(two + [file("city")], behind: id).map(\.on), [false, true, false]) }
    }

    func testBehindOneInAGroupIsBehindTheGroup() throws {
        let group = Element(id: "desk", kind: "group", source: nil, visible: true, opacity: 1, box: .full, boxFixed: false, declared: .init(visible: true, opacity: 1, box: .full))
        XCTAssertEqual(elements(try choices([group, camera("cam", group: "desk"), camera("guest", group: "desk")])[2]), [wall, .has("guest"), .has("cam"), .has("desk")])
    }

    func testAFileGoesTheSameWayAndNowhereOnceItsPersonIsGone() {
        let rows = ElementInspector.rows(show: show([camera("cam"), file("city")]), scene: "SCN", inputs: [])
        XCTAssertEqual(Behind.put(file: "rain-1.mp4", name: "Rain", video: true, behind: "cam", rows: rows, in: scene),
                       .sceneSet(sceneId: "SCN", elements: [.behind(.file("rain-1.mp4", name: "Rain", box: nil), video: true), .has("cam")]))
        XCTAssertNil(Behind.put(file: "rain-1.mp4", name: "Rain", video: true, behind: "gone", rows: rows, in: scene))
    }
}
