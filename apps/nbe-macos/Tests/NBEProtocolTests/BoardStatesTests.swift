import AppKit
import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// The state table, its color-blind check, and what the signals say.
final class BoardStatesTests: XCTestCase {
    /// Every state has a second cue that is not color, and no two states
    /// share both their cue and their word: the board reads in grayscale.
    func testEveryStateHasItsOwnSecondCue() {
        let pairs = BoardRole.allCases.map { "\(BoardStateTable.cue($0))/\(BoardStateTable.word($0))" }
        XCTAssertEqual(Set(pairs).count, BoardRole.allCases.count, pairs.description)
        // The resolutions the operator asked for: muted is never red; preparing
        // has no color of its own; amber means armed only.
        XCTAssertEqual(BoardStateTable.cue(.muted), .slash)
        XCTAssertNotEqual(BoardPalette.ink(.muted), BoardPalette.ink(.onAir))
        XCTAssertEqual(BoardPalette.fill(.preparing), BoardPalette.fill(.neutral))
        XCTAssertEqual(BoardStateTable.cue(.preparing), .spinner)
        for role in BoardRole.allCases where role != .armed {
            XCTAssertNotEqual(BoardPalette.ink(role), BoardPalette.ink(.armed), "\(role) must not be amber")
        }
        XCTAssertEqual(BoardStateTable.cue(.onAir), .filled)
        XCTAssertEqual(BoardStateTable.cue(.fault), .octagon, "a fault is told from on air by its outline and icon")
    }

    /// Legible on the board's background: every ink at WCAG AA for text
    /// (4.5:1), the dimmed "done" and "muted" at the large-text 3:1.
    func testTheInksAreLegibleOnTheBackground() {
        for role in BoardRole.allCases {
            let ratio = BoardVision.contrast(BoardPalette.ink(role), BoardPalette.background)
            let floor = role == .done || role == .muted ? 3.0 : 4.5
            XCTAssertGreaterThanOrEqual(ratio, floor, "\(role): \(String(format: "%.2f", ratio)):1")
        }
    }

    /// The color-blind check (Machado 2009, full severity). For the pairs the
    /// board puts side by side, either the simulated lightness differs by 15 %
    /// or the second cues differ. The deck's own red and green fills fail on
    /// color alone for a deuteranope (0.092 against 0.091 luminance): the
    /// board's inks are told apart by lightness, and the words always carry it.
    func testTheColorBlindCheck() {
        let pairs: [(BoardRole, BoardRole)] = [
            (.onAir, .next), (.onAir, .ready), (.armed, .warning), (.fault, .warning),
            (.fallback, .neutral), (.ready, .neutral), (.muted, .neutral), (.onAir, .fault),
        ]
        for d in BoardVision.Deficiency.allCases {
            for (a, b) in pairs {
                let (la, lb) = (BoardVision.simulatedLuminance(BoardPalette.ink(a), d), BoardVision.simulatedLuminance(BoardPalette.ink(b), d))
                let byLightness = abs(la - lb) / max(la, lb) >= 0.15
                let byCue = BoardStateTable.cue(a) != BoardStateTable.cue(b) || BoardStateTable.word(a) != BoardStateTable.word(b)
                XCTAssertTrue(byLightness || byCue, "\(d): \(a) vs \(b)")
            }
            // On air against ready/next: the inks differ in lightness for every
            // deficiency, so the tally reads even without its word.
            let red = BoardVision.simulatedLuminance(BoardPalette.ink(.onAir), d)
            let green = BoardVision.simulatedLuminance(BoardPalette.ink(.ready), d)
            XCTAssertGreaterThanOrEqual(abs(red - green) / max(red, green), 0.15, "\(d): red vs green inks")
        }
        let fillRed = BoardVision.luminance(BoardPalette.fill(.onAir))
        let fillGreen = BoardVision.luminance(BoardPalette.fill(.next))
        XCTAssertLessThan(abs(fillRed - fillGreen), 0.01, "the deck's fills are one lightness: the words are needed")
    }

    func testTheShowStatus() {
        XCTAssertEqual(ShowStatus.of("RUNNING").role, .onAir)
        XCTAssertEqual(ShowStatus.of("READY").role, .ready)
        XCTAssertEqual(ShowStatus.of("LOADING").role, .preparing)
        XCTAssertEqual(ShowStatus.of("ERROR").role, .fault)
        XCTAssertEqual(ShowStatus.of(nil).word, "—")
        XCTAssertEqual(ShowStatus.of("UNLOADED").word, "NO SHOW")
    }

