import NBEProtocol
@testable import NBEShell
import XCTest

/// Something by its name (v0.4.46 row 82): what is meant by a few letters, and
/// where it goes, which is never the air.
final class FindingTests: XCTestCase {
    private let ana = GraphicPage(templateId: "tpl_name", values: ["name": "Élodie Marchand", "role": "Reporter"])

    private func all(_ slots: [Kept?] = Array(repeating: nil, count: 8), for slot: Int? = nil, view: String? = "B2", preview: String? = "B3", on: Bool = true) -> [Found] {
        Found.all(show: Fixture.show, pages: [ana], slots: slots, slot: slot, viewItem: view, previewItem: on ? preview : nil, previewOn: on, rate: 30)
    }

    private func thing(_ name: String, number: Int? = nil, to: Found.To = .slot(0)) -> Found {
        Found(holds: .sound(name), name: name, what: "Sound", number: number, to: to)
    }

    private func found(_ typed: String, _ names: [String]) -> [String] { Found.find(typed, in: names.map { thing($0) }).map(\.name) }

    func testTheNearestNameIsFirst() {
        XCTAssertEqual(found("guest", ["Host and guest", "Guest list", "Guest"]), ["Guest", "Guest list", "Host and guest"], "the very one, then one that begins so, then a word of it")
        XCTAssertEqual(found("ho gu", ["Harbour", "Host and guest"]), ["Host and guest"], "each word begins one of its words")
        XCTAssertEqual(found("hag", ["Shaggy dog", "Host and guest"]), ["Host and guest", "Shaggy dog"], "its words' first letters, then anywhere in it")
        XCTAssertEqual(found("gu ho", ["Host and guest"]), [], "in their order")
        XCTAssertEqual(found("ELO", ["Élodie Marchand"]), ["Élodie Marchand"], "capitals and marks do not matter")
        XCTAssertEqual(found("a", ["Harbour", "Ana"]), ["Ana"], "one letter begins a word")
        XCTAssertEqual(found("  ", ["Ana"]), [])
        XCTAssertEqual(found("zz", ["Ana"]), [])
        XCTAssertEqual(found("open", ["Open one", "Open two"]), ["Open one", "Open two"], "as they stand when they are as near")
        XCTAssertEqual(found("sou", ["Ana", "Sour note"]), ["Sour note", "Ana"], "all there are of a kind, after a name that begins so")
    }

    func testANumberIsTheOneThatIsSeenOnIt() {
        let things = [thing("Ten to 2", number: 1), thing("Close", number: 12), thing("Field", number: 2), thing("Ana")]
        XCTAssertEqual(Found.find("2", in: things).map(\.name), ["Field", "Ten to 2"])
        XCTAssertEqual(Found.find("1", in: things).map(\.name), ["Ten to 2", "Close"], "then those that begin with it")
    }

    func testWhatCanGoNowhereSaysWhyAndIsLast() {
        XCTAssertEqual(Found.find("cl", in: [thing("Close", to: .nowhere("Its file is missing")), thing("Quiet club")]).map(\.name), ["Quiet club", "Close"])
        let one = { (id: String) in self.all().first { $0.id == "\(id)" }!.to }
        XCTAssertEqual(one("\(Kept.scene("B2"))"), .nowhere("It is on the air"))
        XCTAssertEqual(one("\(Kept.scene("B3"))"), .nowhere("It is in the Preview"))
        XCTAssertEqual(one("\(Kept.scene("C2"))"), .nowhere("Its file is missing"))
    }

