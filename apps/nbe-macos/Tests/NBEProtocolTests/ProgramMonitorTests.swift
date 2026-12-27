import Foundation
import XCTest

@testable import NBEShell

/// The board's program picture (GUI PR 2): the local stream over WHEP, only
/// while STREAM is live, and only from this machine.
final class ProgramMonitorTests: XCTestCase {
    func testOnlyALiveStreamPlays() {
        let url = URL(string: ProgramMonitor.defaultURL)!
        XCTAssertEqual(ProgramMonitor.decide(streamState: "live", url: nil), .playing(url))
        for state in ["idle", "starting", "reconnecting", "stopping", "failed", "held", nil] as [String?] {
            guard case .off(let why) = ProgramMonitor.decide(streamState: state, url: nil) else {
                return XCTFail("\(state ?? "nil") must not play")
            }
            XCTAssertFalse(why.isEmpty)
        }
        XCTAssertEqual(ProgramMonitor.decide(streamState: "failed", url: nil), .off("no picture of the View: the stream FAILED"))
        XCTAssertEqual(
            ProgramMonitor.decide(streamState: "idle", url: nil),
            .off("no picture of the View: STREAM is off (the picture is the local stream)"))
    }

    func testTheDefaultIsTheFirstShowsLocalReaderPage() {
        XCTAssertEqual(ProgramMonitor.defaultURL, "http://127.0.0.1:8889/live/first-show/")
    }

    /// Loopback only (the ruling): a reader page off the machine is refused
    /// even while live; an override on this machine plays.
    func testAReaderPageOffThisMachineIsRefused() {
        XCTAssertEqual(
            ProgramMonitor.decide(streamState: "live", url: "http://192.168.1.20:8889/live/first-show/"),
            .off("no picture of the View: 192.168.1.20 is not this machine (loopback only)"))
        XCTAssertEqual(
            ProgramMonitor.decide(streamState: "live", url: "https://example.com/live/"),
            .off("no picture of the View: example.com is not this machine (loopback only)"))
        XCTAssertEqual(
            ProgramMonitor.decide(streamState: "live", url: "http://localhost:9889/live/other/"),
            .playing(URL(string: "http://localhost:9889/live/other/")!))
        guard case .off = ProgramMonitor.decide(streamState: "live", url: "rtmp://127.0.0.1:19350/live/first-show") else {
            return XCTFail("an RTMP URL is not a reader page")
        }
    }
}
