import Foundation
import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// A frame round a picture, and words in one (spec v0.4.46 row 69, §7.19): how
/// its row reads, what each press sends, and where a hand takes it.
final class FrameLookTests: XCTestCase {
    private typealias Box = ShowStateView.Box
    private typealias Frame = ShowStateView.Frame
    private let scene = InspectedScene(place: .next, id: "SCN_GUEST", item: "B3", name: "Guest", live: false)
    private let news = Frame(color: "#c8102e", width: 0.2, panel: "#0b1a2e", opacity: 0.9, accent: "#c8102e", heading: "Harbour reopens", text: "The first ship is in.")

    private func show(_ elements: [ShellCommand.SceneContent]) -> ShowStateView {
        var show = Fixture.show
        show.set(scene: scene.id, name: nil, elements: elements)
        return show
    }
    private func rows(_ show: ShowStateView) -> [ElementRow] { ElementInspector.rows(show: show, scene: scene.id, inputs: []) }
    /// The guest over all of the picture, and a still over a shoulder.
    private var box: ShowStateView { show([.has("guest"), .framed(.source(.media, "leaf", box: BoxPreset.topRight.framed), .init(news))]) }
    private func sent(_ frame: FrameChange) -> ShellCommand { .elementSet(elementId: "asset-leaf", scope: scene.id, frame: frame) }

    func testItsRowHasWhatIsRoundThePicture() {
        let rows = rows(box)
        XCTAssertEqual(rows.map(\.wears), [news, nil])
        XCTAssertEqual(rows.map(\.canWear), [true, true])
        XCTAssertFalse(rows[0].changed, "it came in it")
        XCTAssertFalse(rows[0].canHave.contains(.corners), "the corners that are round are the frame's")
        XCTAssertTrue(rows[1].canHave.contains(.corners))
        let parts = FramePart.allCases.map(RowDial.frame)
        XCTAssertTrue(ElementInspector.dials(rows[0], low: false).contains(parts))
        XCTAssertFalse(ElementInspector.dials(rows[1], low: false).contains(parts))
        XCTAssertEqual(ElementInspector.title(.frame(.panel), rows[0]), "Panel Behind It  90%")
    }

    func testWordsAloneAreCalledByWhatTheySay() {
        let rows = rows(show([.has("guest"), .card(.init(news), box: BoxPreset.topLeft.framed)]))
        XCTAssertEqual([rows[0].name, rows[0].detail, rows[0].symbol], ["Harbour reopens", "words", "text.rectangle"])
        XCTAssertEqual([rows[0].isCard, rows[0].canWear, rows[0].hasWall, rows[0].canHave.isEmpty], [true, false, false, true])
        let none = self.rows(show([.card(.init(look: FrameLook.first), box: nil)]))
        XCTAssertEqual(none[0].name, "Words")
        XCTAssertNotNil(none[0].wears, "its lines are there to be typed in")
    }

    func testTheKeyPutsItOnAsTheShowsOthersAndTakesItOff() throws {
        let (still, guest) = (rows(box)[0], rows(box)[1])
        XCTAssertEqual(ElementInspector.framed(guest, show: Fixture.show, in: scene, everyScene: false),
                       .elementSet(elementId: "guest", scope: scene.id, frame: .init(look: FrameLook.first)), "a show's first")
        XCTAssertEqual(ElementInspector.framed(guest, show: box, in: scene, everyScene: false), .elementSet(elementId: "guest", scope: scene.id, frame: .init(look: news)))
        XCTAssertNil(FrameChange(look: news).heading, "the look, and none of its words")

        // Off, a picture is drawn to its box: it has its own shape again.
        guard case .elementSet("asset-leaf", scene.id, nil, nil, let place?, nil, nil, nil, nil, nil, let off?, nil, nil, let over?) = ElementInspector.framed(still, show: box, in: scene, everyScene: false) else { return XCTFail("not off") }
        XCTAssertEqual([off, .init(.none)], [.init(.none), .init(.none)])
        XCTAssertEqual(over, ElementInspector.glide)
        XCTAssertTrue(place.isAbout(Box(x: 0.66, y: 0.21, w: 0.3, h: 0.3)), "\(place)")
        // One that is as high as the View and half as wide.
        var tall = box
        tall.media = [.init(id: "leaf", kind: "image", shape: 2)]
        guard case .elementSet(_, _, _, _, let narrow?, _, _, _, _, _, _, _, _, _) = ElementInspector.framed(rows(tall)[0], show: tall, in: scene, everyScene: false) else { return XCTFail("not off") }
        XCTAssertTrue(narrow.isAbout(Box(x: 0.67, y: 0.08, w: 0.28, h: 0.56)), "\(narrow)")
        XCTAssertEqual(ElementInspector.framed(guest, last: news, show: box, in: scene, everyScene: true), .elementSet(elementId: "guest", scope: nil, frame: .init(news)), "and on again as it was, its words too")
    }

