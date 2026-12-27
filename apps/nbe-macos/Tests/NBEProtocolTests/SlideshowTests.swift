import Foundation
import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// A slideshow on the board (spec v0.4.46 row 62): what its row says, what a
/// press or a drag of one of its pictures sends, and what files let go
/// together become.
final class SlideshowTests: XCTestCase {
    private typealias Slides = ShowStateView.Slides
    private typealias Change = ShellCommand.SlidesChange
    private let scene = InspectedScene(place: .next, id: "S", item: "A", name: "Trip", live: false)
    private let air = InspectedScene(place: .onAir, id: "S", item: "A", name: "Trip", live: true)

    private func row(_ id: String, _ slides: Slides?) -> ElementRow {
        var r = ElementRow(id: id, name: id, detail: "", symbol: "", visible: true, opacity: 1, box: .full, movable: true, changed: false,
                           declared: .init(visible: true, opacity: 1, box: .full))
        r.slides = slides
        return r
    }
    private func slides(_ ids: String...) -> Slides { Slides(ids.map { .init(id: $0, name: $0.uppercased()) }) }
    /// The slideshow over a picture of its own; the first of the rows is the top.
    private func rows(_ s: Slides) -> [ElementRow] { [row("trip", s), row("back", nil)] }

    /// What a command changes of the slideshow, everything else left as it is.
    private func change(_ c: ShellCommand?, file: StaticString = #filePath, line: UInt = #line) -> Change? {
        guard case .sceneSet("S", nil, let elements?) = c, elements.count == 2, elements.first == .has("back"), case .slides("trip", let change) = elements[1] else {
            XCTFail("\(String(describing: c))", file: file, line: line)
            return nil
        }
        return change
    }

    func testItsRowSaysWhichPictureIsUp() {
        let trip = row("trip", slides("a", "b", "c"))
        var show = ShowStateView()
        XCTAssertEqual(Slideshow.now(trip, in: scene, show: show), .away)
        show.slides = [.init(on: "view", sceneId: "S", elementId: "trip", assetId: "a"), .init(on: "preview", sceneId: "S", elementId: "trip", assetId: "c")]
        XCTAssertEqual(Slideshow.now(trip, in: scene, show: show), .picture(2), "the Preview's own")
        XCTAssertEqual(Slideshow.now(trip, in: air, show: show), .picture(0))
        XCTAssertEqual(Slideshow.now(row("other", slides("a")), in: air, show: show), .away)
        show.slides = [.init(on: "view", sceneId: "S", elementId: "trip", assetId: nil)]
        XCTAssertEqual(Slideshow.now(trip, in: air, show: show), .none)

        var s = slides("a", "b", "c")
        XCTAssertEqual([.away, .picture(1), .none].map { Slideshow.words($0, s) }, ["3 pictures", "2 of 3", "– of 3"])
        s.hideWhenDone = true
        XCTAssertEqual(Slideshow.words(.none, s), "done")
        XCTAssertEqual(Slideshow.words(.away, slides("a")), "1 picture")
    }

    func testOnAndBackAreForTheOneInThisScene() {
        let trip = row("trip", slides("a", "b"))
        XCTAssertEqual(Slideshow.step(-1, trip, in: scene), .slidesStep(elementId: "trip", scope: "S", .by(-1)))
        XCTAssertEqual(Slideshow.go(to: "b", trip, in: scene), .slidesStep(elementId: "trip", scope: "S", .picture("b")))
    }

    func testAPictureGoesWhereTheHandPutsItAndNothingIsSentWhereItIs() {
        let rows = rows(slides("a", "b", "c"))
        let moved = { (p: String, gap: Int) in Slideshow.move(p, to: gap, rows[0], rows: rows, in: self.scene) }
        XCTAssertEqual(change(moved("a", 3)), Change(pictures: [.has("b"), .has("c"), .has("a")]))
        XCTAssertEqual(change(moved("c", 0)), Change(pictures: [.has("c"), .has("a"), .has("b")]))
        XCTAssertEqual(change(moved("a", 2)), Change(pictures: [.has("b"), .has("a"), .has("c")]))
        for (p, gap) in [("a", 0), ("a", 1), ("b", 1), ("b", 2), ("a", 4), ("a", -1), ("gone", 0)] {
            XCTAssertNil(moved(p, gap), "\(p) to \(gap)")
        }
    }

