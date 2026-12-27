import Foundation
import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// Scenes made and changed on the board (spec v0.4.46 row 37; sheet 1 A1, A5):
/// what the Add menu offers and what each line of it sends, where something
/// new goes, and what a drag of a row does.
final class SceneMakingTests: XCTestCase {
    private typealias Content = ShellCommand.SceneContent
    private let scene = InspectedScene(place: .next, id: "S", item: "A", name: "Host", live: false)

    private func row(_ id: String, _ box: ShowStateView.Box = .full, visible: Bool = true, movable: Bool = true) -> ElementRow {
        ElementRow(id: id, name: id, detail: "", symbol: "", visible: visible, opacity: 1, box: box, movable: movable, changed: false,
                   declared: .init(visible: visible, opacity: 1, box: box))
    }
    private func ids(_ c: ShellCommand?) -> [String]? {
        guard case .sceneSet("S", nil, let elements?) = c else { return nil }
        return elements.map { if case .has(let id) = $0 { id } else { "\($0)" } }
    }

    // MARK: The Add menu

    func testTheMenuOffersWhatTheShowHasByTheOperatorsNamesAndOneMoreGuestAndPage() {
        var show = ShowStateView()
        show.cameraIds = ["main", "wide"]
        show.guestIds = ["guest1"]
        show.browsers = [.init(browserId: "page1", url: nil), .init(browserId: "screen1", url: "screen:")]
        show.media = [.init(id: "desk_loop", kind: "video"), .init(id: "media-storm", name: "Storm", kind: "video", state: "loading"), .init(id: "media-x", name: "Broken", kind: "image", state: "failed")]
        let desk = InputRow(id: "camera:main", kind: .camera, name: "Desk", detail: "", role: .ready, level: nil, muted: false, defaultName: "Camera 1")
        let menu = AddMenu.sources(show: show, inputs: [desk])
        XCTAssertEqual(menu.map { $0.map(\.title) }, [["Desk", "Camera 2"], ["Guest", "New Guest"], ["Web page", "New Web page"], ["Screen share", "New Screen share"], ["Desk loop", "Storm"]],
                       "a file that cannot be shown is not offered")
        XCTAssertEqual(menu.flatMap { $0.map(\.id) },
                       ["camera:main", "camera:wide", "guest:guest1", "guest:guest2", "browser:page1", "browser:page2", "screen:screen1", "screen:screen2", "media:desk_loop", "media:media-storm"],
                       "a new one never takes the id of one there is")
        XCTAssertEqual(menu[1][1].name, "Guest 2", "a scene made of it is called what the IN column will call it")
    }

    func testAShowWithNothingIsStillOfferedOneOfEachKind() {
        let menu = AddMenu.sources(show: ShowStateView(), inputs: [])
        XCTAssertEqual(menu.map { $0.map(\.title) }, [["Camera"], ["Guest"], ["Web page"], ["Screen share"]])
        XCTAssertEqual(menu.flatMap { $0.map(\.id) }, ["camera:cam1", "guest:guest1", "browser:page1", "screen:screen1"])
    }

    /// Row 50: macOS's list comes with the thing it is for; one the show has
    /// is only added, showing what it shows.
    func testANewScreenShareAsksAtOnceWhatToShow() {
        var show = ShowStateView()
        let new = AddMenu.sources(show: show, inputs: [])[3][0]
        XCTAssertEqual(AddMenu.adding(new, AddMenu.scene(of: new)), [
            .rundownAdd(.made(name: "Screen share", [.source(.screen, "screen1", box: nil)]), before: nil),
            .browserOpen(browserId: "screen1", url: "screen:"),
            .browserControl(browserId: "screen1", action: .choose),
        ], "in the show, open, and then the question")
        show.browsers = [.init(browserId: "screen1", url: "screen:")]
        let desk = InputRow(id: "browser:screen1", kind: .screen, name: "Slides", detail: "", role: .ready, level: nil, muted: false, defaultName: "Screen share")
        let there = AddMenu.sources(show: show, inputs: [desk])[3][0]
        XCTAssertEqual(there.name, "Slides")
        XCTAssertEqual(AddMenu.adding(there, .rundownRestore), [.rundownRestore])
    }

    func testBesideTheScenesALineMakesASceneAtTheEnd() {
        let camera = AddMenu.sources(show: nil, inputs: [])[0][0]
        XCTAssertEqual(AddMenu.scene(of: camera), .rundownAdd(.made(name: "Camera", [.source(.camera, "cam1", box: nil)]), before: nil), "over the whole picture")
        XCTAssertEqual(AddMenu.scene(of: nil), .rundownAdd(.made(name: "New scene", []), before: nil))
    }

    func testInTheSceneListALinePutsItOverWhatIsThere() {
        let guest = AddMenu.sources(show: nil, inputs: [])[1][0]
        XCTAssertEqual(AddMenu.put(guest, in: scene, rows: [row("logo", movable: false), row("cam")]),
                       .sceneSet(sceneId: "S", elements: [.has("cam"), .has("logo"), .source(.guest, "guest1", box: BoxPreset.bottomRight.box)]), "the lowest first, the new one last")
        XCTAssertEqual(AddMenu.put(file: "map-1.png", name: "Map", in: scene, rows: []), .sceneSet(sceneId: "S", elements: [.file("map-1.png", name: "Map", box: nil)]))
    }

