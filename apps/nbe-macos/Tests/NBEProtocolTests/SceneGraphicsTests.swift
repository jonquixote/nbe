import NBEProtocol
import XCTest
@testable import NBEShell

/// A graphic and where it belongs (v0.4.46 row 34), and breaking news (row
/// 35): what a press, a drag and a typed headline send, and what lights.
final class SceneGraphicsTests: XCTestCase {
    private let ana = GraphicPage(templateId: "tpl_name", values: ["name": "Ana Ruiz", "role": "Reporter, Lisbon"])
    private let ben = GraphicPage(templateId: "tpl_name", values: ["name": "Ben Ode", "role": "Economist"])
    private let cy = GraphicPage(templateId: "tpl_name", values: ["name": "Cy"])
    /// Ana over every scene; Ben with B3, who waits, and for 8 s with C1.
    private let show = Fixture.graphics
    private let layout = OperateLayout.compute(width: 1440, height: 900, switches: 6)

    // MARK: Where words go

    func testTheMonitorsSayWhichSceneWordsAreGivenTo() {
        let home = { (view: String?, next: String?, on: Bool) in
            GraphicHome.of(show: self.show, viewItem: view, previewItem: next, previewOn: on)
        }
        XCTAssertEqual(home("B2", "B3", true), GraphicHome(item: "B3", name: "Guest", live: false))
        XCTAssertEqual(home("B2", "B3", false), GraphicHome(item: "B2", name: "Host and guest", live: true), "the Preview is off")
        XCTAssertEqual(home("B2", nil, true), GraphicHome(item: "B2", name: "Host and guest", live: true), "or empty")
        XCTAssertNil(home(nil, nil, true))
        XCTAssertNil(home("gone", nil, true))
    }

    func testAKeptGraphicWearsTheColourOfWhereItIsAndAPressTakesItOffTheAir() {
        let role = { (p: GraphicPage, view: String, since: Double?) in p.role(show: self.show, viewItem: view, previewItem: "B3", onAirSeconds: since) }
        XCTAssertEqual([role(ana, "B2", nil), role(ben, "B2", nil), role(cy, "B2", nil)], [.onAir, .next, .neutral])
        XCTAssertEqual(role(ben, "B3", 900), .onAir, "with its scene, for as long as that is on")
        XCTAssertEqual([role(ben, "C1", 7.9), role(ben, "C1", 8)], [.onAir, .next], "for its time, and then only where it waits")

        let press = { (p: GraphicPage, view: String, since: Double?) in p.press(show: self.show, viewItem: view, onAirSeconds: since, seconds: 8) }
        XCTAssertEqual(press(ana, "B2", nil), .graphicHide(templateId: "tpl_name"))
        XCTAssertEqual(press(ben, "B3", 1), .rundownGraphic(itemId: "B3", templateId: "tpl_name", fields: nil), "off the scene it came with")
        XCTAssertEqual(press(ben, "B2", 1), .graphicShow(templateId: "tpl_name", fields: ben.values, seconds: 8), "waiting is not up: a press puts it up")
        XCTAssertEqual(press(ben, "C1", 9), .graphicShow(templateId: "tpl_name", fields: ben.values, seconds: 8), "its time was up: up again")
    }

    func testTheSceneListNamesWhatComesWithTheSceneLastGivenOnTop() {
        var show = show
        show.give([.init(templateId: "tpl_name", fields: ["name": "Ben Ode", "role": "Economist"], seconds: 8), .init(templateId: "tpl_banner", fields: ["headline": "Storm"]),
                   .init(templateId: "tpl_gone", fields: ["text": "x"])], to: "B3")
        let rows = GraphicRow.of(item: "B3", show: show)
        XCTAssertEqual(rows.map(\.name), ["Storm", "Ben Ode — Economist"])
        XCTAssertEqual(rows.map(\.detail), ["comes with the scene", "goes after 8 s"])
        XCTAssertEqual(rows[1].takeOff, .rundownGraphic(itemId: "B3", templateId: "tpl_name", fields: nil))
        XCTAssertEqual(GraphicRow.of(item: "A2", show: show), [])
        XCTAssertEqual(SceneTile.of(show.rundown!.items[3], show: show, viewItem: nil, previewItem: nil, fallback: false, rate: 30).graphics, ["Storm", "Ben Ode — Economist"])
    }

    // MARK: In the hand

    private func target(_ at: CGPoint, _ page: GraphicPage? = nil, previewOn: Bool = true) -> GraphicDrag.Target? {
        GraphicDrag(page: page ?? cy, at: at).target(in: layout, show: show, viewItem: "B2", previewItem: "B3", previewOn: previewOn)
    }

