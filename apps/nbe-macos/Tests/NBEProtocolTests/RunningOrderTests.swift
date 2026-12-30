import NBEProtocol
import XCTest
@testable import NBEShell

/// The running order changed as the show runs (v0.4.46 row 30): what comes
/// next, what a drop does, what a right-click offers, what a change is called.
final class RunningOrderTests: XCTestCase {
    private let mix = TransitionChoice(kind: .mix, durationFrames: 15)

    private func item(_ id: String, _ state: String = "READY", skipped: Bool? = nil, added: Bool? = nil) -> ShowStateView.Item {
        var i = ShowStateView.Item(id: id, state: state, sceneRef: "SCN_\(id)")
        i.skipped = skipped
        i.added = added
        return i
    }

    private func show(_ items: [ShowStateView.Item]) -> ShowStateView {
        var s = ShowStateView()
        s.rundown = .init(id: "r", items: items)
        return s
    }

    func testNextPassesOverTheSkippedAndTheBrokenAndNamesOnlyTheBroken() {
        let items = [item("A"), item("B", skipped: true), item("C", "MISSING"), item("D", "ERROR"), item("E"), item("F", "MISSING")]
        let next = RunningOrder.next(after: "A", in: items)
        XCTAssertEqual(next.item?.id, "E")
        XCTAssertEqual(next.passed.map(\.id), ["C", "D"], "skipping was the operator's own doing: nothing to say")
        XCTAssertEqual(RunningOrder.note(passed: next.passed, show: show(items)), "Passed over SCN C (missing), SCN D (broken)")
        XCTAssertNil(RunningOrder.next(after: "E", in: items).item)
        XCTAssertEqual(RunningOrder.next(after: nil, in: items).item?.id, "A")
        XCTAssertEqual(RunningOrder.next(after: "gone", in: items).item?.id, "A", "an item no longer in the show")
        XCTAssertNil(RunningOrder.next(after: nil, in: []).item)
    }

    func testTheSpaceBarSaysWhatItPassedOver() {
        let s = show([item("A", "LIVE"), item("B", "MISSING"), item("C"), item("D", "MISSING")])
        let space = { (view: String) in KeyAction.of(.next, show: s, viewItem: view, previewItem: nil, previewOn: false, transition: self.mix) { _ in true } }
        XCTAssertEqual(space("A"), .click(item("C"), note: "Passed over SCN B (missing)"))
        XCTAssertEqual(space("C"), .nothing("Nothing left to play. Passed over SCN D (missing)"))
    }

    func testTheSpaceBarsWayIsTheOneOfTheSceneItWillPlay() {
        var s = show([item("A", "LIVE"), item("B", skipped: true), item("C")])
        s.transitions = Fixture.show.transitions
        s.rundown = .init(id: "r", items: [item("A", "LIVE"), item("B", skipped: true), { var c = item("C"); c.transitionIn = "wipe"; return c }()])
        XCTAssertEqual(TransitionSwitches.spaceGoes(show: s, viewItem: "A", previewItem: nil, previewOn: false)?.kind, .wipe)
    }

    func testSkippedScenesTakeNoTimeAndNoPlaceInTheLine() {
        var long = item("B"); long.plannedFrames = 900
        var skipped = long; skipped.skipped = true
        let lane = { (i: ShowStateView.Item) in
            TimingLane.of(items: [self.item("A", "LIVE"), i], viewItem: "A", viewStartFrame: 0, masterFrame: 0, lengthFrames: nil, running: true, rate: 30)
        }
        XCTAssertEqual(lane(long).toGo.value, "0:30")
        XCTAssertEqual(lane(skipped).toGo.value, "0:00")
        let segments = { (view: String) -> Int in
            guard case .segments(let s) = RundownLine.line(items: [self.item("A", "LIVE"), skipped, self.item("C")], viewItem: view, previewItem: nil,
                                                           startFrame: 0, masterFrame: 0, running: true) else { return 0 }
            return s.count
        }
        XCTAssertEqual(segments("A"), 2)
        XCTAssertEqual(segments("B"), 3, "put on air by hand, it is in the line")
    }

    func testASkippedTileSaysSoUntilItIsPlayed() {
        let tile = { (i: ShowStateView.Item, view: String?, preview: String?) in
            SceneTile.of(i, show: nil, viewItem: view, previewItem: preview, fallback: false, rate: 30)
        }
        let b = item("B", "MISSING", skipped: true)
        XCTAssertEqual([tile(b, nil, nil).word, tile(b, nil, nil).role == .done ? "quiet" : "loud"], ["SKIPPED", "quiet"], "a broken scene that is out of the show is no alarm")
        XCTAssertTrue(tile(b, nil, nil).skipped)
        XCTAssertEqual(tile(item("B", "LIVE", skipped: true), "B", nil).word, "ON AIR")
        XCTAssertEqual(tile(item("B", "ARMED", skipped: true), nil, "B").word, "NEXT")
        XCTAssertFalse(tile(item("B", "ARMED", skipped: true), nil, "B").skipped)
    }

