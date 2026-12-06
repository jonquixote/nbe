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
        XCTAssertEqual(ok.value, "6.3 avg · 14.2 max / 33.3 ms")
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

    /// The GPU row (SPEC v0.4.27, the 2026-12-05 ruling): the engine's GPU by
    /// name and kind, and that GPU's busy %, labeled for what it measures.
    func testTheGpuRowNamesTheEnginesGpuAndItsBusyPercent() throws {
        let busy = [
            GpuBusy.Reading(accelerator: "AMDRadeonX4000_AMDBaffinGraphicsAccelerator", percent: 9),
            GpuBusy.Reading(accelerator: "AMDRadeonX4000_AMDBaffinGraphicsAccelerator", percent: 31),
            GpuBusy.Reading(accelerator: "IntelAccelerator", percent: 6),
        ]
        let discrete = try telemetry(#"{"gpu":{"setting":"discrete","source":"default","adapter":"AMD Radeon Pro 555X","kind":"discrete"}}"#)
        let row = BoardHealth.gpu(discrete, busy: busy)
        XCTAssertEqual(row.value, "Radeon Pro 555X · 31 % busy", "the discrete GPU's highest entry")
        XCTAssertTrue(row.means.hasPrefix("discrete GPU"), "the kind is said")
        XCTAssertTrue(row.means.contains("all apps"), "busy % is the whole GPU, not the engine's share")
        XCTAssertFalse(row.means.contains("frame"), "not a per-frame time")
        let integrated = try telemetry(#"{"gpu":{"setting":"integrated","source":"NBE_GPU","adapter":"Intel(R) UHD Graphics 630","kind":"integrated"}}"#)
        XCTAssertEqual(BoardHealth.gpu(integrated, busy: busy).value, "UHD Graphics 630 · 6 % busy")
        XCTAssertTrue(BoardHealth.gpu(integrated, busy: busy).means.hasPrefix("integrated GPU"))
        XCTAssertEqual(BoardHealth.gpu(try telemetry("{}"), busy: busy).value, "not reported")
        let starting = try telemetry(#"{"gpu":{"setting":"discrete","source":"default","adapter":"none","kind":"none"}}"#)
        XCTAssertEqual(BoardHealth.gpu(starting, busy: busy).value, "not reported", "before the GPU is up")
        XCTAssertEqual(BoardHealth.gpu(discrete, busy: [GpuBusy.Reading(accelerator: "AMDRadeonX4000", percent: 90)]).role, .warning)
        XCTAssertEqual(BoardHealth.gpu(discrete, busy: []).value, "Radeon Pro 555X", "no reading: no number")
    }

    /// The IORegistry read works without permission; every reading is a
    /// percentage. (A CI VM may have no accelerator: then none.)
    func testTheLiveGpuBusyReadIsAPercentage() {
        for r in GpuBusy.read() {
            XCTAssertTrue((0...100).contains(r.percent), "\(r.accelerator) \(r.percent)")
            XCTAssertFalse(r.accelerator.isEmpty)
        }
    }
}
