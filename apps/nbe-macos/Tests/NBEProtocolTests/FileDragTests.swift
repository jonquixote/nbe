import NBEProtocol
import XCTest
@testable import NBEShell

/// A video or a picture dragged onto the board (v0.4.46 row 36): where it
/// would land, what is said, and what the board does with a file the show does
/// not have ready.
final class FileDragTests: XCTestCase {
    private let layout = OperateLayout.compute(width: 1440, height: 900, switches: 4)
    private let mix = TransitionChoice(kind: .mix, durationFrames: 15)

    private func files(_ names: String...) -> [URL] { names.map { URL(fileURLWithPath: "/Users/x/\($0)") } }
    private func at(_ r: CGRect) -> CGPoint { CGPoint(x: r.midX, y: r.midY) }
    private func item(_ id: String, media: String? = nil, reason: String? = nil, clip: Bool = true) -> ShowStateView.Item {
        var i = ShowStateView.Item(id: id, durationFrames: clip ? 74 : nil, state: "READY", sceneRef: "SCN_\(id)", clip: clip)
        i.media = media.map { .init(name: "Storm", file: "storm-1.mp4", state: $0, reason: reason) }
        return i
    }

    private func show(_ count: Int) -> ShowStateView {
        var show = ShowStateView()
        show.rundown = .init(id: "r", items: (0..<count).map { item("I\($0)") })
        return show
    }

    func testItLandsWhereAScenesTileWould() {
        let target = { (p: CGPoint, count: Int, preview: Bool) in
            FileDrag(files: self.files("storm.mp4"), at: p).target(in: self.layout, show: self.show(count), viewItem: "I0", previewItem: "I1", previewOn: preview)
        }
        XCTAssertEqual(target(at(layout.viewFrame), 6, true), .view)
        XCTAssertEqual(target(at(layout.previewFrame), 6, true), .preview)
        XCTAssertEqual(target(at(layout.previewFrame), 6, false), .nowhere, "no Preview on the board")
        let second = SceneGrid.frame(1, count: 6, in: layout.tilesFrame)
        XCTAssertEqual(target(CGPoint(x: second.minX + 4, y: second.midY), 6, true), .gap(1))
        XCTAssertEqual(target(CGPoint(x: second.minX + 4, y: second.midY), 6, true),
                       SceneDrag(item: "A", at: CGPoint(x: second.minX + 4, y: second.midY)).target(in: layout, count: 6, previewOn: true))
        XCTAssertEqual(target(at(layout.tilesFrame), 0, true), .gap(0), "a show with no scene yet")
        XCTAssertEqual(target(CGPoint(x: 3, y: 400), 6, true), .nowhere)
    }

    func testWhatIsInTheHandIsNamedAndWhatCannotGoInIsSaidBefore() {
        let drag = { (f: [URL]) in FileDrag(files: f, at: .zero) }
        XCTAssertEqual(drag(files("Storm surge.mp4")).title, "Storm surge")
        XCTAssertEqual(drag(files("Storm.mp4", "Map.heic", "notes.txt")).title, "Storm and 1 more")
        XCTAssertNil(drag(files("Storm.mp4", "notes.txt")).cannot, "what can go in goes in")
        XCTAssertEqual(drag(files("notes.txt")).title, "notes.txt cannot be shown: drop a video, a picture or a chart")
        XCTAssertEqual(drag(files("a.txt", "b.pdf")).cannot, "None of these is a video, a picture or a chart")
        XCTAssertEqual(drag([]).title, "A video, a picture or a chart", "from an app that gives no file yet")
        XCTAssertEqual(FileDrag(files: files("notes.txt"), at: at(layout.viewFrame)).target(in: layout, show: show(6), viewItem: nil, previewItem: nil, previewOn: true), .nowhere)
    }

    func testFromAMonitorItGoesStraightAfterWhatIsOnTheAir() {
        let items = ["A", "B", "C"].map { item($0) }
        let before = { (t: SceneDrag.Target, view: String?) in FileDrag.before(t, items: items, viewItem: view) }
        XCTAssertEqual(before(.view, "A"), "B")
        XCTAssertEqual(before(.preview, "C"), nil, "after the last")
        XCTAssertEqual(before(.preview, nil), "A", "nothing on the air: the first")
        XCTAssertEqual(before(.gap(2), "A"), "C")
        XCTAssertNil(before(.gap(3), "A"))
    }

