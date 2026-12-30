import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// Where the stream goes (v0.4.46 row 42): the three keys of the STREAM panel,
/// what a press does, and a stream key that is told to nobody.
final class StreamPlacesTests: XCTestCase {
    private typealias Kept = ShowStateView.StreamPlace
    private let secret = "live_1234_secretKEY"

    private func line(_ p: Kept, _ now: [StreamPlaceLine] = [], stream: String? = "idle") -> StreamPlaces.Line {
        StreamPlaces.lines([p], now, stream: stream)![0]
    }

    func testAKeySaysHowItsPlaceIsInOneWord() {
        XCTAssertEqual(line(Kept("youtube")).word, "no key")
        XCTAssertEqual(line(Kept("custom")).word, "no address")
        XCTAssertEqual(line(Kept("twitch", ready: true)).word, "off")
        let on = Kept("twitch", on: true, ready: true)
        XCTAssertEqual(line(on).word, "ready")
        XCTAssertEqual(line(on, stream: "failed").word, "ready")
        let other = StreamPlaceLine(id: "show", state: "live")
        XCTAssertEqual(line(on, [], stream: "starting").word, "starting")
        XCTAssertEqual(line(on, [other], stream: "live").word, "starting", "switched on, and not yet heard of")
        XCTAssertEqual(line(on, [], stream: "live").word, "not used", "the stream was started for an address of its own")
        for (state, trouble, word, lamp) in [
            ("live", nil, "live", Lamp.purple), ("reconnecting", nil, "starting", .white), ("reconnecting", "refused", "refused", .orange),
            ("reconnecting", "unreachable", "no contact", .orange), ("reconnecting", "lost", "lost", .orange),
        ] as [(String, String?, String, Lamp)] {
            let l = line(on, [other, StreamPlaceLine(id: "twitch", state: state, trouble: trouble)], stream: "live")
            XCTAssertEqual(l.word, word)
            XCTAssertEqual(l.light.lamp, lamp, word)
            XCTAssertEqual(l.live, word == "live")
        }
        XCTAssertEqual(line(Kept("twitch", ready: true)).light, .dark, "off is dark")
        XCTAssertEqual(line(on).light.glass, .within(.gold), "it goes there when the stream starts")
        XCTAssertEqual(["youtube", "twitch", "custom"].map(StreamPlaces.lamp), [.red, .purple, .blue], "each place's own colour")
        XCTAssertNil(StreamPlaces.lines(nil, [], stream: "idle"), "an older control plane, or a role with no say")
    }

    func testAPressDoesWhatTheHandExpects() {
        XCTAssertEqual(StreamPlaces.press(line(Kept("youtube"))), .keys, "nothing to stream with yet: the fields")
        XCTAssertEqual(StreamPlaces.press(line(Kept("youtube", ready: true))), .send(.streamPlaceSet(place: "youtube", on: true)))
        let on = Kept("youtube", on: true, ready: true)
        XCTAssertEqual(StreamPlaces.press(line(on)), .send(.streamPlaceSet(place: "youtube", on: false)))
        let live = line(on, [StreamPlaceLine(id: "youtube", state: "live")], stream: "live")
        XCTAssertEqual(StreamPlaces.press(live), .arm(.streamPlaceSet(place: "youtube", on: false)), "an audience would lose the picture")
        let refused = line(on, [StreamPlaceLine(id: "youtube", state: "reconnecting", trouble: "refused")], stream: "live")
        XCTAssertEqual(StreamPlaces.press(refused), .send(.streamPlaceSet(place: "youtube", on: false)), "nobody is there to lose it")
    }

    func testAPastedKeyIsKeptAndSwitchedOnButNotIntoARunningStream() {
        XCTAssertEqual(StreamPlaces.save("twitch", key: " \(secret)\n", streaming: false), .streamPlaceSet(place: "twitch", on: true, key: secret))
        XCTAssertEqual(StreamPlaces.save("twitch", key: secret, streaming: true), .streamPlaceSet(place: "twitch", key: secret))
        XCTAssertNil(StreamPlaces.save("twitch", key: "  ", streaming: false))
        XCTAssertEqual(StreamPlaces.save("custom", address: " rtmps://a.example/app ", key: "k", streaming: false),
                       .streamPlaceSet(place: "custom", on: true, key: "k", url: "rtmps://a.example/app"))
        XCTAssertEqual(StreamPlaces.save("custom", address: "rtmps://b.example/app/key", key: "", streaming: false),
                       .streamPlaceSet(place: "custom", on: true, key: "", url: "rtmps://b.example/app/key"), "the last server's key does not go to this one")
        XCTAssertEqual(StreamPlaces.save("custom", key: "k2", streaming: false), .streamPlaceSet(place: "custom", on: true, key: "k2"), "a new key alone keeps the address")
        XCTAssertEqual(StreamPlaces.forget("youtube").payload, ["place": .string("youtube"), "on": .bool(false), "key": .string("")])
        XCTAssertEqual(StreamPlaces.forget("custom").payload["url"], .string(""))
    }

