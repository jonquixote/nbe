import CoreGraphics
import NBEProtocol
import XCTest
@testable import NBEShell

/// A camera, a guest, a page or a screen share carried over the board by hand
/// (v0.4.46 row 64): where it would land, what is said of it, and what letting
/// go does.
final class SourceDragTests: XCTestCase {
    private let layout = OperateLayout.compute(width: 1440, height: 900, switches: 4)
    private let mix = TransitionChoice(kind: .mix, durationFrames: 15)
    private let camera = AddSource(kind: .camera, source: "main", name: "Desk", title: "Desk")

    private func element(_ id: String, _ kind: String, _ source: String, _ box: ShowStateView.Box = .full, visible: Bool = true, fixed: Bool = false) -> ShowStateView.SceneElement {
        .init(id: id, kind: kind, source: .init(kind: kind, id: source), visible: visible, opacity: 1, box: box, boxFixed: fixed, declared: .init(visible: visible, opacity: 1, box: box))
    }

    /// The guest on the air, both of them next, a scene that is not told of,
    /// and one with nothing in it.
    private func show(_ more: [ShowStateView.Scene] = []) -> ShowStateView {
        var show = ShowStateView()
        let scenes: [ShowStateView.Scene] = [
            .init(id: "GUEST", name: "Guest", elements: [element("g", "guest", "g1")]),
            .init(id: "BOTH", name: "Two-shot", elements: [element("g", "guest", "g1", BoxPreset.right.box), element("cam", "camera", "main", BoxPreset.left.box)]),
            .init(id: "FIELD", name: "Field report"),
            .init(id: "EMPTY", name: "Close", elements: []),
        ] + more
        show.scenes = scenes
        show.rundown = .init(id: "r", items: scenes.map { .init(id: "I_\($0.id)", state: "READY", sceneRef: $0.id) })
        return show
    }

    private func at(_ place: InspectedScene.Place, _ x: Double, _ y: Double) -> CGPoint {
        let p = layout.picture(place)
        return CGPoint(x: p.minX + p.width * x, y: p.minY + p.height * y)
    }
    private func onTile(_ i: Int, of count: Int, _ x: Double) -> CGPoint {
        let tile = SceneGrid.frame(i, count: count, in: layout.tilesFrame)
        return CGPoint(x: tile.minX + tile.width * x, y: tile.midY)
    }
    private func target(_ p: CGPoint, _ show: ShowStateView, view: String? = "I_GUEST", preview: String? = "I_BOTH", previewOn: Bool = true) -> SceneDrag.Target {
        Loose.target(p, in: layout, show: show, viewItem: view, previewItem: preview, previewOn: previewOn)
    }
    private func drop(_ target: SceneDrag.Target, _ show: ShowStateView, _ source: AddSource? = nil, view: String? = "I_GUEST", running: Bool = true) -> SourceDrag.Does? {
        SourceDrag(source: source ?? camera, at: .zero).drop(on: target, show: show, viewItem: view, previewItem: "I_BOTH", running: running)
    }

    // MARK: Where

    func testTheMiddleOfAMonitorIsTheMonitorAndACornerIsThatCornerOfItsScene() {
        let show = show()
        for place in InspectedScene.Place.allCases {
            XCTAssertEqual(target(at(place, 0.5, 0.5), show), place == .onAir ? .view : .preview)
            XCTAssertEqual(target(at(place, 0.5, 0.95), show), place == .onAir ? .view : .preview, "between two corners")
            for corner in BoxPreset.corners {
                let b = corner.box
                XCTAssertEqual(target(at(place, b.x + b.w / 2, b.y + b.h / 2), show), .corner(place, corner))
                XCTAssertEqual(target(at(place, b.x < 0.5 ? 0.002 : 0.998, b.y < 0.5 ? 0.002 : 0.998), show), .corner(place, corner), "to the very edge")
            }
        }
        let corner = at(.next, 0.9, 0.9)
        XCTAssertEqual(target(corner, show, preview: nil), .preview, "nothing there to put it into")
        XCTAssertEqual(target(corner, show, preview: "I_FIELD"), .preview, "what is in that scene is not known, and would be lost")
        XCTAssertEqual(target(corner, show, previewOn: false), .nowhere, "no Preview on the board")
        XCTAssertEqual(target(at(.onAir, 0.9, 0.9), show, previewOn: false), .corner(.onAir, .bottomRight))
    }