    func testAPlaceIsForTheWholeBox() {
        let still = rows(box)[0]
        XCTAssertEqual(BoxPreset.of(still), .topRight)
        XCTAssertEqual(ElementInspector.place(.full, still, in: scene, everyScene: false),
                       .elementSet(elementId: "asset-leaf", scope: scene.id, box: .full, over: ElementInspector.boxGlide))
        // Two of them stand beside one another, and none is under a lower third.
        let (l, r) = (BoxPreset.left.framed, BoxPreset.right.framed)
        XCTAssertLessThan(l.x + l.w, r.x)
        for p in [BoxPreset.left, .right, .topLeft, .topRight] { XCTAssertLessThan(p.framed.y + p.framed.h, 0.75) }
        for p in BoxPreset.allCases {
            let b = p.framed
            XCTAssertTrue(b.x >= 0 && b.y >= 0 && b.x + b.w <= 1.0001 && b.y + b.h <= 1.0001, "\(p)")
        }
    }

    func testAFaderAndAColorChangeOnePart() {
        let still = rows(box)[0], guest = rows(box)[1]
        XCTAssertEqual(ElementInspector.frame(.edge, 0.333, still, in: scene, everyScene: false), sent(.init(width: 0.33)))
        XCTAssertEqual(ElementInspector.frame(.panel, 2, still, in: scene, everyScene: false), sent(.init(opacity: 1)))
        XCTAssertNil(ElementInspector.frame(.band, 0.5, still, in: scene, everyScene: false), "a band is there or is not")
        XCTAssertEqual(ElementInspector.color(.panel, "#ffffff", still, in: scene, everyScene: false), sent(.init(panel: "#ffffff")))
        XCTAssertEqual(ElementInspector.color(.band, nil, still, in: scene, everyScene: false), sent(.init(band: FrameChange.Band.none)))
        XCTAssertNil(ElementInspector.color(.panel, nil, still, in: scene, everyScene: false))
        XCTAssertNil(ElementInspector.color(.panel, "#ffffff", guest, in: scene, everyScene: false))
        // A colour that is pressed is seen, where there was nothing of it.
        let bare = rows(show([.framed(.source(.media, "leaf", box: nil), .init(heading: "Rain"))]))[0]
        XCTAssertEqual(ElementInspector.color(.edge, "#f2a900", bare, in: scene, everyScene: false), sent(.init(color: "#f2a900", width: FrameLook.first.width)))
        XCTAssertEqual(ElementInspector.color(.panel, "#0b1a2e", bare, in: scene, everyScene: false), sent(.init(panel: "#0b1a2e", opacity: FrameLook.first.opacity)))
    }

    func testOnlyTheLineThatChangedIsSent() {
        let still = rows(box)[0]
        let say = { (h: String, t: String) in ElementInspector.words(heading: h, text: t, still, in: self.scene, everyScene: false) }
        XCTAssertNil(say("Harbour reopens ", "The first ship is in."))
        XCTAssertEqual(say("Harbour open", "The first ship is in."), sent(.init(heading: "Harbour open")))
        XCTAssertEqual(say("Harbour reopens", ""), sent(.init(text: "")))
        guard case .elementSet(_, _, _, _, _, _, _, _, _, _, let long?, _, _, _)? = say(String(repeating: "x", count: 400), "") else { return XCTFail("nothing sent") }
        XCTAssertEqual(long.heading?.count, Frame.headingMost)
    }

    func testEveryOtherFrameLooksLikeThisAndKeepsItsWords() {
        var show = box
        show.set(scene: "SCN_HOST", name: nil, elements: [.card(.init(FrameLook.first), box: nil), .source(.guest, "g1", box: nil)])
        XCTAssertEqual(ElementInspector.alike(rows(show)[0], in: scene, show: show), [.elementSet(elementId: "words", scope: "SCN_HOST", frame: .init(look: news))])
        XCTAssertEqual(ElementInspector.alike(rows(box)[0], in: scene, show: box), [], "it is the only one")
    }

