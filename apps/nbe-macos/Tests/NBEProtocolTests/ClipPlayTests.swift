import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// A video plays from its first picture each time it is shown, and does at its
/// end what one key of its row says (v0.4.46 row 84).
final class ClipPlayTests: XCTestCase {
    typealias Element = ShowStateView.SceneElement
    private let onAir = InspectedScene(place: .onAir, id: "SCN", item: "B2", name: "Field", live: true)
    private let next = InspectedScene(place: .next, id: "SCN", item: "B2", name: "Field", live: false)

    private func row(_ atEnd: ShowStateView.AtEnd?, visible: Bool = true, declared: ShowStateView.AtEnd? = .stay) -> ElementRow {
        let full = ShowStateView.Box.full
        let e = Element(id: "report", kind: "clip", source: .init(kind: "asset", id: "film"), visible: visible, opacity: 1, box: full, atEnd: atEnd, boxFixed: false,
                        declared: .init(visible: true, opacity: 1, box: full, atEnd: declared))
        var show = ShowStateView()
        show.scenes = [.init(id: "SCN", name: "Field", elements: [e])]
        return ElementInspector.rows(show: show, scene: "SCN", inputs: [])[0]
    }

    private func show(_ clips: [ShowStateView.ClipOnAir]) -> ShowStateView {
        var s = ShowStateView()
        s.clips = clips
        return s
    }

    func testItsRowSaysHowMuchIsLeft() {
        let plays = show([.init(sceneId: nil, elementId: "report", sinceFrame: 0, frames: 9000), .init(sceneId: "SCN", elementId: "report", sinceFrame: 900, frames: 150)])
        let now = { (r: ElementRow, at: Int, scene: InspectedScene) in ClipPlay.now(r, in: scene, show: plays, masterFrame: at, rate: 30) }
        XCTAssertEqual([900, 901, 1021, 1049, 1050, 9000].map { now(row(.stay), $0, onAir) }, [.plays(5), .plays(5), .plays(1), .plays(1), .over, .over])
        XCTAssertEqual([ClipPlay.Now.plays(5), .plays(65), .plays(600), .over].map(ClipPlay.words), ["0:05 left", "1:05 left", "10:00 left", "over"])
        // In the Preview it waits; hidden, it is not there; again and again, it has no end.
        XCTAssertNil(now(row(.stay), 1000, next))
        XCTAssertNil(now(row(.stay, visible: false), 1000, onAir))
        XCTAssertNil(now(row(.again), 1000, onAir))
        XCTAssertNil(now(row(nil, declared: nil), 1000, onAir))
        XCTAssertNil(ClipPlay.now(row(.stay), in: onAir, show: show([]), masterFrame: 1000, rate: 30), "the engine has not said")
        XCTAssertNil(ClipPlay.now(row(.stay), in: onAir, show: plays, masterFrame: nil, rate: 30))
    }

    func testOneThatHidItselfIsGoneThoughItIsOn() {
        XCTAssertTrue(ClipPlay.gone(row(.hide), .over))
        XCTAssertFalse(ClipPlay.gone(row(.hide), .plays(1)))
        XCTAssertFalse(ClipPlay.gone(row(.stay), .over), "its last picture stands")
        XCTAssertEqual(ClipPlay.again(row(.hide), in: onAir), .elementSet(elementId: "report", scope: "SCN", visible: true))
    }

    func testOneKeySaysWhatItDoesAtItsEnd() throws {
        let key = try XCTUnwrap(ClipPlay.setting(row(.stay), in: onAir, everyScene: false))
        XCTAssertEqual([key.word, key.title], ["THEN STOPS", "After Its End"])
        XCTAssertEqual(key.choices.map(\.on), [false, true, false])
        XCTAssertEqual(key.choices.map(\.command), [ShowStateView.AtEnd.again, .stay, .hide].map { .elementSet(elementId: "report", scope: "SCN", atEnd: $0) })
        XCTAssertEqual([row(.hide), row(.again)].map { ClipPlay.setting($0, in: onAir, everyScene: true)?.word }, ["THEN HIDES", "THEN REPEATS"])
        XCTAssertEqual(ClipPlay.setting(row(.stay), in: onAir, everyScene: true)?.choices.last?.command, .elementSet(elementId: "report", scope: nil, atEnd: .hide))
        XCTAssertNil(ClipPlay.setting(row(nil, declared: nil), in: onAir, everyScene: false), "a picture has no end")
    }

    func testResetPutsItsEndBack() {
        XCTAssertNil(ElementInspector.asPlanned(row(.stay), in: onAir))
        XCTAssertEqual(ElementInspector.asPlanned(row(.again), in: onAir), .elementSet(elementId: "report", scope: "SCN", visible: true, opacity: 1, box: .full, atEnd: .stay, over: 9))
    }

    func testTheShowSaysWhereItsClipsAre() throws {
        let told = #"{"showState":"RUNNING","clips":[{"sceneId":"SCN","elementId":"report","sinceFrame":900,"frames":150},{"sceneId":null,"elementId":"bug","sinceFrame":1,"frames":30}]}"#
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data(told.utf8))
        XCTAssertEqual(show.clips?.map(\.elementId), ["report", "bug"])
        XCTAssertEqual(show.clips?.map(\.sceneId), ["SCN", nil])
        XCTAssertTrue(ShellModel.showChanged(["clips"]))
    }
}
