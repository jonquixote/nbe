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
        let view = InputRowView(model: model, row: row, sourcing: SourceDragFeed(), put: { _ in }, fold: fold, toggle: {}, link: nil, newLink: { _, _ in }, rename: { _ in })
        let hosting = NSHostingView(rootView: view.frame(width: width).fixedSize(horizontal: false, vertical: true))
        return hosting.fittingSize.height
    }

    /// The column is folded by what its rows would take: that is held to what
    /// they do take, in the narrowest column and the operator's.
    func testARowIsAsHighAsItIsCounted() {
        XCTAssertEqual(rows.map(\.id), ["mic", "camera:main", "guest:g1", "guest:g2", "guest:g3", "browser:web", "sound:4"])
        for width in [262.0, 385] {
            for row in rows {
                XCTAssertEqual(height(row, .whole, width: width), InputFold.height(row, width: width), accuracy: 4, "\(row.id) at \(width)")
                XCTAssertEqual(height(row, .line, width: width), InputFold.line, accuracy: 4, "\(row.id) as a line at \(width)")
                // Where the arrow takes the keys' room, they go under the name.
                let more = height(row, .open, width: width) - height(row, .whole, width: width)
                XCTAssert((-1...6).contains(more) || abs(more - 31) < 4, "\(row.id), opened, has all it had: \(more) more at \(width)")
            }
        }
    }

    func testOnlyARowWithMoreHasAnArrow() {
        XCTAssertEqual(rows.filter(InputFold.hasMore).map(\.id), ["mic", "guest:g1", "guest:g2", "guest:g3", "browser:web"])
    }

    func testTheRowsAreLinesOnlyWhenTheLibraryWouldBeTooSmall() {
        let one = rows.filter { !["guest:g2", "guest:g3"].contains($0.id) }
        func tight(_ rows: [InputRow], _ height: Double, links: Set<String> = []) -> Bool {
            InputFold.isTight(rows, links: links, width: 385, height: height)
        }
        // The operator's window: 1440 by 900, less the bar.
        XCTAssertFalse(tight(one, 842), "one guest, a page and a sound have all they have")
        XCTAssertTrue(tight(rows, 842), "three guests do not")
        XCTAssertFalse(tight(rows, 1100))
        let quiet = one.filter { $0.kind != .sound }
        for h in stride(from: 400.0, through: 1200, by: 1) {
            XCTAssertEqual(tight(one, h), tight(quiet, h), "a sound that begins moves no key")
        }
        let least = (400...1200).first { !tight(one, Double($0)) }!
        XCTAssertTrue(tight(one, Double(least), links: ["guest:g1"]), "an invitation takes a line of its own")
    }
}
