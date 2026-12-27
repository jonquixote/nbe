import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// Somebody talks into a muted microphone (v0.4.46 row 53): when the board says
/// so, and when it keeps quiet.
final class MutedTalkTests: XCTestCase {
    private func tick(_ micIn: Double?, master: Double = -120, show: String = "RUNNING") -> Telemetry {
        var t = Telemetry()
        t.showState = show
        t.busPeakDbfs = ["master": master, "mic": -120]
        if let micIn { t.busPeakDbfs?["micIn"] = micIn }
        return t
    }

    /// Whether it is said after each of these seconds.
    private func said(_ ticks: [Telemetry], talkback: Bool = false) -> [Bool] {
        var m = MutedTalk()
        return ticks.map {
            m.hear($0, talkback: talkback)
            return m.isOn
        }
    }

    func testTwoSecondsOfAVoiceAreSaidUntilItIsOpenOrStill() {
        let voice = tick(-18), room = tick(-52)
        XCTAssertEqual(said([voice, voice, voice]), [false, true, true])
        XCTAssertEqual(said([voice, room, voice, room]), [false, false, false, false], "a cough")
        XCTAssertEqual(said([voice, voice, room, room, voice, room, room, room]), [false, true, true, true, true, true, true, false], "a breath is no end")
        XCTAssertEqual(said([voice, voice, tick(nil)]), [false, true, false], "opened")
    }

    func testItKeepsQuietWhenTheMicrophoneIsMutedOnPurpose() {
        XCTAssertEqual(said(Array(repeating: tick(-18, master: -14), count: 4)), [false, false, false, false], "a clip plays, and the room hears it")
        XCTAssertEqual(said(Array(repeating: tick(-18), count: 4), talkback: true), [false, false, false, false], "to a guest, off the air")
        XCTAssertEqual(said(Array(repeating: tick(-18, show: "READY"), count: 4)), [false, false, false, false], "no show")
    }

    @MainActor
    func testTheBoardSaysItInTwoPlaces() {
        let model = ShellModel()
        for _ in 0..<2 { model.heard(tick(-18), at: Date()) }
        XCTAssertTrue(model.mutedTalk.isOn)
        let notices = Notices.of(status: StatusSnapshot(), telemetry: Telemetry(), slate: false, armed: [], problem: nil, mutedTalk: true)
        XCTAssertEqual(notices.map(\.id), ["mic.muted"])
        XCTAssertTrue(notices[0].detail.contains("MUTE"))
        let muted = InputRow(id: "mic", kind: .microphone, name: "Microphone", detail: "muted", role: .muted, level: nil, muted: true)
        let cell = TopBar.host(StatusSnapshot(), [muted], true)
        XCTAssertEqual(cell.alert, .warning)
        XCTAssertEqual(cell.words, "muted, and you are talking")
        XCTAssertNil(TopBar.host(StatusSnapshot(), [muted]).alert)
    }
}
