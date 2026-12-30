import XCTest
@testable import NBEShell
@testable import NBEProtocol

/// SPEC v0.4.46 row 48: what the viewers write, on the board and on the air.
@MainActor
final class ChatTests: XCTestCase {
    private func m(_ n: Int, _ text: String = "hello", author: String = "a", name: String = "Ana") -> ChatFrame.Message {
        .init(id: "twitch:\(n)", n: n, author: "twitch:@" + author, name: name, text: text)
    }
    private let open = [ChatFrame.Room(channel: "somebody", state: "open")]

    func testAFrameIsReadAsTheControlPlaneSendsIt() throws {
        let frame = try InboundFrame.decode(Data(#"""
        {"v":"0.3","kind":"chat","fresh":true,"rooms":[{"place":"twitch","channel":"somebody","state":"away","why":"gone"}],
         "add":[{"id":"twitch:1","n":7,"place":"twitch","author":"twitch:@42","name":"Ana","text":"hi","role":"vip","paid":"5 bits"}],"keyed":true,"gone":[{"key":"twitch:@42","n":9}]}
        """#.utf8))
        XCTAssertEqual(frame, .chat(ChatFrame(fresh: true, rooms: [.init(channel: "somebody", state: "away", why: "gone")], keyed: true,
                                              add: [.init(id: "twitch:1", n: 7, author: "twitch:@42", name: "Ana", text: "hi", role: "vip", paid: "5 bits")],
                                              gone: [.init(key: "twitch:@42", n: 9)])))
        XCTAssertEqual(ShellCommand.telemetrySubscribe(intervalMs: 100, levels: true, chat: true).payload, ["intervalMs": 100, "levels": true, "chat": true])
        XCTAssertEqual(ShellCommand.chatSet(place: "twitch", channel: "a").payload, ["place": "twitch", "channel": "a"])
        XCTAssertEqual(ShellCommand.chatSet(place: "youtube", channel: "@a", key: "k").payload, ["place": "youtube", "channel": "@a", "key": "k"])
    }

    func testMessagesComeOnceAndGoWhenAModeratorTakesThemAway() {
        let log = ChatLog()
        XCTAssertTrue(log.heard(ChatFrame(rooms: open, add: [m(1), m(2, author: "b"), m(3)])))
        XCTAssertFalse(log.heard(ChatFrame(rooms: open, add: [m(3)])), "one that is there already")
        // Ana's go, and what Ana writes after it stays.
        log.heard(ChatFrame(rooms: open, add: [m(9)], gone: [.init(key: "twitch:@a", n: 5)]))
        XCTAssertEqual(log.messages.map(\.n), [2, 9])
        log.heard(ChatFrame(rooms: open, gone: [.init(key: "twitch:2", n: 10)]))
        XCTAssertEqual(log.messages.map(\.n), [9])
        log.heard(ChatFrame(rooms: open, add: [m(12)], gone: [.init(key: "twitch:*", n: 11)]))
        XCTAssertEqual(log.messages.map(\.n), [12])
        // Everything told again brings nothing new, and drops what it has not.
        XCTAssertFalse(log.heard(ChatFrame(fresh: true, rooms: [], add: [m(12)])))
        XCTAssertFalse(log.heard(ChatFrame(fresh: true, rooms: [])))
        XCTAssertEqual([log.messages.count, log.rooms.count], [0, 0])
        log.heard(ChatFrame(rooms: open, add: (100..<350).map { m($0) }))
        XCTAssertEqual([log.messages.count, log.messages[0].n], [200, 150])
    }

    func testTheNewestThatFitAreShownWholeAndPagesTurn() {
        let h = [20.0, 30, 20, 40, 20]
        XCTAssertEqual(ChatRows.fit(h, in: 80, end: 5), 2..<5)
        XCTAssertEqual(ChatRows.fit(h, in: 79, end: 5), 3..<5)
        XCTAssertEqual(ChatRows.fit(h, in: 5, end: 5), 4..<5, "one at least")
        XCTAssertEqual(ChatRows.fit(h, in: 500, end: 9), 0..<5)
        XCTAssertEqual(ChatRows.fit([], in: 80, end: 0), 0..<0)
        XCTAssertEqual(ChatRows.fit(h, in: 80, end: 2), 0..<2)
        XCTAssertEqual(ChatRows.later(h, in: 60, end: 2), 4)
        XCTAssertEqual(ChatRows.later(h, in: 5, end: 2), 3)
        XCTAssertEqual(ChatRows.later(h, in: 500, end: 2), 5)
        let list = [m(1), m(4), m(9)]
        XCTAssertEqual([nil, 0, 1, 5, 9].map { ChatRows.end(list, upTo: $0) }, [3, 1, 1, 2, 3])
        XCTAssertEqual(ChatRows.end([], upTo: 4), 0)
    }

    func testWordsForTheAirAreWhatTheShowsFontCanWrite() {
        let latin = CharacterSet(charactersIn: ("\u{20}" as Unicode.Scalar)...("\u{24F}" as Unicode.Scalar)).union(CharacterSet(charactersIn: "…"))
        for (text, says) in [
            ("what a view \u{1F30A}\u{1F30A} wow", "what a view wow"), ("  a\n b ", "a b"), ("\u{1F525}\u{1F525}", nil), ("", nil), ("???", "???"),
            ("\u{3053}\u{3093} hello", nil), ("caf\u{65}\u{301}", "café"), ("1\u{FE0F}\u{20E3} place", "1 place"), ("ok \u{1F44D}\u{1F3FD}", "ok"),
            ("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} family", "family"), ("\u{1F1F5}\u{1F1F9} hi", "hi"), ("a → b", "a b"),
        ] as [(String, String?)] {
            XCTAssertEqual(AirWords.of(text, letters: latin), says, text)
        }
        XCTAssertEqual(AirWords.of("\u{3053}\u{3093} \u{1F30A}", letters: nil), "\u{3053}\u{3093}", "a font that cannot be read has at least no pictures")
        let long = AirWords.of(String(repeating: "word ", count: 80), letters: latin)!
        XCTAssertTrue(long.count <= AirWords.most && long.hasSuffix("word…"), long)
        XCTAssertEqual(AirWords.of(String(repeating: "x", count: 300), letters: latin)?.count, AirWords.most)
        XCTAssertEqual(AirWords.name("\u{30A2}\u{30CA} (ana)", letters: latin), "ana")
        XCTAssertEqual(AirWords.name("Ana (R)", letters: latin), "Ana (R)")
        XCTAssertEqual(AirWords.name("\u{1F680}", letters: latin), "")
    }

    func testTheLettersAreTheShowsOwnFontsAndNoFileOutsideIt() throws {
        let show = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../../shows/live_show").standardizedFileURL
        let letters = try XCTUnwrap(ShowLetters.of(packagePath: show.path))
        XCTAssertTrue("AbzÉé0…".unicodeScalars.allSatisfy(letters.contains))
        XCTAssertFalse(letters.contains("\u{1F30A}") || letters.contains("\u{3053}"))
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("nbe-letters-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: dir) }
        try FileManager.default.createSymbolicLink(at: dir.appendingPathComponent("link.ttf"), withDestinationURL: show.appendingPathComponent("media/Amiri-Regular.ttf"))
        for source in ["link.ttf", "/System/Library/Fonts/Helvetica.ttc", "../../../../../../../../System/Library/Fonts/Helvetica.ttc", "gone.ttf"] {
            try JSONSerialization.data(withJSONObject: ["assets": [["id": "f", "kind": "font", "source": source]]]).write(to: dir.appendingPathComponent("manifest.json"))
            XCTAssertNil(ShowLetters.of(packagePath: dir.path), source)
        }
        XCTAssertNil(ShowLetters.of(packagePath: nil))
        XCTAssertNil(ShowLetters.of(packagePath: "/nowhere"))
    }

    func testAMessageIsTheShowsHeadlineWithItsWriterUnderIt() throws {
        let model = ShellModel()
        model.loadFixture()
        let page = try XCTUnwrap(ChatGraphic.of(m(1, "hello \u{1F30A}", name: "Ana"), show: model.show, letters: nil).page)
        XCTAssertEqual(page.values, ["headline": "hello", "subhead": "Ana"])
        XCTAssertEqual(model.show?.templates?.first { $0.id == page.templateId }?.kind, "lowerThirdHeadline")
        guard case .cannot = ChatGraphic.of(m(1, "\u{1F30A}"), show: model.show, letters: nil) else { return XCTFail("nothing to write") }
        guard case .cannot = ChatGraphic.of(m(1), show: nil, letters: nil) else { return XCTFail("nothing to write it in") }
    }

    func testAMessageTakenAwayLeavesTheAirTheScenesAndWhatIsKept() async throws {
        let model = ShellModel()
        model.pageDefaults = try XCTUnwrap(UserDefaults(suiteName: "nbe.chat.\(UUID().uuidString)"))
        model.loadFixture()
        model.heard(ChatFrame(rooms: open, add: [m(1, "one"), m(2, "two", author: "b"), m(3, "three")]))
        let pages = try model.chat.messages.map { try XCTUnwrap(ChatGraphic.of($0, show: model.show, letters: nil).page) }
        for (message, page) in zip(model.chat.messages, pages) { XCTAssertTrue(model.using(message, as: page)) }
        // One is on the air over every scene and kept, three comes with a scene.
        let item = try XCTUnwrap(model.show?.rundown?.items.first?.id)
        let up: [String: Any] = ["elementId": "graphic", "templateId": pages[0].templateId, "fields": pages[0].values]
        model.show?.graphics = [try JSONDecoder().decode(ShowStateView.Graphic.self, from: JSONSerialization.data(withJSONObject: up))]
        model.show?.give([.init(templateId: pages[2].templateId, fields: pages[2].values)], to: item)
        model.keepPage(pages[0])
        model.keepPage(pages[1])

        let before = try XCTUnwrap(model.show)

        model.heard(ChatFrame(rooms: open, gone: [.init(key: "twitch:2", n: 9)]))
        await settle(model, 0)
        XCTAssertEqual(model.fixtureSent, [], "it was not up")
        XCTAssertEqual(model.graphicPages, [pages[0]])
        XCTAssertFalse(model.using(m(2, "two", author: "b"), as: pages[1]), "a press that comes too late")
        model.heard(ChatFrame(rooms: open, gone: [.init(key: "twitch:@a", n: 10)]))
        await settle(model, 2)
        XCTAssertEqual(model.fixtureSent.count, 2)
        XCTAssertTrue(model.fixtureSent.contains(.graphicHide(templateId: pages[0].templateId)), "off the air")
        XCTAssertTrue(model.fixtureSent.contains(.rundownGraphic(itemId: item, templateId: pages[2].templateId, fields: nil)), "and out of its scene")
        XCTAssertEqual(model.graphicPages, [])
        model.heard(ChatFrame(rooms: open, gone: [.init(key: "twitch:@a", n: 11)]))
        await settle(model, 0)
        XCTAssertEqual(model.fixtureSent.count, 2, "once")
        // An undo, or a press that was on its way, brings them back.
        model.show = before
        await settle(model, 4)
        XCTAssertEqual(model.fixtureSent.count, 4)

        // A board that was closed meanwhile knows what they were, also when
        // it hears of it before the show is loaded.
        let next = ShellModel()
        next.pageDefaults = model.pageDefaults
        next.loadFixture()
        next.show = before
        await settle(next, 2)
        XCTAssertEqual(next.fixtureSent.count, 2)
    }

    /// v0.4.46 row 77: no key of the recall strip brings it back.
    func testAMessageTakenAwayLeavesTheSlotsAndWhatGKnows() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "nbe.chat.\(UUID().uuidString)"))
        let model = ShellModel()
        model.pageDefaults = defaults
        model.loadFixture()
        model.show?.graphics = []
        let one = m(1, "one"), two = m(2, "two", author: "b")
        model.heard(ChatFrame(rooms: open, add: [one, two]))
        let pages = try [one, two].map { try XCTUnwrap(ChatGraphic.of($0, show: model.show, letters: nil).page) }
        XCTAssertTrue(model.using(one, as: pages[0]))
        XCTAssertTrue(model.using(two, as: pages[1]))
        model.putInSlot(.graphic(pages[0]), 0)
        model.putInSlot(.graphic(pages[1]), 1)
        model.putInSlot(.sound("hit_soft"), 2)
        // G took the first off its scene, put the second up with another, and
        // the first for its seconds.
        var memory = SceneGraphic.Memory()
        memory.taken = ["B2": .init(page: pages[0], seconds: nil), "B3": .init(page: pages[1], seconds: nil)]
        memory.given = ["C1": pages[0]]
        memory.timed = pages[0]
        model.remember(memory)

        model.heard(ChatFrame(rooms: open, gone: [.init(key: "twitch:1", n: 9)]))
        XCTAssertEqual(Array(model.slots.prefix(3)), [nil, .graphic(pages[1]), .sound("hit_soft")])
        XCTAssertEqual(model.graphicKey.taken.keys.sorted(), ["B3"])
        XCTAssertEqual(model.graphicKey.given, [:])
        XCTAssertNil(model.graphicKey.timed)
        XCTAssertEqual(SlotStore.load(packagePath: model.status.package?.path, from: defaults), model.slots, "nor after the board was closed")
        // It was in the hand, or under G, at that moment.
        model.putInSlot(.graphic(pages[0]), 4)
        model.remember(memory)
        XCTAssertNil(model.slots[4])
        XCTAssertNil(model.graphicKey.taken["B2"])

        // A board that was closed meanwhile.
        SlotStore.save([.graphic(pages[0])], packagePath: model.status.package?.path, to: defaults)
        let next = ShellModel()
        next.pageDefaults = defaults
        next.loadFixture()
        XCTAssertEqual(next.slots[0], nil)
    }

    func testAMessageThatCanStillAirIsRememberedHoweverManyCameAfterIt() async throws {
        let model = ShellModel()
        model.pageDefaults = try XCTUnwrap(UserDefaults(suiteName: "nbe.chat.\(UUID().uuidString)"))
        model.loadFixture()
        let early = [m(1, "one"), m(2, "two"), m(3, "three")]
        let pages = try early.map { try XCTUnwrap(ChatGraphic.of($0, show: model.show, letters: nil).page) }
        for (message, page) in zip(early, pages) { XCTAssertTrue(model.using(message, as: page)) }
        // One in a slot, one that G can bring back, one that a scene has.
        let item = try XCTUnwrap(model.show?.rundown?.items.first?.id)
        model.putInSlot(.graphic(pages[0]), 0)
        var memory = SceneGraphic.Memory()
        memory.taken = ["B2": .init(page: pages[1], seconds: nil)]
        model.remember(memory)
        model.show?.give([.init(templateId: pages[2].templateId, fields: pages[2].values)], to: item)
        for i in 4...(ChatLog.held + 20) {
            let next = m(i, "message \(i)", author: "b")
            XCTAssertTrue(model.using(next, as: try XCTUnwrap(ChatGraphic.of(next, show: model.show, letters: nil).page)))
        }
        model.heard(ChatFrame(rooms: open, gone: (1...3).map { .init(key: "twitch:\($0)", n: 9_000) }))
        XCTAssertNil(model.slots[0])
        XCTAssertEqual(model.graphicKey.taken, [:])
        await settle(model, 1)
        XCTAssertEqual(model.fixtureSent, [.rundownGraphic(itemId: item, templateId: pages[2].templateId, fields: nil)])
    }

    func testABoardThatHearsOfItBeforeTheShowIsLoadedAppliesIt() async throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "nbe.chat.\(UUID().uuidString)"))
        let first = ShellModel()
        first.pageDefaults = defaults
        first.loadFixture()
        let message = m(1, "one"), page = try XCTUnwrap(ChatGraphic.of(message, show: first.show, letters: nil).page)
        XCTAssertTrue(first.using(message, as: page))
        first.keepPage(page)
        let next = ShellModel()
        next.pageDefaults = defaults
        next.heard(ChatFrame(fresh: true, rooms: open, gone: [.init(key: "twitch:1", n: 8)]))
        next.loadFixture()
        XCTAssertEqual(next.graphicPages, [], "it is kept no longer")
        let up: [String: Any] = ["elementId": "graphic", "templateId": page.templateId, "fields": page.values]
        next.show?.graphics = [try JSONDecoder().decode(ShowStateView.Graphic.self, from: JSONSerialization.data(withJSONObject: up))]
        await settle(next, 1)
        XCTAssertEqual(next.fixtureSent, [.graphicHide(templateId: page.templateId)])
    }

    func testItIsTakenDownUntilTheShowHasItNoMore() async {
        let a = ShellCommand.graphicHide(templateId: "a"), b = ShellCommand.breakingHide
        // Each goes at the try it is given here; the first `held` of `a` are not sent.
        func run(_ needs: [(ShellCommand, Int)], held: Int = 0) async -> (down: Bool, sent: [ShellCommand]) {
            var left = needs, sent: [ShellCommand] = [], held = held
            let down = await TakeDown.until({ left.map(\.0) }, pause: .zero) { command in
                if command == a, held > 0 {
                    held -= 1
                    return false
                }
                sent.append(command)
                let i = left.firstIndex { $0.0 == command }!
                left[i].1 -= 1
                if left[i].1 == 0 { left.remove(at: i) }
                return true
            }
            return (down, sent)
        }
        let once = await run([(a, 1), (b, 1)]), late = await run([(a, 5)], held: 20), never = await run([(a, 6), (b, 2)]), none = await run([])
        let cannot = await run([(a, 1), (b, 2)], held: 1000)
        let both = await run([(a, 3), (b, 2)])
        XCTAssertEqual([once.sent, late.sent], [[a, b], Array(repeating: a, count: 5)])
        XCTAssertEqual(both.sent, [a, b, a, b, a], "each in its turn")
        XCTAssertTrue(once.down && late.down && none.down)
        XCTAssertFalse(never.down, "and the operator is told")
        XCTAssertEqual([never.sent.filter { $0 == a }.count, never.sent.filter { $0 == b }.count], [5, 2], "the other does not wait for it")
        XCTAssertFalse(cannot.down, "one that cannot be sent is not waited for without end")
        XCTAssertEqual(cannot.sent, [b, b])
    }

    func testOneThatMayHaveBeenTakenAwayUnheardIsNotUsed() {
        let model = ShellModel()
        model.loadFixture()
        let page = GraphicPage(templateId: "t", values: [:])
        model.heard(ChatFrame(rooms: open, add: (1...250).map { m($0) }))
        XCTAssertTrue(model.using(m(1), as: page), "no longer listed, and nobody took it away")
        // The chat was cut off, and begins anew.
        model.heard(ChatFrame(fresh: true, rooms: open))
        model.heard(ChatFrame(fresh: true, rooms: open))
        XCTAssertFalse(model.using(m(250), as: page), "also when it begins anew twice")
        model.heard(ChatFrame(fresh: true, rooms: open, add: [m(260), m(261)]))
        XCTAssertEqual([259, 260, 261].map { model.using(m($0), as: page) }, [false, true, true])
    }

    func testAGapInOnePlaceSaysNothingForTheOthers() {
        func y(_ n: Int) -> ChatFrame.Message { .init(id: "youtube:\(n)", n: n, place: "youtube", author: "youtube:@a", name: "Ana", text: "hi") }
        let log = ChatLog()
        log.heard(ChatFrame(rooms: open, add: [m(1), y(2), m(3), y(4)]))
        XCTAssertEqual([m(1), y(2), m(3), y(4)].map(log.mayUse), [true, true, true, true])
        // YouTube's was cut off: its messages are not in the list told anew.
        log.heard(ChatFrame(fresh: true, rooms: open, add: [m(1), m(3)]))
        XCTAssertEqual([m(1), y(2), m(3), y(4), y(5)].map(log.mayUse), [true, false, true, false, true])
        log.heard(ChatFrame(fresh: true, rooms: open, add: [m(3), y(6)]))
        XCTAssertEqual([m(1), m(3), y(5), y(6)].map(log.mayUse), [false, true, false, true])
    }

    func testWhatIsTypedIsGivenAndTheKeyOnlyOnce() {
        let there = ChatFrame.Room(place: "youtube", channel: "@me", state: "open")
        XCTAssertNil(ChatPlaces.save("youtube", typed: " ", key: "", room: there), "nothing typed leaves no chat")
        XCTAssertEqual(ChatPlaces.save("youtube", typed: " @you ", key: "", room: there), .chatSet(place: "youtube", channel: "@you"))
        XCTAssertEqual(ChatPlaces.save("youtube", typed: "", key: " k\n", room: there), .chatSet(place: "youtube", channel: "@me", key: "k"))
        XCTAssertEqual(ChatPlaces.save("youtube", typed: "", key: "k", room: nil), .chatSet(place: "youtube", channel: "", key: "k"))
        let bad = ErrorBody(code: "E_BAD_PAYLOAD", message: "x"), disk = ErrorBody(code: "E_DISK", message: "no room")
        XCTAssertTrue(ChatPlaces.refused("youtube", bad, keyed: false).contains("key of your own"))
        XCTAssertTrue(ChatPlaces.refused("youtube", bad, keyed: true).contains("@"))
        XCTAssertTrue(ChatPlaces.refused("twitch", bad, keyed: true).contains("twitch.tv/"))
        XCTAssertEqual(ChatPlaces.refused("twitch", disk, keyed: true), "no room")
    }

    func testARemovalIsRememberedForAMessageNoLongerListed() {
        let log = ChatLog()
        log.heard(ChatFrame(rooms: open, add: (1...250).map { m($0) }))
        XCTAssertFalse(log.took(m(1)), "listed no more, and not taken away")
        log.heard(ChatFrame(rooms: open, gone: [.init(key: "twitch:1", n: 300)]))
        XCTAssertTrue(log.took(m(1)))
        log.heard(ChatFrame(fresh: true, rooms: open, gone: (0..<520).map { .init(key: "twitch:x\($0)", n: 400) }))
        XCTAssertEqual(log.gone.count, 500)
    }

    func testAShowThatNamesOneFieldTwiceHasOne() {
        let twice = ShowStateView.Template(id: "t", kind: "lowerThirdHeadline", fields: [.init(name: "a", label: nil), .init(name: "a", label: "again")])
        XCTAssertEqual(GraphicControl.fields(twice).map(\.name), ["a"])
        var show = Fixture.show
        show.templates = [twice]
        XCTAssertEqual(ChatGraphic.of(m(1, "hi"), show: show, letters: nil).page?.values, ["a": "Ana: hi"])
    }

    private func settle(_ model: ShellModel, _ sent: Int) async {
        for _ in 0..<200 where model.fixtureSent.count < sent || sent == 0 { try? await Task.sleep(for: .milliseconds(1)) }
    }

    /// v0.4.46 row 78: a stranger's words are looked at once more.
    func testTheFirstPressLinesAMessageUpAndTheSecondPutsItOnTheAir() {
        let log = ChatLog(), at = Date(timeIntervalSince1970: 1_000)
        log.heard(ChatFrame(rooms: open, add: [m(1, "one"), m(2, "two")]))
        XCTAssertFalse(log.press(m(1, "one"), now: at))
        XCTAssertEqual(log.ready, m(1, "one").id)
        XCTAssertFalse(log.press(m(1, "one"), now: at + 0.2), "a double-click is one press")
        XCTAssertEqual(log.ready, m(1, "one").id)
        XCTAssertFalse(log.press(m(2, "two"), now: at + 5), "another is lined up in its place")
        XCTAssertTrue(log.press(m(2, "two"), now: at + 6))
        XCTAssertNil(log.ready)
        XCTAssertFalse(log.press(m(2, "two"), now: at + 7), "taken down and pressed again, it is lined up as at first")
        XCTAssertTrue(log.letGo())
        XCTAssertFalse(log.letGo())
        // Taken away by a moderator, it is not lined up any more.
        XCTAssertFalse(log.press(m(1, "one"), now: at + 8))
        log.heard(ChatFrame(rooms: open, gone: [.init(key: "twitch:1", n: 9)]))
        XCTAssertNil(log.ready)
    }

    func testTheTopBarSaysHowTheChatIs() {
        func cell(_ g: ChatGlance) -> TopBarCell { TopBar.chat(g) }
        XCTAssertEqual([cell(.init()).words, cell(.init()).keys], ["not connected", "Press to choose whose chat to read"])
        XCTAssertFalse(cell(.init()).present)
        let quiet = cell(.init(rooms: open)), new = cell(.init(rooms: open, new: true))
        XCTAssertTrue(quiet.present && quiet.alert == nil)
        XCTAssertEqual(new.line, .on(.gold))
        XCTAssertNotEqual(quiet.line, new.line)
        let gone = ChatFrame.Room(channel: "a", state: "away", why: "Twitch's chat cannot be reached")
        let waits = ChatFrame.Room(place: "youtube", channel: "@a", state: "joining", why: "Waits for your stream")
        let away = cell(.init(rooms: [gone]))
        XCTAssertEqual([away.words, away.alert == .warning ? "warns" : ""], ["Twitch's chat cannot be reached", "warns"])
        XCTAssertFalse(away.present)
        // One of two that is away is said, and the other's new messages light it still.
        let half = cell(.init(rooms: [waits, gone, open[0]], new: true))
        XCTAssertEqual([half.words, half.alert == .warning ? "warns" : ""], ["Twitch's chat cannot be reached", "warns"])
        XCTAssertTrue(half.present && half.line == .on(.gold))
        XCTAssertEqual([[waits], [waits, open[0]], [.init(channel: "a", state: "joining")]].map { cell(.init(rooms: $0)).words },
                       ["Waits for your stream", "open, nothing new", "joining"])
        XCTAssertEqual([ChatGlance(), .init(rooms: open)].map { TopBar.chat($0).opens }, [.chat, .chat])
        XCTAssertEqual([gone, waits, open[0]].map(ChatPlaces.words), ["Twitch's chat cannot be reached. It is tried again", "Waits for your stream", nil])
    }

    func testItIsNewUntilTheChatIsOpen() {
        let model = ShellModel()
        model.loadFixture()
        model.heard(ChatFrame(rooms: open))
        XCTAssertEqual(model.chatGlance, ChatGlance(rooms: open))
        model.heard(ChatFrame(rooms: open, add: [m(1)]))
        XCTAssertTrue(model.chatGlance.new)
        model.heard(ChatFrame(rooms: open))
        XCTAssertTrue(model.chatGlance.new, "still not read")
        model.readChat(true)
        XCTAssertFalse(model.chatGlance.new)
        model.heard(ChatFrame(rooms: open, add: [m(2)]))
        XCTAssertFalse(model.chatGlance.new, "read as it comes")
        model.readChat(false)
        model.heard(ChatFrame(rooms: open, add: [m(3)]))
        XCTAssertTrue(model.chatGlance.new)
        model.heard(ChatFrame(rooms: open, gone: [.init(key: "twitch:*", n: 4)]))
        XCTAssertFalse(model.chatGlance.new, "nothing left to read")
    }
}
