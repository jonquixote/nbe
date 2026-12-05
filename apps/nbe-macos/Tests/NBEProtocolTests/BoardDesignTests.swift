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
