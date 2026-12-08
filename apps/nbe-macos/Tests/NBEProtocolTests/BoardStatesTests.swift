import AppKit
import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// Board v2's state table, its color-blind check, and the status banner.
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
    }

    private func telemetry(_ json: String) throws -> Telemetry {
        try JSONDecoder().decode(Telemetry.self, from: Data(json.utf8))
    }

    private func tile(_ kind: BannerTileKind, _ t: Telemetry, show: String = "RUNNING") -> [BannerTile] {
        var s = StatusSnapshot()
        s.showState = show
        return BannerTiles.compute([kind], status: s, telemetry: t)
    }

    func testTheOutputTiles() throws {
        XCTAssertEqual(BannerTiles.output("recording", showState: "RUNNING", engineConnected: true).0, .onAir)
        XCTAssertEqual(BannerTiles.output("recording", showState: "RUNNING", engineConnected: true).1, "RECORDING")
        XCTAssertEqual(BannerTiles.output("starting", showState: "RUNNING", engineConnected: true).0, .preparing)
        XCTAssertEqual(BannerTiles.output("failed", showState: "RUNNING", engineConnected: true).0, .fault)
        XCTAssertEqual(BannerTiles.output("reconnecting", showState: "RUNNING", engineConnected: true).0, .warning)
        // Idle with a show loaded: "configured", gray and lit, never green
        // READY until the encoder probe proves it can start (2026-12-05).
        XCTAssertEqual(BannerTiles.output("idle", showState: "READY", engineConnected: true).0, .neutral)
        XCTAssertEqual(BannerTiles.output("idle", showState: "READY", engineConnected: true).1, BannerTiles.configured)
        let idle = try telemetry(#"{"recordState":"idle","streamState":"idle","engineConnected":true,"showState":"READY"}"#)
        XCTAssertEqual(tile(.rec, idle).first?.lit, true, "configured is lit")
        XCTAssertEqual(tile(.rec, Telemetry(), show: "UNLOADED").first?.lit, false, "no show: off, dim")
        XCTAssertNotEqual(tile(.rec, idle).first?.role, .ready)
        XCTAssertEqual(BannerTiles.output("idle", showState: "UNLOADED", engineConnected: true).0, .neutral)
        XCTAssertEqual(BannerTiles.output("idle", showState: "READY", engineConnected: false).0, .neutral, "no engine: not ready")
        let t = try telemetry(#"{"recordState":"recording","streamState":"starting","engineConnected":true}"#)
        XCTAssertEqual(tile(.rec, t).first?.role, .onAir)
        XCTAssertEqual(tile(.stream, t).first?.role, .preparing)
    }

    func testTheLiveInputTiles() throws {
        let t = try telemetry(#"""
        {"liveInputs":[{"source":"camera:main","ageMs":20,"mic":false},{"source":"guest:g1","ageMs":40,"mic":true},
                       {"source":"guest:g2","ageMs":3200,"mic":true}]}
        """#)
        let guests = tile(.guests, t)
        XCTAssertEqual(guests.map(\.label), ["GUEST G1", "GUEST G2"])
        XCTAssertEqual(guests.map(\.role), [.ready, .warning])
        XCTAssertEqual(guests[1].value, "stale 3 s")
        let cams = tile(.cameras, t)
        XCTAssertEqual(cams.map(\.label), ["MAIN"])
        XCTAssertEqual(cams.first?.role, .ready)
        XCTAssertEqual(tile(.guests, Telemetry()).first?.value, "none")
    }

    func testTheAudioDiskAndNetworkTiles() throws {
        let t = try telemetry(#"""
        {"busPeakDbfs":{"mic":-18,"clip":-120,"sfx":-24},
         "soundboardVoices":[{"playbackId":1,"assetId":"whoosh","elapsedMs":100,"durationMs":1000}],
         "recordSpaceMib":800,"recordMinutesLeft":9,"streamTransportState":"reconnecting"}
        """#)
        XCTAssertEqual(tile(.hostMic, t).first?.role, .onAir, "audible on the program")
        XCTAssertEqual(tile(.clip, t).first?.role, .neutral, "silent")
        XCTAssertEqual(tile(.sfx, t).first?.value, "whoosh")
        XCTAssertEqual(tile(.sfx, t).first?.role, .onAir)
        XCTAssertEqual(tile(.disk, t).first?.role, .warning, "under 1 GiB")
        // Fine disk and network are not on the banner: a quiet icon is clutter.
        var fine = t
        fine.recordSpaceMib = 500_000
        fine.streamTransportState = "live"
        XCTAssertTrue(tile(.disk, fine).isEmpty)
        XCTAssertTrue(tile(.network, fine).isEmpty)
        XCTAssertEqual(tile(.network, t).first?.role, .warning)
        var low = t
        low.recordSpaceMib = 200
        XCTAssertEqual(tile(.disk, low).first?.role, .fault, "under 256 MiB")
    }

    /// The presets: every one starts with the outputs; rehearsal has them all.
    func testThePresets() {
        XCTAssertEqual(BannerPreset.rehearsal.kinds, BannerTileKind.allCases)
        for p in BannerPreset.allCases { XCTAssertEqual(Array(p.kinds.prefix(2)), [.rec, .stream], p.rawValue) }
        XCTAssertLessThan(BannerPreset.minimal.kinds.count, BannerPreset.show.kinds.count)
    }

    /// The whole row shows at once: items narrow to fit, within bounds.
    func testTheTilesFitTheBanner() {
        XCTAssertEqual(BannerTiles.tileWidth(available: 600, count: 11), BannerTiles.minWidth)
        XCTAssertEqual(BannerTiles.tileWidth(available: 2000, count: 4), BannerTiles.maxWidth)
        let w = BannerTiles.tileWidth(available: 900, count: 11)
        XCTAssertLessThanOrEqual(w * 11 + BannerTiles.gap * 10, 900)
    }

    /// The icon carries the second cue: filled on air, slashed muted, the
    /// outline otherwise; every symbol, in every form, exists.
    func testTheGlyphs() {
        let on = BannerTile(id: "m", kind: .hostMic, symbol: "mic", label: "HOST", value: "", role: .onAir)
        XCTAssertEqual(BannerTiles.glyph(on), "mic.fill")
        let muted = BannerTile(id: "m", kind: .hostMic, symbol: "mic", label: "HOST", value: "", role: .muted)
        XCTAssertEqual(BannerTiles.glyph(muted), "mic.slash")
        let ready = BannerTile(id: "c", kind: .cameras, symbol: "video", label: "MAIN", value: "", role: .ready)
        XCTAssertEqual(BannerTiles.glyph(ready), "video")
        for (outline, filled) in BannerTiles.filled {
            for s in [outline, filled, mutedSymbol(outline)] {
                XCTAssertNotNil(NSImage(systemSymbolName: s, accessibilityDescription: nil), s)
            }
        }
    }

    /// The ticker: the clock runs between ticks while RUNNING, at most 2 s on.
    func testTheClockTicksBetweenTicks() {
        let at = Date(timeIntervalSince1970: 1000)
        XCTAssertEqual(BoardTime.liveFrame(frame: 300, receivedAt: at, now: at.addingTimeInterval(0.5), rate: 30, running: true), 315)
        XCTAssertEqual(BoardTime.liveFrame(frame: 300, receivedAt: at, now: at.addingTimeInterval(9), rate: 30, running: true), 360, "held at 2 s")
        XCTAssertEqual(BoardTime.liveFrame(frame: 300, receivedAt: at, now: at.addingTimeInterval(0.5), rate: 30, running: false), 300, "stopped: no tick")
        XCTAssertNil(BoardTime.liveFrame(frame: nil, receivedAt: at, now: at, rate: 30, running: true))
    }

    /// v0.4.34: the board draws the engine's curve (`gain_reduction_db`'s five
    /// points at gentle, from `compressor.rs`'s `the_static_curve`), and its
    /// preset menu is the catalog's enum for `audio.compressor.set`.
    func testTheCompressorCurveAndPresetsMatchTheEngine() throws {
        let gr = { (x: Double) in CompressorCurve.reductionDb(level: x, thresholdDbfs: -20, ratio: 2, kneeDb: 6) }
        XCTAssertEqual(gr(-30), 0)
        XCTAssertEqual(gr(-23), 0)
        XCTAssertEqual(gr(-20), 0.375, accuracy: 1e-12)
        XCTAssertEqual(gr(-17), 1.5, accuracy: 1e-12)
        XCTAssertEqual(gr(-10), 5, accuracy: 1e-12)
        XCTAssertEqual(CompressorCurve.output(level: -10, thresholdDbfs: -20, ratio: 2, kneeDb: 6), -15, accuracy: 1e-12)

        let desc = try XCTUnwrap(CommandCatalog.bundled()["audio.compressor.set"])
        guard case .object(let keys, _) = desc.payload, case .string(let names?, _) = keys["preset"]?.value else {
            return XCTFail("audio.compressor.set has no preset enum")
        }
        XCTAssertEqual(Set(names), Set(ShellCommand.compressorPresets))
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
        XCTAssertTrue(BannerPreset.show.kinds.contains(.loudness))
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

    /// The master dynamics indicator (v0.4.32): decoded from the engine's
    /// lines; the show's defaults (gentle on, auto-level off) read COMP and
    /// ready; the operator's bypass reads BYPASS, amber; nothing loaded, dim.
    func testTheDynamicsTile() throws {
        let t = try telemetry(#"""
        {"audioCompressor":{"preset":"gentle","source":"default","thresholdDbfs":-20,"ratio":2,"kneeDb":6,"attackMs":10,"releaseMs":200,"bypassed":false},
         "masterCompressorGrDb":2.25,
         "audioAutoLevel":{"enabled":false,"source":"default","targetLufs":-16,"gainDb":0,"profile":"streaming-16","targetSource":"default"}}
        """#)
        let d = try XCTUnwrap(tile(.dynamics, t).first)
        XCTAssertEqual(d.value, "compressor gentle −2.2 dB · auto-level off")
        XCTAssertEqual(d.caption, "COMP")
        XCTAssertEqual(d.role, .ready)

        var bypassed = t
        bypassed.audioCompressor?.bypassed = true
        let b = try XCTUnwrap(tile(.dynamics, bypassed).first)
        XCTAssertEqual(b.caption, "BYPASS")
        XCTAssertEqual(b.role, .warning, "a deliberate departure: amber until restored")
        XCTAssertEqual(b.value, "compressor BYPASSED (gentle) · auto-level off")

        var levelled = t
        levelled.audioAutoLevel = AutoLevelLine(enabled: true, source: "operator", targetLufs: -16, gainDb: 3.5,
                                                profile: "streaming-16", targetSource: "default")
        XCTAssertEqual(tile(.dynamics, levelled).first?.caption, "COMP+LVL")
        XCTAssertEqual(tile(.dynamics, levelled).first?.value, "compressor gentle −2.2 dB · auto-level +3.5 dB")

        var dry = t
        dry.audioCompressor = CompressorLine(preset: "off", source: "show")
        XCTAssertEqual(tile(.dynamics, dry).first?.caption, "DRY")
        XCTAssertEqual(tile(.dynamics, dry).first?.role, .neutral)

        // An older engine omits `bypassed`: not bypassed.
        let old = try telemetry(#"{"audioCompressor":{"preset":"medium","source":"show","thresholdDbfs":-24,"ratio":3,"kneeDb":6,"attackMs":8,"releaseMs":150}}"#)
        XCTAssertEqual(tile(.dynamics, old).first?.caption, "COMP")

        let none = try telemetry(#"{"audioCompressor":{"preset":"off","source":"none","thresholdDbfs":0,"ratio":1,"kneeDb":0,"attackMs":5,"releaseMs":100}}"#)
        XCTAssertEqual(tile(.dynamics, none).first?.value, "—")
        XCTAssertFalse(DynamicsIndicator(compressor: nil, autoLevel: nil, reductionDb: nil).known)
    }
}