    func testSomethingGoesOverAShoulderWhereNothingIs() {
        let guest = [ShellCommand.SceneContent.has("guest")]
        let leaf = AddSource(kind: .media, source: "leaf", name: "Leaf", title: "Leaf")
        let put = { (show: ShowStateView, source: AddSource?) in FrameLook.shoulder(source, in: self.scene, rows: self.rows(show), show: show) }
        let first = FrameChange(look: FrameLook.first)
        XCTAssertEqual(put(show(guest), leaf), .sceneSet(sceneId: scene.id, elements: guest + [.framed(.source(.media, "leaf", box: BoxPreset.topRight.framed), first)]))
        XCTAssertEqual(put(show(guest), nil), .sceneSet(sceneId: scene.id, elements: guest + [.card(first, box: BoxPreset.topRight.framed)]))
        XCTAssertEqual(put(box, nil), .sceneSet(sceneId: scene.id, elements: guest + [.has("asset-leaf"), .card(.init(look: news), box: BoxPreset.topLeft.framed)]),
                       "on the other side, and as the one that is there looks")
        let kinds = Set(FrameLook.sources(show: Fixture.show, inputs: []).joined().map(\.kind))
        XCTAssertTrue(kinds.contains(.media) && kinds.contains(.guest))
        XCTAssertFalse(kinds.contains(.camera), "a camera is who it is beside")
    }

    func testAHandGivesItAnyShape() throws {
        let rows = rows(box), reach = CGSize(width: 0.01, height: 0.01)
        let pull = { (part: ElementGrip.Part, to: CGPoint) in
            try XCTUnwrap(ElementDrag(grip: .init(element: "asset-leaf", part: part), rows: rows, start: .init(x: 0.5, y: 0.5))).box(at: .init(x: 0.5 + to.x, y: 0.5 + to.y), reach: reach, free: true)
        }
        let wide = try pull(.left, .init(x: -0.2, y: 0.3))
        XCTAssertTrue(wide.box.isAbout(Box(x: 0.46, y: 0.08, w: 0.5, h: 0.56)), "\(wide.box)")
        XCTAssertEqual(wide.crop, .all, "the picture is not cut by hand: it fills its place")
        XCTAssertTrue(try pull(.bottomLeft, .init(x: 0.1, y: 0.2)).box.isAbout(Box(x: 0.76, y: 0.08, w: 0.2, h: 0.76)))
        XCTAssertTrue(try pull(.right, .init(x: 0.5, y: 0)).box.isAbout(Box(x: 0.66, y: 0.08, w: 0.34, h: 0.56)), "as far as the frame goes")
        XCTAssertTrue(try pull(.top, .init(x: 0, y: 0.9)).box.isAbout(Box(x: 0.66, y: 0.56, w: 0.3, h: 0.08)), "and never too thin to take hold of")
        let held = try XCTUnwrap(ElementDrag(grip: .init(element: "asset-leaf", part: .right), rows: rows, start: .init(x: 0.96, y: 0.3))).box(at: .init(x: 0.965, y: 0.3), reach: reach)
        XCTAssertEqual(held.guides, [.x(0.97)])
        XCTAssertTrue(held.box.isAbout(Box(x: 0.66, y: 0.08, w: 0.31, h: 0.56)))
    }

    func testAsPlannedIsItsOwnFrameAgain() {
        var show = box
        XCTAssertNil(ElementInspector.asPlanned(rows(show)[0], in: scene))
        let guest = show.scenes!.first { $0.id == scene.id }!.elements!.first { $0.id == "guest" }!
        let dressed = ShowStateView.SceneElement(id: "guest", kind: "guest", source: guest.source, visible: true, opacity: 1, box: .full, entrance: guest.entrance, frame: news, boxFixed: false, declared: guest.declared)
        show.scenes = [.init(id: scene.id, name: "Guest", elements: [dressed])]
        let row = rows(show)[0]
        XCTAssertTrue(row.changed)
        guard case .elementSet("guest", scene.id, _, _, _, _, _, _, _, _, let back?, _, _, _)? = ElementInspector.asPlanned(row, in: scene) else { return XCTFail("no way back") }
        XCTAssertEqual(back, .init(Frame.none))
    }

    /// Two changes that are let go of at once are both sent; of one part of
    /// one thing under a hand, the latest.
    func testTwoThingsChangedAtOnceDoNotTakeEachOthersPlace() {
        let words = sent(.init(heading: "Rain")), width = sent(.init(width: 0.3)), wider = sent(.init(width: 0.4))
        XCTAssertNotEqual(words.changes, width.changes)
        XCTAssertEqual(width.changes, wider.changes)
        let eye = ShellCommand.elementSet(elementId: "a", scope: nil, visible: true)
        XCTAssertEqual([eye.changes, words.changes, ShellCommand.cut(itemRef: "A").changes], ["visible", "frame.heading", ""])
    }
}