    func testTheMiddleOfATileIsItsSceneAndItsEndsAreBetweenTheScenes() {
        let show = show()
        XCTAssertEqual(target(onTile(1, of: 4, 0.5), show), .tile(1))
        XCTAssertEqual(target(onTile(1, of: 4, 0.1), show), .gap(1))
        XCTAssertEqual(target(onTile(1, of: 4, 0.9), show), .gap(2))
        XCTAssertEqual(target(onTile(2, of: 4, 0.3), show), .gap(2), "a scene whose contents are not known")
        XCTAssertEqual(target(CGPoint(x: 3, y: 400), show), .nowhere)
    }

    // MARK: What letting go does

    func testOnAMonitorItIsASceneOfItsOwnOnceAndThenThatOne() {
        let new = ShellCommand.rundownAdd(.made(name: "Desk", [.source(.camera, "main", box: nil)]), before: "I_BOTH")
        XCTAssertEqual(drop(.preview, show()), .make(new), "straight after what is on the air")
        XCTAssertEqual(drop(.view, show()), .make(new))
        XCTAssertEqual(drop(.view, show(), running: false), .nothing("Start the show first: then Desk can go on air"))
        XCTAssertEqual(drop(.gap(3), show()), .send([.rundownAdd(.made(name: "Desk", [.source(.camera, "main", box: nil)]), before: "I_EMPTY")]))
        let own = ShowStateView.Scene(id: "DESK", name: "Desk", elements: [element("hidden", "guest", "g1", visible: false), element("cam", "camera", "main")])
        let has = show([own])
        XCTAssertEqual(drop(.preview, has), .take(has.rundown!.items[4]), "what is hidden in it is not seen")
        XCTAssertEqual(drop(.view, has), .take(has.rundown!.items[4]))
        XCTAssertEqual(drop(.gap(0), has), .send([.rundownAdd(.item("I_DESK"), before: "I_GUEST")]), "that scene once more")
    }

    func testIntoASceneItGoesWhereTheHandPutItAndIsNeverThereTwice() {
        let show = show()
        XCTAssertEqual(drop(.corner(.onAir, .topLeft), show), .send([.sceneSet(sceneId: "GUEST", elements: [.has("g"), .source(.camera, "main", box: BoxPreset.topLeft.box)])]))
        XCTAssertEqual(drop(.tile(3), show), .send([.sceneSet(sceneId: "EMPTY", elements: [.source(.camera, "main", box: nil)])]), "all of the picture, where nothing is")
        XCTAssertEqual(drop(.tile(0), show), .send([.sceneSet(sceneId: "GUEST", elements: [.has("g"), .source(.camera, "main", box: BoxPreset.bottomRight.box)])]), "a corner nothing is in")
        XCTAssertEqual(drop(.corner(.next, .topRight), show), .send([.elementSet(elementId: "cam", scope: "BOTH", box: BoxPreset.topRight.box, over: 9)]), "it is there: it is moved")
        XCTAssertEqual(drop(.tile(1), show), .nothing("Two-shot has Desk in it"))
        XCTAssertNil(drop(.nowhere, show))
        XCTAssertNil(drop(.missing(0), show))
        var hidden = show
        hidden.scenes![1] = .init(id: "BOTH", name: "Two-shot", elements: [element("cam", "camera", "main", visible: false)])
        XCTAssertEqual(drop(.tile(1), hidden), .send([.elementSet(elementId: "cam", scope: "BOTH", visible: true)]), "it was hidden there")
        XCTAssertEqual(drop(.corner(.next, .topLeft), hidden), .send([.elementSet(elementId: "cam", scope: "BOTH", visible: true, box: BoxPreset.topLeft.box, over: 9)]), "it comes there, and is not seen on its way")
    }

