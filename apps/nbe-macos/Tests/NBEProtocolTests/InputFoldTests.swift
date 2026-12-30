import AppKit
import SwiftUI
import XCTest
@testable import NBEOperatorShell
@testable import NBEProtocol
@testable import NBEShell

/// The IN column with more in it than there is room for (spec v0.4.46 row 59).
@MainActor
final class InputFoldTests: XCTestCase {
    private var model: ShellModel!

    override func setUp() async throws {
        model = ShellModel()
        model.loadFixture(state: .panel)
    }

    private var rows: [InputRow] { Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show) }

    private func height(_ row: InputRow, _ fold: InputFold.Row, width: Double) -> Double {
        let view = InputRowView(model: model, row: row, sourcing: SourceDragFeed(), put: { _ in }, fold: fold, toggle: {}, link: nil, invite: { _, _ in }, rename: { _ in })
        let hosting = NSHostingView(rootView: view.frame(width: width).fixedSize(horizontal: false, vertical: true))
        return hosting.fittingSize.height
    }

    /// The column is folded by what its rows would take: that is held to what
    /// they do take, in the narrowest column and the operator's.
    func testARowIsAsHighAsItIsCounted() {
        XCTAssertEqual(rows.map(\.id), ["mic", "camera:main", "guest:g1", "guest:g2", "guest:g3", "browser:web", "sound:4"])
        for width in [262.0, 385] {
            for row in rows {
                let takes = height(row, .whole, width: width), counted = InputFold.height(row, width: width)
                if row.kind == .guest, row.fader != nil, width > 300 {
                    // Beside a short name there is room for the keys: a long one has them under it.
                    XCTAssertEqual(takes, counted - 32, accuracy: 4, "\(row.id) at \(width)")
                } else {
                    XCTAssertEqual(takes, counted, accuracy: 4, "\(row.id) at \(width)")
                }
                if row.kind == .microphone { continue }
                XCTAssertEqual(height(row, .line, width: width), InputFold.line, accuracy: 4, "\(row.id) as a line at \(width)")
                // Where the arrow takes the keys' room, they go under the name.
                let more = height(row, .open, width: width) - height(row, .whole, width: width)
                XCTAssert((-1...6).contains(more) || abs(more - 31) < 4, "\(row.id), opened, has all it had: \(more) more at \(width)")
            }
        }
    }

    func testOnlyARowWithMoreHasAnArrow() {
        XCTAssertEqual(rows.filter(InputFold.hasMore).map(\.id), ["mic", "guest:g1", "guest:g2", "browser:web"], "one who is waited for has all of its keys on its line")
    }

    /// The microphone is live from the first second to the last: its level and
    /// its keys are always there (row 76). Every row is in sight at every size.
    func testTheMicrophoneNeverFoldsAndEveryInputIsInSight() {
        for size in [CGSize(width: 1180, height: 760), CGSize(width: 1280, height: 800), CGSize(width: 1440, height: 900), CGSize(width: 2560, height: 1440)] {
            let l = OperateLayout.compute(width: size.width, height: size.height, switches: 6)
            XCTAssertEqual(InputFold.row(rows[0], tight: true, open: "guest:g1"), .whole)
            XCTAssertEqual([InputFold.row(rows[2], tight: true, open: "guest:g1"), InputFold.row(rows[3], tight: true, open: "guest:g1"), InputFold.row(rows[3], tight: false, open: nil)].map { "\($0)" }, ["open", "line", "whole"])
            let some = rows.filter { !["guest:g2", "guest:g3"].contains($0.id) }
            guard InputFold.isTight(some, width: l.side, height: l.inputs) else { continue }
            let line = InputFold.lines(some, open: nil, width: l.side, height: l.inputs)
            XCTAssertLessThanOrEqual(InputFold.head + InputFold.height(some[0], width: l.side) + Double(some.count - 1) * line, l.inputs + 0.5, "\(size)")
        }
    }

    func testTheRowsAreLinesOnlyWhenTheirPanelIsTooSmall() {
        let one = rows.filter { !["guest:g2", "guest:g3"].contains($0.id) }
        func tight(_ rows: [InputRow], _ height: Double, links: Set<String> = []) -> Bool {
            InputFold.isTight(rows, links: links, width: 385, height: height)
        }
        // The operator's window, 1440 by 900: the microphone, a camera and a guest.
        let share = OperateLayout.compute(width: 1440, height: 900, switches: 6).inputs
        XCTAssertFalse(tight(rows.filter { ["mic", "camera:main", "guest:g1"].contains($0.id) }, share), "have all they have")
        XCTAssertTrue(tight(rows, share), "three guests, a page and a sound do not")
        XCTAssertFalse(tight(rows, 1100))
        let quiet = one.filter { $0.kind != .sound }
        for h in stride(from: 300.0, through: 1200, by: 1) {
            XCTAssertEqual(tight(one, h), tight(quiet, h), "a sound that begins moves no key")
        }
        let asked = rows.filter { $0.id != "guest:g2" }, least = (300...1200).first { !tight(asked, Double($0)) }!
        XCTAssertTrue(tight(asked, Double(least), links: ["guest:g3"]), "an invitation takes a line of its own")
        XCTAssertFalse(tight(asked, Double(least), links: ["guest:g1"]), "until its guest is here")
    }
}
