import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// The board's design system (2026-12-04): colour carries the deck's
/// meanings only; the layout puts the View first and fits the window.
final class BoardDesignTests: XCTestCase {
    /// The repo root, from this file's path (Tests/NBEProtocolTests/...).
    private var repo: URL {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    }

    private func hex(_ name: String, in source: String) -> Int? {
        guard let r = source.range(of: "\(name): 0x"), let end = source[r.upperBound...].firstIndex(where: { !$0.isHexDigit }) else { return nil }
        return Int(source[r.upperBound..<end], radix: 16)
    }

    private func value(_ c: BoardRGB) -> Int { c.r << 16 | c.g << 8 | c.b }

    /// The fills are the deck's own key colours, read from the deck's code:
    /// the board and the deck cannot drift apart unnoticed.
    func testTheFillsAreTheDecksColours() throws {
        let layout = try String(contentsOf: repo.appendingPathComponent("packages/control-plane/src/companion-layout.ts"), encoding: .utf8)
        XCTAssertEqual(value(BoardPalette.fill(.onAir)), try XCTUnwrap(hex("guarded", in: layout)), "stops red")
        XCTAssertEqual(value(BoardPalette.fill(.next)), try XCTUnwrap(hex("take", in: layout)), "TAKE green")
        XCTAssertEqual(value(BoardPalette.fill(.fallback)), try XCTUnwrap(hex("fallback", in: layout)), "FALLBACK blue")
        XCTAssertEqual(value(BoardPalette.fill(.neutral)), try XCTUnwrap(hex("normal", in: layout)), "the rest grey")
        let armed = try String(contentsOf: repo.appendingPathComponent("packages/control-plane/src/armed-png.ts"), encoding: .utf8)
        XCTAssertTrue(armed.contains("ARMED_RGB: readonly [number, number, number] = [0xff, 0xb0, 0x00]"))
        XCTAssertEqual(value(BoardPalette.fill(.armed)), 0xFFB000, "CONFIRM amber")
    }

    /// Green means "ready to go" and nothing else (board v2's table: the
    /// Preview, NEXT, and a source or output that could go on air, READY;
    /// the deck's TAKE): no other role's ink is green-led.
    func testOnlyReadyToGoIsGreen() {
        for role in BoardRole.allCases {
            let c = BoardPalette.ink(role)
            let greenLed = c.g > c.r + 40 && c.g > c.b + 40
            XCTAssertEqual(greenLed, role == .next || role == .ready, "\(role): \(c)")
        }
        XCTAssertNotEqual(BoardPalette.ink(.onAir), BoardPalette.ink(.next))
        XCTAssertNotEqual(BoardPalette.ink(.fallback), BoardPalette.ink(.onAir))
    }

    func testTheRundownRowsMeaning() {
        XCTAssertEqual(RundownRole.of(state: "LIVE", onView: true, onPreview: false).role, .onAir)
        XCTAssertEqual(RundownRole.of(state: "LIVE", onView: true, onPreview: false).word, "ON AIR")
        XCTAssertEqual(RundownRole.of(state: "PLAYING", onView: false, onPreview: false).role, .onAir)
        let under = RundownRole.of(state: "LIVE", onView: true, onPreview: false, fallback: true)
        XCTAssertEqual(under.role, .fallback)
        XCTAssertEqual(under.word, "UNDER SLATE")
        XCTAssertEqual(RundownRole.of(state: "ARMED", onView: false, onPreview: true).word, "NEXT")
        XCTAssertEqual(RundownRole.of(state: "READY", onView: false, onPreview: true).role, .next, "the Preview is next whatever its state")
        XCTAssertEqual(RundownRole.of(state: "DONE", onView: false, onPreview: false).role, .done)
        XCTAssertEqual(RundownRole.of(state: "READY", onView: false, onPreview: false).role, .neutral)
        XCTAssertEqual(RundownRole.of(state: "MISSING", onView: true, onPreview: false).role, .fault, "a fault shows even on air")
    }