    // MARK: - Where a drag lands

    private func layout(_ w: Double = 1440, _ h: Double = 900) -> OperateLayout { .compute(width: w, height: h, switches: 6) }

    func testADragsTargetsAreTheMonitorsAndTheGaps() {
        let l = layout()
        let at = { (x: Double, y: Double, on: Bool) in SceneDrag(item: "A", at: CGPoint(x: x, y: y)).target(in: l, count: 6, previewOn: on) }
        XCTAssertEqual(at(l.viewFrame.midX, l.viewFrame.midY, true), .view)
        XCTAssertEqual(at(l.previewFrame.midX, l.previewFrame.midY, true), .preview)
        XCTAssertEqual(at(l.previewFrame.midX, l.previewFrame.midY, false), .nowhere, "the Preview is off")
        XCTAssertEqual(at(40, 300, true), .nowhere, "the inputs")
        XCTAssertEqual(at(l.width - 40, 600, true), .nowhere, "the library")
        let w = l.tilesFrame.width / 6, y = l.tilesFrame.midY
        XCTAssertEqual(at(l.tilesFrame.minX + w * 0.4, y, true), .gap(0))
        XCTAssertEqual(at(l.tilesFrame.minX + w * 0.6, y, true), .gap(1))
        XCTAssertEqual(at(l.tilesFrame.maxX - 2, y, true), .gap(6), "after the last")
        XCTAssertEqual(at(l.tilesFrame.minX + w * 2.1, l.tilesFrame.minY - 7, true), .gap(2), "a little off the row is the row still")
        XCTAssertEqual(at(l.tilesFrame.minX + w * 2.1, l.tilesFrame.minY - 40, true) == .gap(2), false)
        // Three scenes do not fill the row.
        let few = { (i: Int, part: Double) in
            let tile = SceneGrid.frame(i, count: 3, in: l.tilesFrame)
            return SceneDrag(item: "A", at: CGPoint(x: tile.minX + tile.width * part, y: y)).target(in: l, count: 3, previewOn: true)
        }
        XCTAssertEqual([few(1, 0.4), few(1, 0.6), few(2, 0.4), few(2, 0.6), few(2, 2)], [.gap(1), .gap(2), .gap(2), .gap(3), .gap(3)])
    }

    func testTheGapsRunOverTheRows() {
        let l = layout(1180, 760)
        let count = 11, tiles = l.tilesFrame
        let shape = SceneGrid.shape(count: count, width: tiles.width)
        XCTAssertGreaterThan(shape.rows, 1)
        let second = SceneGrid.frame(shape.columns, count: count, in: tiles)
        XCTAssertEqual(SceneDrag(item: "A", at: CGPoint(x: second.minX + 3, y: second.midY)).target(in: l, count: count, previewOn: true), .gap(shape.columns))
        XCTAssertEqual(SceneDrag(item: "A", at: CGPoint(x: tiles.maxX - 3, y: tiles.maxY - 3)).target(in: l, count: count, previewOn: true), .gap(count))
    }

    func testTheTargetsAreWhereThePiecesAre() {
        for (w, h) in [(1180.0, 760.0), (1440, 900), (2560, 1440), (3440, 900)] {
            let l = layout(w, h)
            XCTAssertGreaterThanOrEqual(l.viewFrame.minX, l.side)
            XCTAssertLessThanOrEqual(l.viewFrame.maxX, l.side + l.centre)
            XCTAssertLessThanOrEqual(l.previewFrame.maxY, l.tilesFrame.minY, "\(w)x\(h)")
            XCTAssertEqual(l.tilesFrame.maxY, l.slotsFrame.minY)
            XCTAssertEqual(l.slotsFrame.maxY, l.height)
        }
    }

    // MARK: - What letting go does

    private func drop(_ i: ShowStateView.Item, _ target: SceneDrag.Target, in items: [ShowStateView.Item], preview: String? = "P", previewOn: Bool = true,
                      running: Bool = true, transition: TransitionChoice? = nil) -> SceneClick? {
        SceneDrag.drop(i, on: target, show: show(items), viewItem: "V", previewItem: preview, previewOn: previewOn, running: running, transition: transition ?? mix)
    }

    func testInTheRowItMovesInFrontOfTheTileItIsLetGoBefore() {
        let items = ["A", "B", "C", "D"].map { item($0) }
        XCTAssertEqual(drop(items[3], .gap(1), in: items), .send([.rundownMove(itemId: "D", before: "B")]))
        XCTAssertEqual(drop(items[0], .gap(4), in: items), .send([.rundownMove(itemId: "A", before: nil)]))
        XCTAssertNil(drop(items[1], .gap(1), in: items), "its own place, from the left")
        XCTAssertNil(drop(items[1], .gap(2), in: items), "and from the right")
        XCTAssertNil(drop(items[1], .nowhere, in: items))
    }

