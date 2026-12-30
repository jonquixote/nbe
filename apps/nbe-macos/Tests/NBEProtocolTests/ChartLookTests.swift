import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// A chart in a scene (spec v0.4.46 row 70, §7.20): how its row reads, and what
/// each press on it sends.
final class ChartLookTests: XCTestCase {
    private let scene = InspectedScene(place: .next, id: "SCN_GUEST", item: "B3", name: "Guest", live: false)
    private let facts = ShowStateView.ChartFacts(
        title: "Rain and heat", lines: [.init(id: "rain", name: "Rain"), .init(id: "heat", name: "Heat"), .init(id: "wind", name: "Wind")], cases: ["As it is", "With trees"])

    /// The guest over all of the picture, and a chart over a shoulder.
    private func show(_ chart: ShowStateView.Chart = .init(), read: Bool = true) -> ShowStateView {
        var show = Fixture.show
        show.media = (show.media ?? []) + [.init(id: "world", kind: "chart", chart: read ? facts : nil)]
        show.set(scene: scene.id, name: nil, elements: [.has("guest"), .source(.media, "world", box: BoxPreset.topRight.framed)])
        // As it is shown now, over how it was planned.
        let elements = show.scenes!.first { $0.id == scene.id }!.elements!.map { e in
            e.chart == nil ? e : ShowStateView.SceneElement(id: e.id, kind: e.kind, source: e.source, visible: true, opacity: 1, box: e.box, entrance: e.entrance, chart: chart, boxFixed: false, declared: e.declared)
        }
        show.scenes = [.init(id: scene.id, name: "Guest", elements: elements)]
        return show
    }
    private func rows(_ show: ShowStateView) -> [ElementRow] { ElementInspector.rows(show: show, scene: scene.id, inputs: []) }
    private func row(_ chart: ShowStateView.Chart = .init(), read: Bool = true) -> ElementRow { rows(show(chart, read: read))[0] }
    private func sent(_ chart: ChartChange) -> ShellCommand { .elementSet(elementId: "asset-world", scope: scene.id, chart: chart, over: ElementInspector.boxGlide) }

    func testItsRowIsAChartsAndNoPictures() {
        let row = row()
        XCTAssertEqual([row.name, row.detail, row.symbol], ["World", "chart", ChartLook.symbol])
        XCTAssertEqual([row.canWear, row.hasWall, row.canHave.isEmpty, row.sound == nil], [true, false, true, true], "a frame, and nothing that is a picture's")
        XCTAssertTrue(row.fills, "it has the shape of its place")
        XCTAssertFalse(row.changed)
        XCTAssertNil(rows(show())[1].chart)
        XCTAssertEqual(ElementInspector.place(.full, row, in: scene, everyScene: false),
                       .elementSet(elementId: "asset-world", scope: scene.id, box: .full, over: ElementInspector.boxGlide))
        XCTAssertTrue(ElementInspector.dials(row, low: true).contains([.chart]))
        XCTAssertFalse(ElementInspector.dials(row, low: false).contains([.chart]), "where there is room it has a line of its own")
        let on = { (chosen: RowDial?, low: Bool) in ElementInspector.on(chosen, row, low: low) }
        XCTAssertEqual([on(nil, true), on(.solid, true), on(nil, false), on(.chart, false), on(.effect(.blur), true)], [.chart, .solid, .solid, .solid, .chart])
        XCTAssertEqual(ElementInspector.on(.background, rows(show())[1], low: true), .background)
        XCTAssertEqual(ElementInspector.on(.background, rows(show())[1], low: false), .solid, "a line of its own there")
    }

    func testAPressOnALineTakesItOutAndBringsItBack() {
        XCTAssertEqual(ChartLook.lines(row()).map(\.on), [true, true, true])
        XCTAssertEqual(ChartLook.press("heat", row(), in: scene, everyScene: false), sent(.init(lines: .only(["rain", "wind"]))))
        let two = row(.init(lines: ["wind", "rain"]))
        XCTAssertEqual(ChartLook.lines(two).map(\.on), [true, false, true])
        XCTAssertEqual(ChartLook.press("heat", two, in: scene, everyScene: false), sent(.init(lines: .all)), "all of them, whichever they are by the next time")
        let one = row(.init(lines: ["wind"]))
        XCTAssertNil(ChartLook.press("wind", one, in: scene, everyScene: false), "the last one stays")
        XCTAssertEqual(ChartLook.press("rain", one, in: scene, everyScene: false), sent(.init(lines: .only(["rain", "wind"]))), "in the chart's own order")
        XCTAssertEqual(ChartLook.lines(row(.init(lines: ["of another file"]))).map(\.on), [true, true, true])
        XCTAssertEqual(ChartLook.only("heat", one, in: scene, everyScene: true), .elementSet(elementId: "asset-world", scope: nil, chart: .init(lines: .only(["heat"])), over: ElementInspector.boxGlide))
    }

    func testOneLookToTheOtherAndBackAsItWasPlanned() {
        XCTAssertEqual(ChartLook.show(.combined, row(), in: scene, everyScene: false), sent(.init(look: .combined)))
        XCTAssertNil(ElementInspector.asPlanned(row(), in: scene))
        let together = row(.init(look: .combined))
        XCTAssertTrue(together.changed)
        guard case .elementSet("asset-world", scene.id, _, _, _, _, _, _, _, _, nil, let back?, _, _)? = ElementInspector.asPlanned(together, in: scene) else { return XCTFail("not back") }
        XCTAssertEqual(back, .init(.init()))
    }

    func testItsRowIsAsHighAsItsLinesNeed() {
        XCTAssertEqual(ChartLook.height(row()), ChartLook.lineHeight + 8)
        XCTAssertEqual(ChartLook.height(row(read: false)), 0, "before it is read there is nothing to choose")
        XCTAssertEqual(ChartLook.height(rows(show())[1]), 0)
    }

    func testWhatIsSentIsWhatTheControlPlaneReads() throws {
        let payload = { (c: ChartChange) in self.sent(c).payload["patch"] }
        XCTAssertEqual(payload(.init(look: .combined)), .object(["chart": .object(["look": .string("combined")])]))
        XCTAssertEqual(payload(.init(lines: .all)), .object(["chart": .object(["lines": .null])]))
        XCTAssertEqual(payload(.init(lines: .only(["rain"]))), .object(["chart": .object(["lines": .array([.string("rain")])])]))
        let told = Data(#"{"look": "panels", "lines": null}"#.utf8)
        XCTAssertEqual(try JSONDecoder().decode(ShowStateView.Chart.self, from: told), .init())
    }
}
