import Foundation
@testable import NBEProtocol
@testable import NBEShell
import XCTest

/// The lines that follow a voice (v0.4.46 row 26): ten levels a second, and
/// nothing else on the board redrawn for them.
@MainActor
final class LiveLevelsTests: XCTestCase {
    private let t0 = Date(timeIntervalSinceReferenceDate: 1000)

    private func at(_ s: Double) -> Date { t0.addingTimeInterval(s) }

    private func decode<T: Decodable>(_ json: String) throws -> T { try JSONDecoder().decode(T.self, from: Data(json.utf8)) }

    /// Up with the voice, down as a meter falls: a word's end does not
    /// switch the light off.
    func testALevelRisesAtOnceAndFallsSteadily() {
        let l = LiveLevels()
        l.heard(.init(busPeakDbfs: ["mic": -30]), at: at(0))
        XCTAssertEqual(l.peaks["mic"], -30, "the first is where it is, not a fall from nowhere")
        l.heard(.init(busPeakDbfs: ["mic": -10]), at: at(0.1))
        XCTAssertEqual(l.peaks["mic"], -10)
        l.heard(.init(busPeakDbfs: ["mic": -120]), at: at(0.2))
        XCTAssertEqual(l.peaks["mic"] ?? 0, -10 - 0.1 * LiveLevels.fall, accuracy: 0.001)
        l.heard(.init(busPeakDbfs: ["mic": -120]), at: at(0.7))
        XCTAssertEqual(l.peaks["mic"] ?? 0, -10 - 0.6 * LiveLevels.fall, accuracy: 0.001, "by the clock, not by the frame")
        l.heard(.init(busPeakDbfs: ["mic": -14]), at: at(0.8))
        XCTAssertEqual(l.peaks["mic"], -14, "a level louder than the fall is itself")
        l.heard(.init(busPeakDbfs: ["mic": -120]), at: at(9))
        XCTAssertEqual(l.peaks["mic"], -60, "the foot of the scale is as far as it falls")
    }

    func testSilenceRedrawsNothing() {
        let l = LiveLevels()
        l.heard(.init(busPeakDbfs: ["mic": -120, "master": -120]), at: at(0))
        var redrawn = 0
        let watch = l.objectWillChange.sink { redrawn += 1 }
        defer { watch.cancel() }
        for i in 1...10 { l.heard(.init(busPeakDbfs: ["mic": -120, "master": -90]), at: at(Double(i) / 10)) }
        XCTAssertEqual(redrawn, 0)
        l.heard(.init(busPeakDbfs: ["mic": -40, "master": -120]), at: at(1.1))
        XCTAssertEqual(redrawn, 1)
    }

    /// The tick's own levels are the board's where nothing faster is heard:
    /// an older engine, a quiet one, a bus these do not name.
    func testTheTicksLevelStandsWhereNothingFasterIsHeard() {
        let l = LiveLevels()
        let mic = LampLine.sound(bus: "mic", dbfs: -20)
        XCTAssertEqual(l.now(mic), mic)
        XCTAssertEqual(l.bars([0.1, 0.2]), [0.1, 0.2])
        l.heard(.init(busPeakDbfs: ["mic": -6]), at: at(0))
        XCTAssertEqual(l.now(mic), .sound(bus: "mic", dbfs: -6))
        XCTAssertEqual(l.now(.sound(bus: "guest:g1", dbfs: -33)), .sound(bus: "guest:g1", dbfs: -33))
        l.heard(.init(busPeakDbfs: ["mic": -6, "guestIn:g1": -12]), at: at(0))
        XCTAssertEqual(l.now(.unheard(bus: "guestIn:g1", dbfs: -40)), .unheard(bus: "guestIn:g1", dbfs: -12), "a voice nobody else hears, too")
        XCTAssertEqual(l.now(.on(.red)), .on(.red), "a line that is no sound's stays as it is")
        XCTAssertEqual(l.bars([0.1]), TopBar.buses.map { $0 == "mic" ? 0.9 : 0 })
        l.expire(now: at(LiveLevels.stale))
        XCTAssertEqual(l.now(mic), .sound(bus: "mic", dbfs: -6), "not yet")
        l.expire(now: at(LiveLevels.stale + 0.1))
        XCTAssertEqual(l.now(mic), mic)
        l.heard(.init(busPeakDbfs: ["mic": -50]), at: at(60))
        XCTAssertEqual(l.peaks["mic"], -50, "heard again, it starts from there")
    }