    func testOnTheViewItGoesOnAirAndThePreviewKeepsWhatItHeld() {
        let items = [item("V", "LIVE"), item("P", "ARMED"), item("X"), item("Y", "DONE")]
        XCTAssertEqual(drop(items[2], .view, in: items), .send([.previewSet(itemRef: "X"), mix.take, .previewSet(itemRef: "P")]))
        XCTAssertEqual(drop(items[2], .view, in: items, transition: .cut), .send([.cut(itemRef: "X")]), "a cut leaves the Preview alone")
        XCTAssertEqual(drop(items[1], .view, in: items), .send([mix.take]), "the Preview's own scene is staged already")
        XCTAssertEqual(drop(items[3], .view, in: items, preview: nil), .send([.itemReset(itemId: "Y"), .previewSet(itemRef: "Y"), mix.take]))
        XCTAssertEqual(drop(items[2], .view, in: items, previewOn: false), .send([.previewSet(itemRef: "X"), mix.take]), "the Preview is off: nothing waits there")
        XCTAssertEqual(drop(items[0], .view, in: items), .nothing("V is on air already"))
        XCTAssertEqual(drop(items[2], .view, in: items, running: false), .nothing("Start the show first: then a scene can go on air"))
    }

    func testAMonitorSaysWhatLettingGoDoes() {
        let x = item("X")
        XCTAssertEqual(SceneDrag.words(.view, item: x, show: nil, viewItem: "V", transition: mix, rate: 30), "Let go: ON AIR, MIX 0.5 s")
        XCTAssertEqual(SceneDrag.words(.preview, item: x, show: nil, viewItem: "V", transition: mix, rate: 30), "Let go: into the Preview")
        XCTAssertNil(SceneDrag.words(.gap(1), item: x, show: nil, viewItem: "V", transition: mix, rate: 30))
    }

    // MARK: - The right-click, and what a change is called

    func testTheMenuSkipsAddsRemovesAndMoves() {
        let items = [item("A"), item("B", skipped: true), item("B-2", added: true)]
        let menu = { (i: Int, view: String?, preview: String?) in SceneMenu.of(items[i], show: self.show(items), viewItem: view, previewItem: preview) }
        XCTAssertEqual(menu(0, nil, nil).map(\.title), ["Skip", "Add Again After This", "Move Earlier", "Move Later"], "a scene of the show as written is skipped, never removed")
        XCTAssertEqual(menu(0, nil, nil).map(\.command), [
            .rundownSkip(itemId: "A", skip: true), .rundownAdd(.item("A"), before: "B"), .rundownMove(itemId: "A", before: nil), .rundownMove(itemId: "A", before: "B-2"),
        ])
        XCTAssertEqual(menu(0, nil, nil)[2].not, "it is the first")
        XCTAssertEqual(menu(1, nil, nil)[0].title, "Put Back in the Show")
        XCTAssertEqual(menu(1, nil, nil)[0].command, .rundownSkip(itemId: "B", skip: false))
        XCTAssertEqual(menu(1, nil, nil)[2].command, .rundownMove(itemId: "B", before: "A"))
        XCTAssertEqual(menu(1, nil, nil)[3].command, .rundownMove(itemId: "B", before: nil), "past the last")
        let added = menu(2, nil, nil)
        XCTAssertEqual(added.map(\.title), ["Skip", "Add Again After This", "Remove", "Move Earlier", "Move Later"])
        XCTAssertEqual(added[1].command, .rundownAdd(.item("B-2"), before: nil))
        XCTAssertNil(added[2].not)
        XCTAssertEqual(added[4].not, "it is the last")
        XCTAssertEqual(menu(2, "B-2", nil)[2].not, "it is on air")
        XCTAssertEqual(menu(2, nil, "B-2")[2].not, "it is in the Preview")
    }

    func testUndoSaysWhatItWillUndo() {
        let s = show([item("A")])
        let title = { (did: String, id: String?) in RunningOrder.title("Undo", .init(did: did, itemId: id), show: s) }
        XCTAssertEqual([title("move", "A"), title("skip", "A"), title("unskip", "A"), title("add", "A"), title("remove", "gone"), title("restore", nil)],
                       ["Undo Move SCN A", "Undo Skip SCN A", "Undo Put Back SCN A", "Undo Add SCN A", "Undo Remove", "Undo Put the Show Back"])
        XCTAssertEqual([title("graphic", "A"), title("graphicOff", "A")], ["Undo Graphic on SCN A", "Undo Graphic off SCN A"])
        XCTAssertEqual(RunningOrder.title("Redo", nil, show: s), "Redo")
    }

    func testAChangeMadeAnywhereReachesTheBoard() {
        for key in ["rundown", "itemStates", "elementPatches", "graphics", "pages", "guests", "package"] { XCTAssertTrue(ShellModel.showChanged([key]), key) }
        XCTAssertFalse(ShellModel.showChanged(["audioBuses"]))
        XCTAssertFalse(ShellModel.showChanged(["rundown.move"]), "a state change names keys of the state, never a command")
    }
}
