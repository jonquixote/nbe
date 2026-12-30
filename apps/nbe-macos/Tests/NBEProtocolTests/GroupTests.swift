import CoreGraphics
import Foundation
import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// Several things of a scene as one, and a scene in a scene (spec v0.4.46 row
/// 60): how the Scene list reads, what a drag of a row and a right-click send,
/// and where a hand on a monitor puts what is in a group.
final class GroupTests: XCTestCase {
    private typealias Box = ShowStateView.Box
    private typealias Element = ShowStateView.SceneElement
    private let scene = InspectedScene(place: .next, id: "S", item: "A", name: "Host", live: false)
    private let reach = CGSize(width: 0.02, height: 0.02)

    private func element(_ id: String, _ kind: String = "camera", in group: String? = nil, _ box: ShowStateView.Box = .full, visible: Bool = true, source: Element.Source? = nil) -> Element {
        Element(id: id, kind: kind, source: source, group: group, visible: visible, opacity: 1, box: box, boxFixed: kind == "templateGraphic",
                declared: .init(visible: true, opacity: 1, box: box))
    }
    private func show(_ elements: [Element]) -> ShowStateView {
        var show = ShowStateView()
        show.scenes = [.init(id: "S", name: "Host", elements: elements)]
        return show
    }
    private func rows(_ elements: [Element]) -> [ElementRow] { ElementInspector.rows(show: show(elements), scene: "S", inputs: []) }

    /// Top first: a name, two pictures as one in the right half, and a camera.
    private var duo: [ElementRow] {
        rows([element("name", "templateGraphic"), element("duo", "group", Box(x: 0.5, y: 0, w: 0.5, h: 0.5)),
              element("left", in: "duo", Box(x: 0, y: 0, w: 0.4, h: 1)), element("right", in: "duo", Box(x: 0.6, y: 0.2, w: 0.4, h: 0.8)), element("cam")])
    }

    /// What is asked for, the lowest first.
    private func words(_ c: ShellCommand?) -> [String]? {
        guard case .sceneSet("S", nil, let elements?) = c else { return nil }
        return elements.map { e in
            switch e {
            case .has(let id): id
            case .holds(let id, let children): "\(id)(\(children.joined(separator: " ")))"
            case .group(let children): "+(\(children.joined(separator: " ")))"
            default: "\(e)"
            }
        }
    }

    // MARK: The list

    func testAGroupsThingsStandUnderIt() {
        // As the control plane sends them, by what is over what alone.
        let mixed = rows([element("right", in: "duo"), element("name", "templateGraphic"), element("duo", "group"), element("cam"), element("left", in: "duo"), element("lost", in: "gone")])
        XCTAssertEqual(mixed.map(\.id), ["name", "duo", "right", "left", "cam", "lost"])
        XCTAssertEqual(mixed.map(\.depth), [0, 0, 1, 1, 0, 0])
        XCTAssertEqual([mixed[1].name, mixed[1].detail], ["Duo", "2 things"])
        XCTAssertEqual(rows([element("a", "group"), element("b", "group", in: "a"), element("cam", in: "b")]).map(\.depth), [0, 1, 2])
        XCTAssertEqual(rows([element("a", "group"), element("cam", in: "a")])[0].detail, "1 thing")
        XCTAssertEqual(duo.map(\.hasWall), [false, false, true, true, true])
    }

    func testAnotherSceneGoesByItsName() {
        var s = show([element("s", "sceneRef", source: .init(kind: "scene", id: "T"))])
        s.scenes?.append(.init(id: "T", name: "The guest", elements: []))
        let row = ElementInspector.rows(show: s, scene: "S", inputs: [], names: [InputNames.element("s", show: nil): "Old"])[0]
        XCTAssertEqual([row.name, row.detail], ["The guest", "scene"])
        XCTAssertNil(row.naming, "it is named on its own tile")
        XCTAssertFalse(row.hasWall)
    }

