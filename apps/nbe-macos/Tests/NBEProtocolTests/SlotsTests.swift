import CoreGraphics
import Foundation
import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// Fast recall (spec v0.4.46 row 77; sheet 3 B9): G, eight slots and C. What
/// each press sends, what each key says of itself, what is kept for which
/// show, and which letters are no presses.
final class SlotsTests: XCTestCase {
    /// Row 78: the red edge is on what the viewers see at once, and on nothing else.
    func testASlotSaysWhetherItsPressIsSeenAtOnce() {
        func slot(_ holds: Kept?, _ role: BoardRole, _ does: RecallSlot.Does) -> RecallSlot {
            RecallSlot(id: 0, holds: holds, name: "", symbol: "", role: role, does: does, help: "")
        }
        let show = ShellCommand.overlayShow(overlayId: "bug"), media = AddSource(kind: .media, source: "leaf", name: "Leaf", title: "Leaf")
        func airs(_ s: RecallSlot) -> [Bool] { [true, false].map { s.airs(previewOn: $0) } }
        XCTAssertEqual(airs(slot(.overlay("bug"), .neutral, .send(show))), [true, true])
        XCTAssertEqual(airs(slot(.overlay("bug"), .onAir, .send(show))), [false, false], "the press takes it down")
        XCTAssertEqual(airs(slot(.media("leaf"), .neutral, .cue(media))), [false, true], "to the Preview, while it is on")
        XCTAssertEqual(airs(slot(.media("leaf"), .done, .find("leaf"))), [false, false])
        XCTAssertEqual(airs(slot(.sound("hit"), .neutral, .send(.soundboardPlay(assetId: "hit")))), [false, false])
        XCTAssertEqual(airs(slot(nil, .done, .nothing(""))), [false, false])
    }

    private let ana = GraphicPage(templateId: "tpl_name", values: ["name": "Ana Ruiz", "role": "Reporter, Lisbon"])
    private let ben = GraphicPage(templateId: "tpl_name", values: ["name": "Ben Ode", "role": "Economist"])
    /// Nothing up by hand, nothing given to a scene.
    private var show: ShowStateView = {
        var s = Fixture.show
        s.graphics = []
        s.breakingVisible = false
        return s
    }()

    private func now(_ show: ShowStateView? = nil, visible: Set<String> = [], playing: Set<String> = [], view: String? = "B2", preview: String? = "B3",
                     previewOn: Bool = true, seconds onAir: Double? = 5, timed: Double? = nil) -> SlotsNow {
        SlotsNow(show: show ?? self.show, visible: visible, playing: playing, viewItem: view, previewItem: preview, previewOn: previewOn, onAirSeconds: onAir, seconds: timed)
    }

    private func slot(_ kept: Kept?, _ now: SlotsNow) -> RecallSlot { RecallSlot.all([kept], now, rate: 30)[0] }

    /// The show once `page` came with `item`.
    private func given(_ page: GraphicPage, to item: String, seconds: Double? = nil) -> ShowStateView {
        with { $0.give([.init(templateId: page.templateId, fields: page.values, seconds: seconds)], to: item) }
    }

    private func with(_ change: (inout ShowStateView) -> Void) -> ShowStateView {
        var s = show
        change(&s)
        return s
    }

    // MARK: Whole pictures wait, what goes over them goes at once

    func testWhatCoversThePictureGoesToThePreviewAndTheRestAtOnce() {
        guard case .cue(let source) = slot(.media("field_report"), now()).does else { return XCTFail("a video waits in the Preview") }
        XCTAssertEqual(source.source, "field_report")
        guard case .click(let item) = slot(.scene("C1"), now()).does else { return XCTFail("a scene goes where a click on its tile sends it") }
        XCTAssertEqual(item.id, "C1")
        XCTAssertEqual(slot(.graphic(ana), now()).does, .send(.graphicShow(templateId: "tpl_name", fields: ana.values)))
        XCTAssertEqual(slot(.sound("hit_soft"), now()).does, .send(.soundboardPlay(assetId: "hit_soft")))
        XCTAssertEqual(slot(.overlay("bug"), now()).does, .send(.overlayShow(overlayId: "bug")))
        XCTAssertEqual(slot(.routine("1"), now()).does, .send(.routineRun(id: "1")))
        XCTAssertTrue(slot(.media("field_report"), now()).help.contains("to the Preview"))
        XCTAssertTrue(slot(.media("field_report"), now(previewOn: false)).help.contains("ON AIR"), "with the Preview off it says where it goes")
    }

