import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// Board v2 PR 5: each component's small, medium and large looks.
final class BoardSizeTests: XCTestCase {
    private func items(_ ids: [String]) throws -> [ShowStateView.Item] {
        let json = "[" + ids.map { #"{"id":"\#($0)","kind":"clip","state":"READY"}"# }.joined(separator: ",") + "]"
        return try JSONDecoder().decode([ShowStateView.Item].self, from: Data(json.utf8))
    }

    func testMediumIsTheBoardAsDesigned() {
        XCTAssertEqual(BoardSize.medium.scale, 1)
        XCTAssertEqual(BoardSize.medium.pt(22), 22)
        XCTAssertEqual(BoardSize.medium.bannerHeight, BoardLayout.header)
        XCTAssertTrue(BoardSize.medium.showsDetail)
    }

    func testTheScaleGrowsSmallToLargeOnHalfPoints() {
        XCTAssertLessThan(BoardSize.small.pt(15), BoardSize.medium.pt(15))
        XCTAssertGreaterThan(BoardSize.large.pt(15), BoardSize.medium.pt(15))
        for s in BoardSize.allCases {
            for base in [10.0, 11, 13, 15, 22, 30] {
                XCTAssertEqual(s.pt(base) * 2, (s.pt(base) * 2).rounded(), "\(s) \(base)")
            }
        }
        XCTAssertLessThan(BoardSize.small.bannerHeight, BoardSize.medium.bannerHeight)
        XCTAssertGreaterThan(BoardSize.large.bannerHeight, BoardSize.medium.bannerHeight)
        XCTAssertFalse(BoardSize.small.showsDetail)
        XCTAssertTrue(BoardSize.large.showsDetail)
    }

    /// Small shows the rows around now: one before the View, the View, the
    /// Preview, one after; at least four rows when the show has them.
    func testSmallTrimsTheRundownToAroundNow() throws {
        let all = try items(["A1", "A2", "B1", "B2", "B3", "C1", "C2", "C3"])
        XCTAssertEqual(BoardSize.small.rundown(all, viewItem: "B2", previewItem: "B3").map(\.id), ["B1", "B2", "B3", "C1"])
        XCTAssertEqual(BoardSize.small.rundown(all, viewItem: "A1", previewItem: "A2").map(\.id), ["A1", "A2", "B1", "B2"], "at the top: four rows")
        XCTAssertEqual(BoardSize.small.rundown(all, viewItem: "C3", previewItem: nil).map(\.id), ["C2", "C3"], "at the end: what is left")
        XCTAssertEqual(BoardSize.small.rundown(all, viewItem: "B1", previewItem: "C2").map(\.id), ["A2", "B1", "B2", "B3", "C1", "C2", "C3"], "the Preview far ahead: everything between")
        XCTAssertEqual(BoardSize.small.rundown(all, viewItem: nil, previewItem: nil).map(\.id), ["A1", "A2", "B1", "B2"], "nothing on air: the top")
        XCTAssertEqual(BoardSize.medium.rundown(all, viewItem: "B2", previewItem: "B3").count, all.count)
        XCTAssertEqual(BoardSize.large.rundown(all, viewItem: "B2", previewItem: "B3").count, all.count)
    }

    /// A taller banner leaves the pictures less height: the layout reads it.
    func testTheLayoutMakesRoomForTheBannersSize() {
        let small = BoardLayout.compute(width: 1440, height: 900, header: BoardSize.small.bannerHeight)
        let large = BoardLayout.compute(width: 1440, height: 900, header: BoardSize.large.bannerHeight)
        XCTAssertGreaterThan(small.viewWidth, large.viewWidth)
        XCTAssertLessThanOrEqual(large.picturesHeight, 900 - BoardSize.large.bannerHeight - 2 * BoardLayout.margin + 0.5)
    }
}
