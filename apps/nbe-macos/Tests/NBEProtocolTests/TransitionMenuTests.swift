import Foundation
import XCTest

@testable import NBEProtocol
@testable import NBEShell

/// How a transition key goes (v0.4.46 row 61): what a right-click offers.
final class TransitionMenuTests: XCTestCase {
    private typealias Way = ShowStateView.TransitionKey
    private let leaf = ShowStateView.Picture(id: "leaf", name: "Leaf")

    private func key(_ way: Way) -> TransitionChoice {
        TransitionChoice(kind: ShellCommand.Transition(rawValue: way.kind)!, durationFrames: way.durationFrames, way: way)
    }

    private func menu(_ way: Way) -> [TransitionMenu.Part] { TransitionMenu.of(key(way), pictures: [leaf], rate: 30) }
    private func part(_ id: String, _ way: Way) -> TransitionMenu.Part? { menu(way).first { $0.id == id } }
    private func on(_ id: String, _ way: Way) -> [String] { (part(id, way)?.choices ?? []).filter(\.on).map(\.title) }
    private func words(_ way: Way) -> String { TransitionMenu.words(key(way), pictures: [leaf], rate: 30) }

    func testEachKindOffersWhatItHasAndNoMore() {
        XCTAssertEqual(menu(Way(kind: "mix", durationFrames: 15)).map(\.id), ["length"])
        XCTAssertEqual(menu(Way(kind: "move", durationFrames: 20)).map(\.id), ["length"])
        XCTAssertEqual(menu(Way(kind: "slide", durationFrames: 20)).map(\.id), ["side", "length"])
        XCTAssertEqual(menu(Way(kind: "swipe", durationFrames: 20)).map(\.id), ["side", "length"])
        XCTAssertEqual(menu(Way(kind: "dip", durationFrames: 30)).map(\.id), ["color", "length"])
        XCTAssertEqual(menu(Way(kind: "wipe", durationFrames: 20)).map(\.id), ["shape", "picture", "side", "edge", "length"])
        XCTAssertEqual(menu(Way(kind: "wipe", durationFrames: 20, changed: true)).last?.choices.map(\.command), [.transitionSet(kind: .wipe, [])], "back to how it was written")
        XCTAssertEqual(menu(Way(kind: "sting")), [], "its clip is all it is")
        XCTAssertEqual(TransitionMenu.of(.cut, pictures: [], rate: 30), [])
        // Every command it can send is one the control plane has the words for.
        for kind in ["mix", "wipe", "move", "slide", "swipe", "dip"] {
            for c in menu(Way(kind: kind, durationFrames: 20, changed: true)).flatMap(\.choices) {
                XCTAssertEqual(c.command.name, "transition.set")
                XCTAssertEqual(c.command.payload["kind"], .string(kind))
            }
        }
    }

    func testAShapeIsPickedAndRunsItsOwnWayFromThen() throws {
        XCTAssertEqual(on("shape", Way(kind: "wipe")), ["Straight Edge"], "none named")
        XCTAssertEqual(on("shape", Way(kind: "wipe", shape: "clock")), ["Clock"])
        XCTAssertEqual(on("shape", Way(kind: "wipe", shape: "clock", matteAssetId: "leaf")), [], "it goes by the picture")
        XCTAssertEqual(on("picture", Way(kind: "wipe", shape: "clock", matteAssetId: "leaf")), ["Leaf"])
        let pick = { (title: String, now: Way) in self.menu(now).flatMap(\.choices).first { $0.title == title }?.command }
        let fromTheRight = Way(kind: "wipe", direction: "left")
        // "From the right" is no way for a circle to go: it opens, until told to close.
        XCTAssertEqual(pick("Circle", fromTheRight), .transitionSet(kind: .wipe, [.shape(.circle), .direction(.right)]))
        XCTAssertEqual(pick("Leaf", fromTheRight), .transitionSet(kind: .wipe, [.picture("leaf"), .direction(.right)]))
        XCTAssertEqual(pick("Blinds", fromTheRight), .transitionSet(kind: .wipe, [.shape(.blinds)]), "each slat from the right")
        XCTAssertEqual(pick("Closes", Way(kind: "wipe", shape: "circle")), .transitionSet(kind: .wipe, [.direction(.left)]))
    }