    func testMorePicturesGoAfterTheOnesItHasAndTheLastTakenOutTakesItAlong() {
        let rows = rows(slides("a", "b"))
        XCTAssertEqual(change(Slideshow.add([.file("map-1.png", name: "Map")], to: rows[0], rows: rows, in: scene)),
                       Change(pictures: [.has("a"), .has("b"), .file("map-1.png", name: "Map")]))
        XCTAssertEqual(change(Slideshow.takeOut("a", rows[0], rows: rows, in: scene)), Change(pictures: [.has("b")]))
        let one = self.rows(slides("a"))
        XCTAssertEqual(Slideshow.takeOut("a", one[0], rows: one, in: scene), .sceneSet(sceneId: "S", elements: [.has("back")]))
    }

    func testARightClickOnAPictureOffersWhatCanBeDoneAndSaysWhatCannot() {
        let rows = rows(slides("a", "b"))
        let menu = { Slideshow.menu($0, rows[0], rows: rows, in: self.scene).map { "\($0.title)\($0.not.map { " (\($0))" } ?? "")" } }
        XCTAssertEqual(menu("a"), ["Move Earlier (it is the first)", "Move Later", "Make It the First (it is the first)", "Take Out of the Slideshow"])
        XCTAssertEqual(menu("b"), ["Move Earlier", "Move Later (it is the last)", "Make It the First", "Take Out of the Slideshow"])
        XCTAssertEqual(menu("gone"), [])
    }

    func testHowItGoesIsFourWordsEachWithWhatItCanBeInstead() throws {
        let settings = { (s: Slides) in Slideshow.settings(self.row("trip", s), rows: self.rows(s), in: self.scene) }
        var s = slides("a", "b")
        XCTAssertEqual(settings(s).map(\.word), ["5 SEC", "MIX", "REPEATS", "WHOLE"])
        // One choice is on in each, and only that one.
        XCTAssertEqual(settings(s).map { $0.choices.filter(\.on).map(\.title) },
                       [["5 Seconds"], ["Mix"], ["Start Again with the First"], ["Is Seen Whole"]])
        s = Slides(s.pictures, seconds: 7.5, change: "slide", loop: false, hideWhenDone: true, byHand: false, fill: true)
        XCTAssertEqual(settings(s).map(\.word), ["7.5 SEC", "SLIDE", "HIDES", "FILLED"])
        XCTAssertTrue(settings(s)[0].choices.map(\.title).contains("7.5 Seconds"), "one the show was written with")
        s.byHand = true
        s.hideWhenDone = false
        XCTAssertEqual(settings(s).map(\.word), ["BY HAND", "SLIDE", "STOPS", "FILLED"])
        XCTAssertEqual(settings(s)[0].choices.filter(\.on).map(\.title), ["Until You Press ›"])

        let sends = { (key: Int, title: String) in self.change(settings(s)[key].choices.first { $0.title == title }?.command) }
        XCTAssertEqual(sends(0, "10 Seconds"), Change(seconds: 10, byHand: false), "a time is not by hand")
        XCTAssertEqual(sends(0, "Until You Press ›"), Change(byHand: true))
        XCTAssertEqual(sends(1, "Cut"), Change(change: "cut"))
        XCTAssertEqual(sends(2, "Start Again with the First"), Change(loop: true))
        XCTAssertEqual(sends(2, "Stay on the Last One"), Change(loop: false, hideWhenDone: false))
        XCTAssertEqual(sends(2, "Hide the Slideshow"), Change(loop: false, hideWhenDone: true))
        XCTAssertEqual(sends(3, "Is Seen Whole"), Change(fill: false))
        XCTAssertEqual(settings(slides()).count, 4)
        XCTAssertTrue(Slideshow.settings(row("cam", nil), rows: [], in: scene).isEmpty)
    }

