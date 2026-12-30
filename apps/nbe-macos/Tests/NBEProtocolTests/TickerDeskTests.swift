import XCTest
@testable import NBEShell
@testable import NBEProtocol

/// SPEC v0.4.46 row 71: what the ticker says, on the board.
final class TickerDeskTests: XCTestCase {
    private typealias Ticker = ShowStateView.Ticker
    private let news = [Ticker.News(id: "p:1", "Storm", from: "The Post"), Ticker.News(id: "c:1", "Ferry", from: "City", skipped: true, on: false),
                        Ticker.News(id: "p:2", "Bridge", from: "The Post", on: false)]

    func testItIsReadAsTheControlPlaneSendsIt() throws {
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"""
        {"ticker":{"source":"mixed","mine":[{"text":"Mine","breaking":true,"endsAtMs":null}],"news":[{"id":"f:a","text":"Storm","feed":"f","from":"The Post","skipped":true,"on":false}],
                   "lines":1,"breaking":true,"speed":6,"showSpeed":4,"paused":true,"way":"flip","overlays":["ol_ticker"]},
         "feeds":[{"id":"f","url":"https://post.example/rss","name":"The Post","on":true,"state":"away","why":"it cannot be reached","headlines":3}]}
        """#.utf8))
        XCTAssertEqual(show.ticker, Ticker(source: .mixed, mine: [.init("Mine", breaking: true)], news: [.init(id: "f:a", "Storm", from: "The Post", skipped: true, on: false)],
                                           breaking: true, speed: 6, showSpeed: 4, paused: true, way: .flip, overlays: ["ol_ticker"]))
        XCTAssertEqual(show.feeds, [.init(id: "f", url: "https://post.example/rss", name: "The Post", state: "away", why: "it cannot be reached", headlines: 3)])
        XCTAssertNil(try JSONDecoder().decode(ShowStateView.self, from: Data(#"{"ticker":null}"#.utf8)).ticker, "a show without one")
    }

    func testTheListIsOfTheSourceThatIsChosenAndSaysWhatGoes() {
        var t = Ticker(mine: [.init("One"), .init("Two")], news: news)
        let said = { TickerDesk.rows(t).map { "\($0.text) \($0.state)" } }
        XCTAssertEqual(said(), ["One goes", "Two goes"])
        t.source = .rss
        XCTAssertEqual(said(), ["Storm goes", "Ferry out", "Bridge waits"])
        t.source = .mixed
        XCTAssertEqual(said(), ["One goes", "Two goes", "Storm goes", "Ferry out", "Bridge waits"])
        (t.mine, t.breaking) = ([.init("One"), .init("Shut", breaking: true)], true)
        XCTAssertEqual(said(), ["Shut goes", "One waits", "Storm waits", "Ferry out", "Bridge waits"])
        t.source = .rss
        XCTAssertEqual(said().first, "Shut goes", "what is breaking is there whatever is chosen")
    }

    func testAPressTakesALineOutAndLeavesAHeadlineOutOrPutsItBack() {
        let now = Date(timeIntervalSince1970: 1000)
        let t = Ticker(source: .mixed, mine: [.init("One"), .init("Two", endsAtMs: 1_030_500), .init("Shut", breaking: true)], news: news, breaking: true)
        let press = { (text: String) in TickerDesk.rows(t).first { $0.text == text }.map { TickerDesk.press($0, t, now: now) } }
        XCTAssertEqual(press("One"), .tickerOverride(items: [.init("Two", ttlSec: 31), .init("Shut", breaking: true)]), "one that ends still does")
        XCTAssertEqual(press("Shut"), .tickerOverride(items: [.init("One"), .init("Two", ttlSec: 31)]))
        XCTAssertEqual(press("Storm"), .tickerSkip(id: "p:1", skipped: true))
        XCTAssertEqual(press("Ferry"), .tickerSkip(id: "c:1", skipped: false))
    }

    func testWhatIsTypedGoesAfterTheRestAndWhatIsBreakingBeforeIt() {
        let t = Ticker(mine: [.init("One")])
        XCTAssertEqual(TickerDesk.say(" Two \n\n  Three\r\n", t), .tickerOverride(items: [.init("Two"), .init("Three")], mode: .append), "each line pasted is one of its own")
        XCTAssertEqual(TickerDesk.say("Shut", breaking: true, t), .tickerOverride(items: [.init("Shut", breaking: true)], mode: .prepend))
        XCTAssertNil(TickerDesk.say("  \n ", t))
        XCTAssertNotNil(TickerDesk.say(String(repeating: "a", count: 120), t))
        XCTAssertNil(TickerDesk.say(String(repeating: "a", count: 121), t))
        XCTAssertEqual(TickerDesk.problem(String(repeating: "a", count: 121), t), "121 letters: a line has 120 at the most")
        XCTAssertEqual(TickerDesk.problem("x", Ticker(mine: (0..<30).map { .init("\($0)") })), "30 lines at the most: take some out")
    }

    func testItSaysWhyNothingIsSeen() {
        let feed = ShowStateView.Feed(id: "f", url: "https://post.example/rss", name: "The Post")
        var t = Ticker(mine: [.init("One")], overlays: ["ol_ticker"])
        let words = { (visible: Set<String>, feeds: [ShowStateView.Feed]?) in TickerDesk.words(t, visible: visible, feeds: feeds) }
        XCTAssertEqual(words(["ol_logo"], []), "Off the air: press TICKER above")
        XCTAssertNil(words(["ol_ticker"], []))
        t.source = .mixed
        XCTAssertEqual(words(["ol_ticker"], []), "The news is of the feeds you give it: press FEEDS")
        XCTAssertNil(words(["ol_ticker"], nil), "whoever may not choose them is not sent to them")
        XCTAssertEqual(words(["ol_ticker"], [.init(id: "f", url: "", name: "", on: false, state: "off")]), "No feed is on: press FEEDS")
        XCTAssertNil(words(["ol_ticker"], [feed]))
        t = Ticker()
        XCTAssertEqual(words([], []), "Nothing here: it says what the show gives it", "one that is in a scene is on the air with it")
    }

    func testTheFaderGoesOverTheSpeedsThatAreRead() {
        XCTAssertEqual([1.0, 16, 40, 0].map(TickerDesk.place), [0, 1, 1, 0])
        XCTAssertEqual([-1.0, 0, 0.2, 1, 3].map(TickerDesk.speed(at:)), [1, 1, 4, 16, 16])
        for s in 1...16 { XCTAssertEqual(TickerDesk.speed(at: TickerDesk.place(Double(s))), s) }
        XCTAssertEqual(ShellCommand.tickerSet(.speed(nil)).payload, ["speed": .null], "the show's own")
    }

    func testAFeedSaysHowItIs() {
        let now = Date(timeIntervalSince1970: 10_000)
        let feed = { (on: Bool, state: String, why: String?, ago: Double?, n: Int) in
            TickerDesk.words(.init(id: "f", url: "https://post.example/rss", name: "The Post", on: on, state: state, why: why, readAt: ago.map { (10_000 - $0) * 1000 }, headlines: n), now: now)
        }
        XCTAssertEqual(feed(true, "open", nil, 20, 1), "1 headline, read just now")
        XCTAssertEqual(feed(true, "open", nil, 200, 12), "12 headlines, read 3 min ago")
        XCTAssertEqual(feed(true, "reading", nil, nil, 0), "Reading\u{2026}")
        XCTAssertEqual(feed(true, "away", "it cannot be reached", nil, 0), "It cannot be reached. It is tried again")
        XCTAssertEqual(feed(true, "away", "it cannot be reached", 7300, 12), "It cannot be reached. It is tried again; 12 headlines of 2 h ago stay")
        XCTAssertEqual(feed(false, "off", nil, 20, 3), "Off")
        let light = { (states: [String]) in TickerDesk.light(states.map { .init(id: $0, url: "", name: "", on: $0 != "off", state: $0) }) }
        XCTAssertEqual([["open", "away"], ["open", "reading"], ["open", "off"], ["off"], []].map(light), [.bead(.orange), .bead(.white), .bead(.green), .dark, .dark])
    }

    func testNothingScrollsTheListTurns() {
        XCTAssertEqual(TickerDesk.shown(5, fit: 9, from: 0), 0..<5)
        XCTAssertEqual(TickerDesk.shown(20, fit: 6, from: 0), 0..<6)
        XCTAssertEqual(TickerDesk.shown(20, fit: 6, from: 18), 14..<20, "the last page is full")
        XCTAssertEqual(TickerDesk.shown(4, fit: 6, from: 18), 0..<4, "a list that got shorter is there")
        XCTAssertEqual(TickerDesk.shown(4, fit: 0, from: -3), 0..<1)
        XCTAssertEqual(TickerDesk.shown(0, fit: 6, from: 0), 0..<0)
    }
}