    @MainActor
    func testAKeyIsNotInTheBoardsLog() {
        let model = ShellModel()
        model.loadFixture()
        model.run(.streamPlaceSet(place: "custom", on: true, key: secret, url: "rtmps://a.example/app/\(secret)"))
        XCTAssertEqual(model.fixtureSent.count, 1)
        XCTAssertTrue(model.log.contains { $0.contains("stream.place.set") && $0.contains("custom") }, "that it was sent is there")
        model.run(.chatSet(place: "youtube", channel: "@somebody", key: secret))
        model.run(.tickerFeedSet(url: "https://a.example/rss?key=\(secret)"))
        model.run(.browserOpen(browserId: "web", url: "https://a.example/?token=\(secret)"))
        XCTAssertTrue(model.log.contains { $0.contains("chat.set") && $0.contains("@somebody") })
        XCTAssertFalse(model.log.joined().contains(secret))
        XCTAssertTrue(ShellModel.sent(.streamStart(outputId: nil, delaySeconds: 7)).contains("delaySeconds"))
    }

    /// v0.4.46 row 85: what the operator says, written down while they say it.
    func testTheMicrophoneKeySaysHowItIs() throws {
        func hearing(_ hear: Bool?, _ hears: String?, running: Bool = true) -> StreamPlaces.Hearing {
            StreamPlaces.hearing(.init(on: true, at: "foot", hear: hear, hears: hears), running: running)
        }
        XCTAssertEqual([hearing(nil, nil), hearing(false, "off")], [.off, .off], "off until it is pressed")
        XCTAssertEqual([hearing(true, "starting"), hearing(true, "off"), hearing(true, "on")], [.starting, .starting, .on])
        XCTAssertEqual(hearing(true, "off", running: false), .on, "it waits for the show")
        guard case .trouble(let missing) = hearing(true, "missing"), case .trouble(let stopped) = hearing(true, "stopped") else { return XCTFail("both say so") }
        XCTAssertTrue(missing.contains("fetch-scribe"), "and what to do about it")
        XCTAssertTrue(stopped.contains("The show goes on"))
        XCTAssertEqual(ShellCommand.captionsSet(hear: true).payload, ["hear": .bool(true)], "the captions themselves stay as they are")
        let frame = try InboundFrame.decode(Data(#"{"v":"0.3","kind":"heard","hears":"on","words":[{"word":"Good","frame":300,"frames":9}],"pause":false}"#.utf8))
        guard case .heard(let heard) = frame else { return XCTFail("\(frame)") }
        XCTAssertEqual(heard.words.map(\.word), ["Good"])
        XCTAssertEqual(Spoken.after("", ["Good", "evening."]), "Good evening.")
        let long = Spoken.after(String(repeating: "word ", count: 30) + "the", ["last"])
        XCTAssertTrue(long.hasSuffix("word the last") && long.count <= Spoken.letters && long.hasPrefix("word "), long)
    }

    /// v0.4.46 row 83: YouTube takes captions only when it was told before the
    /// broadcast, and nobody but the operator can tell it.
    func testYouTubesOwnSwitchIsSaidWhereItsKeyIs() throws {
        let on = StatusSnapshot.Captions(on: true, at: "foot"), off = StatusSnapshot.Captions(on: false, at: "foot")
        XCTAssertTrue(try XCTUnwrap(StreamPlaces.captionsNote("youtube", on)).contains("Embedded 608/708"))
        XCTAssertNil(StreamPlaces.captionsNote("twitch", on), "it needs nothing")
        for none in [off, nil] { XCTAssertNil(StreamPlaces.captionsNote("youtube", none)) }
        XCTAssertEqual(ShellCommand.captionsSet(at: "top").payload, ["at": .string("top")], "whether they are on stays as it is")
        // From an older control plane there is no such key at all.
        XCTAssertNil(try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"showState":"READY"}"#.utf8)).captions)
        var status = Fixture.status
        status.apply(try JSONDecoder().decode(StateChange.self, from: Data(#"{"v":"0.3","stateVersion":414,"changed":["captionsOut"],"state":{"captions":{"on":true,"at":"top"}}}"#.utf8)))
        XCTAssertEqual(status.captions, .init(on: true, at: "top"))
    }

    func testWithNoPlaceOnItSaysWhereTheStreamWouldGo() {
        let off = StreamPlaces.lines([Kept("youtube", ready: true), Kept("twitch")], [], stream: "idle")
        XCTAssertEqual(StreamPlaces.nowhere(off, own: .init(host: "127.0.0.1", thisMac: true)), "stays on this Mac")
        XCTAssertEqual(StreamPlaces.nowhere(off, own: .init(host: "live.example.com", thisMac: false)), "no place is on", "it is not sent there")
        XCTAssertEqual(StreamPlaces.nowhere(off, own: nil), "no place is on")
        XCTAssertNil(StreamPlaces.nowhere(StreamPlaces.lines([Kept("youtube", on: true, ready: true)], [], stream: "idle"), own: nil))
        XCTAssertNil(StreamPlaces.nowhere(nil, own: nil))
    }

    func testAPlaceInTroubleIsANoticeAndNotAnAlarm() throws {
        var t = Telemetry()
        t.streamPlaces = [.init(id: "youtube", state: "live"), .init(id: "twitch", state: "reconnecting", trouble: "refused"),
                          .init(id: "custom", state: "reconnecting", trouble: "unreachable"), .init(id: "show", state: "reconnecting", trouble: "unreachable")]
        let said = StreamPlaces.notices(t.streamPlaces)
        XCTAssertEqual(said.map(\.id), ["stream.place.twitch", "stream.place.custom"], "this Mac's own is not the operator's trouble")
        XCTAssertEqual(said.map(\.role), [.warning, .warning])
        XCTAssertTrue(said[0].detail.contains("Check its stream key"), said[0].detail)
        // What is broken comes first; the refusal of a press and the rest after.
        let alerts = #"[{"id":"item.failed","severity":"critical","reason":"held","since":1,"auditEvent":null},{"id":"audio.underrun","severity":"warning","reason":"3 underruns","since":1,"auditEvent":null}]"#
        t.alerts = try JSONDecoder().decode([Alert].self, from: Data(alerts.utf8))
        let all = Notices.of(status: StatusSnapshot(), telemetry: t, slate: .off, armed: [], problem: nil).map(\.id)
        XCTAssertEqual(all, ["item.failed", "stream.place.twitch", "stream.place.custom", "audio.underrun"])
    }

    func testTheTopBarSaysWhenItIsNotLiveEverywhere() {
        var t = Telemetry()
        t.showState = "RUNNING"
        t.streamState = "live"
        t.engineConnected = true
        t.streamPlaces = [.init(id: "youtube", state: "live"), .init(id: "twitch", state: "live")]
        let fine = TopBar.stream(StatusSnapshot(), t, Date())
        XCTAssertNil(fine.alert)
        XCTAssertEqual(fine.lamp, .blue)
        t.streamPlaces = [.init(id: "youtube", state: "live"), .init(id: "twitch", state: "reconnecting", trouble: "refused")]
        let half = TopBar.stream(StatusSnapshot(), t, Date())
        XCTAssertEqual(half.alert, .warning)
        XCTAssertEqual(half.lamp, .orange)
        XCTAssertTrue(half.words.hasSuffix("Twitch did not take it"), half.words)
        XCTAssertEqual([half.tag, half.keys], ["LIVE", "END STREAM is at the right"], "and it can still be ended")
    }

    func testWhatTheControlPlaneSendsIsRead() throws {
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"""
        {"streamPlaces":[{"place":"youtube","on":true,"ready":true},{"place":"custom","on":false,"ready":true,"host":"live.example.com"}],"streamOwn":{"host":"127.0.0.1","thisMac":true}}
        """#.utf8))
        XCTAssertEqual(show.streamPlaces, [Kept("youtube", on: true, ready: true), Kept("custom", ready: true, host: "live.example.com")])
        XCTAssertEqual(show.streamOwn, .init(host: "127.0.0.1", thisMac: true))
        let t = try JSONDecoder().decode(Telemetry.self, from: Data(#"{"streamPlaces":[{"id":"twitch","state":"reconnecting","trouble":"lost","dropped":4}]}"#.utf8))
        XCTAssertEqual(t.streamPlaces, [.init(id: "twitch", state: "reconnecting", trouble: "lost", dropped: 4)])
    }
}
