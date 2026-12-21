import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// Kept graphics, the board's quick recall (spec v0.4.46 row 13; sheet 3 B9):
/// a template's words kept, put up with one press and taken down with the
/// next.
@MainActor
final class GraphicPagesTests: XCTestCase {
    private func decode<T: Decodable>(_ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    private func show(onAir: [String] = [], breaking: Bool = false) throws -> ShowStateView {
        let graphics = onAir.map { #"{"elementId": "rt_\#($0)", "templateId": "\#($0)"}"# }.joined(separator: ",")
        return try decode("""
            {"templates": [{"id": "tpl_name", "kind": "lowerThirdName", "fields": [{"name": "name", "label": "Name"}, {"name": "role", "label": "Role"}]},
                           {"id": "tpl_banner", "kind": "breakingBanner", "fields": [{"name": "headline", "label": "Headline"}, {"name": "subhead", "label": "Subhead"}]}],
             "graphics": [\(graphics)], "breakingVisible": \(breaking)}
            """)
    }

    private func template(_ id: String, in show: ShowStateView) -> ShowStateView.Template {
        show.templates!.first { $0.id == id }!
    }

    func testKeepTakesTheTemplatesTypedWordsTrimmedAndNothingWithoutTheFirst() throws {
        let s = try show()
        let t = template("tpl_name", in: s)
        let page = GraphicPage.keep(t, values: ["name": "  Ana Ruiz ", "role": "", "stray": "x"])
        XCTAssertEqual(page?.values, ["name": "Ana Ruiz"], "trimmed; an empty field and a field not the template's are dropped")
        XCTAssertNil(GraphicPage.keep(t, values: ["name": " ", "role": "Reporter"]), "no first field, nothing SHOW would send, nothing kept")
        XCTAssertEqual(GraphicPage(templateId: "tpl_name", values: ["name": "Ana Ruiz", "role": "Reporter"]).title(t), "Ana Ruiz — Reporter",
                       "its words, in the template's field order")
    }

    func testTheSameWordsKeptTwiceAreOnePage() {
        let a = GraphicPage(templateId: "tpl_name", values: ["role": "Reporter", "name": "Ana"])
        let again = GraphicPage(templateId: "tpl_name", values: ["name": "Ana ", "role": "Reporter"])
        let other = GraphicPage(templateId: "tpl_name", values: ["name": "Ben"])
        XCTAssertEqual(a.id, again.id)
        let pages = GraphicPages.adding(again, to: GraphicPages.adding(other, to: GraphicPages.adding(a, to: [])))
        XCTAssertEqual(pages.map(\.id), [a.id, other.id], "kept in the order kept, not doubled")
        XCTAssertEqual(GraphicPages.removing(a.id, from: pages).map(\.id), [other.id])
    }

    func testAPressPutsThePageUpAndAPressOnThePageUpTakesItDown() throws {
        let ana = GraphicPage(templateId: "tpl_name", values: ["name": "Ana", "role": "Reporter"])
        let ben = GraphicPage(templateId: "tpl_name", values: ["name": "Ben"])
        let off = try show()
        XCTAssertEqual(ana.press(show: off, shown: [:]), .graphicShow(templateId: "tpl_name", fields: ["name": "Ana", "role": "Reporter"]))
        XCTAssertFalse(ana.isOnAir(show: off, shown: ["tpl_name": ana.id]), "not up: the template is off the air")
        let up = try show(onAir: ["tpl_name"])
        XCTAssertTrue(ana.isOnAir(show: up, shown: ["tpl_name": ana.id]))
        XCTAssertEqual(ana.press(show: up, shown: ["tpl_name": ana.id]), .graphicHide(templateId: "tpl_name"), "the page up comes down")
        XCTAssertFalse(ben.isOnAir(show: up, shown: ["tpl_name": ana.id]), "another page of the template is not claimed")
        XCTAssertEqual(ben.press(show: up, shown: ["tpl_name": ana.id]), .graphicShow(templateId: "tpl_name", fields: ["name": "Ben"]),
                       "a press on another page puts it up in place of the one up")
        XCTAssertFalse(ana.isOnAir(show: up, shown: [:]), "up from elsewhere, with words this board did not send: not claimed")
    }

    func testAPageWhoseTemplateLeftTheShowDoesNothing() throws {
        let gone = GraphicPage(templateId: "tpl_gone", values: ["text": "x"])
        XCTAssertNil(gone.press(show: try show(), shown: [:]))
        XCTAssertFalse(gone.isOnAir(show: try show(onAir: ["tpl_gone"]), shown: ["tpl_gone": gone.id]))
    }

    func testABreakingPageGoesUpAsTheBreakingBannerAndLightsWhenAccepted() throws {
        let model = ShellModel()
        model.show = try show()
        let t = template("tpl_banner", in: model.show!)
        let page = try XCTUnwrap(GraphicPage.keep(t, values: ["headline": "Storm warning", "subhead": "Coast closed"]))
        let press = page.press(show: model.show, shown: model.shownPages)
        XCTAssertEqual(press, .breakingShow(headline: "Storm warning", subhead: "Coast closed"))
        model.recordShown(try XCTUnwrap(press))
        model.show = try show(breaking: true)
        XCTAssertTrue(page.isOnAir(show: model.show, shown: model.shownPages), "the accepted breaking.show is this page's words")
        XCTAssertEqual(page.press(show: model.show, shown: model.shownPages), .breakingHide)
    }

    func testWordsTypedAndShownLightTheKeptPageWithTheSameWords() throws {
        let model = ShellModel()
        model.show = try show(onAir: ["tpl_name"])
        let t = template("tpl_name", in: model.show!)
        let typed = ["name": "Ana ", "role": "Reporter"]
        let page = try XCTUnwrap(GraphicPage.keep(t, values: typed))
        model.recordShown(try XCTUnwrap(GraphicControl.show(t, values: typed)))
        XCTAssertTrue(page.isOnAir(show: model.show, shown: model.shownPages), "SHOW with the same words is the same page up")
        model.recordShown(.graphicShow(templateId: "tpl_name", fields: ["name": "Ben"]))
        XCTAssertFalse(page.isOnAir(show: model.show, shown: model.shownPages), "other words up: no longer this page")
        model.recordShown(.graphicHide(templateId: "tpl_name"))
        XCTAssertNotNil(model.shownPages["tpl_name"], "a hide leaves the record; the template off the air unlights the page")
    }

    func testAShowsKeptGraphicsAreSavedWithItsPackageAndComeBackWithIt() throws {
        let suite = "nbe.tests.graphicPages.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let dress: StatusSnapshot = try decode(#"{"package": {"path": "/shows/dress"}}"#)
        let other: StatusSnapshot = try decode(#"{"package": {"path": "/shows/other"}}"#)
        let ana = GraphicPage(templateId: "tpl_name", values: ["name": "Ana"])
        let ben = GraphicPage(templateId: "tpl_name", values: ["name": "Ben"])

        let first = ShellModel()
        first.pageDefaults = defaults
        first.status = dress
        first.keepPage(ana)
        first.keepPage(ben)
        first.keepPage(ana)
        first.removePage(ben.id)
        XCTAssertEqual(first.graphicPages, [ana])

        let next = ShellModel()
        next.pageDefaults = defaults
        next.status = dress
        XCTAssertEqual(next.graphicPages, [ana], "kept across runs, for that show")
        next.status = other
        XCTAssertEqual(next.graphicPages, [], "another show has its own")
        next.status = dress
        XCTAssertEqual(next.graphicPages, [ana])
    }
}