    func testTheScenesOfferedDoNotHaveThisOneInThem() {
        let of = { (id: String) in self.element("in-\(id)", "sceneRef", source: .init(kind: "scene", id: id)) }
        var show = ShowStateView()
        show.scenes = [.init(id: "S", name: "Host", elements: []), .init(id: "HAS", name: "Has it", elements: [of("S")]), .init(id: "DEEP", name: "Has that", elements: [of("HAS")]),
                       .init(id: "FREE", name: nil, elements: [of("OTHER")]), .init(id: "OTHER", name: "Other", elements: []), .init(id: "media-storm", name: "Storm", elements: [])]
        show.files = [.init(id: "media-storm", name: "Storm", kind: "video", state: "ready")]
        let offered = AddMenu.scenes(for: "S", show: show)
        XCTAssertEqual(offered.map(\.title), ["FREE", "Other"], "and a file is offered as the file")
        XCTAssertEqual(AddMenu.put(offered[1], in: scene, rows: duo),
                       .sceneSet(sceneId: "S", elements: [.has("cam"), .has("right"), .has("left"), .has("duo"), .has("name"), .source(.scene, "OTHER", box: BoxPreset.bottomRight.box)]))
        XCTAssertEqual(AddMenu.scenes(for: "OTHER", show: show).map(\.source), ["S", "HAS", "DEEP"])
    }

    // MARK: A row in the hand

    func testARowLetGoAmongAGroupsIsInIt() {
        let move = { (id: String, gap: Int) in self.words(Layers.move(id, to: gap, rows: self.duo, in: self.scene)) }
        // Rows: name, duo, left, right, cam.
        XCTAssertEqual(move("cam", 3), ["right", "cam", "left", "duo(right cam left)", "name"], "between the two")
        XCTAssertEqual(move("cam", 2), ["right", "left", "cam", "duo(right left cam)", "name"], "right under the group's own row: in it, in front")
        XCTAssertEqual(move("cam", 1), ["right", "left", "duo", "cam", "name"], "over it: not in it")
        XCTAssertEqual(move("left", 4), ["cam", "left", "right", "duo(right)", "name"], "under the last of them: out of it")
        XCTAssertEqual(move("right", 2), ["cam", "left", "right", "duo", "name"], "within it, it is only a matter of order")
        XCTAssertEqual(move("duo", 0), ["cam", "name", "right", "left", "duo"], "all of it goes")
        XCTAssertEqual(move("duo", 5), ["right", "left", "duo", "cam", "name"])
        XCTAssertEqual(["duo", "duo", "duo", "left", "right"].enumerated().map { move($1, [2, 3, 4, 3, 3][$0]) }, [nil, nil, nil, nil, nil], "not into itself, and not where it is")
        XCTAssertEqual((0...5).map { Layers.depth(at: $0, rows: duo) }, [0, 0, 1, 1, 0, 0])
    }

    func testTheLastThingOutOfAGroupTakesItAway() {
        let one = rows([element("g", "group"), element("a", in: "g"), element("cam")])
        XCTAssertEqual(words(Layers.move("a", to: 0, rows: one, in: scene)), ["cam", "a"])
        XCTAssertEqual(words(Layers.takeOut("a", rows: one, in: scene)), ["cam"])
        XCTAssertEqual(words(Layers.takeOut("duo", rows: duo, in: scene)), ["cam", "name"], "a group goes with what is in it")
        XCTAssertEqual(words(Layers.takeOut("left", rows: duo, in: scene)), ["cam", "right", "duo", "name"], "the show takes it out of the group by itself")
    }

    // MARK: A right-click

    private func menu(_ id: String, _ rows: [ElementRow]) -> [String: [String]?] {
        let row = rows.first { $0.id == id }!, groups = Layers.groupMenu(row, rows: rows, in: scene)
        let all = groups.with.map { ("with \($0.title)", $0.command) } + (groups.others + Layers.menu(row, rows: rows, in: scene).filter { $0.not == nil }).map { ($0.title, $0.command) }
        return Dictionary(uniqueKeysWithValues: all.map { ($0.0, words($0.1)) })
    }

    func testTwoThingsAreMadeOneAndAreThemselvesAgain() {
        let three = rows([element("a"), element("b"), element("c")])
        XCTAssertEqual(menu("c", three), [
            "with A": ["c", "b", "a", "+(c a)"], "with B": ["c", "b", "+(c b)", "a"],
            "Bring to Front": ["b", "a", "c"], "Bring Forward": ["b", "c", "a"], "Take Out of the Scene": ["b", "a"],
        ], "the group is where the upper of them was")
        let its = menu("duo", duo)
        XCTAssertEqual(its["Ungroup"], ["cam", "right", "left", "name"])
        XCTAssertEqual(its["with Cam"], ["right", "left", "cam", "duo(right left cam)", "name"], "one more into the group there is")
        XCTAssertEqual(menu("cam", duo)["with Duo"], its["with Cam"], "whichever of the two is asked")
    }

