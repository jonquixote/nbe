import CoreGraphics
import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// Row 33: what a hand on a monitor has hold of, and where the picture goes.
final class ElementHandsTests: XCTestCase {
    private typealias Box = ShowStateView.Box

    private let reach = CGSize(width: 0.02, height: 0.02)

    private func row(_ id: String, _ box: ShowStateView.Box, visible: Bool = true, crop: ShowStateView.Crop = .all, movable: Bool = true) -> ElementRow {
        ElementRow(id: id, name: id, detail: "", symbol: "", visible: visible, opacity: 1, box: box, crop: crop, movable: movable, changed: false,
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
        XCTAssertEqual(grip(0.6, 0.205, twoShot), .init(element: "guest", part: .top))
        XCTAssertEqual(grip(0.6, 0.595, twoShot), .init(element: "guest", part: .bottom))
        XCTAssertEqual(grip(0.395, 0.4, twoShot), .init(element: "guest", part: .left), "an edge from just outside too")
        XCTAssertEqual(grip(0.805, 0.4, twoShot), .init(element: "guest", part: .right))
        XCTAssertEqual(grip(0.6, 0.215, twoShot), .init(element: "guest", part: .body), "a little further in, it is moved")
    }

    func testTheBackgroundIsLeftAloneUnlessPickedAndAFullPictureOnlyShrinks() {
        XCTAssertNil(grip(0.9, 0.9, twoShot))
        XCTAssertNil(grip(0.995, 0.995, twoShot), "not even by its corner")
        XCTAssertEqual(grip(0.995, 0.995, twoShot, picked: "bg"), .init(element: "bg", part: .bottomRight))
        let alone = [row("cam", .full)]
        XCTAssertEqual(grip(0.995, 0.005, alone), .init(element: "cam", part: .topRight), "a camera alone is made smaller by a corner")
        XCTAssertEqual(grip(0.5, 0.995, alone), .init(element: "cam", part: .bottom), "and cropped by an edge")
        XCTAssertNil(grip(0.5, 0.5, alone), "and has nowhere to go")
        XCTAssertNil(grip(0.5, 0.3, [row("guest", Box(x: 0.4, y: 0.2, w: 0.4, h: 0.4), visible: false)]), "what is not seen is not there")
    }

    private func drag(_ id: String, _ part: ElementGrip.Part, _ rows: [ElementRow], from: (Double, Double), to: (Double, Double), free: Bool = false)
        throws -> (box: ShowStateView.Box, crop: ShowStateView.Crop, guides: [ElementDrag.Guide]) {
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

    func testAnEdgeGoesOverThePictureAndNotPastIt() throws {
        let whole = [row("cam", Box(x: 0.2, y: 0.3, w: 0.4, h: 0.2))]
        func pulled(_ part: ElementGrip.Part, _ dx: Double, _ dy: Double, _ rows: [ElementRow]? = nil, free: Bool = true) throws
            -> (box: ShowStateView.Box, crop: ShowStateView.Crop, guides: [ElementDrag.Guide]) {
            try drag("cam", part, rows ?? whole, from: (0.5, 0.5), to: (0.5 + dx, 0.5 + dy), free: free)
        }
        // What is left of it stays where it was, and as large.
        for (part, dx, dy, box, crop) in [
            (ElementGrip.Part.left, 0.1, 0.3, Box(x: 0.3, y: 0.3, w: 0.3, h: 0.2), ShowStateView.Crop(u: 0.25, v: 0, w: 0.75, h: 1)),
            (.right, -0.1, 0.3, Box(x: 0.2, y: 0.3, w: 0.3, h: 0.2), .init(u: 0, v: 0, w: 0.75, h: 1)),
            (.top, 0.3, 0.1, Box(x: 0.2, y: 0.4, w: 0.4, h: 0.1), .init(u: 0, v: 0.5, w: 1, h: 0.5)),
            (.bottom, 0.3, -0.1, Box(x: 0.2, y: 0.3, w: 0.4, h: 0.1), .init(u: 0, v: 0, w: 1, h: 0.5)),
        ] {
            let now = try pulled(part, dx, dy)
            XCTAssertEqual(now.box, box, "\(part)")
            XCTAssertEqual(now.crop, crop, "\(part)")
            let back = try pulled(part, -5 * part.side.x * -1, -5 * part.side.y * -1, [row("cam", now.box, crop: now.crop)])
            XCTAssertEqual(back.box, Box(x: 0.2, y: 0.3, w: 0.4, h: 0.2), "\(part): back as far as there is picture")
            XCTAssertEqual(back.crop, .all, "\(part)")
        }
        let least = try pulled(.right, -5, 0)
        XCTAssertEqual(least.box.w, 0.08, "never too small to take hold of again")
        XCTAssertEqual(least.crop.w, 0.2)
        // Half of the picture is past the frame's own edge: out to that and no further.
        let half = try pulled(.right, 5, 0, [row("cam", Box(x: 0.6, y: 0.3, w: 0.2, h: 0.2), crop: .init(u: 0, v: 0, w: 0.25, h: 1))])
        XCTAssertEqual(half.box, Box(x: 0.6, y: 0.3, w: 0.4, h: 0.2))
        XCTAssertEqual(half.crop.w, 0.5)
        let middle = try pulled(.right, -0.095, 0, free: false)
        XCTAssertEqual([middle.box.w, middle.crop.w], [0.3, 0.75], "its edge rests on the frame's middle")
        XCTAssertEqual(middle.guides, [.x(0.5)])
        let moved = try pulled(.body, 0.1, 0, [row("cam", Box(x: 0.2, y: 0.3, w: 0.2, h: 0.2), crop: .init(u: 0.5, v: 0, w: 0.5, h: 1))])
        XCTAssertEqual(moved.crop, .init(u: 0.5, v: 0, w: 0.5, h: 1), "moved, the same part of it is shown")
    }

    /// A show can have it as thin as it likes, or half outside the frame.
    func testNoBoxAndNoPullMakesAnEdgeStumble() throws {
        for (x, w) in [(0.0, 0.0), (0.3, 0.0), (0.92, 0.08), (0.123, 0.0799), (0.61, 0.08), (-0.5, 0.3), (0.95, 0.3), (-1.0, 3.0), (0.7, 0.01)] {
            for part in ElementGrip.Part.edges {
                for by in [-5.0, -0.1, -0.0001, 0, 0.0001, 0.1, 5] {
                    for crop in [ShowStateView.Crop.all, .init(u: 0.99, v: 0.99, w: 0.01, h: 0.01), .init(u: 0.3, v: 0.3, w: 0.4, h: 0.4)] {
                        let now = try drag("cam", part, [row("cam", Box(x: x, y: x, w: w, h: w), crop: crop)], from: (0.5, 0.5), to: (0.5 + by, 0.5 + by))
                        XCTAssertGreaterThanOrEqual(min(now.box.w, now.box.h, now.crop.u, now.crop.v), 0)
                        XCTAssertGreaterThanOrEqual(min(now.crop.w, now.crop.h), 0.0099, "\(x) \(w) \(part) \(by)")
                        XCTAssertLessThanOrEqual(max(now.crop.u + now.crop.w, now.crop.v + now.crop.h), 1.0001)
                    }
                }
            }
        }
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
        XCTAssertEqual([title("crop", "TWO"), title("wall", "TWO"), title("entrance", "TWO")], ["Undo Crop Guest", "Undo Background of Guest", "Undo Entrance of Guest"])
        XCTAssertEqual([title("show", nil), title("hide", nil), title("element", "TWO")], ["Undo Show Guest", "Undo Hide Guest", "Undo Change Guest"])
        XCTAssertEqual(title("place", "GONE"), "Undo Move Guest", "of a scene the show no longer has: as another scene names it")
        XCTAssertEqual(title("place", "GONE", "name_box"), "Undo Move Name box", "no scene has it")
    }
}