    /// v0.4.46 row 27: one key, always what can be done next. A board that has
    /// not heard how the show is does not offer to open one over it.
    func testTheShowsNextStep() {
        XCTAssertEqual(ShowStep.of("UNLOADED"), .open)
        XCTAssertEqual(ShowStep.of("LOADED"), .start)
        XCTAssertEqual(ShowStep.of("STOPPED"), .start)
        XCTAssertEqual(ShowStep.of("RUNNING"), .stop)
        XCTAssertEqual(ShowStep.of(nil), .start)
        XCTAssertEqual(ShowStep.of("LOADING"), .start)
        XCTAssertEqual(["LOADING", "LOADED", "STOPPED", "RUNNING", nil].map(ShowStep.isWaiting), [true, false, false, false, false])
        XCTAssertEqual([ShowStep.open, .start, .stop].map(\.title), ["OPEN SHOW", "START SHOW", "STOP SHOW"])
    }

    func testTheRoomToRecordIsSaidOnlyWhenLow() throws {
        func low(_ json: String) throws -> (role: BoardRole, words: String)? { BoardSignals.lowDisk(try telemetry(json)) }
        XCTAssertEqual(try low(#"{"recordSpaceMib":800,"recordMinutesLeft":9}"#)?.role, .warning, "under 1 GiB")
        XCTAssertEqual(try low(#"{"recordSpaceMib":800,"recordMinutesLeft":9}"#)?.words, "800 MiB free, about 9 min")
        XCTAssertEqual(try low(#"{"recordSpaceMib":200}"#)?.role, .fault, "under 256 MiB")
        XCTAssertNil(try low(#"{"recordSpaceMib":1024}"#))
        XCTAssertNil(try low(#"{"recordSpaceMib":0}"#), "0 is unmeasured, not full")
        XCTAssertNil(try low("{}"))
    }

    private func telemetry(_ json: String) throws -> Telemetry {
        try JSONDecoder().decode(Telemetry.self, from: Data(json.utf8))
    }

    func testAnOutputsState() {
        XCTAssertEqual(BoardSignals.output("recording", showState: "RUNNING", engineConnected: true).0, .onAir)
        XCTAssertEqual(BoardSignals.output("recording", showState: "RUNNING", engineConnected: true).1, "RECORDING")
        XCTAssertEqual(BoardSignals.output("starting", showState: "RUNNING", engineConnected: true).0, .preparing)
        XCTAssertEqual(BoardSignals.output("failed", showState: "RUNNING", engineConnected: true).0, .fault)
        XCTAssertEqual(BoardSignals.output("reconnecting", showState: "RUNNING", engineConnected: true).0, .warning)
        // Idle with a show loaded: "configured", gray and lit, never green
        // READY until the encoder probe proves it can start (2026-12-05).
        XCTAssertEqual(BoardSignals.output("idle", showState: "READY", engineConnected: true).0, .neutral)
        XCTAssertEqual(BoardSignals.output("idle", showState: "READY", engineConnected: true).1, BoardSignals.configured)
        XCTAssertEqual(BoardSignals.output("idle", showState: "UNLOADED", engineConnected: true).0, .neutral)
        XCTAssertEqual(BoardSignals.output("idle", showState: "READY", engineConnected: false).0, .neutral, "no engine: not ready")
    }

    /// The ticker: the clock runs between ticks while RUNNING, at most 2 s on.
    func testTheClockTicksBetweenTicks() {
        let at = Date(timeIntervalSince1970: 1000)
        XCTAssertEqual(BoardTime.liveFrame(frame: 300, receivedAt: at, now: at.addingTimeInterval(0.5), rate: 30, running: true), 315)
        XCTAssertEqual(BoardTime.liveFrame(frame: 300, receivedAt: at, now: at.addingTimeInterval(9), rate: 30, running: true), 360, "held at 2 s")
        XCTAssertEqual(BoardTime.liveFrame(frame: 300, receivedAt: at, now: at.addingTimeInterval(0.5), rate: 30, running: false), 300, "stopped: no tick")
        XCTAssertNil(BoardTime.liveFrame(frame: nil, receivedAt: at, now: at, rate: 30, running: true))
    }

    /// v0.4.37: the board's loudness meter. Near the target: ready, the
    /// distance in LU; past the alerts' lines (more than 3 over, more than 6
    /// under): amber at once; silence and no reading: dim; no target: the
    /// reading alone. The bar spans −60…0 LUFS with the target marked.
    func testTheLoudnessMeter() throws {
        let al = #""audioAutoLevel":{"enabled":false,"source":"default","targetLufs":-16,"gainDb":0,"profile":"streaming-16","targetSource":"default"}"#
        func meter(_ st: Double, target: Bool = true) throws -> LoudnessMeter {
            try LoudnessMeter(telemetry("{" + (target ? al + "," : "") + #""programShortTermLufs":\#(st),"programMomentaryLufs":-17.5,"programIntegratedLufs":-1,"programTruePeakDbtp":-3.1}"#))
        }
        let near = try meter(-18.2)
        XCTAssertEqual(near.caption, "-2 LU")
        XCTAssertEqual(near.role, .ready)
        XCTAssertTrue(near.lit)
        XCTAssertEqual(near.level!, (60 - 18.2) / 60, accuracy: 1e-9)
        XCTAssertEqual(near.mark!, 44.0 / 60, accuracy: 1e-9)
        XCTAssertTrue(near.value.contains("momentary -17.5 LUFS"))
        XCTAssertTrue(near.value.contains("true peak -3.1 dBTP"))
        XCTAssertFalse(near.value.contains("integrated"), "no integrated reading yet (-1): not shown")
        XCTAssertEqual(try meter(-13.0).role, .ready, "3 over is not more than 3")
        XCTAssertEqual(try meter(-12.9).role, .warning)
        XCTAssertEqual(try meter(-22.0).role, .ready, "6 under is not more than 6")
        XCTAssertEqual(try meter(-22.1).role, .warning)
        let silent = try meter(-90)
        XCTAssertEqual([silent.caption, String(silent.lit)], ["SILENT", "false"])
        XCTAssertEqual(silent.role, .neutral)
        // v0.4.39: the engine's meter reports silence as exactly −70.
        XCTAssertEqual(try meter(-70).caption, "SILENT")
        XCTAssertEqual(try meter(-69.9).caption, "-54 LU")
        // v0.4.39: the target in force leads the value, the default labelled.
        XCTAssertEqual(near.targetLine, "target -16 LUFS (streaming-16, default, not measured)")
        XCTAssertTrue(near.value.hasPrefix("target -16 LUFS (streaming-16, default, not measured) · short-term -18.2 LUFS"))
        let none = try meter(-1)
        XCTAssertEqual([none.caption, String(none.lit)], ["—", "false"])
        XCTAssertNil(none.level)
        let noTarget = try meter(-20, target: false)
        XCTAssertEqual(noTarget.caption, "-20 LUFS")
        XCTAssertEqual(noTarget.role, .neutral)
        XCTAssertNil(noTarget.mark)
        XCTAssertNil(noTarget.targetLine)
        // v0.4.39: a profile, an override, and an older engine's line.
        func line(_ json: String) throws -> String? {
            LoudnessMeter.targetLine(try telemetry(#"{"audioAutoLevel":"# + json + "}").audioAutoLevel)
        }
        XCTAssertEqual(try line(#"{"enabled":true,"source":"show","targetLufs":-23,"gainDb":0,"profile":"broadcast-23","targetSource":"profile"}"#),
                       "target -23 LUFS (broadcast-23, profile)")
        XCTAssertEqual(try line(#"{"enabled":true,"source":"show","targetLufs":-18.5,"gainDb":0,"profile":null,"targetSource":"override"}"#),
                       "target -18.5 LUFS (override)")
        XCTAssertNil(try line(#"{"enabled":false,"source":"default","targetLufs":-16,"gainDb":0}"#), "an older engine: no source, no line")
        XCTAssertNil(try line(#"{"enabled":false,"source":"none","targetLufs":-16,"gainDb":0,"profile":null,"targetSource":"none"}"#))
    }

    /// v0.4.35: the spectrum decodes when present and is nil while the
    /// analyzer is off; the board's bands are the engine's 30.
    func testTheSpectrumLine() throws {
        XCTAssertEqual(SpectrumBands.centresHz.count, 30)
        XCTAssertEqual(SpectrumBands.centresHz.first, 25)
        XCTAssertEqual(SpectrumBands.centresHz[16], 1000)
        XCTAssertEqual(SpectrumBands.centresHz.last, 20000)
        let on = try telemetry(#"{"masterSpectrumDb":[-120,-60,-12]}"#)
        XCTAssertEqual(on.masterSpectrumDb, [-120, -60, -12])
        XCTAssertNil(try telemetry("{}").masterSpectrumDb)
    }
}
