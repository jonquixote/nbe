import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// Board v2's health panel (PR 3b): load against the budget, the sentinel
/// read as "not measured", the active scene, the machine's CPU counters.
final class BoardHealthTests: XCTestCase {
    private func telemetry(_ json: String) throws -> Telemetry {
        try JSONDecoder().decode(Telemetry.self, from: Data(json.utf8))
    }

    func testFrameWorkIsJudgedByTheWorstFrameAgainstTheBudget() throws {
        // 30 fps: 33.3 ms. Worst 14.2: neutral; 26: warning (>= 75 %); 40: fault.
        let ok = BoardHealth.frameWork(try telemetry(#"{"frameWorkMsMax":14.2,"frameWorkMsMean":6.3}"#), rate: 30)
        XCTAssertEqual(ok.role, .neutral)
        XCTAssertEqual(ok.value, "6.3 avg · 14.2 worst / 33.3 ms")
        XCTAssertEqual(ok.fraction ?? 0, 14.2 / (1000.0 / 30), accuracy: 1e-9)
        XCTAssertEqual(BoardHealth.frameWork(try telemetry(#"{"frameWorkMsMax":26,"frameWorkMsMean":6}"#), rate: 30).role, .warning)
        let over = BoardHealth.frameWork(try telemetry(#"{"frameWorkMsMax":40,"frameWorkMsMean":6}"#), rate: 30)
        XCTAssertEqual(over.role, .fault)
        XCTAssertEqual(over.fraction, 1, "the bar caps at full")
        // 60 fps halves the budget: 14.2 of 16.7 is a warning.
        XCTAssertEqual(BoardHealth.frameWork(try telemetry(#"{"frameWorkMsMax":14.2,"frameWorkMsMean":6}"#), rate: 60).role, .warning)
    }

    func testTheSentinelAndAnAbsentFieldReadNotMeasuredNeverZero() throws {
        for json in [#"{"frameWorkMsMax":-1,"frameWorkMsMean":-1,"engineCpuPercent":-1}"#, "{}"] {
            let t = try telemetry(json)
            XCTAssertEqual(BoardHealth.frameWork(t, rate: 30).value, "not measured", json)
            XCTAssertNil(BoardHealth.frameWork(t, rate: 30).fraction)
            XCTAssertEqual(BoardHealth.engineCPU(t).value, "not measured", json)
        }
        XCTAssertEqual(BoardHealth.machineCPU(nil).value, "not measured")
        XCTAssertEqual(BoardHealth.engineCPU(try telemetry(#"{"engineCpuPercent":0}"#)).value, "0 %", "0 is a measurement")
    }

    func testEveryLoadRowSaysWhatItMeasures() throws {
        let t = try telemetry("{}")
        XCTAssertTrue(BoardHealth.frameWork(try telemetry(#"{"frameWorkMsMax":5}"#), rate: 30).means.contains("not GPU"))
        XCTAssertTrue(BoardHealth.engineCPU(t).means.contains("one core"))
        XCTAssertTrue(BoardHealth.machineCPU(10).means.contains("whole machine"))
        XCTAssertEqual(BoardHealth.machineCPU(90).role, .warning)
        XCTAssertEqual(BoardHealth.machineCPU(40).role, .neutral)
    }

    /// Disk and network leave the banner while fine; the panel always shows
    /// them, by the banner's own thresholds.
    func testDiskAndNetworkAlwaysShowOnThePanel() throws {
        let fine = try telemetry(#"{"recordSpaceMib":512000,"streamTransportState":"live","streamBufferMs":210}"#)
        XCTAssertEqual(BoardHealth.disk(fine).role, .neutral)
        XCTAssertNotEqual(BoardHealth.disk(fine).value, "—")
        XCTAssertEqual(BoardHealth.network(fine).value, "buffer 210 ms")
        let low = try telemetry(#"{"recordSpaceMib":200,"streamTransportState":"reconnecting"}"#)
        XCTAssertEqual(BoardHealth.disk(low).role, .fault)
        XCTAssertEqual(BoardHealth.network(low).role, .warning)
    }

    func testTheActiveSceneIsTheViewItemsSceneRef() throws {
        let status = try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"viewItem":"B2"}"#.utf8))
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"""
        {"rundown":{"id":"R","items":[{"id":"B2","kind":"scene","state":"LIVE","sceneRef":"SCN_TWO"},{"id":"C1","kind":"clip","state":"READY"}]}}
        """#.utf8))
        XCTAssertEqual(BoardHealth.activeScene(status: status, show: show), "SCN_TWO")
        let clip = try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"viewItem":"C1"}"#.utf8))
        XCTAssertEqual(BoardHealth.activeScene(status: clip, show: show), "C1", "no sceneRef: the item's id")
        XCTAssertNil(BoardHealth.activeScene(status: try JSONDecoder().decode(StatusSnapshot.self, from: Data("{}".utf8)), show: show))
    }

    func testMachineCPUIsBusyOverTotalBetweenReads() {
        XCTAssertEqual(MachineCPU.percent(from: (100, 1000), to: (350, 2000)), 25)
        XCTAssertNil(MachineCPU.percent(from: (100, 1000), to: (100, 1000)), "no ticks: no reading")
        let cpu = MachineCPU()
        XCTAssertNil(cpu.sample(), "the first read only samples")
        Thread.sleep(forTimeInterval: 0.05)
        if let p = cpu.sample() { XCTAssert((0...100).contains(p), "\(p)") }
    }

    func testThePanelsSourcesAreTheBannersTiles() throws {
        let s = try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"viewSources":["camera:main"],"audioBuses":{"mic":{"muted":true,"gainDb":null}}}"#.utf8))
        let t = try telemetry(#"{"liveInputs":[{"source":"camera:main","ageMs":10}]}"#)
        XCTAssertEqual(BoardHealth.sources(status: s, telemetry: t), BannerTiles.compute([.hostMic, .guests, .cameras], status: s, telemetry: t))
        XCTAssertEqual(BoardHealth.sources(status: s, telemetry: t).map(\.role), [.muted, .neutral, .onAir])
    }
}