    func testTheWaysItCanRunAreSaidInWords() {
        let ways = { (shape: String?, picture: String?) in self.part("side", Way(kind: "wipe", shape: shape, matteAssetId: picture))!.choices.map(\.title) }
        XCTAssertEqual(ways(nil, nil), ["From the Left", "From the Right", "From the Top", "From the Bottom"])
        XCTAssertEqual(ways("diagonal", nil), ["From the Top Left", "From the Bottom Right", "From the Top Right", "From the Bottom Left"])
        XCTAssertEqual(ways("doors", nil), ["Open to the Sides", "Close from the Sides", "Open Up and Down", "Close from Top and Bottom"])
        XCTAssertEqual(ways("circle", nil), ["Opens", "Closes"])
        XCTAssertEqual(ways("clock", nil), ["Clockwise", "The Other Way Round"])
        XCTAssertEqual(ways("circle", "leaf"), ["Its Dark Parts First", "Its Light Parts First"])
        XCTAssertEqual(on("side", Way(kind: "wipe", direction: "up", shape: "circle")), ["Closes"], "a show may have written it so")
        XCTAssertEqual(on("side", Way(kind: "slide", direction: "down")), ["From the Top"])
        // The titles are the order of the sides on the wire: right begins at the left.
        XCTAssertEqual(part("side", Way(kind: "slide"))!.choices.map(\.command), [.right, .left, .down, .up].map { .transitionSet(kind: .slide, [.direction($0)]) })
    }

    func testTheLengthItHasIsAmongTheOnesOffered() {
        let lengths = { (frames: Int, rate: Int) in
            TransitionMenu.of(self.key(Way(kind: "mix", durationFrames: frames)), pictures: [], rate: rate)[0].choices.map { $0.on ? "[\($0.title)]" : $0.title }
        }
        XCTAssertEqual(lengths(15, 30), ["0.3 s", "[0.5 s]", "0.7 s", "1.0 s", "1.5 s", "2.0 s", "3.0 s"])
        XCTAssertEqual(lengths(20, 30), ["0.3 s", "0.5 s", "[0.7 s]", "1.0 s", "1.5 s", "2.0 s", "3.0 s"], "twenty frames are said as 0.7 s, once")
        XCTAssertEqual(lengths(36, 30), ["0.3 s", "0.5 s", "0.7 s", "1.0 s", "[1.2 s]", "1.5 s", "2.0 s", "3.0 s"], "one of its own")
        XCTAssertEqual(lengths(60, 60), ["0.3 s", "0.5 s", "0.7 s", "[1.0 s]", "1.5 s", "2.0 s", "3.0 s"], "at sixty frames a second")
        let half = TransitionMenu.of(key(Way(kind: "mix", durationFrames: 60)), pictures: [], rate: 60)[0].choices[1]
        XCTAssertEqual(half.command, .transitionSet(kind: .mix, [.durationFrames(30)]))
    }

    func testTheKeySaysWhatItDoes() {
        XCTAssertEqual(words(Way(kind: "mix", durationFrames: 15)), "a mix: 0.5 s")
        XCTAssertEqual(words(Way(kind: "wipe", durationFrames: 20)), "a wipe: from the left, 0.7 s")
        XCTAssertEqual(words(Way(kind: "wipe", durationFrames: 30, direction: "left", shape: "circle", softness: 0.1)), "a wipe: circle, closes, its edge soft, 1.0 s")
        XCTAssertEqual(words(Way(kind: "wipe", matteAssetId: "leaf")), "a wipe: by the picture Leaf")
        XCTAssertEqual(words(Way(kind: "dip", durationFrames: 30, color: "#FFFFFF")), "a dip: to white, 1.0 s")
        XCTAssertEqual(words(Way(kind: "dip", color: "#123456")), "a dip: to #123456")
        XCTAssertEqual(TransitionMenu.words(.cut, pictures: [], rate: 30), "a cut")
        XCTAssertEqual(on("edge", Way(kind: "wipe")), ["Hard"])
        XCTAssertEqual(on("edge", Way(kind: "wipe", softness: 0.1)), ["Soft"])
        XCTAssertEqual(on("color", Way(kind: "dip")), ["To Black"])
    }
}
