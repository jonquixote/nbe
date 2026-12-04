import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// The read-only board (`--board`, Johnny's ruling 2026-12-04): the deck is
/// the only control, so the board sends reads and nothing else, and it shows
/// the audio device, REC and STREAM as tiles.
@MainActor
final class BoardTests: XCTestCase {
    /// The board's local rule and the server's `monitor` role name the same
    /// commands: a read the board may send, the monitor may send, and no other.
    func testTheReadOnlyCommandsAreExactlyTheMonitorRolesCommands() throws {
        let catalog = try CommandCatalog.bundled()
        for command in ShellCommand.samples {
            let monitorMay = try XCTUnwrap(catalog[command.name], command.name).allows(.monitor)
            XCTAssertEqual(command.isReadOnly, monitorMay, "\(command.name): read-only \(command.isReadOnly), monitor \(monitorMay)")
        }
        XCTAssertEqual(
            Set(ShellCommand.samples.filter(\.isReadOnly).map(\.name)),
            ["show.getState", "system.status", "system.telemetry.subscribe"])
    }

    /// With contact and every role's permission (the fixture), a read-only
    /// board still refuses every command that changes the show, and says so;
    /// the reads stay allowed.
    func testABoardSendsNothingThatChangesTheShow() {
        let model = ShellModel()
        model.readOnly = true
        model.loadFixture(staleSeconds: 0)
        model.now = Date()
        XCTAssertFalse(model.noContact)
        for command in ShellCommand.samples {
            XCTAssertEqual(model.may(command), command.isReadOnly, command.name)
            guard !command.isReadOnly else { continue }
            XCTAssertTrue(model.why(command).contains("read-only board"), model.why(command))
            model.run(command)
            XCTAssertEqual(model.log.first, "read-only board: \(command.name) not sent")
            XCTAssertTrue(model.inFlight.isEmpty)
        }
        // A costly stop does not even ask: there is nothing to confirm.
        model.press(.recordStop)
        XCTAssertNil(model.awaitingConfirmation)
        XCTAssertEqual(model.log.first, "read-only board: record.stop not sent")
    }

    /// The control: the same model without the board's rule may send them all.
    func testWithoutTheBoardRuleTheSameFixtureMaySendEverything() {
        let model = ShellModel()
        model.loadFixture(staleSeconds: 0)
        model.now = Date()
        XCTAssertTrue(ShellCommand.samples.allSatisfy { model.may($0) })
        model.run(.take(transition: .cut, durationFrames: nil))
        XCTAssertTrue(model.log.first?.hasPrefix("→ view.take") == true, model.log.first ?? "")
    }

    private func device(_ json: String) throws -> AudioDevice {
        try JSONDecoder().decode(AudioDevice.self, from: Data(json.utf8))
    }

