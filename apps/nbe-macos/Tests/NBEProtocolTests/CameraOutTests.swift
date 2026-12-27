import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// The show as a camera in other programs (v0.4.46 row 51): the switch in the
/// OUT column, which camera to choose there, and what is said when it stops.
final class CameraOutTests: XCTestCase {
    private func line(_ on: Bool, _ state: String, _ reason: String? = nil) -> CameraOut.Line {
        CameraOut.line(.init(on: on, state: state, reason: reason))!
    }

    func testTheSwitchSaysWhichCameraToChoose() {
        XCTAssertNil(CameraOut.line(nil), "a role that is not told")
        let off = line(false, "off")
        XCTAssertEqual([off.on, off.trouble], [false, false])
        XCTAssertEqual(off.light, .dark)
        XCTAssertEqual(line(false, "on"), off, "switched off, and the engine has not said so yet")
        XCTAssertEqual(line(true, "off").words, "Starting…", "switched on, and not yet heard of")
        XCTAssertEqual(line(true, "opening").light.lamp, .white)
        let on = line(true, "on")
        XCTAssertTrue(on.words.contains("OBS Virtual Camera"))
        XCTAssertEqual(on.light.glass, .within(.blue))
    }

    func testTroubleSaysWhatToDoAndIsANoticeToo() {
        let missing = line(true, "missing"), failed = line(true, "failed", "the camera has stopped taking the picture")
        XCTAssertTrue(missing.words.contains("Start Virtual Camera"))
        XCTAssertEqual(failed.words, "Not sent. The camera has stopped taking the picture")
        for l in [missing, failed] { XCTAssertEqual(l.light.glass, .within(.orange)) }
        XCTAssertEqual(CameraOut.notices(.init(on: true, state: "failed", reason: "x")).map(\.role), [.warning])
        for (on, state) in [(true, "on"), (true, "opening"), (false, "off"), (false, "missing")] {
            XCTAssertEqual(CameraOut.notices(.init(on: on, state: state)), [], state)
        }
    }

    @MainActor
    func testTheSampleShowHasIt() {
        let model = ShellModel()
        model.loadFixture()
        XCTAssertEqual(model.show?.devices?.webcam, .init(on: false, state: "off"))
        XCTAssertTrue(ShellModel.showChanged(["webcam"]), "another board's press is seen here")
    }
}