    func testSomethingNewLeavesInSightWhatTheSceneShows() {
        XCTAssertNil(AddMenu.place(in: []), "the first thing in a scene fills it")
        XCTAssertNil(AddMenu.place(in: [row("words", movable: false), row("cam", visible: false)]), "a graphic or what is hidden fills nothing")
        XCTAssertEqual(AddMenu.place(in: [row("cam")]), BoxPreset.bottomRight.box)
        XCTAssertEqual(AddMenu.place(in: [row("ana", BoxPreset.bottomRight.box), row("cam")]), BoxPreset.topRight.box, "never over another picture in a corner")
        let half = { (x: Double) in ShowStateView.Box(x: x, y: 0, w: 0.5, h: 1) }
        XCTAssertEqual(AddMenu.place(in: [row("ana", half(0.5))]), BoxPreset.bottomLeft.box)
        XCTAssertEqual(AddMenu.place(in: [row("ana", half(0.5)), row("cam", half(0))]), BoxPreset.bottomRight.box, "no corner is free: the first")
    }

    // MARK: What is in front

    func testARowGoesWhereTheHandPutsIt() {
        let rows = ["a", "b", "c", "d"].map { row($0) }
        let move = { (id: String, gap: Int) in self.ids(Layers.move(id, to: gap, rows: rows, in: self.scene)) }
        XCTAssertEqual(move("c", 0), ["d", "b", "a", "c"], "the lowest first: c is on top now")
        XCTAssertEqual(move("a", 4), ["a", "d", "c", "b"])
        XCTAssertEqual(move("a", 2), ["d", "c", "a", "b"])
        XCTAssertEqual(["b", "b", "gone"].enumerated().map { move($1, $0 == 0 ? 1 : 2) }, [nil, nil, nil], "where it is, or not there: nothing is sent")
        XCTAssertNil(move("a", 5))
    }

    func testTheGapIsTheOneTheHandIsNearest() {
        let frames = [CGRect(x: 0, y: 100, width: 200, height: 30), CGRect(x: 0, y: 134, width: 200, height: 130), CGRect(x: 0, y: 268, width: 200, height: 30)]
        XCTAssertEqual([90, 114, 116, 198, 200, 282, 284, 900].map { Layers.gap(at: $0, rows: frames) }, [0, 0, 1, 1, 2, 2, 3, 3])
    }

    func testARightClickOnARowOffersItsLayersAndTakesItOut() {
        let rows = ["a", "b", "c"].map { row($0) }
        let menu = { (id: String) in Layers.menu(rows.first { $0.id == id }!, rows: rows, in: self.scene) }
        XCTAssertEqual(menu("b").map(\.title), ["Bring to Front", "Bring Forward", "Send Backward", "Send to Back", "Take Out of the Scene"])
        XCTAssertEqual(menu("b").map(\.not), [nil, nil, nil, nil, nil])
        XCTAssertEqual(menu("b").map { ids($0.command) }, [["c", "a", "b"], ["c", "a", "b"], ["b", "c", "a"], ["b", "c", "a"], ["c", "a"]])
        XCTAssertEqual(menu("a").map(\.not), ["it is in front", "it is in front", nil, nil, nil])
        XCTAssertEqual(menu("c").map(\.not), [nil, nil, "it is at the back", "it is at the back", nil])
    }

    // MARK: Its words

    func testAFileInASceneGoesByItsOwnName() {
        var show = Fixture.show
        show.files = [.init(id: "media-storm", name: "Storm surge", kind: "video", state: "ready"), .init(id: "media-map", name: "Map", kind: "image", state: "ready")]
        show.set(scene: "SCN_HOST", name: "Me", elements: [.source(.camera, "main", box: nil), .source(.media, "media-map", box: nil), .source(.media, "media-storm", box: nil)])
        let rows = ElementInspector.rows(show: show, scene: "SCN_HOST", inputs: [])
        XCTAssertEqual(rows.map(\.name), ["Storm surge", "Map", "Camera"])
        XCTAssertEqual(rows.map(\.detail), ["video", "picture", "camera"])
    }

    func testUndoSaysWhichSceneAndWhatInIt() {
        var show = Fixture.show
        show.set(scene: "SCN_HOST", name: "Me", elements: [])
        let title = { (did: String, element: String?) in
            RunningOrder.title("Undo", .init(did: did, itemId: nil, elementId: element, sceneId: "SCN_HOST"), show: show,
                               inputs: Inputs.rows(status: Fixture.status, telemetry: Fixture.telemetry(alerts: "[]"), show: show, names: ["camera:main": "Desk"]))
        }
        XCTAssertEqual([title("rename", nil), title("layers", nil), title("scene", nil), title("putIn", nil)], ["Undo Rename Me", "Undo Rearrange Me", "Undo Change Me", "Undo Add Me"])
        XCTAssertEqual(title("takeOut", "cam"), "Undo Take Out Desk", "gone from this scene, it has its name from another")
        XCTAssertEqual(title("takeOut", "old_clock"), "Undo Take Out Old clock")
    }
}