    /// The audio tile: 2026-12-04's lost device is red and names the remedy;
    /// an open device is plain; the other states say what they are.
    func testTheAudioTileForEachDeviceState() throws {
        let lost = BoardIndication.audio(try XCTUnwrap(Fixture.lostDevice))
        XCTAssertEqual(lost.word, "AUDIO LOST")
        XCTAssertEqual(lost.tint, .red)
        XCTAssertTrue(lost.detail.contains("the device stopped calling back for over 1s"), lost.detail)
        XCTAssertTrue(lost.detail.contains("retries the device"), lost.detail)
        XCTAssertTrue(lost.detail.contains("restart the engine"), lost.detail)

        let open = BoardIndication.audio(try device(#"{"state":"open","name":"MacBook Pro Speakers","rateHz":48000}"#))
        XCTAssertEqual(open, BoardTile(word: "AUDIO", detail: "MacBook Pro Speakers · 48 kHz", tint: .gray))

        let absent = BoardIndication.audio(try device(#"{"state":"absent","reason":"no output device"}"#))
        XCTAssertEqual(absent, BoardTile(word: "NO AUDIO DEVICE", detail: "no output device", tint: .red))

        XCTAssertEqual(BoardIndication.audio(try device(#"{"state":"null","reason":"NBE_AUDIO_SINK=null"}"#)).tint, .yellow)
        XCTAssertEqual(BoardIndication.audio(try device(#"{"state":"none"}"#)).tint, .gray)
        XCTAssertEqual(BoardIndication.audio(nil).word, "AUDIO —")
    }

    /// REC and STREAM tiles: the word in capitals, red when on, the failure
    /// reason only when FAILED, else the space or buffer line.
    func testTheOutputTiles() {
        XCTAssertEqual(
            BoardIndication.output("REC", state: "recording", failure: nil, extra: "7.5 GiB free"),
            BoardTile(word: "REC RECORDING", detail: "7.5 GiB free", tint: .red))
        XCTAssertEqual(
            BoardIndication.output("STREAM", state: "failed", failure: "publisher closed", extra: "buffer 0 ms"),
            BoardTile(word: "STREAM FAILED", detail: "publisher closed", tint: .red))
        XCTAssertEqual(
            BoardIndication.output("STREAM", state: "idle", failure: "stale", extra: ""),
            BoardTile(word: "STREAM IDLE", detail: "", tint: .gray))
        XCTAssertEqual(BoardIndication.output("REC", state: "reconnecting", failure: nil).tint, .yellow)
        XCTAssertEqual(BoardIndication.output("REC", state: nil, failure: nil).word, "REC —")
    }

    /// U5's acceptance, the shell's half (Johnny's ruling 2026-12-04): the
    /// engine's ticks say the device was lost, then reopened; the board's
    /// audio tile goes red, then back to plain, with the new device's name.
    func testTheAudioTileGoesLostThenBackAsTheTicksSay() throws {
        let model = ShellModel()
        model.readOnly = true
        model.loadFixture()
        XCTAssertEqual(BoardIndication.audio(model.telemetry.audioDevice).word, "AUDIO", "the fixture's device is open")
        model.telemetry.audioDevice = try XCTUnwrap(Fixture.lostDevice)
        let lost = BoardIndication.audio(model.telemetry.audioDevice)
        XCTAssertEqual(lost.word, "AUDIO LOST")
        XCTAssertEqual(lost.tint, .red)
        // The engine's tick after `audio device reopened (U5)`.
        model.telemetry.audioDevice = try device(#"{"state":"open","name":"MacBook Pro Speakers","rateHz":48000,"reason":null}"#)
        XCTAssertEqual(
            BoardIndication.audio(model.telemetry.audioDevice),
            BoardTile(word: "AUDIO", detail: "MacBook Pro Speakers · 48 kHz", tint: .gray))
    }

    func testTheAudioLostFixtureCarriesTheLostDevice() {
        let model = ShellModel()
        model.loadFixture(state: .audioLost)
        XCTAssertEqual(model.telemetry.audioDevice?.state, "lost")
        XCTAssertEqual(BoardIndication.audio(model.telemetry.audioDevice).tint, .red)
    }
}

/// GUI PR 4: the SOUNDS tile from the tick's `soundboardVoices`.
final class BoardSoundsTests: XCTestCase {
    private func voices(_ json: String) throws -> [SoundboardVoice] {
        try JSONDecoder().decode([SoundboardVoice].self, from: Data(json.utf8))
    }

    func testTheSoundsTileNamesWhatPlaysOldestFirst() throws {
        let two = try voices(#"[{"playbackId":4,"assetId":"bed_news","elapsedMs":12133,"durationMs":60000},{"playbackId":5,"assetId":"whoosh","elapsedMs":200,"durationMs":1000}]"#)
        XCTAssertEqual(
            BoardIndication.sounds(two),
            BoardTile(word: "PLAYING 2", detail: "bed_news 12 s / 60 s · whoosh 0 s / 1 s", tint: .yellow))
        XCTAssertEqual(BoardIndication.sounds([]), BoardTile(word: "SOUNDS", detail: "nothing playing", tint: .gray))
        XCTAssertEqual(BoardIndication.sounds(nil).word, "SOUNDS —", "an older control plane")
    }

    func testTheTickDecodesTheField() throws {
        let t = try JSONDecoder().decode(Telemetry.self, from: Data(#"{"soundboardVoices":[{"playbackId":1,"assetId":"stab","elapsedMs":10,"durationMs":400}]}"#.utf8))
        XCTAssertEqual(t.soundboardVoices?.first?.assetId, "stab")
        let old = try JSONDecoder().decode(Telemetry.self, from: Data(#"{"showState":"RUNNING"}"#.utf8))
        XCTAssertNil(old.soundboardVoices)
    }
}