    /// The whole picture waits in the Preview; everything else, and all of it
    /// with the Preview off, goes on the first key that is empty.
    func testNothingThatIsFoundGoesOnTheAir() {
        func to(_ kept: Kept, _ list: [Found]) -> Found.To? { list.first { $0.holds == kept }?.to }
        var slots = [Kept?](repeating: nil, count: 8)
        slots[0] = .overlay("bug")
        let now = all(slots)
        XCTAssertEqual(to(.scene("A2"), now), .preview)
        XCTAssertEqual(to(.media("leaf"), now), .preview)
        XCTAssertEqual(to(.sound("hit_soft"), now), .slot(1), "Q is taken: W")
        XCTAssertEqual(to(.graphic(ana), now), .slot(1))
        XCTAssertEqual(to(.routine("1"), now), .slot(1))
        XCTAssertEqual(to(.overlay("bug"), now), .nowhere("It is on the Q key"))
        XCTAssertEqual(to(.overlay("lt1"), now), .slot(1))

        let off = all(slots, on: false)
        XCTAssertTrue(off.allSatisfy { $0.to != .preview }, "with the Preview off a press of a scene is the air's: a key, then")
        XCTAssertEqual(to(.scene("A2"), off), .slot(1))
        XCTAssertEqual(to(.media("leaf"), off), .slot(1))

        XCTAssertTrue(all(slots, for: 3).allSatisfy { $0.to == .slot(3) }, "looked for one key: it goes on that one")
        let full = all((0..<8).map { .sound("s\($0)") })
        XCTAssertEqual(to(.sound("hit_soft"), full), .nowhere(Found.full), "none is thrown out unasked")
        XCTAssertEqual(to(.scene("A2"), full), .preview)
        XCTAssertEqual(Found.all(show: nil, pages: [], slots: slots, slot: nil, viewItem: nil, previewItem: nil, previewOn: true, rate: 30), [])
    }

    /// Those that come next are nearer than those that have been.
    func testTheScenesAfterTheOneOnTheAirComeFirst() {
        func ids(_ list: [Found]) -> [String] { list.compactMap { if case .scene(let i) = $0.holds { i } else { nil } } }
        XCTAssertEqual(ids(all()), ["B3", "C1", "C2", "A1", "A2", "B2"])
        XCTAssertEqual(ids(all(view: nil)).first, "A1")
    }

    /// The budget: anything there is is first by three letters of its own
    /// name, or by its number; of two that have one name, Tab goes to the other.
    func testAnythingIsFirstByThreeLetters() {
        let show = all()
        for f in show {
            if case .nowhere = f.to { continue }
            let words = Found.words(f.name)
            let ways = words.map { String($0.prefix(3)) } + [String(words.joined().prefix(3)), f.number.map(String.init)].compactMap { $0 }
            let twin = show.contains { $0.id != f.id && Found.words($0.name) == words }
            XCTAssertTrue(ways.contains { Found.find($0, in: show).prefix(twin ? 2 : 1).contains { $0.id == f.id } }, "\(f.id) \(f.name): \(ways)")
        }
    }

    func testTheListGoesRoundAndTheNextOneIsTyped() {
        var s = Search(typed: "op", slot: nil)
        s.step(1, of: 3); XCTAssertEqual(s.chosen, 1)
        s.step(1, of: 3); s.step(1, of: 3); XCTAssertEqual(s.chosen, 0)
        s.step(-1, of: 3); XCTAssertEqual(s.chosen, 2)
        s.step(1, of: 2); XCTAssertEqual(s.chosen, 0, "the list has become shorter")
        s.step(1, of: 0); XCTAssertEqual(s.chosen, 0)
        s.asked = 4
        let next = s.after("Hit soft is on the Q key. Another?")
        XCTAssertEqual([next.typed, next.told], ["", "Hit soft is on the Q key. Another?"])
        XCTAssertEqual(next.asked, 4, "its field has the keyboard already")
    }

    func testTheKeyAndTheLettersOnItsHeels() {
        XCTAssertEqual(BoardKey.of(characters: "/", isRepeat: false, menuModifier: false), .find)
        let act = { (show: ShowStateView?) in KeyAction.of(.find, show: show, viewItem: nil, previewItem: nil, previewOn: true, transition: .cut) { _ in true } }
        XCTAssertEqual(act(Fixture.show), .find)
        XCTAssertEqual(act(nil), .nothing("Open a show first"))
        // "/sam", faster than its field has the keyboard: no slate, no mute.
        var t = TypingGuard()
        XCTAssertTrue(t.isPress(.find, at: 10))
        for (key, at) in [(BoardKey.slate, 10.05), (.slot(0), 10.4), (.mute, 10.9), (.scene(2), 11.4)] { XCTAssertFalse(t.isPress(key, at: at)) }
        t.field(ends: true, at: 12)
        XCTAssertTrue(t.isPress(.slate, at: 12.1), "Escape, then S")
    }
}