    func testTheSameKeyTakesItOffAgain() {
        let up = with { $0.graphics = [.init(elementId: "e", templateId: "tpl_name", fields: ana.values.mapValues { .string($0) })] }
        let one = slot(.graphic(ana), now(up))
        XCTAssertEqual(one.role, .onAir)
        XCTAssertEqual(one.does, .send(.graphicHide(templateId: "tpl_name")))
        XCTAssertEqual(slot(.graphic(ben), now(up)).does, .send(.graphicShow(templateId: "tpl_name", fields: ben.values)), "another name takes its place")
        XCTAssertEqual(slot(.sound("bed_news"), now(playing: ["bed_news"])).does, .send(.soundboardStop(assetId: "bed_news")))
        XCTAssertEqual(slot(.sound("bed_news"), now(playing: ["bed_news"])).role, .onAir)
        XCTAssertEqual(slot(.overlay("bug"), now(visible: ["bug"])).does, .send(.overlayHide(overlayId: "bug")))
    }

    func testASlotIsGoldOnAirGreenInThePreviewAndDarkWhenItCanDoNothing() {
        XCTAssertEqual(slot(.scene("B2"), now()).role, .onAir)
        XCTAssertEqual(slot(.scene("B3"), now()).role, .next)
        XCTAssertEqual(slot(.scene("B3"), now(previewOn: false)).role, .neutral, "with the Preview off nothing waits in it")
        XCTAssertEqual(slot(.graphic(ana), now(given(ana, to: "B3"))).role, .next, "it waits with the scene in the Preview")
        for gone in [Kept.graphic(GraphicPage(templateId: "tpl_old", values: ["name": "Ana"])), .media("old"), .sound("old"), .routine("9"), .overlay("old"), .scene("Z9")] {
            let s = slot(gone, now())
            XCTAssertEqual(s.role, .done, "\(gone)")
            guard case .nothing(let why) = s.does else { return XCTFail("\(gone) is not in the show") }
            XCTAssertTrue(why.hasSuffix("is not in this show any more"), why)
        }
        guard case .nothing(let why) = slot(nil, now()).does else { return XCTFail("empty") }
        XCTAssertEqual(why, "Nothing is in Q yet: click it and choose")
    }

    func testAMissingFileIsAskedForNotPutOnAir() {
        var lost = with { $0.media = [.init(id: "lost", kind: "video", state: "missing")] }
        XCTAssertEqual(slot(.media("lost"), now(lost)).does, .nothing("Lost is missing"), "a control plane that does not say where it was")
        lost.missing = [.init(id: "lost", kind: "video", source: "media/lost.mp4")]
        XCTAssertEqual(slot(.media("lost"), now(lost)).does, .find("lost"))
        XCTAssertEqual(slot(.media("lost"), now(lost)).role, .done)
    }

    // MARK: Kept for its show, moved by nobody

