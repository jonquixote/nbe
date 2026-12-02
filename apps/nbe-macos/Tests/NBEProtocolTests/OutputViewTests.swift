import XCTest

@testable import NBEShell

final class OutputViewTests: XCTestCase {
    /// The tick carries the engine-driven word (LOADED after LOADING, LIVE
    /// after STARTING); a stale status must not hide it.
    func testTheTickWinsOverAStaleStatus() {
        XCTAssertEqual(OperatorView.pick(telemetry: "LOADED", status: "LOADING"), "LOADED")
        XCTAssertEqual(OperatorView.pick(telemetry: "live", status: "starting"), "live")
        XCTAssertEqual(OperatorView.pick(telemetry: nil, status: "starting"), "starting")
    }

    /// STARTING is grey like LOADING, never the live red; FAILED is red and
    /// RECONNECTING yellow (2026-12-02); nothing is orange (amber is the deck's CONFIRM).
    func testStartingIsGreyAndFailedIsRed() {
        XCTAssertEqual(OutputTint.of("starting"), .gray)
        XCTAssertEqual(OutputTint.of("live"), .red)
        XCTAssertEqual(OutputTint.of("recording"), .red)
        XCTAssertEqual(OutputTint.of("failed"), .red)
        XCTAssertEqual(OutputTint.of("error"), .red)
        XCTAssertEqual(OutputTint.of("reconnecting"), .yellow)
        XCTAssertEqual(OutputTint.of("idle"), .gray)
    }
}

final class RecordSpaceTextTests: XCTestCase {
    func testFreeSpaceAndMinutesLeft() {
        XCTAssertEqual(RecordSpaceText.line(freeMib: 800, minutesLeft: 9), "800 MiB free, about 9 min")
        XCTAssertEqual(RecordSpaceText.line(freeMib: 40570, minutesLeft: 688), "39.6 GiB free, about 688 min")
        XCTAssertEqual(RecordSpaceText.line(freeMib: 800, minutesLeft: nil), "800 MiB free", "an older control plane sends no minutes")
        XCTAssertEqual(RecordSpaceText.line(freeMib: 0, minutesLeft: nil), "", "0 is unmeasured, not full")
    }
}