    func testTheSpectrumMovesTheSameWay() {
        let l = LiveLevels()
        let tick = LampLine.spectrum([-40, -40, -40])
        XCTAssertEqual(l.now(tick), tick)
        l.heard(.init(busPeakDbfs: [:], masterSpectrumDb: [-20, -120, -50]), at: at(0))
        XCTAssertEqual(l.now(tick), .spectrum([-20, SoundSpectrum.floor, -50]))
        l.heard(.init(busPeakDbfs: [:], masterSpectrumDb: [-120, -30, -120]), at: at(0.1))
        XCTAssertEqual(l.bands?[0] ?? 0, -20 - 0.1 * LiveLevels.fall, accuracy: 0.001)
        XCTAssertEqual(l.bands?[1], -30)
        l.heard(.init(busPeakDbfs: [:]), at: at(0.2))
        XCTAssertNil(l.bands, "the analyzer switched off")
        XCTAssertEqual(tick.drawn, SoundSpectrum.line([-40, -40, -40]))
        XCTAssertEqual(LampLine.sound(bus: "mic", dbfs: -3).lamp, .green)
        XCTAssertTrue(LampLine.sound(bus: "mic", dbfs: -3).isLit)
        XCTAssertFalse(LampLine.sound(bus: "mic", dbfs: nil).isLit)
    }

    /// What each input's line is: a voice's level, a sound's progress, a
    /// camera's tally.
    func testEachInputsLine() throws {
        let status: StatusSnapshot = try decode(#"{"audioBuses": {"mic": {"muted": false, "gainDb": 0}}, "guests": [{"guestId": "g1", "muted": true}, {"guestId": "g2", "muted": false}]}"#)
        let t: Telemetry = try decode(#"""
            {"busPeakDbfs": {"mic": -12, "guest:g1": -20, "guest:g2": -25}, "liveInputs": [{"source": "camera:main", "ageMs": 5}],
             "soundboardVoices": [{"playbackId": 4, "assetId": "bed_news", "elapsedMs": 15000, "durationMs": 60000},
                                  {"playbackId": 5, "assetId": "hit", "elapsedMs": 0, "durationMs": 0}]}
            """#)
        let show: ShowStateView = try decode(#"{"showState": "RUNNING", "items": [], "guestIds": ["g1", "g2"]}"#)
        let rows = Inputs.rows(status: status, telemetry: t, show: show)
        let lines = Dictionary(uniqueKeysWithValues: rows.map { ($0.id, $0.line) })
        XCTAssertEqual(lines["mic"], .sound(bus: "mic", dbfs: -12))
        XCTAssertEqual(lines["guest:g1"], .dark, "muted")
        XCTAssertEqual(lines["guest:g2"], .sound(bus: "guest:g2", dbfs: -25))
        XCTAssertEqual(lines["camera:main"], .dark, "ready, and not seen")
        XCTAssertEqual(lines["sound:4"], .along(.gold, 0.25, of: 1), "a quarter played")
        XCTAssertEqual(lines["sound:5"], .dark, "of no known length")
    }

    /// The operator's look: gold is what viewers have, green what is next. A
    /// row is lit for what is seen of it; what is heard of it is its meter.
    func testARowIsLitForWhatIsSeenOfIt() {
        let row = { (kind: InputRow.Kind, role: BoardRole, muted: Bool) in
            InputRow(id: "x", kind: kind, name: "It", detail: "", role: role, level: -20, muted: muted).light
        }
        for kind in [InputRow.Kind.camera, .guest, .page, .screen] {
            XCTAssertEqual([row(kind, .onAir, false), row(kind, .next, false), row(kind, .ready, false), row(kind, .neutral, false), row(kind, .warning, false), row(kind, .fault, false)],
                           [.within(.gold), .within(.green), .dark, .dark, .within(.orange), .within(.red)])
        }
        XCTAssertEqual(row(.guest, .onAir, true), .within(.gold), "muted, and seen all the same")
        XCTAssertEqual([row(.microphone, .onAir, false), row(.sound, .onAir, false)], [.dark, .dark])
    }

    /// The words on the wire, both ways.
    func testTheFrameAndItsSubscription() throws {
        let frame = try InboundFrame.decode(Data(#"{"v":"0.3","kind":"levels","busPeakDbfs":{"mic":-18.5}}"#.utf8))
        XCTAssertEqual(frame, .levels(LevelsFrame(busPeakDbfs: ["mic": -18.5])))
        XCTAssertEqual(ShellCommand.telemetrySubscribe(intervalMs: 100, levels: true).payload, ["intervalMs": 100, "levels": true])
        XCTAssertEqual(ShellCommand.telemetrySubscribe(intervalMs: 100).payload, ["intervalMs": 100])
    }

    /// Ten a second, and not one of them redraws the board: only the lines
    /// watching `sound` follow it.
    func testALevelIsContactAndRedrawsNothingElse() {
        let model = ShellModel()
        model.now = Date()
        var redrawn = 0
        let watch = model.objectWillChange.sink { redrawn += 1 }
        defer { watch.cancel() }
        for i in 0..<10 { model.fold(.levels(.init(busPeakDbfs: ["mic": -40 + Double(i)]))) }
        XCTAssertEqual(redrawn, 0)
        XCTAssertEqual(model.sound.peaks["mic"], -31)
        XCTAssertNotNil(model.contact.lastReceivedAt)
        model.sound.expire(now: Date().addingTimeInterval(5))
        XCTAssertTrue(model.sound.peaks.isEmpty)
    }
}