    func testAScreenShareIsKnownByThePageItIs() {
        var show = show()
        show.scenes![1] = .init(id: "BOTH", name: "Two-shot", elements: [element("s", "browser", "screen1")])
        XCTAssertEqual(drop(.tile(1), show, AddSource(kind: .screen, source: "screen1", name: "Slides", title: "Slides")), .nothing("Two-shot has Slides in it"))
    }

    // MARK: What is said first

    func testAPlaceSaysWhatLettingGoDoesAndThatViewersWouldSeeIt() {
        let show = show()
        let words = { (t: SceneDrag.Target, view: String?) in
            SourceDrag(source: self.camera, at: .zero).words(t, show: show, viewItem: view, previewItem: "I_BOTH", transition: self.mix, rate: 30)
        }
        XCTAssertEqual(words(.view, "I_GUEST"), "Let go: ON AIR, MIX 0.5 s")
        XCTAssertEqual(words(.preview, "I_GUEST"), "Let go: into the Preview")
        XCTAssertEqual(words(.corner(.next, .topLeft), "I_GUEST"), "Let go: in this corner of Two-shot")
        XCTAssertEqual(words(.corner(.onAir, .topLeft), "I_GUEST"), "Let go: ON AIR, in this corner of Guest")
        XCTAssertEqual(words(.corner(.next, .topLeft), "I_BOTH"), "Let go: ON AIR, in this corner of Two-shot", "it is on both monitors")
        XCTAssertEqual(words(.tile(1), "I_GUEST"), "Let go: into Two-shot")
        XCTAssertEqual(words(.tile(0), "I_GUEST"), "Let go: ON AIR, into Guest")
        XCTAssertNil(words(.gap(1), "I_GUEST"))
    }

    func testWhatCanBeCarriedIsWhatCanBeSeen() {
        let row = { (id: String, kind: InputRow.Kind) in InputRow(id: id, kind: kind, name: "It", detail: "", role: .ready, level: nil, muted: false) }
        XCTAssertEqual(SourceDrag.source(of: row("camera:main", .camera))?.id, "camera:main")
        XCTAssertEqual(SourceDrag.source(of: row("guest:g1", .guest))?.id, "guest:g1")
        XCTAssertEqual(SourceDrag.source(of: row("browser:web", .page))?.id, "browser:web")
        XCTAssertEqual(SourceDrag.source(of: row("browser:screen1", .screen))?.id, "screen:screen1")
        XCTAssertNil(SourceDrag.source(of: row("mic", .microphone)), "in every scene already")
        XCTAssertNil(SourceDrag.source(of: row("sound:horn", .sound)))
    }

    // MARK: Of the library's Media side

    func testAVideoOfTheShowIsTakenByItsOwnSceneAndAFilePutInByTheOneItHas() {
        let clip = ShowStateView.SceneElement(id: "c", kind: "clip", source: .init(kind: "asset", id: "storm"), visible: true, opacity: 1, box: .full, boxFixed: false,
                                              declared: .init(visible: true, opacity: 1, box: .full))
        let storm = AddSource(kind: .media, source: "storm", name: "Storm", title: "Storm")
        XCTAssertEqual(drop(.preview, show(), storm), .make(.rundownAdd(.made(name: "Storm", [.source(.media, "storm", box: nil)]), before: "I_BOTH")))
        let with = show([.init(id: "STORM", name: "Storm surge", elements: [clip])])
        guard case .take(let item)? = drop(.preview, with, storm) else { return XCTFail("the scene the show has of it") }
        XCTAssertEqual(item.sceneRef, "STORM")
        // One that is only in another scene now has a scene all the same.
        var put = show()
        put.files = [.init(id: "media-fire", name: "Fire", kind: "video", state: "ready")]
        XCTAssertEqual(drop(.view, put, AddSource(kind: .media, source: "media-fire", name: "Fire", title: "Fire")), .make(.rundownAdd(.scene("media-fire"), before: "I_BOTH")))
        XCTAssertEqual(drop(.tile(3), show(), storm), .send([.sceneSet(sceneId: "EMPTY", elements: [.source(.media, "storm", box: nil)])]))
    }
}
