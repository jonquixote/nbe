import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// How a MUTE key is pressed (v0.4.46 row 52): tapped it switches and stays,
/// held it is for as long as the hand is on it.
final class MuteHoldTests: XCTestCase {
    private let shut = ShellCommand.audioBusMute(bus: "mic", muted: true), open = ShellCommand.audioBusMute(bus: "mic", muted: false)
    private let held = ShellCommand.audioBusHoldOpen(bus: "mic")
    private let t0 = Date(timeIntervalSince1970: 1000)

    func testATapSwitchesAndStays() {
        var key = MuteHold()
        XCTAssertEqual(key.down([shut], now: t0), [shut], "as it goes down: the cough is not heard")
        XCTAssertEqual(key.up(now: t0 + 0.1), [])
        XCTAssertEqual(key.up(now: t0 + 5), [], "a release of nothing")
        XCTAssertEqual(key.down([open], now: t0 + 6), [held], "and the next tap switches back")
        XCTAssertEqual(key.up(now: t0 + 6.1), [open], "to stay, with no hand on it")
    }

    func testHeldItIsForAMomentEitherWay() {
        var key = MuteHold()
        _ = key.down([shut], now: t0)
        XCTAssertEqual(key.up(now: t0 + 2), [open], "a cough: the microphone is open again")
        XCTAssertEqual(key.down([open], now: t0 + 3), [held], "said to be held: a board that goes away leaves it muted")
        XCTAssertEqual(key.down([shut], now: t0 + 3.1), [], "down already, by the keyboard or by the mouse")
        XCTAssertEqual(key.up(now: t0 + 3 + TalkKey.holdSeconds), [shut], "a word: it is muted again")
    }

    func testEveryGuestIsPutBackAsTheyWere() {
        var key = MuteHold()
        let mute = ["g1", "g3"].map { ShellCommand.guestMute(guestId: $0, muted: true) }
        XCTAssertEqual(key.down(mute, now: t0), mute)
        XCTAssertEqual(key.up(now: t0 + 1), ["g1", "g3"].map { .guestMute(guestId: $0, muted: false) }, "and not a guest who was muted before")
        XCTAssertTrue(MuteHold.holds(mute))
        XCTAssertFalse(MuteHold.holds([.streamStop]), "END STREAM is no key to hold")
        XCTAssertFalse(MuteHold.holds([]))
        let talk = [ShellCommand.guestMute(guestId: "g1", muted: false)]
        XCTAssertEqual(key.down(talk, now: t0 + 2), [.guestHoldOpen(guestId: "g1")])
        XCTAssertEqual(key.up(now: t0 + 4), [.guestMute(guestId: "g1", muted: true)])
    }

    func testAMuteThatWasNotAcceptedIsSentAgain() {
        for refusal in [nil, "E_RATE_LIMIT", "E_ENGINE"] { XCTAssertTrue(MuteHold.again(shut, refusal: refusal)) }
        XCTAssertFalse(MuteHold.again(.guestMute(guestId: "g1", muted: true), refusal: "E_NOT_FOUND"), "they have left")
        XCTAssertFalse(MuteHold.again(open, refusal: nil), "nothing opens a microphone but a hand")
        XCTAssertFalse(MuteHold.again(held, refusal: nil))
        var queue = TalkQueue()
        XCTAssertEqual(queue.want(held), held)
        XCTAssertNil(queue.want(shut))
        XCTAssertEqual(queue.last, shut)
        XCTAssertEqual(queue.answered(), shut)
        XCTAssertNil(queue.answered())
        XCTAssertEqual(queue.last, shut, "still what is wanted, until a hand wants something else")
    }

    @MainActor
    func testTheKeyboardsKeyIsTheMicrophones() {
        for c in ["m", "M"] { XCTAssertEqual(BoardKey.of(characters: c, isRepeat: false, menuModifier: false), .mute) }
        XCTAssertNil(BoardKey.of(characters: "m", isRepeat: false, menuModifier: true), "Command-M is the Dock's")
        let act = KeyAction.of(.mute, show: nil, viewItem: nil, previewItem: nil, previewOn: false, transition: .cut) { _ in true }
        XCTAssertEqual(act, .mute)
        XCTAssertTrue(MuteHold.help("Ana", muted: false).contains("cough"))
        XCTAssertTrue(MuteHold.help("the microphone", muted: true, key: "M").hasSuffix("(M)"))
    }
}