    func testInAGroupTheLayersAreItsOwn() {
        XCTAssertEqual(menu("left", duo), [
            "Take Out of the Group": ["cam", "right", "duo(right)", "left", "name"],
            "Send Backward": ["cam", "left", "right", "duo", "name"], "Send to Back": ["cam", "left", "right", "duo", "name"],
            "Take Out of the Scene": ["cam", "right", "duo", "name"],
        ])
        let nested = rows([element("out", "group"), element("in", "group", in: "out"), element("a", in: "in"), element("b", in: "in"), element("c", in: "out")])
        XCTAssertEqual(menu("in", nested)["Ungroup"], ["c", "b", "a", "out(c b a)"], "into the group that one was in")
        XCTAssertEqual(menu("a", nested)["Take Out of the Group"], ["c", "b", "in(b)", "a", "out(c in a)"])
        let two = rows([element("g", "group"), element("a", in: "g"), element("h", "group"), element("b", in: "h")])
        XCTAssertEqual(menu("h", two)["with G"], ["b", "h", "a", "g", "+(h g)"], "two groups are one of two groups")
    }

    // MARK: On a monitor

    func testAGroupIsSeenRoundWhatIsInItAndEachThingWhereItIs() {
        XCTAssertEqual(duo.map(\.box), [.full, Box(x: 0.5, y: 0, w: 0.5, h: 0.5), Box(x: 0.5, y: 0, w: 0.2, h: 0.5), Box(x: 0.8, y: 0.1, w: 0.2, h: 0.4), .full])
        // A group over the whole frame, of two that take a part of it.
        let wide = rows([element("g", "group"), element("a", in: "g", Box(x: 0.1, y: 0.2, w: 0.2, h: 0.2)), element("b", in: "g", Box(x: 0.5, y: 0.3, w: 0.2, h: 0.3)),
                         element("not seen", in: "g", visible: false)])
        XCTAssertTrue(wide[0].box.isAbout(Box(x: 0.1, y: 0.2, w: 0.6, h: 0.4)))
        XCTAssertEqual(rows([element("g", "group", Box(x: 0, y: 0, w: 0.5, h: 0.5)), element("name", "templateGraphic", in: "g")])[0].box, Box(x: 0, y: 0, w: 0.5, h: 0.5),
                       "of what has no place of its own, the group's")
    }

    private func grip(_ x: Double, _ y: Double, picked: String? = nil) -> ElementGrip? {
        ElementGrip.at(CGPoint(x: x, y: y), rows: Array(duo.dropLast()), picked: picked, reach: reach)
    }

    func testAPressOnAThingInAGroupTakesTheGroup() {
        XCTAssertEqual(grip(0.6, 0.2), .init(element: "duo", part: .body))
        XCTAssertEqual(grip(0.9, 0.3), .init(element: "duo", part: .body))
        XCTAssertNil(grip(0.75, 0.2), "between the two there is nothing")
        XCTAssertEqual(grip(0.6, 0.2, picked: "left"), .init(element: "left", part: .body), "picked in the list, the thing itself")
        XCTAssertEqual(grip(0.9, 0.3, picked: "left"), .init(element: "duo", part: .body))
        XCTAssertEqual(grip(0.5, 0.5), .init(element: "duo", part: .bottomLeft))
        XCTAssertEqual(grip(0.6, 0.495), .init(element: "duo", part: .body), "a group is not cropped by its edge")
        XCTAssertEqual(grip(0.6, 0.495, picked: "left"), .init(element: "left", part: .bottom))
    }

    /// What is sent for a hand that took `id` from one place to another, and
    /// the scene as it is then.
    private func sent(_ id: String, _ part: ElementGrip.Part, _ rows: [ElementRow], from: (Double, Double), to: (Double, Double)) throws -> (seen: ShowStateView.Box, kept: ShowStateView.Box) {
        let drag = try XCTUnwrap(ElementDrag(grip: .init(element: id, part: part), rows: rows, start: CGPoint(x: from.0, y: from.1)))
        let seen = drag.box(at: CGPoint(x: to.0, y: to.1), reach: reach, free: true).box
        guard case .elementSet(id, "S", nil, nil, let kept?, nil, nil, nil, nil, nil, nil, nil, nil, nil) = ElementInspector.put(seen, rows.first { $0.id == id }!, in: scene, everyScene: false) else { throw XCTSkip("not a place") }
        return (seen, kept)
    }