    func testTheOutputsMeaning() {
        XCTAssertEqual(OutputRole.of("recording").role, .onAir)
        XCTAssertEqual(OutputRole.of("live").role, .onAir)
        XCTAssertEqual(OutputRole.of("failed").role, .fault)
        XCTAssertEqual(OutputRole.of("reconnecting").role, .warning)
        XCTAssertEqual(OutputRole.of("starting").role, .neutral)
        XCTAssertEqual(OutputRole.of("idle").word, "OFF")
        XCTAssertEqual(OutputRole.of(nil).role, .done)
    }

    func testTheClocks() {
        XCTAssertEqual(BoardTime.clock(0), "0:00")
        XCTAssertEqual(BoardTime.clock(65), "1:05")
        XCTAssertEqual(BoardTime.clock(3725), "1:02:05")
        XCTAssertEqual(BoardTime.timecode(frame: 54000, rate: 30), "00:30:00:00")
        XCTAssertEqual(BoardTime.timecode(frame: 31, rate: 30), "00:00:01:01")
        XCTAssertEqual(BoardTime.timecode(frame: nil, rate: 30), "--:--:--:--")
        // On air 360 frames (12 s), untimed: how long.
        XCTAssertEqual(BoardTime.onAir(masterFrame: 54000, startFrame: 53640, durationFrames: nil, rate: 30), "0:12")
        // A 10 s clip 6 s in: 4 s left; past its end: 0:00 left.
        XCTAssertEqual(BoardTime.onAir(masterFrame: 1180, startFrame: 1000, durationFrames: 300, rate: 30), "0:04 left")
        XCTAssertEqual(BoardTime.onAir(masterFrame: 1400, startFrame: 1000, durationFrames: 300, rate: 30), "0:00 left")
        XCTAssertNil(BoardTime.onAir(masterFrame: 10, startFrame: 20, durationFrames: nil, rate: 30), "a start after now is no clock")
        XCTAssertNil(BoardTime.onAir(masterFrame: 10, startFrame: nil, durationFrames: nil, rate: 30))
        // v0.4.46 row 21: a live item planned at 30 s counts down to it,
        // then up past it; a clip's own length wins over a plan.
        XCTAssertEqual(BoardTime.onAir(masterFrame: 1600, startFrame: 1000, durationFrames: nil, plannedFrames: 900, rate: 30), "0:10 left")
        XCTAssertEqual(BoardTime.onAir(masterFrame: 1900, startFrame: 1000, durationFrames: nil, plannedFrames: 900, rate: 30), "+0:00 over")
        XCTAssertEqual(BoardTime.onAir(masterFrame: 2260, startFrame: 1000, durationFrames: nil, plannedFrames: 900, rate: 30), "+0:12 over")
        XCTAssertEqual(BoardTime.onAir(masterFrame: 1180, startFrame: 1000, durationFrames: 300, plannedFrames: 900, rate: 30), "0:04 left")
    }

    /// The fixture's rundown at 30 fps: A1 a played 5 s clip, A2 planned
    /// 20 s, B2 on air since 53640 and planned 30 s, B3 planned 60 s, C1 a
    /// 10 s clip, C2 a missing clip.
    private func laneItems(b3Planned: Int? = 1800) -> [ShowStateView.Item] {
        [
            .init(id: "A1", kind: "clip", durationFrames: 150, state: "DONE"),
            .init(id: "A2", state: "READY", plannedFrames: 600),
            .init(id: "B2", state: "LIVE", plannedFrames: 900),
            .init(id: "B3", state: "ARMED", plannedFrames: b3Planned),
            .init(id: "C1", kind: "clip", durationFrames: 300, state: "READY"),
            .init(id: "C2", kind: "clip", durationFrames: 90, state: "MISSING"),
        ]
    }

    private func lane(_ items: [ShowStateView.Item], view: String? = "B2", master: Int? = 54000, length: Int?,
                      running: Bool = true) -> TimingLane {
        TimingLane.of(items: items, viewItem: view, viewStartFrame: view == nil ? nil : 53640, masterFrame: master,
                      lengthFrames: length, running: running, rate: 30)
    }