    func testThePageWithThePictureThatIsUpShowsFirst() {
        let page = { (count: Int, at: Int?, turned: Int) in
            let p = Slideshow.page(count: count, at: at, width: 5 * Slideshow.pictureWidth, turned: turned)
            return "\(p.range) of \(p.of)"
        }
        XCTAssertEqual(page(5, 4, 0), "0..<5 of 1", "all of them, with no keys to turn")
        XCTAssertEqual(page(9, nil, 0), "0..<4 of 3")
        XCTAssertEqual(page(9, 5, 0), "4..<8 of 3")
        XCTAssertEqual(page(9, 5, 1), "8..<9 of 3")
        XCTAssertEqual(page(9, 5, 9), "8..<9 of 3")
        XCTAssertEqual(page(0, nil, 0), "0..<0 of 1")
        XCTAssertEqual(Slideshow.page(count: 3, at: 2, width: 0, turned: 0).range, 2..<3, "no room yet: never none")
    }

    func testSeveralPicturesLetGoTogetherAreOneSlideshow() {
        let f = { (name: String) in URL(fileURLWithPath: "/x/\(name)") }
        XCTAssertEqual(Slideshow.given([f("a.png")]), [.one(f("a.png"))])
        XCTAssertEqual(Slideshow.given([f("a.png"), f("b.mp4")]), [.one(f("a.png")), .one(f("b.mp4"))])
        XCTAssertEqual(Slideshow.given([f("v.mp4"), f("a.png"), f("w.mov"), f("b.jpg")]), [.one(f("v.mp4")), .slideshow([f("a.png"), f("b.jpg")]), .one(f("w.mov"))])
    }

    func testANewOneIsMadeInASceneOrIsOneByItself() {
        var show = ShowStateView()
        XCTAssertEqual(Slideshow.name(in: show), "Slideshow")
        show.scenes = [.init(id: "S", name: "Slideshow", elements: []), .init(id: "T", name: "Slideshow 2", elements: [])]
        XCTAssertEqual(Slideshow.name(in: show), "Slideshow 3")
        let two: [ShellCommand.Picture] = [.file("a-1.png", name: "A"), .file("b-1.png", name: "B")]
        XCTAssertEqual(AddMenu.scene(slideshow: two, show: show, before: "I"), .rundownAdd(.made(name: "Slideshow 3", [.slideshow(two, box: nil)]), before: "I"))
        XCTAssertEqual(AddMenu.put(slideshow: two, in: scene, rows: []), .sceneSet(sceneId: "S", elements: [.slideshow(two, box: nil)]), "nothing under it: the whole frame")
        guard case .sceneSet("S", nil, let over?) = AddMenu.put(slideshow: two, in: scene, rows: [row("back", nil)]), case .slideshow(two, let box?)? = over.last else {
            return XCTFail("over something it has a place of its own")
        }
        XCTAssertNotEqual(box, .full)
    }

    func testFilesInTheHandSayTheyWillBeASlideshow() {
        let drag = { (names: [String]) in FileDrag(files: names.map { URL(fileURLWithPath: "/x/\($0)") }, at: .zero) }
        XCTAssertEqual(drag(["a.png", "b.png"]).words(.preview), "Let go: a slideshow into the Preview")
        XCTAssertEqual(drag(["a.png", "b.png"]).words(.view), "Let go: a slideshow ON AIR as soon as it is ready")
        XCTAssertEqual(drag(["a.png", "b.mp4"]).words(.preview), "Let go: into the Preview")
        XCTAssertTrue(drag(["a.png", "b.mp4"]).hasPictures)
        XCTAssertTrue(drag([]).hasPictures, "not known yet: it is not refused")
        XCTAssertFalse(drag(["b.mp4"]).hasPictures)
        XCTAssertFalse(drag(["b.txt"]).hasPictures)
    }
}
