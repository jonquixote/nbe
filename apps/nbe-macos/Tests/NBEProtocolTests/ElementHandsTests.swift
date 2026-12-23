import CoreGraphics
import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// Row 33: what a hand on a monitor has hold of, and where the picture goes.
final class ElementHandsTests: XCTestCase {
    private typealias Box = ShowStateView.Box

    private let reach = CGSize(width: 0.02, height: 0.02)

    private func row(_ id: String, _ box: ShowStateView.Box, visible: Bool = true, movable: Bool = true) -> ElementRow {
        ElementRow(id: id, name: id, detail: "", symbol: "", visible: visible, opacity: 1, box: box, movable: movable, changed: false,
                   declared: .init(visible: true, opacity: 1, box: box))
    }

    /// The live show's two-shot: a name over two pictures over a background.
    private var twoShot: [ElementRow] {
        [row("name", Box(x: 0.06, y: 0.7, w: 0.42, h: 0.16), movable: false), row("guest", Box(x: 0.4, y: 0.2, w: 0.4, h: 0.4)),
         row("cam", Box(x: 0.1, y: 0.1, w: 0.4, h: 0.4)), row("bg", .full)]
    }

    private func grip(_ x: Double, _ y: Double, _ rows: [ElementRow], picked: String? = nil) -> ElementGrip? {
        ElementGrip.at(CGPoint(x: x, y: y), rows: rows, picked: picked, reach: reach)
    }

    func testAPressTakesTheTopmostPictureOrThePickedOne() {
        XCTAssertEqual(grip(0.45, 0.3, twoShot), .init(element: "guest", part: .body), "where both are, the one on top")
        XCTAssertEqual(grip(0.45, 0.3, twoShot, picked: "cam"), .init(element: "cam", part: .body), "the picked one first")
        XCTAssertEqual(grip(0.2, 0.2, twoShot), .init(element: "cam", part: .body))
        XCTAssertEqual(grip(0.41, 0.21, twoShot), .init(element: "guest", part: .topLeft))
        XCTAssertEqual(grip(0.79, 0.19, twoShot), .init(element: "guest", part: .topRight))
        XCTAssertEqual(grip(0.11, 0.49, twoShot), .init(element: "cam", part: .bottomLeft))
        XCTAssertEqual(grip(0.81, 0.61, twoShot), .init(element: "guest", part: .bottomRight), "a corner from just outside too")
        XCTAssertNil(grip(0.2, 0.75, twoShot), "a graphic has its place from its template")
    }

    func testTheBackgroundIsLeftAloneUnlessPickedAndAFullPictureOnlyShrinks() {
        XCTAssertNil(grip(0.9, 0.9, twoShot))
        XCTAssertNil(grip(0.995, 0.995, twoShot), "not even by its corner")
        XCTAssertEqual(grip(0.995, 0.995, twoShot, picked: "bg"), .init(element: "bg", part: .bottomRight))
        let alone = [row("cam", .full)]
        XCTAssertEqual(grip(0.995, 0.005, alone), .init(element: "cam", part: .topRight), "a camera alone is made smaller by a corner")
        XCTAssertNil(grip(0.5, 0.5, alone), "and has nowhere to go")
        XCTAssertNil(grip(0.5, 0.3, [row("guest", Box(x: 0.4, y: 0.2, w: 0.4, h: 0.4), visible: false)]), "what is not seen is not there")
    }

    private func drag(_ id: String, _ part: ElementGrip.Part, _ rows: [ElementRow], from: (Double, Double), to: (Double, Double), free: Bool = false)
        throws -> (box: ShowStateView.Box, guides: [ElementDrag.Guide]) {
        try XCTUnwrap(ElementDrag(grip: .init(element: id, part: part), rows: rows, start: CGPoint(x: from.0, y: from.1)))
            .box(at: CGPoint(x: to.0, y: to.1), reach: reach, free: free)
    }

    func testAMoveKeepsThePictureWholeInsideTheFrame() throws {
        let one = [row("cam", Box(x: 0.1, y: 0.1, w: 0.4, h: 0.4))]
        let moved = try drag("cam", .body, one, from: (0.2, 0.2), to: (0.33, 0.45))
        XCTAssertEqual(moved.box, Box(x: 0.23, y: 0.35, w: 0.4, h: 0.4))
        XCTAssertEqual(moved.guides, [])
        for (to, x, y) in [((5.0, 5.0), 0.6, 0.6), ((-5.0, -5.0), 0.0, 0.0)] {
            XCTAssertEqual(try drag("cam", .body, one, from: (0.2, 0.2), to: to, free: true).box, Box(x: x, y: y, w: 0.4, h: 0.4))
        }
    }