    func testAThingInAGroupGoesWhereTheHandPutsIt() throws {
        let (seen, kept) = try sent("left", .body, duo, from: (0.6, 0.2), to: (0.4, 0.3))
        XCTAssertEqual(seen, Box(x: 0.3, y: 0.1, w: 0.2, h: 0.5), "out of the group's own box as well")
        XCTAssertEqual(kept, Box(x: -0.4, y: 0.2, w: 0.4, h: 1), "in parts of the group")
        let after = rows([element("duo", "group", Box(x: 0.5, y: 0, w: 0.5, h: 0.5)), element("left", in: "duo", kept)])
        XCTAssertTrue(after[1].box.isAbout(seen))
        guard case .elementSet(_, _, _, _, let corner?, _, _, _, _, _, _, _, _, _) = ElementInspector.place(.topLeft, duo[2], in: scene, everyScene: false) else { return XCTFail("no place") }
        XCTAssertTrue(corner.part(of: Box(x: 0.5, y: 0, w: 0.5, h: 0.5)).isAbout(BoxPreset.topLeft.box), "a place is a place on the screen, in a group too")
        XCTAssertEqual(BoxPreset.of(rows([element("g", "group", Box(x: 0.5, y: 0, w: 0.5, h: 0.5)), element("left", in: "g", corner)])[1]), .topLeft)
    }

    func testAGroupIsMovedAndSizedByWhatIsSeenOfIt() throws {
        // Two that take a part of a group as large as the frame.
        let of = { (g: ShowStateView.Box) in
            self.rows([self.element("g", "group", g), self.element("a", in: "g", Box(x: 0.1, y: 0.2, w: 0.2, h: 0.2)), self.element("b", in: "g", Box(x: 0.5, y: 0.3, w: 0.2, h: 0.3))])
        }
        let moved = try sent("g", .body, of(.full), from: (0.2, 0.3), to: (0.3, 0.5))
        XCTAssertTrue(moved.seen.isAbout(Box(x: 0.2, y: 0.4, w: 0.6, h: 0.4)))
        XCTAssertTrue(moved.kept.isAbout(Box(x: 0.1, y: 0.2, w: 1, h: 1)))
        XCTAssertTrue(of(moved.kept)[0].box.isAbout(moved.seen))

        let half = try sent("g", .bottomRight, of(moved.kept), from: (0.8, 0.8), to: (0.5, 0.6))
        XCTAssertTrue(half.seen.isAbout(Box(x: 0.2, y: 0.4, w: 0.3, h: 0.2)), "\(half.seen)")
        let small = of(half.kept)
        XCTAssertTrue(small[0].box.isAbout(half.seen), "\(small[0].box)")
        XCTAssertTrue(small[1].box.isAbout(Box(x: 0.2, y: 0.4, w: 0.1, h: 0.1)), "and what is in it with it: \(small[1].box)")

        // A place takes as much of it as is seen, in its own shape.
        guard case .elementSet(_, _, _, _, let full?, _, _, _, _, _, _, _, _, _) = ElementInspector.place(.full, small[0], in: scene, everyScene: false) else { return XCTFail("no place") }
        XCTAssertTrue(of(full)[0].box.isAbout(Box(x: 0, y: 1.0 / 6, w: 1, h: 2.0 / 3)), "\(of(full)[0].box)")
        XCTAssertEqual(BoxPreset.of(of(full)[0]), .full)
    }

    func testWhatGoesAlongIsNoLineToRestOn() throws {
        let lines = { (id: String) in try XCTUnwrap(ElementDrag(grip: .init(element: id, part: .body), rows: self.duo, start: .zero)).xs }
        XCTAssertFalse(try lines("duo").contains(0.7), "the edge of a thing in it")
        XCTAssertFalse(try lines("left").contains(0.75), "the middle of the group it is in")
        XCTAssertTrue(try lines("left").contains(0.8), "the other thing in it")
    }

    func testUndoSaysThatThingsWereGrouped() {
        XCTAssertEqual(RunningOrder.title("Undo", .init(did: "group", itemId: nil, elementId: nil, sceneId: "S"), show: show([])), "Undo Group in Host")
    }
}