    /// v0.4.46 row 21 (sheet 4 C3, sheet 3 A6): what is to come is what the
    /// scene on air has left plus every planned scene after it that can
    /// still play; against the length it runs long or short; the end counts
    /// down, warns in its last minute, and counts up past it.
    func testTheTimingLaneCountsBackFromTheShowsLength() {
        // B2 has 18 s left (540), then B3 1800 and C1 300; A2 is behind the
        // View and C2 is missing, so neither counts: 2640 frames, 1:28.
        // On air 54000 (30:00) + 2640 against 63000 (35:00): 212 s short.
        var l = lane(laneItems(), length: 63000)
        XCTAssertEqual(l.onAir, .init(label: "ON AIR", value: "30:00", role: .onAir))
        XCTAssertEqual(l.toGo, .init(label: "TO GO", value: "1:28", role: .neutral))
        XCTAssertEqual(l.runs, .init(label: "RUNS", value: "3:32 SHORT", role: .neutral))
        XCTAssertEqual(l.end, .init(label: "OFF AIR IN", value: "5:00", role: .neutral))
        XCTAssertEqual(l.untimed, 0)

        // Against 55000: 1640 frames long, 55 s (rounded up); 1000 frames
        // (34 s) to the end is in its last minute.
        l = lane(laneItems(), length: 55000)
        XCTAssertEqual(l.runs, .init(label: "RUNS", value: "0:55 LONG", role: .warning))
        XCTAssertEqual(l.end, .init(label: "OFF AIR IN", value: "0:34", role: .warning))

        // Within a second of the length is on time.
        l = lane(laneItems(), length: 56640 + 29)
        XCTAssertEqual(l.runs, .init(label: "RUNS", value: "ON TIME", role: .ready))

        // Past the end it counts up: 4000 frames, 2:13.
        l = lane(laneItems(), length: 50000)
        XCTAssertEqual(l.end, .init(label: "PAST THE END", value: "+2:13", role: .fault))

        // A scene with no plan is not guessed: the lane says how many.
        l = lane(laneItems(b3Planned: nil), length: 63000)
        XCTAssertEqual(l.toGo, .init(label: "TO GO (1 UNTIMED)", value: "0:28", role: .neutral))
        XCTAssertEqual(l.untimed, 1)

        // Before the start: everything that can play is to come, the end is
        // the length, and the clock is not on air.
        l = lane(laneItems(), view: nil, master: 0, length: 63000, running: false)
        XCTAssertEqual(l.onAir, .init(label: "ON AIR", value: "0:00", role: .neutral))
        XCTAssertEqual(l.toGo.value, "2:00", "A2 600 + B2 900 + B3 1800 + C1 300; A1 played, C2 missing")
        XCTAssertEqual(l.runs, .init(label: "RUNS", value: "33:00 SHORT", role: .neutral))
        XCTAssertEqual(l.end, .init(label: "LENGTH", value: "35:00", role: .neutral))

        // Without a length there is nothing to run against.
        l = lane(laneItems(), length: nil)
        XCTAssertNil(l.runs)
        XCTAssertNil(l.end)
        XCTAssertEqual(l.toGo.value, "1:28")
    }

    private func alert(_ id: String, _ severity: String) -> String {
        #"{"id":"\#(id)","severity":"\#(severity)","reason":"r \#(id)","since":1,"auditEvent":null}"#
    }

