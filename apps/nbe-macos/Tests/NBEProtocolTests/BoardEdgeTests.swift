import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// Board v2 PR 4: the window's two rings and their priority.
final class BoardEdgeTests: XCTestCase {
    private func status(_ json: String) throws -> StatusSnapshot {
        try JSONDecoder().decode(StatusSnapshot.self, from: Data(json.utf8))
    }

    private func telemetry(_ json: String) throws -> Telemetry {
        try JSONDecoder().decode(Telemetry.self, from: Data(json.utf8))
    }

    func testStreamingInTheFallbackShowsBothRings() throws {
        let t = try telemetry(#"{"showState":"RUNNING","streamState":"live","engineConnected":true}"#)
        let r = BoardEdge.rings(status: StatusSnapshot(), telemetry: t, fallback: true)
        XCTAssertEqual(r, EdgeRings(outer: .fallback, inner: .onAir), "blue outside, red inside: neither hides the other")
        XCTAssertEqual(r.single, .fallback, "one ring only: the fallback first")
    }

    func testOnAirStartingAndIdle() throws {
        let rec = try telemetry(#"{"showState":"RUNNING","recordState":"recording","streamState":"starting","engineConnected":true}"#)
        XCTAssertEqual(BoardEdge.rings(status: StatusSnapshot(), telemetry: rec, fallback: false), EdgeRings(outer: nil, inner: .onAir), "on air beats starting")
        let starting = try telemetry(#"{"showState":"RUNNING","streamState":"starting","engineConnected":true}"#)
        XCTAssertEqual(BoardEdge.rings(status: StatusSnapshot(), telemetry: starting, fallback: false).inner, .preparing)
        let idle = try telemetry(#"{"showState":"READY","recordState":"idle","streamState":"idle","engineConnected":true}"#)
        XCTAssertEqual(BoardEdge.rings(status: StatusSnapshot(), telemetry: idle, fallback: false), EdgeRings(outer: nil, inner: nil))
    }

    /// Never green unless it can really start (2026-12-05): configured is not
    /// enough; only a proven start (the encoder probe's answer) is.
    func testGreenOnlyWhenAnOutputCanReallyStart() throws {
        let idle = try telemetry(#"{"showState":"READY","recordState":"idle","streamState":"idle","engineConnected":true}"#)
        XCTAssertNil(BoardEdge.rings(status: StatusSnapshot(), telemetry: idle, fallback: false).inner)
        XCTAssertEqual(BoardEdge.rings(status: StatusSnapshot(), telemetry: idle, fallback: false, canStart: true).inner, .ready)
        let unloaded = try telemetry(#"{"showState":"UNLOADED","engineConnected":true}"#)
        XCTAssertNil(BoardEdge.rings(status: StatusSnapshot(), telemetry: unloaded, fallback: false, canStart: true).inner, "nothing loaded: nothing to start")
    }

    func testAFaultIsTheOuterRing() throws {
        let lost = try telemetry(#"{"showState":"RUNNING","streamState":"live","engineConnected":true,"audioDevice":{"state":"lost","name":"X","rateHz":null,"reason":"gone"}}"#)
        XCTAssertEqual(BoardEdge.rings(status: StatusSnapshot(), telemetry: lost, fallback: false), EdgeRings(outer: .fault, inner: .onAir))
        let failed = try telemetry(#"{"showState":"RUNNING","recordState":"failed","engineConnected":true}"#)
        XCTAssertEqual(BoardEdge.rings(status: StatusSnapshot(), telemetry: failed, fallback: false).outer, .fault)
        let critical = try status(#"{"alerts":[{"id":"disk.low","severity":"critical","reason":"200 MiB left","since":0}]}"#)
        XCTAssertEqual(BoardEdge.rings(status: critical, telemetry: Telemetry(), fallback: false).outer, .fault)
        let warning = try status(#"{"alerts":[{"id":"disk.low","severity":"warning","reason":"800 MiB left","since":0}]}"#)
        XCTAssertNil(BoardEdge.rings(status: warning, telemetry: Telemetry(), fallback: false).outer, "a warning is a banner, not a ring")
        XCTAssertEqual(BoardEdge.rings(status: critical, telemetry: Telemetry(), fallback: true).outer, .fallback, "the fallback outranks a fault")
    }

    func testThePriorityOrder() {
        XCTAssertEqual(EdgeRings.priority, [.fallback, .fault, .onAir, .preparing, .ready])
        XCTAssertEqual(EdgeRings(outer: .fault, inner: .onAir).single, .fault)
        XCTAssertEqual(EdgeRings(outer: nil, inner: .preparing).single, .preparing)
        XCTAssertNil(EdgeRings(outer: nil, inner: nil).single)
    }
}