    func testWhereADraggedGraphicLandsAndWhatItSaysFirst() throws {
        let tiles = layout.tilesFrame
        let tile = { (i: Int) in SceneGrid.frame(i, count: 6, in: tiles) }
        let drop = { (t: GraphicDrag.Target) in GraphicDrag(page: self.cy, at: .zero).drop(on: t, show: self.show, seconds: nil) }

        let view = try XCTUnwrap(target(CGPoint(x: layout.viewFrame.midX, y: layout.viewFrame.midY)))
        XCTAssertEqual(drop(view), .graphicShow(templateId: "tpl_name", fields: ["name": "Cy"]))
        XCTAssertEqual(GraphicDrag.words(view), "Let go: ON AIR, over every scene")

        let preview = try XCTUnwrap(target(CGPoint(x: layout.previewFrame.midX, y: layout.previewFrame.midY)))
        XCTAssertEqual(drop(preview), .rundownGraphic(itemId: "B3", templateId: "tpl_name", fields: ["name": "Cy"]))
        XCTAssertEqual(GraphicDrag.words(preview), "Let go: comes in with Guest")
        XCTAssertNil(target(CGPoint(x: layout.previewFrame.midX, y: layout.previewFrame.midY), previewOn: false))

        let field = try XCTUnwrap(target(CGPoint(x: tile(4).midX, y: tile(4).midY)))
        XCTAssertEqual(field, .with(GraphicHome(item: "C1", name: "Field report", live: false), tile: 4))
        XCTAssertEqual(GraphicDrag(page: cy, at: .zero).drop(on: field, show: show, seconds: 8), .rundownGraphic(itemId: "C1", templateId: "tpl_name", fields: ["name": "Cy"], seconds: 8))
        let live = try XCTUnwrap(target(CGPoint(x: tile(2).midX, y: tile(2).midY)))
        XCTAssertEqual(GraphicDrag.words(live), "Let go: ON AIR, with Host and guest")

        XCTAssertNil(target(CGPoint(x: 40, y: 500)), "the column it came from")
        XCTAssertNil(target(CGPoint(x: tile(4).midX, y: tile(4).midY), GraphicPage(templateId: "tpl_gone", values: ["text": "x"])))
    }

    // MARK: Breaking news

    func testAHeadlineMakesTheNextSceneWithItsBannerUp() {
        let banner = { (words: [String: String]) in ShellCommand.ItemGraphic(templateId: "tpl_banner", fields: words) }
        var b = Breaking(headline: "  Storm warning ", subhead: "Coast closed")
        XCTAssertEqual(b.add(show: show, last: nil, viewItem: "B2"),
                       .rundownAdd(.scene("SCN_TWO_SHOT"), before: "B3", graphic: banner(["headline": "Storm warning", "subhead": "Coast closed"])),
                       "straight after the one on the air, over the first scene with a camera in it")
        b.subhead = " "
        XCTAssertEqual(b.add(show: show, last: "SCN_HOST", viewItem: "C2"),
                       .rundownAdd(.scene("SCN_HOST"), before: nil, graphic: banner(["headline": "Storm warning"])), "the scene of the last time; at the end, after the last")
        b.scene = "SCN_GUEST"
        XCTAssertEqual(b.add(show: show, last: "SCN_HOST", viewItem: nil), .rundownAdd(.scene("SCN_GUEST"), before: "A1", graphic: banner(["headline": "Storm warning"])),
                       "the scene picked; with nothing on the air it is the first")
        b.scene = "SCN_GONE"
        XCTAssertEqual(b.home(show: show, last: "SCN_GONE", viewItem: nil)?.id, "SCN_TWO_SHOT")
        b.headline = " "
        XCTAssertNil(b.add(show: show, last: nil, viewItem: "B2"), "no headline, no news")
    }

    func testBreakingNeedsAShowWithABannerAndTheRightToAddAScene() {
        var plain = show
        plain.templates = plain.templates?.filter { $0.kind != "breakingBanner" }
        XCTAssertEqual([Breaking.not(nil), Breaking.not(plain), Breaking.not(show)], ["Open a show first", "This show has no breaking banner", nil])
        let key = { (s: ShowStateView?, may: Bool) in
            KeyAction.of(.breaking, show: s, viewItem: "B2", previewItem: nil, previewOn: true, transition: .init(kind: .mix, durationFrames: 15)) { _ in may }
        }
        XCTAssertEqual([key(show, true), key(plain, true)], [.breaking, .nothing("This show has no breaking banner")])
        XCTAssertEqual(key(show, false), .nothing("A scene cannot be added now"))
    }
}