    func testWhatBreaksThroughAndInWhatOrder() throws {
        var t = try JSONDecoder().decode(
            Telemetry.self,
            from: Data(#"{"alerts":[\#(alert("record.lowSpace", "warning")),\#(alert("item.failed", "critical"))]}"#.utf8))
        let s = StatusSnapshot()
        XCTAssertEqual(BoardBanners.of(status: s, telemetry: t).map(\.role), [.fault, .warning], "critical first")
        XCTAssertEqual(BoardBanners.of(status: s, telemetry: t, fallback: true).map(\.id), ["fallback", "item.failed", "record.lowSpace"])
        // A lost device with no show loaded (no audio.device alert): still a bar.
        t.audioDevice = try XCTUnwrap(Fixture.lostDevice)
        XCTAssertEqual(BoardBanners.of(status: s, telemetry: t).first?.id, "audio.device")
        XCTAssertEqual(BoardBanners.of(status: s, telemetry: t).first?.role, .fault)
        // With the lane's own audio.device alert: one bar, not two.
        t.alerts?.append(try JSONDecoder().decode(Alert.self, from: Data(alert("audio.device", "critical").utf8)))
        XCTAssertEqual(BoardBanners.of(status: s, telemetry: t).filter { $0.id == "audio.device" }.count, 1)
        XCTAssertEqual(BoardBanners.of(status: StatusSnapshot(), telemetry: Telemetry()), [], "quiet: nothing breaks through")
    }

    /// The View leads and everything fits, at the laptop's size, the
    /// minimum, and a 1080p external display.
    func testTheLayoutPutsTheViewFirstAndFits() {
        for (w, h) in [(1440.0, 900.0), (1100.0, 720.0), (1920.0, 1080.0)] {
            let l = BoardLayout.compute(width: w, height: h)
            let available = h - BoardLayout.header - 2 * BoardLayout.margin
            XCTAssertLessThanOrEqual(l.picturesHeight, available + 0.5, "\(w)x\(h): the pictures fit the height")
            XCTAssertEqual(l.previewWidth, (l.viewWidth * BoardLayout.previewShare).rounded(.down), "\(w)x\(h)")
            XCTAssertGreaterThan(l.viewWidth, l.previewWidth, "the View leads")
            XCTAssertLessThanOrEqual(l.viewWidth, (w - 2 * BoardLayout.margin) * BoardLayout.pictureShareMax + 0.5)
            XCTAssertGreaterThan(l.railWidth, 300, "\(w)x\(h): room for the rundown")
        }
        let laptop = BoardLayout.compute(width: 1440, height: 900)
        // Board v2's status banner takes 104 pt (was 56): the View gives up a
        // little width for the at-a-glance row (692 at 1440x900).
        XCTAssertGreaterThanOrEqual(laptop.viewWidth, 680, "a large program picture on the laptop")
        XCTAssertEqual(laptop.railColumns, 2)
        XCTAssertEqual(BoardLayout.compute(width: 1100, height: 720).railColumns, 1)
        // Equal Preview: both pictures the same, still fitting.
        let equal = BoardLayout.compute(width: 1440, height: 900, previewEqual: true)
        XCTAssertEqual(equal.previewWidth, equal.viewWidth)
        XCTAssertLessThanOrEqual(equal.picturesHeight, 900 - BoardLayout.header - 2 * BoardLayout.margin + 0.5)
        // Alert bars take height from the pictures, never overflow.
        let alerting = BoardLayout.compute(width: 1440, height: 900, bannerHeight: 112)
        XCTAssertLessThan(alerting.viewWidth, laptop.viewWidth)
        XCTAssertLessThanOrEqual(alerting.picturesHeight, 900 - BoardLayout.header - 112 - 2 * BoardLayout.margin + 0.5)
    }

    func testTheMetersColour() {
        XCTAssertEqual(MeterRole.of(-12.3), .neutral, "a working level is not a warning")
        XCTAssertEqual(MeterRole.of(-5), .warning)
        XCTAssertEqual(MeterRole.of(-0.5), .fault)
        XCTAssertEqual(MeterRole.of(nil), .done)
        XCTAssertEqual(MeterRole.of(-120), .done)
        XCTAssertEqual(MeterRole.fraction(0), 1)
        XCTAssertEqual(MeterRole.fraction(-90), 0)
        XCTAssertEqual(MeterRole.fraction(-30), 0.5, accuracy: 1e-9)
    }
}
