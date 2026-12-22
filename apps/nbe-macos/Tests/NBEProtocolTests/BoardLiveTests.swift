import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// The board with the control plane's fields (SPEC v0.4.25): on air vs ready
/// vs muted for mics, guests and cameras, and the take timers.
final class BoardLiveTests: XCTestCase {
    private func status(_ json: String) throws -> StatusSnapshot {
        try JSONDecoder().decode(StatusSnapshot.self, from: Data(json.utf8))
    }

    private func telemetry(_ json: String) throws -> Telemetry {
        try JSONDecoder().decode(Telemetry.self, from: Data(json.utf8))
    }

    func testTheFieldsDecodeAndSurviveAStateChangeMerge() throws {
        var s = try status(#"""
        {"showState":"RUNNING","viewItem":"B1","viewItemStartFrame":90,"viewSources":["camera:main","guest:g1"],"previewSources":["camera:main"],
         "audioBuses":{"mic":{"muted":true,"gainDb":-3}},"guests":[{"guestId":"g1","displayName":"Ana","muted":false}]}
        """#)
        XCTAssertEqual(s.viewSources, ["camera:main", "guest:g1"])
        XCTAssertEqual(s.audioBuses?["mic"]?.muted, true)
        XCTAssertEqual(s.guests?.first?.displayName, "Ana")
        // A stateChange that names other keys keeps these (the merge re-encodes them).
        let change = try JSONDecoder().decode(StateChange.self, from: Data(#"{"v":"0.3","kind":"stateChange","stateVersion":9,"changed":["previewItem"],"state":{"previewItem":"C1"}}"#.utf8))
        s.apply(change)
        XCTAssertEqual(s.previewItem, "C1")
        XCTAssertEqual(s.viewSources, ["camera:main", "guest:g1"])
        XCTAssertEqual(s.audioBuses?["mic"]?.muted, true)
        XCTAssertEqual(s.viewItemStartFrame, 90)
    }

    func testAnOpenMicIsOnAirAndAMutedOneIsGrayNeverRed() throws {
        let t = try telemetry(#"{"busPeakDbfs":{"mic":-70}}"#)
        func mic(_ muted: Bool) throws -> InputRow? {
            Inputs.rows(status: try status(#"{"audioBuses":{"mic":{"muted":\#(muted),"gainDb":null}}}"#), telemetry: t, show: nil).first
        }
        XCTAssertEqual(try mic(false)?.role, .onAir, "an open mic is live whatever it hears")
        XCTAssertEqual(try mic(true)?.role, .muted)
    }

    /// Muted wins over on air: a guest in the View's scene whose mic is muted
    /// is gray, never red.
    func testGuestsAndCamerasOnAirNextReadyMutedStaleAndAbsent() throws {
        let s = try status(#"""
        {"viewSources":["camera:main","guest:g1","guest:g5"],"previewSources":["camera:wide"],
         "guests":[{"guestId":"g1","displayName":"Ana","muted":false},{"guestId":"g2","displayName":"Ben","muted":true},
                   {"guestId":"g4","displayName":"Dee","muted":false},{"guestId":"g5","displayName":"Eve","muted":true}]}
        """#)
        let t = try telemetry(#"""
        {"liveInputs":[{"source":"guest:g1","ageMs":20,"mic":true},{"source":"guest:g2","ageMs":20,"mic":true},
                       {"source":"guest:g4","ageMs":4000,"mic":true},{"source":"guest:g5","ageMs":20,"mic":true},
                       {"source":"camera:main","ageMs":20},{"source":"camera:wide","ageMs":20},{"source":"camera:jib","ageMs":20}]}
        """#)
        var show = ShowStateView()
        show.guestIds = ["g1", "g2", "g3", "g4", "g5"]
        let rows = Inputs.rows(status: s, telemetry: t, show: show)
        let guests = rows.filter { $0.kind == .guest }
        XCTAssertEqual(guests.map(\.name), ["Ana", "Ben", "Guest 3", "Dee", "Eve"], "a guest without a name is numbered")
        XCTAssertEqual(guests.map(\.role), [.onAir, .muted, .done, .warning, .muted])
        XCTAssertEqual(guests[2].detail, "not connected")
        let cams = rows.filter { $0.kind == .camera }
        XCTAssertEqual(cams.map(\.id), ["camera:jib", "camera:main", "camera:wide"])
        XCTAssertEqual(cams.map(\.role), [.ready, .onAir, .next])
    }

    func testTheTakeTimers() {
        let now = Date(timeIntervalSince1970: 10_000)
        XCTAssertEqual(BoardSignals.liveFor(9_917_000, now: now), "1:23")
        XCTAssertEqual(BoardSignals.liveFor(9_755_000, now: now), "4:05")
        XCTAssertNil(BoardSignals.liveFor(nil, now: now))
    }
}