    func testOnTheViewItGoesOnceReadyAndNeverLateNorOverSomethingElse() {
        let step = { (state: String, view: String?, running: Bool, seconds: Double) in
            FileDrag.onAir(self.item("M", media: state, reason: "This video cannot be played."), name: "Storm", viewItem: view, aired: "A",
                           running: running, seconds: seconds)
        }
        XCTAssertEqual(step("loading", "A", true, 1), .wait)
        XCTAssertEqual(step("ready", "A", true, 1), .go)
        let waits = FileDrag.Step.stop("Storm is in the show: click it to put it on air")
        XCTAssertEqual(step("ready", "B", true, 1), waits, "something else went on since")
        XCTAssertEqual(step("ready", "A", true, 5.1), waits, "a copy that took a while")
        XCTAssertEqual(step("loading", "A", true, 5.1), waits)
        XCTAssertEqual(step("ready", "A", false, 1), waits, "the show was stopped")
        XCTAssertEqual(step("failed", "A", true, 1), .stop("Storm cannot be shown. This video cannot be played."))
        XCTAssertEqual(FileDrag.onAir(nil, name: "", viewItem: "A", aired: "A", running: true, seconds: 1), .stop(nil), "taken back")
    }

    func testAFileThatIsNotReadyIsPassedOverAndSaysSo() {
        var show = ShowStateView()
        show.rundown = .init(id: "r", items: [item("A"), item("M", media: "loading"), item("N", media: "failed"), item("B")])
        show.scenes = [.init(id: "SCN_M", name: "Storm"), .init(id: "SCN_N", name: "Map")]
        let key = { (k: BoardKey, view: String?, preview: String?) in
            KeyAction.of(k, show: show, viewItem: view, previewItem: preview, previewOn: preview != nil, transition: self.mix) { _ in true }
        }
        XCTAssertEqual(key(.next, "A", nil), .click(show.rundown!.items[3], note: "Passed over Storm (getting ready), Map (cannot be shown)"))
        XCTAssertEqual(key(.next, "A", "M"), .nothing("Storm is still getting ready"))
        let click = { (i: Int, preview: Bool) in
            SceneClick.of(item: show.rundown!.items[i], viewItem: "A", previewItem: nil, previewOn: preview, transition: self.mix)
        }
        XCTAssertEqual(click(1, true), .send([.previewSet(itemRef: "M")]), "it can wait in the Preview")
        XCTAssertEqual(click(1, false), .nothing("Storm is still getting ready"))
        XCTAssertEqual(click(2, false), .nothing("Storm cannot be shown."))
    }

    func testItsTileSaysWhatItIsAndHowFarItHasCome() {
        let tile = { (i: ShowStateView.Item) in SceneTile.of(i, show: nil, viewItem: nil, previewItem: nil, fallback: false, rate: 30) }
        let loading = tile(item("media-storm-2", media: "loading"))
        XCTAssertEqual([loading.detail, loading.word], ["VIDEO · 0:03", "GETTING READY"])
        XCTAssertTrue(loading.waits)
        let failed = tile(item("media-storm-2", media: "failed", reason: "This video cannot be played."))
        XCTAssertEqual([failed.word, failed.reason], ["CANNOT BE SHOWN", "This video cannot be played."])
        XCTAssertEqual(failed.role, .fault)
        let ready = tile(item("media-map-2", media: "ready", clip: false))
        XCTAssertEqual(ready.detail, "PICTURE")
        XCTAssertFalse(ready.waits)
        XCTAssertEqual(tile(item("A")).detail, "0:03", "the show's own go by their names")
    }

    func testTheShowsAnswerIsRead() throws {
        let data = Data("""
        {"mediaFolder": "/tmp/media/show-1", "rundown": {"id": "R", "items": [
          {"id": "media-storm-2", "kind": "sceneRef", "state": "READY", "clip": true, "added": true,
           "media": {"name": "Storm", "file": "storm-1.mp4", "state": "failed", "reason": "It is not a file."}},
          {"id": "A", "kind": "sceneRef", "state": "READY", "media": null}]}}
        """.utf8)
        let show = try JSONDecoder().decode(ShowStateView.self, from: data)
        XCTAssertEqual(show.mediaFolder, "/tmp/media/show-1")
        XCTAssertEqual(show.rundown?.items[0].media, .init(name: "Storm", file: "storm-1.mp4", state: "failed", reason: "It is not a file."))
        XCTAssertNil(show.rundown?.items[1].media)
    }
}
