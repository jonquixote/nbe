import Foundation
import XCTest

@testable import NBEShell

/// Board v2 PR 6: the 12-column grid, its moves, resizes, packing and lock.
final class BoardGridTests: XCTestCase {
    func testTheStandardGridIsValidAndHoldsEveryPanel() {
        XCTAssertTrue(BoardGrid.standard.isValid)
        XCTAssertEqual(Set(BoardGrid.standard.cells.map(\.id)), Set(BoardGrid.panels))
        XCTAssertEqual(BoardGrid.standard.height, BoardGrid.rows, "the standard grid fills the window, no more")
    }

    func testMovingUpPushesWhatItLandsOnDownAndStaysValid() {
        var g = BoardGrid.standard
        g.move("health", col: 0, row: 0)
        XCTAssertTrue(g.isValid)
        XCTAssertEqual(g.cell("health")?.col, 0)
        XCTAssertEqual(g.cell("health")?.row, 0)
        XCTAssertGreaterThanOrEqual(g.cell("view")!.row, g.cell("health")!.h, "the View went below it")
    }

    func testMovingDownOntoAPanelSwapsThem() {
        var g = BoardGrid.standard
        g.move("view", col: 0, row: 7)
        XCTAssertTrue(g.isValid)
        XCTAssertEqual(g.cell("preview")?.row, 0, "the Preview took the View's row")
        XCTAssertEqual(g.cell("view")?.row, 5, "the View sits right under it, packed")
    }

    func testMovesClampInsideTheColumns() {
        var g = BoardGrid.standard
        g.move("sounds", col: 40, row: -3)
        XCTAssertEqual(g.cell("sounds")?.col, BoardGrid.columns - 3)
        XCTAssertEqual(g.cell("sounds")?.row, 0)
        XCTAssertTrue(g.isValid)
    }

    func testResizeKeepsTheMinimumAndTheColumns() {
        var g = BoardGrid.standard
        g.resize("view", w: 1, h: 1)
        XCTAssertEqual(g.cell("view")?.w, 4)
        XCTAssertEqual(g.cell("view")?.h, 3)
        g.resize("view", w: 30, h: 8)
        XCTAssertEqual(g.cell("view")?.w, 12, "as wide as the grid, no wider")
        XCTAssertTrue(g.isValid, "what it now covers was pushed down")
    }

    func testThePackingClosesGaps() {
        var g = BoardGrid(cells: [
            .init(id: "view", col: 0, row: 4, w: 6, h: 4),
            .init(id: "preview", col: 0, row: 10, w: 4, h: 3),
        ])
        g.compact()
        XCTAssertEqual(g.cell("view")?.row, 0)
        XCTAssertEqual(g.cell("preview")?.row, 4)
    }

    func testFramesAndTheSnap() {
        let f = BoardGrid.standard.frame("rundown", width: 1188, height: 600, gap: 12)!
        XCTAssertEqual(f.x, 6 * 100, accuracy: 1e-9)
        XCTAssertEqual(f.w, 3 * 100 - 12, accuracy: 1e-9)
        XCTAssertEqual(f.h, 8 * 51 - 12, accuracy: 1e-9)
        let snap = BoardGrid.cells(dx: 160, dy: -30, width: 1188, height: 600, gap: 12)
        XCTAssertEqual(snap.dc, 2, "1.6 cells rounds to 2")
        XCTAssertEqual(snap.dr, -1)
    }

    func testTheLayoutSurvivesAJSONRoundTrip() throws {
        var g = BoardGrid.standard
        g.move("health", col: 0, row: 0)
        let back = try JSONDecoder().decode(BoardGrid.self, from: JSONEncoder().encode(g))
        XCTAssertEqual(back, g)
    }

    func testTheLock() {
        XCTAssertFalse(LayoutLock.canEdit(locked: true))
        XCTAssertTrue(LayoutLock.canEdit(locked: false))
        XCTAssertTrue(LayoutLock.unlockNeedsConfirmation(showState: "RUNNING"))
        XCTAssertFalse(LayoutLock.unlockNeedsConfirmation(showState: "READY"))
    }
}
