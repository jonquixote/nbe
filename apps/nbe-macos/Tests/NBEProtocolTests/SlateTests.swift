import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// The slate as the operator meets it (v0.4.46 row 73).
final class SlateTests: XCTestCase {
    private func slate(_ by: String?, state: String = "LIVE", status: Bool = false) throws -> Slate {
        let t = try JSONDecoder().decode(Telemetry.self, from: Data(#"{"fallbackActive":\#(by != nil),"fallbackBy":[\#(by ?? "")],"viewItem":"B"}"#.utf8))
        var s = StatusSnapshot()
        s.fallbackActive = status
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"{"rundown":{"items":[{"id":"B","kind":"scene","state":"\#(state)"}]}}"#.utf8))
        return Slate.of(status: s, telemetry: t, show: show) { ["guest:g1": "Ana", "camera:main": "Camera 1"][$0]! }
    }

    func testItSaysWhyItIsUpAndWhatTakesItOff() throws {
        XCTAssertEqual(try slate(nil), .off)
        for (by, words) in [
            ("\"held\"", "It was put up by hand. Press SLATE OFF, or the scene under it, to go back"),
            ("\"late\"", "This Mac fell behind. It goes by itself when the Mac keeps up again"),
            ("\"draw\"", "The picture could not be drawn. It is tried again by itself"),
            ("\"live:guest:g1\"", "Ana is not connected. It goes by itself when the picture is back, or put another scene on"),
            ("\"live:camera:main\"", "Camera 1 gives no picture. It goes by itself when the picture is back, or put another scene on"),
            ("\"held\",\"late\"", "This Mac fell behind. It goes by itself when the Mac keeps up again"),
        ] {
            XCTAssertEqual(try slate(by).words, words)
        }
        XCTAssertEqual(try slate("\"held\"", state: "MISSING").words, "What was on air cannot be shown any more. Put another scene on")
    }

    func testAPressPutsItUpAndTakesItOffAndSaysSoWhenItCannot() throws {
        XCTAssertEqual(Slate.off.press, .send(.viewFallback(reason: "operator")))
        XCTAssertEqual(try slate("\"held\"").press, .send(.viewFallback(on: false)))
        XCTAssertEqual(try slate("\"draw\"").press, .send(.viewFallback(on: false)), "tried again now")
        XCTAssertEqual(try slate(nil, status: true).press, .send(.viewFallback(on: false)), "the engine has not said so yet")
        for up in [try slate("\"late\""), try slate("\"live:guest:g1\""), try slate("\"held\"", state: "ERROR")] {
            XCTAssertEqual(up.press, .nothing(up.words))
        }
        XCTAssertEqual(ShellCommand.viewFallback(on: false).payload, ["on": .bool(false)])
        XCTAssertEqual(ShellCommand.viewFallback(reason: "operator").payload, ["reason": .string("operator")])
    }

    func testTheSceneUnderItIsGoneBackTo() throws {
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"{"rundown":{"items":[{"id":"B","kind":"scene","state":"LIVE"}]}}"#.utf8))
        let click = { (slate: Slate, previewOn: Bool) in
            SceneClick.of(item: show.rundown!.items[0], viewItem: "B", previewItem: nil, previewOn: previewOn, transition: .cut, slate: slate)
        }
        for previewOn in [true, false] {
            XCTAssertEqual(click(try slate("\"held\""), previewOn), .send([.viewFallback(on: false)]))
            XCTAssertEqual(click(try slate("\"late\""), previewOn), .nothing(try slate("\"late\"").words))
            XCTAssertEqual(click(.off, previewOn), .nothing("B is on air already"))
        }
    }

    func testTheShieldTakesItOffAndIsNeverThePreviewsSwitchMeanwhile() throws {
        let shield = TopBar.safety(previewOn: true, slate: try slate("\"held\""))
        XCTAssertNil(shield.here)
        XCTAssertEqual(shield.press, [.viewFallback(on: false)])
        XCTAssertEqual(shield.words, "on air. It was put up by hand")
        let late = TopBar.safety(previewOn: true, slate: try slate("\"late\""))
        XCTAssertNil(late.here)
        XCTAssertEqual(late.press, [])
    }

    func testAnItemWithNobodyThereSaysSoOnItsTile() throws {
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"""
        {"rundown":{"items":[{"id":"A","kind":"scene","state":"READY"},{"id":"B","kind":"scene","state":"LIVE"},{"id":"C","kind":"scene","state":"DONE"},
         {"id":"D","kind":"scene","state":"READY","skipped":true}]}}
        """#.utf8))
        let tile = { (i: Int, away: [String], preview: String?) in
            SceneTile.of(show.rundown!.items[i], show: show, viewItem: "B", previewItem: preview, fallback: false, notThere: away, rate: 30)
        }
        let guest = tile(0, ["guest:g1"], nil)
        XCTAssertEqual([guest.word, guest.reason], ["NO GUEST", "On air it is the slate"])
        XCTAssertEqual(guest.role, .warning)
        XCTAssertEqual(tile(0, ["guest:g1"], "A").word, "NEXT · NO GUEST")
        XCTAssertEqual(tile(0, ["guest:g1"], "A").role, .next)
        XCTAssertEqual(tile(2, ["camera:main"], nil).word, "NO CAMERA")
        XCTAssertEqual(tile(1, ["camera:main"], nil).word, "ON AIR", "it is on, and the slate says why if it is up")
        XCTAssertEqual(tile(3, ["camera:main"], nil).word, "SKIPPED")
        XCTAssertEqual(tile(0, [], nil).word, "READY")
        XCTAssertFalse(tile(0, [], nil).away)
    }

    func testWhatGoesOnAirIsKnownBeforeItIsSent() {
        let of = { Slate.airing($0, previewItem: "P") }
        XCTAssertEqual(of([.take(transition: .mix, durationFrames: 15)]), "P")
        XCTAssertEqual(of([.itemReset(itemId: "A"), .previewSet(itemRef: "A"), .takePreset(preset: "x"), .previewSet(itemRef: "P")]), "A")
        XCTAssertEqual(of([.cut(itemRef: "A")]), "A")
        XCTAssertNil(of([.previewSet(itemRef: "A")]))
        XCTAssertNil(of([.viewFallback(on: false)]))
        XCTAssertEqual(ShellCommand.take(transition: .cut, durationFrames: nil).allTheSame.payload, ["transition": .string("cut"), "anyway": .bool(true), "ready": .string("next")])
        XCTAssertEqual(ShellCommand.cut(itemRef: "A").allTheSame.payload, ["itemRef": .string("A"), "anyway": .bool(true), "ready": .string("next")])
        XCTAssertEqual(ShellCommand.previewSet(itemRef: "A").allTheSame, .previewSet(itemRef: "A"))
    }

    func testASecondPressIsOneOfTheHandAndNotOfADoubleClick() {
        let t = Date(timeIntervalSince1970: 100)
        var ask = SecondPress()
        XCTAssertFalse(ask.press("A", now: t))
        XCTAssertFalse(ask.press("A", now: t.addingTimeInterval(0.2)), "a double click")
        XCTAssertTrue(ask.press("A", now: t.addingTimeInterval(1)))
        XCTAssertFalse(ask.press("A", now: t.addingTimeInterval(1.5)), "and that was it")
        XCTAssertFalse(ask.press("B", now: t.addingTimeInterval(2)), "another scene is asked for itself")
        XCTAssertFalse(ask.press("B", now: t.addingTimeInterval(8)), "too long ago")
        var key = OnePress()
        XCTAssertEqual([0, 0.3, 0.6, 0.9].map { key.counts(now: t.addingTimeInterval($0)) }, [true, false, false, true])
    }
}
