import NBEClient
import XCTest
@testable import NBEOperatorShell
@testable import NBEProtocol
@testable import NBEShell

/// The small picture on a scene's tile (v0.4.46 row 76).
@MainActor
final class ScenePlanTests: XCTestCase {
    private var show: ShowStateView {
        let model = ShellModel()
        model.loadFixture(state: .running)
        return model.show!
    }

    private func scene(_ id: String) -> ShowStateView.Scene? { show.scenes?.first { $0.id == id } }

    func testAPlanIsWhatIsSeenWhereItIsTheLowestFirst() {
        let pieces = ScenePlan.pieces(scene("SCN_TWO_SHOT"), show: show)
        XCTAssertEqual(pieces.map(\.symbol), ["video.fill", "person.crop.circle.fill", "textformat"], "the loop behind them is hidden")
        XCTAssertEqual(pieces[1].box.x, 0.51, accuracy: 0.001)
        XCTAssertEqual(pieces.map(\.fills), [false, false, false])
        XCTAssertEqual(ScenePlan.pieces(scene("SCN_HOST"), show: show).map(\.fills), [true])
        XCTAssertEqual(ScenePlan.pieces(nil, show: show), [])
    }

    private func image(_ value: UInt8) -> CGImage {
        let c = CGContext(data: nil, width: 16, height: 9, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)!
        c.setFillColor(gray: Double(value) / 255, alpha: 1)
        c.fill(CGRect(x: 0, y: 0, width: 16, height: 9))
        return c.makeImage()!
    }

    /// A scene that has just come up may be half of a mix: it is kept the
    /// second time it is seen.
    func testAMonitorsPictureIsKeptOnceTheSceneStandsThere() {
        let shots = SceneShots(), a = image(10), b = image(200)
        shots.look(.preview, item: "A", picture: .image(a))
        XCTAssertNil(shots.shots["A"])
        shots.look(.preview, item: "A", picture: .image(b))
        XCTAssertTrue(shots.shots["A"] === b)
        shots.look(.view, item: "A", picture: .image(a))
        XCTAssertTrue(shots.shots["A"] === b, "the View has it for the first time")
        shots.look(.preview, item: nil, picture: .image(a))
        shots.look(.preview, item: "A", picture: .image(a))
        XCTAssertTrue(shots.shots["A"] === b, "it went and came")
        shots.forget()
        XCTAssertTrue(shots.shots.isEmpty)
        shots.look(.preview, item: "A", picture: .image(a))
        XCTAssertNil(shots.shots["A"], "another show has its own A")
    }

    func testAPictureLeavesRoomForTheNameAtEverySize() {
        for (w, h) in [(1180.0, 760.0), (1280, 800), (1440, 900), (2560, 1440)] {
            let tiles = OperateLayout.compute(width: w, height: h, switches: 6).tilesFrame
            let tile = SceneGrid.frame(0, count: 6, in: tiles)
            let height = SceneTileView.pictureHeight(tile.size)
            XCTAssertLessThanOrEqual(height + 50, tile.height, "\(w)x\(h): two lines under it")
            XCTAssertLessThanOrEqual(height * 16 / 9 + 60, tile.width, "\(w)x\(h): the number and the marks beside it")
        }
    }
}
