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

    /// `up`: the words over every scene from the name template.
    private func show(up: [String: String]? = nil, breaking: String? = nil) throws -> ShowStateView {
        let words = try up.map { String(decoding: try JSONEncoder().encode($0), as: UTF8.self) }
        let graphics = words.map { #"{"elementId": "tpl_name-graphic", "templateId": "tpl_name", "fields": \#($0)}"# } ?? ""
        return try decode("""
            {"templates": [{"id": "tpl_name", "kind": "lowerThirdName", "fields": [{"name": "name", "label": "Name"}, {"name": "role", "label": "Role"}]},
                           {"id": "tpl_banner", "kind": "breakingBanner", "fields": [{"name": "headline", "label": "Headline"}, {"name": "subhead", "label": "Subhead"}]}],
             "graphics": [\(graphics)], "breakingVisible": \(breaking != nil), "breakingFields": \(breaking ?? "null")}
            """)
    }

    private func press(_ page: GraphicPage, _ show: ShowStateView?) -> ShellCommand? { page.press(show: show, viewItem: nil, onAirSeconds: nil) }
    private func lit(_ page: GraphicPage, _ show: ShowStateView?) -> Bool {
        page.role(show: show, viewItem: nil, previewItem: nil, onAirSeconds: nil) == .onAir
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
        XCTAssertEqual(press(ana, off), .graphicShow(templateId: "tpl_name", fields: ["name": "Ana", "role": "Reporter"]))
        XCTAssertFalse(lit(ana, off))
        // Whoever put it up: the control plane says the words.
        let up = try show(up: ["name": "Ana", "role": "Reporter"])
        XCTAssertTrue(lit(ana, up))
        XCTAssertEqual(press(ana, up), .graphicHide(templateId: "tpl_name"), "the page up comes down")
        XCTAssertFalse(lit(ben, up), "another page of the template is not claimed")
        XCTAssertEqual(press(ben, up), .graphicShow(templateId: "tpl_name", fields: ["name": "Ben"]),
                       "a press on another page puts it up in place of the one up")
        XCTAssertFalse(lit(ana, try show(up: ["name": "Ana"])), "her name with another role is not this page")
    }

    func testAPageWhoseTemplateLeftTheShowDoesNothing() throws {
        let gone = GraphicPage(templateId: "tpl_gone", values: ["text": "x"])
        XCTAssertNil(press(gone, try show()))
        XCTAssertFalse(lit(gone, try show(up: ["text": "x"])))
    }

    func testABreakingPageGoesUpAsTheBreakingBannerAndLightsByItsWords() throws {
        let t = template("tpl_banner", in: try show())
        let page = try XCTUnwrap(GraphicPage.keep(t, values: ["headline": "Storm warning", "subhead": "Coast closed"]))
        XCTAssertEqual(press(page, try show()), .breakingShow(headline: "Storm warning", subhead: "Coast closed"))
        let up = try show(breaking: #"{"headline": "Storm warning", "subhead": "Coast closed"}"#)
        XCTAssertTrue(lit(page, up))
        XCTAssertEqual(press(page, up), .breakingHide)
        XCTAssertFalse(lit(page, try show(breaking: #"{"headline": "Storm warning"}"#)), "another banner")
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