    func testTheSlotsAreKeptByShowAndAnotherShowsAreEmpty() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "nbe.slots.tests"))
        defer { defaults.removePersistentDomain(forName: "nbe.slots.tests") }
        let kept: [Kept?] = [.graphic(ana), nil, .media("m"), .sound("s"), .routine("1"), .overlay("o"), .scene("A1"), nil]
        SlotStore.save(kept, packagePath: "/shows/a", to: defaults)
        XCTAssertEqual(SlotStore.load(packagePath: "/shows/a", from: defaults), kept)
        XCTAssertEqual(SlotStore.load(packagePath: "/shows/b", from: defaults), Array(repeating: nil, count: 8), "a new show's are empty")
        XCTAssertEqual(SlotStore.load(packagePath: nil, from: defaults).count, 8)
        defaults.set(Data("[]".utf8), forKey: "nbe.slots./shows/c")
        XCTAssertEqual(SlotStore.load(packagePath: "/shows/c", from: defaults).count, 8, "always eight")
    }

    func testEverythingOnePressDoesSomethingWithCanBeChosen() {
        let groups = RecallSlot.choices(show: show, pages: [ana, GraphicPage(templateId: "tpl_old", values: [:])], rate: 30)
        XCTAssertEqual(groups.map(\.title), ["Graphics", "Media", "Sounds", "Routines", "Overlays", "Scenes"])
        XCTAssertEqual(groups[0].choices.map(\.name), ["Ana Ruiz \u{2014} Reporter, Lisbon"], "not one whose template has left the show")
        for c in groups.flatMap(\.choices) { XCTAssertNotEqual(slot(c.holds, now()).name, "", c.name) }
        XCTAssertEqual(RecallSlot.choices(show: nil, pages: [], rate: 30), [])
    }

    // MARK: G

    private func press(_ m: SceneGraphic.Memory, _ n: SlotsNow, _ inputs: [InputRow] = []) -> SceneGraphic { .of(m, n, inputs: inputs) }

    func testGTakesTheScenesGraphicDownAndPutsItUpAgain() {
        let up = press(.init(), now(given(ana, to: "B2")))
        XCTAssertEqual(up.title, "Ana Ruiz")
        XCTAssertTrue(up.isUp)
        XCTAssertEqual(up.press, .rundownGraphic(itemId: "B2", templateId: "tpl_name", fields: nil))
        // It is off the scene now, and G knows what it took.
        let down = press(up.after, now())
        XCTAssertFalse(down.isUp)
        XCTAssertEqual(down.press, .rundownGraphic(itemId: "B2", templateId: "tpl_name", fields: ana.values), "back with its scene, so it leaves with it")
        XCTAssertNil(press(up.after, now(view: "C1")).press, "another scene has nothing of it")
    }

    func testAGraphicWhoseTimeIsUpComesBackForItsSeconds() {
        let show = given(ana, to: "B2", seconds: 6)
        XCTAssertTrue(press(.init(), now(show, seconds: 3)).isUp)
        let late = press(.init(), now(show, seconds: 60))
        XCTAssertFalse(late.isUp)
        XCTAssertEqual(late.press, .graphicShow(templateId: "tpl_name", fields: ana.values, seconds: 6))
        var there = show
        there.graphics = [.init(elementId: "e", templateId: "tpl_name", fields: ana.values.mapValues { .string($0) })]
        XCTAssertEqual(press(late.after, now(there, seconds: 62)).press, .graphicHide(templateId: "tpl_name"), "and down again before that")
    }

    func testWithNoGraphicOfItsOwnGIsTheGuestsName() {
        func guest(_ name: String) -> [InputRow] { [InputRow(id: "guest:g1", kind: .guest, name: name, detail: "", role: .onAir, level: nil, muted: false)] }
        let named = press(.init(), now(), guest("Ana Ruiz, harbour master"))
        XCTAssertEqual(named.title, "Ana Ruiz")
        XCTAssertEqual(named.press, .rundownGraphic(itemId: "B2", templateId: "tpl_name", fields: ["name": "Ana Ruiz", "role": "harbour master"]),
                       "with the scene: a name never stands over the next face")
        XCTAssertEqual(press(.init(), now(timed: 8), guest("Ana")).press, .graphicShow(templateId: "tpl_name", fields: ["name": "Ana"], seconds: 8),
                       "for its seconds from now: the scene has been on for a while")
        let unnamed = press(.init(), now(), guest("Guest 1"))
        XCTAssertNil(unnamed.press)
        XCTAssertEqual(unnamed.why, "The guest has no name yet: click it in INPUTS and type it")
        XCTAssertNil(press(.init(), now(view: "A2"), guest("Ana")).press, "nobody but the host in this scene")
        XCTAssertEqual(press(.init(), now(view: nil)).why, "Nothing is on air yet")
    }

    func testGNeverPutsASecondNameOverOneThatIsUp() {
        let up = with { $0.graphics = [.init(elementId: "e", templateId: "tpl_name", fields: ben.values.mapValues { .string($0) })] }
        let g = press(.init(), now(up), [InputRow(id: "guest:g1", kind: .guest, name: "Ana", detail: "", role: .onAir, level: nil, muted: false)])
        XCTAssertTrue(g.isUp)
        XCTAssertEqual(g.press, .graphicHide(templateId: "tpl_name"))
    }

    // MARK: C

    func testClearTakesDownWhatAHandPutUpAndNothingElse() {
        XCTAssertEqual(ClearGraphics.of(.init(), now(given(ana, to: "B2"), visible: ["bug"])).commands, [], "what came with the scene stays, and so does the logo")
        let up = with {
            $0.graphics = [.init(elementId: "e", templateId: "tpl_name", fields: ana.values.mapValues { .string($0) })]
            $0.breakingVisible = true
        }
        XCTAssertEqual(Set(ClearGraphics.of(.init(), now(up)).commands.map(\.name)), ["graphic.hide", "breaking.hide"])
        // G gave the scene a name: that was a hand's too, and G can bring it back.
        let g = press(.init(), now(), [InputRow(id: "guest:g1", kind: .guest, name: "Ana", detail: "", role: .onAir, level: nil, muted: false)])
        let named = given(GraphicPage(templateId: "tpl_name", values: ["name": "Ana"]), to: "B2")
        let clear = ClearGraphics.of(g.after, now(named))
        XCTAssertEqual(clear.commands, [.rundownGraphic(itemId: "B2", templateId: "tpl_name", fields: nil)])
        XCTAssertEqual(press(clear.after, now()).press, .rundownGraphic(itemId: "B2", templateId: "tpl_name", fields: ["name": "Ana"]))
    }

    // MARK: Where they are

    func testTheStripLiesAsTheKeysLieUnderTheHands() {
        XCTAssertEqual(RecallSlot.keys, ["Q", "W", "E", "R", "U", "I", "O", "P"])
        for (w, h) in [(1180.0, 760.0), (1440, 900), (2560, 1440)] {
            let l = OperateLayout.compute(width: w, height: h, switches: 6), s = l.slots
            let order = Array(s.slots[0..<4]) + [s.graphic, s.clear] + Array(s.slots[4..<8])
            for (a, b) in zip(order, order.dropFirst()) { XCTAssertEqual(a.maxX, b.minX, accuracy: 0.001, "\(w): left to right, touching") }
            XCTAssertEqual(order.last!.maxX, w, accuracy: 0.001)
            XCTAssertEqual(s.slots.map(\.minY), Array(repeating: l.tilesFrame.maxY, count: 8), "\(w): under the scenes")
            XCTAssertGreaterThanOrEqual(s.slots[0].width, 110, "\(w): room for a name")
            for (i, f) in s.slots.enumerated() { XCTAssertEqual(s.slot(at: CGPoint(x: f.midX, y: f.midY)), i) }
            XCTAssertNil(s.slot(at: CGPoint(x: s.graphic.midX, y: s.graphic.midY)), "G is the scene's: nothing is dropped on it")
        }
    }

    func testTheGraphicsSideKeepsItsFormWholeAndAtLeastOneKeptRow() {
        // The smallest window's library under its keys, over the routines' line.
        let low = OperateLayout.compute(width: 1180, height: 760, switches: 6)
        let room = low.libraryFrame.height - OutPlan.libraryKeys(low.side) - 11 - 5 - 35
        let plan = GraphicsPlan.of(kept: 3, fields: 2, height: room)
        XCTAssertTrue(plan.beside)
        XCTAssertGreaterThanOrEqual(room, GraphicsPlan.form(fields: 1, gap: plan.gap) + GraphicsPlan.row + plan.gap, "a kept graphic and the whole form")
        XCTAssertEqual(GraphicsPlan.of(kept: 0, fields: 2, height: room).beside, false, "with none kept the fields stand one under the other")
        XCTAssertGreaterThanOrEqual(GraphicsPlan.of(kept: 9, fields: 2, height: 400).rows, 7)
    }

    // MARK: Typing is not pressing

    func testLettersStraightAfterAFieldOrOnEachOthersHeelsAreTyping() {
        var t = TypingGuard()
        XCTAssertTrue(t.isPress(.graphic, at: 10))
        XCTAssertFalse(t.isPress(.slot(4), at: 10.08), "\"gu\u{2026}\": a word is being typed")
        XCTAssertFalse(t.isPress(.slot(2), at: 10.17))
        XCTAssertTrue(t.isPress(.slot(2), at: 10.5), "two presses that are meant are further apart")
        XCTAssertTrue(t.isPress(.next, at: 10.51), "Space and the numbers are no letters")
        XCTAssertTrue(t.isPress(.scene(1), at: 10.52))
        // The field went away under the hand.
        t.field(ends: false, at: 20)
        XCTAssertFalse(t.isPress(.next, at: 20.2))
        XCTAssertFalse(t.isPress(.clear, at: 20.8), "it goes on while the hand types on")
        XCTAssertTrue(t.isPress(.clear, at: 21.6))
        t.field(ends: false, at: 30)
        XCTAssertTrue(t.isPress(.escape, at: 30.1), "Escape is always one")
        t.field(ends: true, at: 40)
        XCTAssertTrue(t.isPress(.graphic, at: 40.1), "Return ended it: the next key is meant")
    }

    func testTheLettersAreKeysOfTheBoard() {
        for (i, k) in RecallSlot.keys.enumerated() {
            XCTAssertEqual(BoardKey.of(characters: k.lowercased(), isRepeat: false, menuModifier: false), .slot(i))
            XCTAssertEqual(BoardKey.of(characters: k, isRepeat: false, menuModifier: false), .slot(i), "with Caps Lock on")
        }
        XCTAssertEqual(BoardKey.of(characters: "g", isRepeat: false, menuModifier: false), .graphic)
        XCTAssertEqual(BoardKey.of(characters: "c", isRepeat: false, menuModifier: false), .clear)
        XCTAssertNil(BoardKey.of(characters: "c", isRepeat: false, menuModifier: true), "Command-C copies")
    }
}
