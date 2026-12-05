import AppKit
import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// Board v2 with the control plane's fields (SPEC v0.4.25): on air vs ready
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
        let open = BannerTiles.compute([.hostMic], status: try status(#"{"audioBuses":{"mic":{"muted":false,"gainDb":null}}}"#), telemetry: t)
        XCTAssertEqual(open.first?.role, .onAir, "an open mic is live whatever it hears")
        let muted = BannerTiles.compute([.hostMic], status: try status(#"{"audioBuses":{"mic":{"muted":true,"gainDb":null}}}"#), telemetry: t)
        XCTAssertEqual(muted.first?.role, .muted)
        XCTAssertEqual(mutedSymbol("mic"), "mic.slash")
    }

    func testGuestsAndCamerasOnAirNextReadyMutedStaleAndAbsent() throws {
        let s = try status(#"""
        {"viewSources":["camera:main","guest:g1"],"previewSources":["camera:wide"],
         "guests":[{"guestId":"g1","displayName":"Ana","muted":false},{"guestId":"g2","displayName":"Ben","muted":true},
                   {"guestId":"g3","displayName":null,"muted":false},{"guestId":"g4","displayName":"Dee","muted":false}]}
        """#)
        let t = try telemetry(#"""
        {"liveInputs":[{"source":"guest:g1","ageMs":20,"mic":true},{"source":"guest:g2","ageMs":20,"mic":true},
                       {"source":"guest:g4","ageMs":4000,"mic":true},{"source":"camera:main","ageMs":20},
                       {"source":"camera:wide","ageMs":20},{"source":"camera:jib","ageMs":20}]}
        """#)
        let guests = BannerTiles.compute([.guests], status: s, telemetry: t)
        XCTAssertEqual(guests.map(\.label), ["ANA", "BEN", "GUEST G3", "DEE"], "a guest without a name is GUEST <id>")
        XCTAssertEqual(guests.map(\.role), [.onAir, .muted, .neutral, .warning])
        XCTAssertEqual(guests[2].value, "not connected")
        let cams = BannerTiles.compute([.cameras], status: s, telemetry: t)
        XCTAssertEqual(cams.map(\.label), ["MAIN", "WIDE", "JIB"])
        XCTAssertEqual(cams.map(\.role), [.onAir, .next, .ready])
    }

    /// Muted wins over on air: a guest in the View's scene whose mic is
    /// muted is gray and slashed, never red.
    func testAMutedGuestInTheViewIsMutedNotOnAir() throws {
        let s = try status(#"{"viewSources":["guest:g5"],"guests":[{"guestId":"g5","displayName":"Eve","muted":true}]}"#)
        let t = try telemetry(#"{"liveInputs":[{"source":"guest:g5","ageMs":20,"mic":true}]}"#)
        XCTAssertEqual(BannerTiles.compute([.guests], status: s, telemetry: t).first?.role, .muted)
    }

    func testTheTakeTimers() throws {
        let now = Date(timeIntervalSince1970: 10_000)
        let t = try telemetry(#"{"recordState":"recording","recordLiveSince":9917000,"streamState":"live","streamLiveSince":9755000,"engineConnected":true}"#)
        let s = try status(#"{"showState":"RUNNING"}"#)
        let tiles = BannerTiles.compute([.rec, .stream], status: s, telemetry: t, now: now)
        XCTAssertEqual(tiles.map(\.caption), ["REC 1:23", "LIVE 4:05"], "the timer is the caption")
        XCTAssertEqual(tiles.map(\.value), ["RECORDING 1:23", "LIVE 4:05"])
        XCTAssertNil(BannerTiles.liveFor(nil, now: now))
    }

    /// Every symbol an item can show exists in SF Symbols (a missing one
    /// draws nothing: the muted guest had no icon before this test). The
    /// banner's own set is checked by BoardStatesTests.testTheGlyphs; the
    /// guests' mic.circle is checked here in every form.
    func testEveryTileSymbolExists() throws {
        for s in ["mic.circle", BannerTiles.filled["mic.circle"]!, mutedSymbol("mic.circle")] {
            XCTAssertNotNil(NSImage(systemSymbolName: s, accessibilityDescription: nil), s)
        }
    }
}