    func testNearALineThePictureRestsOnItAndCommandLetsItGo() throws {
        let one = [row("cam", Box(x: 0.1, y: 0.1, w: 0.4, h: 0.4))]
        let centred = try drag("cam", .body, one, from: (0.2, 0.2), to: (0.389, 0.41))
        XCTAssertEqual(centred.box, Box(x: 0.3, y: 0.3, w: 0.4, h: 0.4), "its middle on the frame's")
        XCTAssertEqual(centred.guides, [.x(0.5), .y(0.5)])
        let free = try drag("cam", .body, one, from: (0.2, 0.2), to: (0.389, 0.41), free: true)
        XCTAssertEqual(free.box, Box(x: 0.289, y: 0.31, w: 0.4, h: 0.4))
        XCTAssertEqual(free.guides, [])
        XCTAssertEqual(try drag("cam", .body, one, from: (0.2, 0.2), to: (0.665, 0.25)).guides, [.x(0.97)], "the margin")
        // The other picture's top edge and its left one.
        let beside = try drag("cam", .body, twoShot, from: (0.2, 0.2), to: (0.105, 0.29))
        XCTAssertEqual(beside.box, Box(x: 0, y: 0.2, w: 0.4, h: 0.4))
        XCTAssertTrue(beside.guides.contains(.y(0.2)) && beside.guides.count == 2, "\(beside.guides)")
    }

    func testACornerSizesThePictureFromTheCornerAcross() throws {
        let one = [row("cam", Box(x: 0.2, y: 0.3, w: 0.4, h: 0.2))]
        func sized(_ part: ElementGrip.Part, _ dx: Double, _ dy: Double, free: Bool = true) throws -> ShowStateView.Box {
            try drag("cam", part, one, from: (0.5, 0.5), to: (0.5 + dx, 0.5 + dy), free: free).box
        }
        XCTAssertEqual(try sized(.bottomRight, 0.1, 0), Box(x: 0.2, y: 0.3, w: 0.5, h: 0.25), "its shape kept, whatever it is")
        XCTAssertEqual(try sized(.bottomRight, 0, 0.1), Box(x: 0.2, y: 0.3, w: 0.6, h: 0.3), "the way the hand went further counts")
        XCTAssertEqual(try sized(.topLeft, -0.1, 0), Box(x: 0.1, y: 0.25, w: 0.5, h: 0.25))
        XCTAssertEqual(try sized(.topRight, 0.1, 0), Box(x: 0.2, y: 0.25, w: 0.5, h: 0.25))
        XCTAssertEqual(try sized(.bottomLeft, -0.1, 0), Box(x: 0.1, y: 0.3, w: 0.5, h: 0.25))
        XCTAssertEqual(try sized(.bottomRight, 5, 5), Box(x: 0.2, y: 0.3, w: 0.8, h: 0.4), "to the frame's edge and no further")
        XCTAssertEqual(try sized(.bottomRight, -5, -5), Box(x: 0.2, y: 0.3, w: 0.16, h: 0.08), "never too small to take hold of again")
        let onLine = try drag("cam", .bottomRight, one, from: (0.5, 0.5), to: (0.862, 0.5))
        XCTAssertEqual(onLine.box, Box(x: 0.2, y: 0.3, w: 0.77, h: 0.385))
        XCTAssertEqual(onLine.guides, [.x(0.97)])
    }

    func testTheHandReachesTheViewOnlyWithThePreviewOff() throws {
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data("""
            {"rundown":{"id":"r","items":[{"id":"A","kind":"scene","autoFollow":false,"state":"LIVE","sceneRef":"ONE"},
              {"id":"B","kind":"scene","autoFollow":false,"state":"ARMED","sceneRef":"TWO"}]},
             "scenes":[{"id":"ONE","name":"One"},{"id":"TWO","name":"Two"}]}
            """.utf8))
        func scene(_ place: InspectedScene.Place, view: String?, preview: String?, on: Bool) -> String? {
            ElementInspector.underHand(place, show: show, viewItem: view, previewItem: preview, previewOn: on)?.id
        }
        XCTAssertEqual(scene(.next, view: "A", preview: "B", on: true), "TWO")
        XCTAssertNil(scene(.onAir, view: "A", preview: "B", on: true))
        XCTAssertEqual(scene(.onAir, view: "A", preview: "B", on: false), "ONE")
        XCTAssertNil(scene(.next, view: "A", preview: "B", on: false))
        XCTAssertNil(scene(.next, view: "A", preview: "A", on: true), "the same scene on both is on the air")
    }

    func testTheEditMenuNamesTheElementAsTheBoardDoes() throws {
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data("""
            {"scenes":[{"id":"TWO","name":"Two","elements":[{"id":"guest_box","kind":"guest","source":{"kind":"guest","id":"g1"},"visible":true,
              "opacity":1,"box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":false,"declared":{"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1}},
              "changedHere":[],"changedEverywhere":[]}]}]}
            """.utf8))
        func title(_ did: String, _ scene: String?, _ element: String = "guest_box") -> String {
            RunningOrder.title("Undo", .init(did: did, itemId: nil, elementId: element, sceneId: scene), show: show)
        }
        XCTAssertEqual(title("place", "TWO"), "Undo Move Guest")
        XCTAssertEqual(title("opacity", nil), "Undo Fade Guest")
        XCTAssertEqual([title("show", nil), title("hide", nil), title("element", "TWO")], ["Undo Show Guest", "Undo Hide Guest", "Undo Change Guest"])
        XCTAssertEqual(title("place", "GONE"), "Undo Move Guest", "of a scene the show no longer has: as another scene names it")
        XCTAssertEqual(title("place", "GONE", "name_box"), "Undo Move Name box", "no scene has it")
    }
}
