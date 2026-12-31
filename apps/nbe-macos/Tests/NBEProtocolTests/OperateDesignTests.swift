import Foundation
import XCTest

@testable import NBEProtocol
@testable import NBEShell

/// Board v3 (the operator's goal of 2026-12-19): the operating window's
/// decisions, apart from its views.
final class OperateDesignTests: XCTestCase {
    private func decode<T: Decodable>(_ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    private let mix = TransitionChoice(kind: .mix, durationFrames: 15)

    // MARK: Transitions

    func testTheSwitchesAreCutThenTheShowsKeysInTheirPlaces() throws {
        var show = ShowStateView()
        XCTAssertEqual(TransitionSwitches.of(nil).map(\.word), ["CUT", "MIX", "WIPE", "MOVE", "SLIDE", "DIP"], "no show open: the keys there are in every one")
        XCTAssertEqual(TransitionSwitches.of(show), TransitionSwitches.of(nil))
        show.switches = [.init(kind: "mix", durationFrames: 15), .init(kind: "wipe", durationFrames: 20, shape: "circle"), .init(kind: "dve", durationFrames: 9),
                         .init(kind: "dip", durationFrames: 30), .init(kind: "sting")]
        let keys = TransitionSwitches.of(show)
        XCTAssertEqual(keys.map(\.id), ["cut", "mix", "wipe", "dip", "sting"], "as the control plane has them; a kind drawn as a cut has no key")
        XCTAssertEqual(keys[2].way?.shape, "circle")
        XCTAssertEqual(keys[2].take, .take(transition: .wipe, durationFrames: 20), "the take names the kind; how it goes is the show's")
        XCTAssertEqual(keys[4].take, .take(transition: .sting, durationFrames: nil))
        XCTAssertEqual(TBar.command(position: 0.3, inForce: keys[4]), .viewTbar(position: 0.3, transition: .mix, durationFrames: nil), "a hand cannot hold a sting")

        // The one in force: the pick, however it was set since; else the show's first.
        show.transitions = [.init(id: "c", kind: "cut", durationFrames: nil), .init(id: "d", kind: "dip", durationFrames: 30), .init(id: "m", kind: "mix", durationFrames: 15)]
        XCTAssertEqual(TransitionSwitches.inForce(show, picked: "").kind, .dip)
        XCTAssertEqual(TransitionSwitches.inForce(show, picked: "wipe").kind, .wipe)
        show.switches?[1].durationFrames = 60
        XCTAssertEqual(TransitionSwitches.inForce(show, picked: "wipe").durationFrames, 60)
        show.transitions = []
        XCTAssertEqual(TransitionSwitches.inForce(show, picked: "gone").kind, .mix, "a show with none of its own")
        XCTAssertEqual(mix.length(rate: 30), "0.5 s")
        XCTAssertNil(TransitionChoice.cut.length(rate: 30))
        XCTAssertEqual(mix.take, .take(transition: .mix, durationFrames: 15))
    }

    func testAPairPresetThenThePickThenTheDefault() {
        let switches = [TransitionChoice.cut, mix, TransitionChoice(kind: .wipe, durationFrames: 20)]
        XCTAssertEqual(TransitionSwitches.resolve(selected: nil, switches: switches), mix, "the default: the first that is not a cut")
        XCTAssertEqual(TransitionSwitches.resolve(selected: "wipe", switches: switches).kind, .wipe, "the operator's pick")
        XCTAssertEqual(TransitionSwitches.resolve(selected: "gone", switches: switches), mix, "a pick the show no longer has: the default")
        XCTAssertEqual(TransitionSwitches.resolve(pair: .cut, selected: "wipe", switches: switches), .cut, "a pair's preset wins")
        XCTAssertEqual(TransitionSwitches.resolve(selected: nil, switches: [.cut]), .cut)
    }

    // MARK: A scene click

    private func item(_ id: String, _ state: String) -> ShowStateView.Item { .init(id: id, state: state, sceneRef: "SCN_\(id)") }

    func testWithThePreviewOnAClickStagesTheSceneAndNeverTouchesTheView() {
        XCTAssertEqual(SceneClick.of(item: item("B3", "READY"), viewItem: "B2", previewItem: nil, previewOn: true, transition: mix),
                       .send([.previewSet(itemRef: "B3")]))
        XCTAssertEqual(SceneClick.of(item: item("B3", "READY"), viewItem: "B2", previewItem: "A1", previewOn: true, transition: .cut),
                       .send([.previewSet(itemRef: "B3")]), "whatever transition is picked: the Preview only")
        XCTAssertEqual(SceneClick.of(item: item("A1", "DONE"), viewItem: "B2", previewItem: nil, previewOn: true, transition: mix),
                       .send([.itemReset(itemId: "A1"), .previewSet(itemRef: "A1")]), "a scene that played is made ready first")
        XCTAssertEqual(SceneClick.of(item: item("B3", "ARMED"), viewItem: "B2", previewItem: "B3", previewOn: true, transition: mix),
                       .nothing("B3 is in the Preview. PUT ON AIR or the space bar takes it"))
    }

    func testWithTheViewAloneAClickGoesToAirWithTheTransitionInForce() {
        XCTAssertEqual(SceneClick.of(item: item("B3", "READY"), viewItem: "B2", previewItem: nil, previewOn: false, transition: mix),
                       .send([.previewSet(itemRef: "B3"), .take(transition: .mix, durationFrames: 15)]))
        XCTAssertEqual(SceneClick.of(item: item("B3", "READY"), viewItem: "B2", previewItem: nil, previewOn: false, transition: .cut),
                       .send([.cut(itemRef: "B3")]))
        XCTAssertEqual(SceneClick.of(item: item("C2", "ERROR"), viewItem: "B2", previewItem: nil, previewOn: false, transition: .cut),
                       .send([.itemReset(itemId: "C2"), .cut(itemRef: "C2")]))
        XCTAssertEqual(SceneClick.of(item: item("A1", "DONE"), viewItem: "B2", previewItem: "B3", previewOn: false, transition: mix),
                       .send([.itemReset(itemId: "A1"), .previewSet(itemRef: "A1"), .take(transition: .mix, durationFrames: 15)]))
    }

    func testTheSceneOnAirIsLeftAlone() {
        for previewOn in [true, false] {
            XCTAssertEqual(SceneClick.of(item: item("B2", "LIVE"), viewItem: "B2", previewItem: nil, previewOn: previewOn, transition: mix),
                           .nothing("B2 is on air already"))
            XCTAssertEqual(SceneClick.of(item: item("A1", "PLAYING"), viewItem: nil, previewItem: nil, previewOn: previewOn, transition: mix),
                           .nothing("A1 is on air already"))
        }
    }

    // MARK: Keys

    func testTheKeysAreTheTilesSpaceBreakingMuteAndEscapeAndNothingElse() {
        XCTAssertEqual(BoardKey.of(characters: "1", isRepeat: false, menuModifier: false), .scene(0))
        XCTAssertEqual(BoardKey.of(characters: "9", isRepeat: false, menuModifier: false), .scene(8))
        XCTAssertEqual(BoardKey.of(characters: "0", isRepeat: false, menuModifier: false), .scene(9), "0 is the tenth tile")
        XCTAssertEqual(BoardKey.of(characters: " ", isRepeat: false, menuModifier: false), .next)
        XCTAssertEqual(BoardKey.of(characters: "\u{1b}", isRepeat: false, menuModifier: false), .escape)
        XCTAssertEqual(["b", "B"].map { BoardKey.of(characters: $0, isRepeat: false, menuModifier: false) }, [.breaking, .breaking])
        XCTAssertNil(BoardKey.of(characters: " ", isRepeat: true, menuModifier: false), "a held space does not fire twice")
        XCTAssertNil(BoardKey.of(characters: "1", isRepeat: false, menuModifier: true), "Command-1 is the menus'")
        for other in ["a", "!", "12", "", "\r"] {
            XCTAssertNil(BoardKey.of(characters: other, isRepeat: false, menuModifier: false), other)
        }
        XCTAssertNil(BoardKey.of(characters: nil, isRepeat: false, menuModifier: false))
        XCTAssertEqual((0..<11).map { BoardKey.label(tile: $0) }, ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", nil])
    }

    func testANumberKeyIsAClickOnItsTile() {
        var show = ShowStateView()
        show.rundown = .init(id: "r", items: [item("A1", "DONE"), item("A2", "READY"), item("B2", "LIVE")])
        let act = { (k: BoardKey) in KeyAction.of(k, show: show, viewItem: "B2", previewItem: nil, previewOn: true, transition: self.mix) { _ in true } }
        XCTAssertEqual(act(.scene(1)), .click(item("A2", "READY")), "the second tile")
        XCTAssertEqual(act(.scene(3)), .nothing("No scene 4 on the board"))
        XCTAssertEqual(act(.escape), .disarm)
    }

    func testSpaceWithThePreviewOnPutsThePreviewOnAirWithTheTransitionInForce() {
        var show = ShowStateView()
        show.rundown = .init(id: "r", items: [item("A1", "DONE"), item("A2", "ARMED"), item("B2", "LIVE")])
        XCTAssertEqual(KeyAction.of(.next, show: show, viewItem: "B2", previewItem: "A2", previewOn: true, transition: mix) { _ in true },
                       .send(.take(transition: .mix, durationFrames: 15)), "as the lit switch would, never the next scene")
        XCTAssertEqual(KeyAction.of(.next, show: show, viewItem: "B2", previewItem: "A2", previewOn: true, transition: .cut) { _ in true },
                       .send(.take(transition: .cut, durationFrames: nil)))
        XCTAssertEqual(KeyAction.of(.next, show: show, viewItem: "B2", previewItem: nil, previewOn: true, transition: mix) { _ in true },
                       .nothing("Nothing in the Preview: click a scene or press its number"), "an empty Preview: nothing goes on air")
        XCTAssertEqual(KeyAction.of(.next, show: show, viewItem: "B2", previewItem: "A2", previewOn: true, transition: mix) { _ in false },
                       .nothing("The Preview cannot go on air now"), "what the switch may not do, the key may not either")
    }

    func testSpaceWithTheViewAlonePutsTheNextSceneOnAir() {
        var show = ShowStateView()
        show.rundown = .init(id: "r", items: [item("A1", "DONE"), item("A2", "READY"), item("B2", "READY")])
        let next = { (view: String?) in KeyAction.of(.next, show: show, viewItem: view, previewItem: "B2", previewOn: false, transition: self.mix) { _ in true } }
        XCTAssertEqual(next("A1"), .click(item("A2", "READY")), "the scene after the one on air, as a click on its tile")
        XCTAssertEqual(next(nil), .click(item("A1", "DONE")), "nothing on air: the first scene")
        XCTAssertEqual(next("B2"), .nothing("The last scene is on air"))
        XCTAssertEqual(KeyAction.of(.next, show: nil, viewItem: nil, previewItem: nil, previewOn: false, transition: mix) { _ in true },
                       .nothing("No scenes: open a show"))
    }

    // MARK: A scene's own way on air (v0.4.46 row 10)

    /// A1 on air (it has a wipe of its own); A2 comes in by its own wipe, but
    /// by a mix from A1; B2 by a sting; C1 names a preset the show does not
    /// offer; D1 has none; E1 is a cut.
    private func ownWays() -> ShowStateView {
        var show = ShowStateView()
        show.transitions = [
            .init(id: "MIX", kind: "mix", durationFrames: 15), .init(id: "WIPE", kind: "wipe", durationFrames: 21),
            .init(id: "STING", kind: "sting", durationFrames: nil), .init(id: "CUT", kind: "cut", durationFrames: nil),
        ]
        var a1 = item("A1", "LIVE"); a1.transitionIn = "WIPE"
        var a2 = item("A2", "READY"); a2.transitionIn = "WIPE"; a2.transitionFrom = ["A1": "MIX"]
        var b2 = item("B2", "READY"); b2.transitionIn = "STING"
        var c1 = item("C1", "READY"); c1.transitionIn = "GONE"
        var e1 = item("E1", "READY"); e1.transitionIn = "CUT"
        show.rundown = .init(id: "r", items: [a1, a2, b2, c1, item("D1", "READY"), e1])
        return show
    }

    private func scene(_ show: ShowStateView, _ id: String) -> ShowStateView.Item { show.rundown!.items.first { $0.id == id }! }

    func testAPairWinsOverTheScenesOwnWhichWinsOverTheSwitch() {
        let show = ownWays()
        XCTAssertEqual(TransitionSwitches.pair(to: scene(show, "A2"), from: "A1", show: show),
                       TransitionChoice(kind: .mix, durationFrames: 15, preset: "MIX"), "from A1, its pair")
        XCTAssertEqual(TransitionSwitches.pair(to: scene(show, "A2"), from: "B2", show: show),
                       TransitionChoice(kind: .wipe, durationFrames: 21, preset: "WIPE"), "from anything else, its own")
        XCTAssertEqual(TransitionSwitches.pair(to: scene(show, "A2"), from: nil, show: show)?.preset, "WIPE", "nothing on air: its own")
        XCTAssertEqual(TransitionSwitches.pair(to: scene(show, "B2"), from: "A1", show: show),
                       TransitionChoice(kind: .sting, durationFrames: nil, preset: "STING"))
        XCTAssertNil(TransitionSwitches.pair(to: scene(show, "D1"), from: "A1", show: show), "none of its own: the switch decides")
        XCTAssertNil(TransitionSwitches.pair(to: scene(show, "C1"), from: "A1", show: show), "a preset the show does not offer: the switch")
        XCTAssertEqual(TransitionChoice(kind: .wipe, durationFrames: 21, preset: "WIPE").take, .takePreset(preset: "WIPE"),
                       "sent by its preset, which carries the wipe's edge or the sting's clip")
        XCTAssertEqual(ShellCommand.takePreset(preset: "WIPE").payload, ["preset": .string("WIPE"), "ready": .string("next")])
        XCTAssertEqual(ShellCommand.takePreset(preset: "WIPE").name, "view.take")
        XCTAssertEqual(TransitionChoice(kind: .wipe, durationFrames: 21, preset: "WIPE").label(rate: 30), "WIPE 0.7 s")
        XCTAssertEqual(TransitionChoice(kind: .sting, durationFrames: nil, preset: "STING").label(rate: 30), "STING")
    }

    func testSpaceAndAClickWithTheViewAloneBringASceneInItsOwnWay() {
        let show = ownWays()
        let pair = { (id: String) in TransitionSwitches.pair(to: self.scene(show, id), from: "A1", show: show) }
        XCTAssertEqual(SceneClick.of(item: scene(show, "B2"), viewItem: "A1", previewItem: nil, previewOn: false, transition: mix, pair: pair("B2")),
                       .send([.previewSet(itemRef: "B2"), .takePreset(preset: "STING")]), "its own sting, not the mix in force")
        XCTAssertEqual(SceneClick.of(item: scene(show, "E1"), viewItem: "A1", previewItem: nil, previewOn: false, transition: mix, pair: pair("E1")),
                       .send([.cut(itemRef: "E1")]), "its own cut is a cut")
        XCTAssertEqual(SceneClick.of(item: scene(show, "D1"), viewItem: "A1", previewItem: nil, previewOn: false, transition: mix, pair: pair("D1")),
                       .send([.previewSet(itemRef: "D1"), .take(transition: .mix, durationFrames: 15)]), "none of its own: the switch in force")
        XCTAssertEqual(SceneClick.of(item: scene(show, "B2"), viewItem: "A1", previewItem: nil, previewOn: true, transition: mix, pair: pair("B2")),
                       .send([.previewSet(itemRef: "B2")]), "with the Preview on a click only stages it")
        XCTAssertEqual(KeyAction.of(.next, show: show, viewItem: "A1", previewItem: "B2", previewOn: true, transition: mix) { _ in true },
                       .send(.takePreset(preset: "STING")), "Space brings the Preview's scene in its own way")
        XCTAssertEqual(KeyAction.of(.next, show: show, viewItem: "A1", previewItem: "D1", previewOn: true, transition: mix) { _ in true },
                       .send(.take(transition: .mix, durationFrames: 15)), "or by the switch in force when it has none")
    }

    func testTheBarAndTheTilesSayWhatTheSceneComesInBy() {
        let show = ownWays()
        XCTAssertEqual(TransitionSwitches.spaceGoes(show: show, viewItem: "A1", previewItem: "B2", previewOn: true)?.preset, "STING",
                       "Preview on: the Preview's scene")
        XCTAssertNil(TransitionSwitches.spaceGoes(show: show, viewItem: "A1", previewItem: "D1", previewOn: true), "none: the SPACE switch")
        XCTAssertNil(TransitionSwitches.spaceGoes(show: show, viewItem: "A1", previewItem: nil, previewOn: true))
        XCTAssertEqual(TransitionSwitches.spaceGoes(show: show, viewItem: "A1", previewItem: nil, previewOn: false)?.preset, "MIX",
                       "the View alone: the next scene's, here its pair with the one on air")
        XCTAssertNil(TransitionSwitches.spaceGoes(show: show, viewItem: "C1", previewItem: nil, previewOn: false), "D1 next: none")
        let tile = { (id: String) in SceneTile.of(self.scene(show, id), show: show, viewItem: "A1", previewItem: nil, fallback: false, rate: 30) }
        XCTAssertEqual(tile("A2").comesIn, "MIX 0.5 s")
        XCTAssertEqual(tile("B2").comesIn, "STING")
        XCTAssertNil(tile("D1").comesIn)
        XCTAssertNil(tile("A1").comesIn, "the scene on air says nothing of coming in")
    }

    // MARK: Faders

    func testAFaderRunsMinus60ToPlus12WithRoomWhereLevelsAreSet() {
        XCTAssertEqual(Fader.position(dB: -60), 0)
        XCTAssertEqual(Fader.position(dB: 12), 1)
        XCTAssertEqual(Fader.position(dB: -30), 0.25, "the bottom quarter is -60 to -30")
        XCTAssertEqual(Fader.position(dB: 0), 0.25 + 30.0 / 42 * 0.75, accuracy: 1e-9)
        XCTAssertEqual(Fader.position(dB: -99), 0, "past the bounds: held at them")
        XCTAssertEqual(Fader.position(dB: 40), 1)
        for db in stride(from: -60.0, through: 12, by: 0.5) where abs(db) >= 1 {
            XCTAssertEqual(Fader.dB(position: Fader.position(dB: db)), db, "\(db) dB round-trips")
        }
        XCTAssertEqual(Fader.dB(position: Fader.position(dB: 0.5)), 0, "0 dB holds the knob near it")
        XCTAssertEqual(Fader.dB(position: Fader.position(dB: -0.5)), 0)
        XCTAssertEqual(Fader.dB(position: Fader.position(dB: 0.3) + 0.001), 0, "half decibels, then the hold")
    }

    func testADragMovesFromWhereTheKnobIsAndAClickMovesNothing() {
        XCTAssertEqual(Fader.dragged(from: -6, by: 0, width: 200), -6, "no jump to where the hand landed")
        XCTAssertEqual(Fader.dragged(from: 0, by: 200, width: 200), 12, "a whole width up: the top")
        XCTAssertEqual(Fader.dragged(from: 0, by: -400, width: 200), -60, "past the bottom: the bottom")
        let w = 300.0
        let step = Fader.dragged(from: -10, by: w * (Fader.position(dB: -4) - Fader.position(dB: -10)), width: w)
        XCTAssertEqual(step, -4, accuracy: 0.5)
        XCTAssertEqual(Fader.dragged(from: -6, by: 50, width: 0), -6, "no width yet: no change")
    }

    func testTheLevelReadsInPlainDecibels() {
        XCTAssertEqual(Fader.readout(0), "0 dB")
        XCTAssertEqual(Fader.readout(3), "+3 dB")
        XCTAssertEqual(Fader.readout(-6.5), "-6.5 dB")
        XCTAssertEqual(Fader.readout(-60), "-60 dB")
    }

    func testOneLevelInFlightPerBusAndTheLastOneAlwaysLands() {
        var q = LatestQueue<Double>()
        XCTAssertEqual(q.want("mic", -3), -3, "nothing on its way: send now")
        XCTAssertNil(q.want("mic", -4), "one on its way: kept")
        XCTAssertNil(q.want("mic", -5), "the newer replaces the kept one")
        XCTAssertEqual(q.want("master", 2), 2, "another bus is not held up")
        XCTAssertEqual(q.answered("mic"), -5, "answered: the last value goes, -4 never does")
        XCTAssertNil(q.answered("mic"), "nothing moved meanwhile: the bus is free")
        XCTAssertEqual(q.want("mic", -1), -1)
        XCTAssertNil(q.answered("master"))
    }

    func testTheMicrophoneAndEachConnectedGuestHaveAFaderOfTheirOwn() throws {
        // v0.4.46 row 8: a guest's fader is their own level, `guest:g1`, the
        // key the control plane keeps it under; a guest the show names but
        // who is not connected has none (the engine has no level for them).
        let status: StatusSnapshot = try decode("""
            {"audioBuses": {"mic": {"muted": false, "gainDb": -4}}, "guests": [{"guestId": "g1", "displayName": "Ana", "muted": false}]}
            """)
        var show = ShowStateView()
        show.guestIds = ["g1", "g2"]
        let here: Telemetry = try decode(#"{"liveInputs": [{"source": "guest:g1", "framesIn": 4, "ageMs": 5}]}"#)
        let rows = Inputs.rows(status: status, telemetry: here, show: show)
        XCTAssertEqual(rows.map(\.id), ["mic", "guest:g1", "guest:g2"])
        XCTAssertEqual(rows.map(\.fader), ["mic", "guest:g1", nil])
        // Row 79: one who is invited and has not been here has nothing to set yet.
        let asked: Telemetry = try decode(#"{"liveInputs": [{"source": "guest:g1", "framesIn": 0, "ageMs": -1}]}"#)
        let unknown: Telemetry = try decode(#"{"liveInputs": []}"#)
        for t in [unknown, asked] {
            let row = Inputs.rows(status: status, telemetry: t, show: show)[1]
            XCTAssertEqual([row.detail, row.fader], ["waiting for Ana", nil])
            XCTAssertTrue(row.waits)
            XCTAssertEqual(row.role, .warning, "the engine says -1 until there is a picture: that is not a new one")
        }
        // Somebody who is heard has a MUTE, seen or not; and so has one of whom the engine says nothing.
        let heard: Telemetry = try decode(#"{"liveInputs": [{"source": "guest:g1", "framesIn": 0, "micFramesIn": 480, "ageMs": -1}]}"#)
        for (t, word) in [(heard, "no picture"), (Telemetry(), "no word from the engine")] {
            let row = Inputs.rows(status: status, telemetry: t, show: show)[1]
            XCTAssertEqual([row.detail, row.fader], [word, "guest:g1"])
            XCTAssertFalse(row.waits)
        }
    }

    func testAFadersKeyIsItsLevelCommandAGuestsCarriesTheirId() {
        XCTAssertEqual(ShellCommand.level("mic", gainDb: -4).name, "audio.bus.set")
        XCTAssertEqual(ShellCommand.level("mic", gainDb: -4).payload, ["bus": .string("mic"), "gainDb": .number(-4)])
        XCTAssertEqual(ShellCommand.level("guest:g1", gainDb: -6).payload,
                       ["bus": .string("guest"), "gainDb": .number(-6), "guestId": .string("g1")],
                       "a guest's own level, not the shared guest bus")
        XCTAssertEqual(ShellCommand.level("guest:g:2", gainDb: 0).payload["guestId"], .string("g:2"), "the id is all after the first colon")
        XCTAssertEqual(ShellCommand.level("browser:web", gainDb: -6).payload,
                       ["bus": .string("clip"), "gainDb": .number(-6), "browserId": .string("web")],
                       "a page's own level, not every clip's")
    }

    // MARK: Talkback (v0.4.46 row 11)

    func testATalkKeyHeldTalksWhileHeldAndTappedKeepsTalking() {
        // A press on a key not lit talks to its guest; every guest for nil.
        XCTAssertEqual(TalkKey.press(guestId: "g1", lit: false), .audioTalkback(on: true, guestId: "g1"))
        XCTAssertEqual(TalkKey.press(guestId: nil, lit: false), .audioTalkback(on: true, guestId: nil))
        XCTAssertNil(TalkKey.press(guestId: "g1", lit: true), "a lit key's press sends nothing: its release decides")
        // Held: the release ends the talk. Tapped: it keeps talking (the latch).
        XCTAssertEqual(TalkKey.release(wasLit: false, held: 0.8), .audioTalkback(on: false, guestId: nil), "hold to talk")
        XCTAssertEqual(TalkKey.release(wasLit: false, held: TalkKey.holdSeconds), .audioTalkback(on: false, guestId: nil))
        XCTAssertNil(TalkKey.release(wasLit: false, held: 0.1), "a tap latches")
        // A tap on a lit key ends it; so does a hold.
        XCTAssertEqual(TalkKey.release(wasLit: true, held: 0.1), .audioTalkback(on: false, guestId: nil), "a second tap stops")
        XCTAssertEqual(TalkKey.release(wasLit: true, held: 0.8), .audioTalkback(on: false, guestId: nil))
    }

    func testATalkKeyIsLitForJustTheOneItTalksTo() throws {
        let toG1 = StatusSnapshot.Talkback(guestId: "g1")
        XCTAssertTrue(TalkKey.lit(toG1, guestId: "g1"))
        XCTAssertFalse(TalkKey.lit(toG1, guestId: "g2"))
        XCTAssertFalse(TalkKey.lit(toG1, guestId: nil), "TALK ALL is not lit for talk to one guest")
        let toAll = StatusSnapshot.Talkback(guestId: nil)
        XCTAssertTrue(TalkKey.lit(toAll, guestId: nil))
        XCTAssertFalse(TalkKey.lit(toAll, guestId: "g1"), "a guest's key is not lit for talk to all")
        XCTAssertFalse(TalkKey.lit(nil, guestId: nil))
        XCTAssertFalse(TalkKey.lit(nil, guestId: "g1"))
    }

    func testTalkbackSendsGoOneAtATimeAndAReleaseIsNeverDropped() {
        var q = TalkQueue()
        let on = ShellCommand.audioTalkback(on: true, guestId: "g1")
        let off = ShellCommand.audioTalkback(on: false, guestId: nil)
        XCTAssertEqual(q.want(on), on, "nothing in flight: it goes")
        XCTAssertNil(q.want(off), "the release waits for the press's answer")
        XCTAssertEqual(q.answered(), off, "then goes")
        XCTAssertNil(q.answered(), "and the queue is free")
        XCTAssertEqual(q.want(on), on)
        XCTAssertNil(q.want(off))
        XCTAssertNil(q.want(.audioTalkback(on: true, guestId: "g2")), "the latest wins")
        XCTAssertEqual(q.answered(), .audioTalkback(on: true, guestId: "g2"))
        XCTAssertNil(q.answered())
    }

    func testTalkingTheMicSaysToWhomAndThatItIsOffTheAir() throws {
        var status: StatusSnapshot = try decode("""
            {"audioBuses": {"mic": {"muted": false, "gainDb": 0}}, "guests": [{"guestId": "g1", "displayName": "Ana", "muted": false}],
             "talkback": {"guestId": "g1"}}
            """)
        var show = ShowStateView()
        show.guestIds = ["g1"]
        var mic = Inputs.rows(status: status, telemetry: Telemetry(), show: show).first
        XCTAssertEqual(mic?.detail, "talking to Ana, off the air")
        XCTAssertEqual(mic?.role, .warning, "not red: the mic is off the air")
        mic = Inputs.rows(status: status, telemetry: Telemetry(), show: show, names: ["guest:g1": "Ana B"]).first
        XCTAssertEqual(mic?.detail, "talking to Ana B, off the air", "the guest's name as the IN column calls them")

        // Talk to every guest arrives as {} (no guestId); a state change about
        // something else keeps it; null ends it.
        let all = try JSONDecoder().decode(StateChange.self, from: Data(#"{"v":"0.3","kind":"stateChange","stateVersion":5,"changed":[],"state":{"talkback":{"guestId":null}}}"#.utf8))
        status.apply(all)
        XCTAssertEqual(status.talkback, StatusSnapshot.Talkback(guestId: nil))
        let other = try JSONDecoder().decode(StateChange.self, from: Data(#"{"v":"0.3","kind":"stateChange","stateVersion":6,"changed":[],"state":{"previewItem":"C1"}}"#.utf8))
        status.apply(other)
        XCTAssertEqual(status.talkback, StatusSnapshot.Talkback(guestId: nil), "kept across a change about something else")
        XCTAssertEqual(Inputs.rows(status: status, telemetry: Telemetry(), show: show).first?.detail, "talking to every guest, off the air")
        let done = try JSONDecoder().decode(StateChange.self, from: Data(#"{"v":"0.3","kind":"stateChange","stateVersion":7,"changed":[],"state":{"talkback":null}}"#.utf8))
        status.apply(done)
        XCTAssertNil(status.talkback)
        mic = Inputs.rows(status: status, telemetry: Telemetry(), show: show).first
        XCTAssertEqual(mic?.detail, "live")
        XCTAssertEqual(mic?.role, .onAir)
    }

    // MARK: The soundboard window (v0.4.46 row 12)

    func testTheSoundboardHasAPadPerSoundInTheShowsOrderAndPlayingOnesSayTheirTimeLeft() throws {
        let voices: [SoundboardVoice] = try decode("""
            [{"playbackId": 4, "assetId": "bed_news", "elapsedMs": 12133, "durationMs": 60000},
             {"playbackId": 9, "assetId": "elsewhere", "elapsedMs": 0, "durationMs": 1000}]
            """)
        let pads = SoundPad.pads(sounds: ["hit_soft", "bed_news", "sting_breaking"], voices: voices)
        XCTAssertEqual(pads.map(\.assetId), ["hit_soft", "bed_news", "sting_breaking"], "the show's sounds, in its order; a voice of no pad makes none")
        XCTAssertEqual(pads.map(\.name), ["Hit soft", "Bed news", "Sting breaking"])
        XCTAssertEqual(pads.map(\.playing), [0, 1, 0])
        XCTAssertNil(pads[0].line, "a pad not playing says nothing")
        XCTAssertNil(pads[0].progress)
        XCTAssertEqual(pads[1].line, "0:47 left")
        XCTAssertEqual(pads[1].progress ?? -1, 12133.0 / 60000.0, accuracy: 1e-9)
    }

    func testAPadCountsItsTimeLeftAsTheInRowDoes() throws {
        // One sound reads one time wherever it shows: 47.9 s left is 0:47
        // on the pad and on the IN row alike.
        let voices: [SoundboardVoice] = try decode(#"[{"playbackId": 1, "assetId": "bed_news", "elapsedMs": 12100, "durationMs": 60000}]"#)
        var t = Telemetry()
        t.soundboardVoices = voices
        let row = Inputs.rows(status: StatusSnapshot(), telemetry: t, show: ShowStateView()).first { $0.kind == .sound }
        let pad = SoundPad.pads(sounds: ["bed_news"], voices: voices)[0]
        XCTAssertEqual(pad.line, "0:47 left")
        XCTAssertEqual(row?.detail, "playing, \(pad.line ?? "")")
    }

    func testAPadPlayingTwiceFollowsItsNewestStartAndSaysHowMany() throws {
        let voices: [SoundboardVoice] = try decode("""
            [{"playbackId": 7, "assetId": "hit_soft", "elapsedMs": 500, "durationMs": 3000},
             {"playbackId": 3, "assetId": "hit_soft", "elapsedMs": 2500, "durationMs": 3000}]
            """)
        let pad = SoundPad.pads(sounds: ["hit_soft"], voices: voices)[0]
        XCTAssertEqual(pad.playing, 2)
        XCTAssertEqual(pad.leftSeconds, 2, "the newest start (id 7), not the first listed or the oldest")
        XCTAssertEqual(pad.line, "0:02 left · 2 playing")
        XCTAssertEqual(pad.progress ?? -1, 500.0 / 3000.0, accuracy: 1e-9)
    }

    func testAPadWithNoLengthIsAllTheWayThroughAndPastItsEndIsAtNothingLeft() throws {
        let voices: [SoundboardVoice] = try decode("""
            [{"playbackId": 1, "assetId": "a", "elapsedMs": 0, "durationMs": 0},
             {"playbackId": 2, "assetId": "b", "elapsedMs": 4000, "durationMs": 3000}]
            """)
        let pads = SoundPad.pads(sounds: ["a", "b"], voices: voices)
        XCTAssertEqual(pads.map(\.progress), [1, 1])
        XCTAssertEqual(pads.map(\.leftSeconds), [0, 0])
    }

    func testTheMicrophoneIsNotOnAirWhileItTalksToAGuest() throws {
        let talking: StatusSnapshot = try decode(#"{"audioBuses": {"mic": {"muted": false, "gainDb": 0}}, "talkback": {"guestId": "g1"}}"#)
        XCTAssertEqual(Inputs.rows(status: talking, telemetry: Telemetry(), show: nil).first?.role, .warning, "not red: the mic is off the air")
        let open: StatusSnapshot = try decode(#"{"audioBuses": {"mic": {"muted": false, "gainDb": 0}}}"#)
        XCTAssertEqual(Inputs.rows(status: open, telemetry: Telemetry(), show: nil).first?.role, .onAir)
    }

    func testTheTalkbackCommandNamesAGuestOnlyWhenItHasOne() {
        XCTAssertEqual(ShellCommand.audioTalkback(on: true, guestId: "g1").payload, ["on": .bool(true), "guestId": .string("g1")])
        XCTAssertEqual(ShellCommand.audioTalkback(on: true, guestId: nil).payload, ["on": .bool(true)])
        XCTAssertEqual(ShellCommand.audioTalkback(on: false, guestId: nil).name, "audio.talkback")
    }

    // MARK: The T-bar (v0.4.46 row 9)

    func testTheBarFollowsTheHandDownAndBack() {
        XCTAssertEqual(TBar.position(start: 0, dy: 50, height: 200), 0.25)
        XCTAssertEqual(TBar.position(start: 0.25, dy: 100, height: 200), 0.75, "taken hold of again, it carries on from where it was")
        XCTAssertEqual(TBar.position(start: 0.5, dy: -50, height: 200), 0.25, "pulled back, it goes back")
        XCTAssertEqual(TBar.position(start: 0.5, dy: -400, height: 200), 0, "the top is the top")
        XCTAssertEqual(TBar.position(start: 0.9, dy: 500, height: 200), 1, "the bottom is the end")
        XCTAssertEqual(TBar.position(start: 0.3, dy: 50, height: 0), 0.3, "no track, no move")
    }

    func testLetGoBeforeHalfItGoesBackAndFromHalfOnItIsFinished() {
        XCTAssertEqual(TBar.LetGo.at(0.49), .back)
        XCTAssertEqual(TBar.LetGo.at(0.5), .onAir)
        XCTAssertEqual([TBar.LetGo.back.words, TBar.LetGo.onAir.words], ["LET GO: BACK", "LET GO: ON AIR"])
        let mix = TransitionChoice(kind: .mix, durationFrames: 20)
        XCTAssertEqual(TBar.seconds(from: 0.4, inForce: mix), 8.0 / 30, accuracy: 1e-9, "its switch's length for the way back")
        XCTAssertEqual(TBar.seconds(from: 0.5, inForce: mix), 10.0 / 30, accuracy: 1e-9)
        XCTAssertEqual(TBar.seconds(from: 0.4, inForce: TransitionChoice(kind: .mix, durationFrames: 300)), 1, accuracy: 1e-9, "a second at most")
        XCTAssertEqual(TBar.seconds(from: 0.4, inForce: .cut), 6.0 / 30, accuracy: 1e-9, "a cut comes in as a mix, of 15 frames")
        XCTAssertEqual(TBar.command(position: 0.4, inForce: mix, letGo: true).payload["letGo"], .bool(true))
        XCTAssertNil(TBar.command(position: 0.4, inForce: mix).payload["letGo"])
    }

    func testTheFirstMoveCarriesTheSwitchInForceAndACutComesInAsAMix() {
        let mix = TransitionChoice(kind: .mix, durationFrames: 15)
        let wipe = TransitionChoice(kind: .wipe, durationFrames: 20)
        XCTAssertEqual(TBar.command(position: 0.3, inForce: mix).name, "view.tbar")
        XCTAssertEqual(TBar.command(position: 0.3, inForce: mix).payload,
                       ["position": .number(0.3), "transition": .string("mix"), "durationFrames": .number(15), "ready": .string("next")])
        XCTAssertEqual(TBar.command(position: 0.3, inForce: wipe).payload["transition"], .string("wipe"))
        XCTAssertEqual(TBar.command(position: 0.3, inForce: TransitionChoice(kind: .move, durationFrames: 20)).payload["transition"],
                       .string("move"), "the hand holds a move too (v0.4.46 row 18)")
        for kind in [ShellCommand.Transition.slide, .swipe, .dip] {
            XCTAssertEqual(TBar.command(position: 0.3, inForce: TransitionChoice(kind: kind, durationFrames: 24)).payload,
                           ["position": .number(0.3), "transition": .string(kind.rawValue), "durationFrames": .number(24), "ready": .string("next")],
                           "the hand holds a \(kind.rawValue) too (v0.4.46 row 20)")
        }
        XCTAssertEqual(TBar.command(position: 0.3, inForce: .cut).payload,
                       ["position": .number(0.3), "transition": .string("mix"), "ready": .string("next")], "a cut cannot be held")
    }

    func testTheBarIsUsableWithThePreviewOnAndSomethingToBringInOrHeld() {
        let held = StatusSnapshot.HandTake(item: "B3", position: 0.4)
        XCTAssertTrue(TBar.usable(previewOn: true, previewItem: "B3", held: nil))
        XCTAssertTrue(TBar.usable(previewOn: true, previewItem: nil, held: held), "a take in the hand carries on with the Preview empty")
        XCTAssertFalse(TBar.usable(previewOn: true, previewItem: nil, held: nil), "nothing to bring in")
        XCTAssertFalse(TBar.usable(previewOn: false, previewItem: "B3", held: nil), "with the Preview off, a click is the take")
        XCTAssertFalse(TBar.usable(previewOn: true, previewItem: "B3", held: nil, slateUp: true), "under the slate there is no picture to mix from")
    }

    func testTheBarShowsTheHandThenTheHeldTakeThenTheTop() throws {
        var status: StatusSnapshot = try decode(#"{"previewItem": null, "tbar": {"item": "B3", "position": 0.4}}"#)
        XCTAssertEqual(status.tbar, StatusSnapshot.HandTake(item: "B3", position: 0.4))
        XCTAssertEqual(TBar.shown(dragging: 0.7, status: status), 0.7)
        XCTAssertEqual(TBar.shown(dragging: nil, status: status), 0.4)
        // A state change about something else keeps the take in the hand; one
        // that lets it go puts the bar back at the top.
        let other = try JSONDecoder().decode(StateChange.self, from: Data(#"{"v":"0.3","kind":"stateChange","stateVersion":9,"changed":[],"state":{"previewItem":"C1"}}"#.utf8))
        status.apply(other)
        XCTAssertEqual(status.tbar?.position, 0.4)
        let done = try JSONDecoder().decode(StateChange.self, from: Data(#"{"v":"0.3","kind":"stateChange","stateVersion":10,"changed":[],"state":{"tbar":null}}"#.utf8))
        status.apply(done)
        XCTAssertNil(status.tbar)
        XCTAssertEqual(TBar.shown(dragging: nil, status: status), 0)
    }

    // MARK: Armed stops

    func testAStopArmsThenFiresOnADeliberateSecondPress() {
        let t0 = Date(timeIntervalSince1970: 1000)
        var a = ArmedStops()
        XCTAssertFalse(a.press("show.stop", now: t0), "the first press arms")
        XCTAssertTrue(a.isArmed("show.stop", now: t0.addingTimeInterval(1)))
        XCTAssertEqual(a.secondsLeft("show.stop", now: t0.addingTimeInterval(0.5)), 3)
        XCTAssertFalse(a.press("show.stop", now: t0.addingTimeInterval(0.1)), "a double click does not fire")
        XCTAssertTrue(a.isArmed("show.stop", now: t0.addingTimeInterval(0.2)), "and leaves it armed")
        XCTAssertTrue(a.press("show.stop", now: t0.addingTimeInterval(1.2)), "a deliberate second press fires")
        XCTAssertNil(a.armed, "and disarms")
    }

    func testAnArmedStopLapsesAndOneArmsAtATime() {
        let t0 = Date(timeIntervalSince1970: 1000)
        var a = ArmedStops()
        _ = a.press("stream.stop", now: t0)
        XCTAssertFalse(a.isArmed("stream.stop", now: t0.addingTimeInterval(3.5)))
        XCTAssertFalse(a.press("stream.stop", now: t0.addingTimeInterval(3.5)), "after the window a press arms again")
        XCTAssertFalse(a.press("record.stop", now: t0.addingTimeInterval(4)), "another stop arms itself")
        XCTAssertFalse(a.isArmed("stream.stop", now: t0.addingTimeInterval(4)), "and the first is no longer armed")
        XCTAssertFalse(a.press("stream.stop", now: t0.addingTimeInterval(4.6)), "so its next press arms, never fires")
    }

    /// v0.4.46 row 38: a scene written without the microphone says so, on its
    /// row and at the top, and MUTE is still the operator's.
    func testAMicrophoneThatAnItemHasOffIsNotLive() throws {
        var status: StatusSnapshot = try decode(#"{"audioBuses": {"mic": {"muted": false, "gainDb": 0}}}"#)
        let closed: Telemetry = try decode(#"{"micClosed": true}"#)
        let rows = Inputs.rows(status: status, telemetry: closed, show: nil)
        XCTAssertEqual(rows.map(\.detail), ["off in this scene"])
        XCTAssertEqual(rows.first?.role, .muted)
        XCTAssertEqual(rows.first?.muted, false, "the operator has not muted it")
        let cell = TopBar.host(status, rows)
        XCTAssertTrue(cell.struck)
        XCTAssertEqual(cell.keys?.hasPrefix("MUTE is"), true)
        let open: Telemetry = try decode(#"{"micClosed": false}"#)
        XCTAssertEqual(Inputs.rows(status: status, telemetry: open, show: nil).map(\.detail), ["live"])
        status = try decode(#"{"audioBuses": {"mic": {"muted": true, "gainDb": 0}}}"#)
        XCTAssertEqual(Inputs.rows(status: status, telemetry: closed, show: nil).map(\.detail), ["muted"])
    }

    func testAnOpenMicIsLiveAndNoMicBusIsNoRow() throws {
        let open: StatusSnapshot = try decode(#"{"audioBuses": {"mic": {"muted": false, "gainDb": 0}}}"#)
        let rows = Inputs.rows(status: open, telemetry: Telemetry(), show: nil)
        XCTAssertEqual(rows.map(\.detail), ["live"])
        XCTAssertEqual(rows.first?.role, .onAir)
        // A guest's stale picture, with sound, says nothing about the mic.
        let stale: Telemetry = try decode(#"{"liveInputs": [{"source": "guest:g1", "ageMs": 5000, "mic": true}]}"#)
        XCTAssertEqual(Inputs.rows(status: open, telemetry: stale, show: nil).first?.detail, "live")
        XCTAssertEqual(Inputs.rows(status: StatusSnapshot(), telemetry: Telemetry(), show: nil), [], "nothing reported: no rows")
    }

    /// Principle 8: a clip on the Preview waits on its first frame; its
    /// switch runs it, and STOP stages it again on that frame. A scene that
    /// is no clip, or an older control plane's item, has no switch.
    func testThePreviewSwitchIsAClipsOnly() throws {
        let item = { (clip: Bool?) in ShowStateView.Item(id: "C1", kind: "clip", durationFrames: 300, state: "ARMED", clip: clip) }
        var show = ShowStateView()
        show.previewItem = "C1"
        show.rundown = .init(id: "r", items: [item(true)])
        let waiting = try XCTUnwrap(PreviewCueSwitch.of(show))
        XCTAssertEqual(waiting.word, "PLAY")
        XCTAssertEqual(waiting.command, .previewPlay(playing: true))
        show.previewPlaying = true
        let running = try XCTUnwrap(PreviewCueSwitch.of(show))
        XCTAssertEqual(running.word, "STOP")
        XCTAssertEqual(running.command, .previewSet(itemRef: "C1"), "STOP stages it again, on its first frame")
        show.rundown = .init(id: "r", items: [item(false)])
        XCTAssertNil(PreviewCueSwitch.of(show), "a scene with no clip has no switch: it would do nothing")
        show.rundown = .init(id: "r", items: [item(nil)])
        XCTAssertNil(PreviewCueSwitch.of(show), "an older control plane says nothing: no switch")
        show.previewItem = nil
        XCTAssertNil(PreviewCueSwitch.of(show))
    }

    func testWhatArms() {
        XCTAssertTrue(ArmedStops.needsArming(.showStop(force: false)))
        XCTAssertTrue(ArmedStops.needsArming(.streamStop))
        XCTAssertTrue(ArmedStops.needsArming(.recordStop))
        XCTAssertTrue(ArmedStops.needsArming(.viewFtb(on: true)), "to black arms")
        XCTAssertFalse(ArmedStops.needsArming(.viewFtb(on: false)), "back from black does not")
        XCTAssertFalse(ArmedStops.needsArming(.showStart))
        XCTAssertFalse(ArmedStops.needsArming(.viewFallback(reason: "operator")), "the slate is the safety: at once")
        XCTAssertFalse(ArmedStops.needsArming(.take(transition: .cut, durationFrames: nil)))
    }

    // MARK: Inputs

    func testTheInputsAreTheMicTheCamerasTheGuestsAndWhatIsPlaying() throws {
        let status: StatusSnapshot = try decode("""
            {"audioBuses": {"mic": {"muted": true, "gainDb": 0}}, "guests": [{"guestId": "g1", "displayName": "Ana", "muted": false}],
             "viewSources": ["camera:main"]}
            """)
        let t: Telemetry = try decode("""
            {"busPeakDbfs": {"mic": -20.5, "guest:g1": -30}, "liveInputs": [
               {"source": "guest:g1", "ageMs": 5000, "mic": true}, {"source": "camera:main", "ageMs": 40, "mic": true}],
             "soundboardVoices": [{"playbackId": 7, "assetId": "bed_news", "elapsedMs": 2000, "durationMs": 62000}]}
            """)
        var show = ShowStateView()
        show.guestIds = ["g1", "g2"]
        let rows = Inputs.rows(status: status, telemetry: t, show: show)
        XCTAssertEqual(rows.map(\.id), ["mic", "camera:main", "guest:g1", "guest:g2", "sound:7"],
                       "one microphone, the mic bus: a guest's sound (listed first, mic true) is not it")
        XCTAssertEqual(rows[0].role, .muted)
        XCTAssertTrue(rows[0].muted)
        XCTAssertEqual(rows[0].level, -20.5)
        XCTAssertEqual(rows[1].name, "Camera 1", "a camera is numbered, not named by its source id")
        XCTAssertEqual(rows[1].role, .onAir, "in the View's scene")
        XCTAssertEqual(rows[2].name, "Ana")
        XCTAssertEqual(rows[2].detail, "Ana is gone: waiting", "they were here, and keep their keys")
        XCTAssertFalse(rows[2].waits)
        XCTAssertEqual(rows[3].detail, "not here")
        XCTAssertEqual(rows[3].name, "Guest 2", "a guest without a name is numbered in the show's order")
        XCTAssertEqual(rows[4].name, "Bed news")
        XCTAssertEqual(rows[4].detail, "playing, 00:01:00 left".replacingOccurrences(of: "00:01:00", with: BoardTime.clock(60)))
    }

    /// Principle 7: devices and guests by plain names the operator can
    /// change; theirs wins, clearing it brings the default back.
    func testTheOperatorNamesWinAndClearingBringsTheDefaultBack() throws {
        let status: StatusSnapshot = try decode("""
            {"audioBuses": {"mic": {"muted": false, "gainDb": 0}}, "guests": [{"guestId": "g1", "displayName": "Ana", "muted": false}]}
            """)
        let t: Telemetry = try decode("""
            {"liveInputs": [{"source": "camera:side", "ageMs": 40}, {"source": "camera:main", "ageMs": 40}]}
            """)
        var show = ShowStateView()
        show.guestIds = ["g1"]
        let plain = Inputs.rows(status: status, telemetry: t, show: show)
        XCTAssertEqual(plain.map(\.name), ["Microphone", "Camera 1", "Camera 2", "Ana"])
        XCTAssertEqual(Array(plain.map(\.id)[1...2]), ["camera:main", "camera:side"], "numbered in source order, stable tick to tick")

        var names = InputNames.renamed([:], id: "camera:side", to: "  Wide shot ", defaultName: "Camera 2")
        names = InputNames.renamed(names, id: "guest:g1", to: "Dr. Ana Ruiz", defaultName: "Ana")
        names = InputNames.renamed(names, id: "mic", to: "Host mic", defaultName: "Microphone")
        let named = Inputs.rows(status: status, telemetry: t, show: show, names: InputNames.decode(InputNames.encode(names)))
        XCTAssertEqual(named.map(\.name), ["Host mic", "Camera 1", "Wide shot", "Dr. Ana Ruiz"])
        XCTAssertEqual(named[2].defaultName, "Camera 2", "the default stays known, to bring back")

        XCTAssertNil(InputNames.renamed(names, id: "camera:side", to: "   ", defaultName: "Camera 2")["camera:side"], "cleared: the default again")
        XCTAssertNil(InputNames.renamed(names, id: "mic", to: "Microphone", defaultName: "Microphone")["mic"], "the default's own words store nothing")
        XCTAssertEqual(InputNames.renamed([:], id: "mic", to: String(repeating: "x", count: 99), defaultName: nil)["mic"]?.count, 40)
        XCTAssertEqual(InputNames.decode("not json"), [:], "a damaged store reads as no names")
    }

    /// Row 90: the viewers read a guest's name where there is no picture of
    /// them, so a name given here goes to the show, and is not its plain one.
    func testAGuestRenamedHereIsRenamedForTheViewers() throws {
        var status: StatusSnapshot = try decode(#"{"guests": [{"guestId": "g1", "muted": false}, {"guestId": "g2", "muted": false}]}"#)
        let ana = ["guest:g1": "Ana", "camera:main": "Wide shot"]
        XCTAssertEqual(InputNames.told(was: [:], now: ana, guests: status.guests ?? []), [.guestName(guestId: "g1", name: "Ana")])
        XCTAssertEqual(InputNames.told(was: ana, now: [:], guests: status.guests ?? []), [.guestName(guestId: "g1", name: "")])
        XCTAssertEqual(InputNames.told(was: ana, now: ana, guests: status.guests ?? []), [])
        XCTAssertEqual(InputNames.told(was: [:], now: ana, guests: []), [], "who is not waited for gets it with the invite")
        // The show says it back: typed once more it stays, taken away it is
        // the plain one again.
        status = try decode(#"{"guests": [{"guestId": "g1", "displayName": "Ana", "muted": false}]}"#)
        var show = ShowStateView()
        show.guestIds = ["g1"]
        let row = try XCTUnwrap(Inputs.rows(status: status, telemetry: try decode("{}"), show: show, names: ana).first)
        XCTAssertEqual([row.name, row.defaultName], ["Ana", "Guest 1"])
        XCTAssertEqual(InputNames.renamed(ana, id: "guest:g1", to: "Ana", defaultName: row.defaultName), ana)
    }

    /// An arming button looks different only while it counts: at rest it has
    /// no moments to come, armed it has them until its time has run out.
    func testAnArmingButtonCountsOnlyWhileItIsArmed() throws {
        var stops = ArmedStops()
        let t0 = Date(timeIntervalSince1970: 1_000)
        XCTAssertEqual(stops.ticks("show.stop"), [.distantPast], "at rest")
        XCTAssertFalse(stops.press("show.stop", now: t0))
        let ticks = stops.ticks("show.stop")
        XCTAssertEqual(ticks.first, t0)
        XCTAssertEqual(ticks.map { stops.secondsLeft("show.stop", now: $0) }.first, 3)
        XCTAssertNil(stops.secondsLeft("show.stop", now: try XCTUnwrap(ticks.last)), "the last one shows it at rest again")
        XCTAssertEqual(stops.ticks("record.stop"), [.distantPast], "and only the one pressed")
    }

    // MARK: Scene tiles

    func testASceneTileReadsTheScenesOwnName() {
        var show = ShowStateView()
        show.scenes = [.init(id: "SCN_HOST", name: "Host camera")]
        let a2 = ShowStateView.Item(id: "A2", state: "LIVE", sceneRef: "SCN_HOST")
        let tile = SceneTile.of(a2, show: show, viewItem: "A2", previewItem: nil, fallback: false, rate: 30)
        XCTAssertEqual(tile.name, "Host camera")
        XCTAssertEqual(tile.role, .onAir)
        let a1 = ShowStateView.Item(id: "A1", durationFrames: 150, state: "ARMED", sceneRef: "SCN_OPEN")
        let open = SceneTile.of(a1, show: show, viewItem: "A2", previewItem: "A1", fallback: false, rate: 30)
        XCTAssertEqual(open.name, "SCN OPEN", "a scene with no name: its id, readable")
        XCTAssertEqual(open.detail, BoardTime.clock(5))
        XCTAssertEqual(open.role, .next)
    }

    func testTheScenesRowNeverScrolls() {
        XCTAssertEqual(SceneGrid.shape(count: 8, width: 1356).columns, 8, "room for all: one row")
        XCTAssertEqual(SceneGrid.shape(count: 8, width: 1356).rows, 1)
        let few = CGRect(x: 0, y: 792, width: 1356, height: 108)
        XCTAssertEqual(SceneGrid.frame(1, count: 2, in: few), CGRect(x: SceneGrid.maxTile, y: 792, width: SceneGrid.maxTile, height: 108), "two scenes are not two walls: they stand at the left")
        XCTAssertEqual(SceneGrid.frame(5, count: 6, in: few).maxX, 1356, accuracy: 0.01, "six fill the row")
        let tight = SceneGrid.shape(count: 8, width: 572)
        XCTAssertEqual(tight.columns, 4, "four and four")
        XCTAssertGreaterThanOrEqual(572 / Double(tight.columns), SceneGrid.minTile, "they touch, and none is narrower than its words")
        XCTAssertEqual(tight.rows, 2, "a narrow centre: two rows")
        let seven = SceneGrid.shape(count: 7, width: 660)
        XCTAssertEqual([seven.columns, seven.rows], [4, 2], "two even rows, not six and one")
        let many = SceneGrid.shape(count: 40, width: 572)
        XCTAssertEqual(many.rows, SceneGrid.maxRows, "never more than three rows")
        XCTAssertGreaterThanOrEqual(many.columns * many.rows, 40, "every scene has a tile")
        XCTAssertEqual(SceneGrid.shape(count: 0, width: 572).columns, 0)
    }

    // MARK: The layout

    func testEverythingFitsOneScreenWithNothingToScroll() {
        for (w, h) in [(1180.0, 760.0), (1280, 800), (1440, 900), (1512, 982), (1728, 1117), (1920, 1080), (2560, 1440), (3840, 2160)] {
            // Every number of switches a show can offer.
            for n in 1...TransitionSwitches.offered.count {
                let l = OperateLayout.compute(width: w, height: h, switches: n)
                let at = "\(w)x\(h), \(n) switches"
                XCTAssertTrue(l.fits(switches: n), "\(at): \(l)")
                XCTAssertLessThan(l.previewWidth, l.viewWidth, "\(at): the Preview is the smaller")
                XCTAssertEqual(OperateLayout.air + l.previewWidth + OperateLayout.air + l.bar.width, OperateLayout.air + l.viewWidth + OperateLayout.air,
                               accuracy: 0.001, "\(at): the bar takes the rest of the row under the View")
                XCTAssertGreaterThanOrEqual(l.viewWidth, 480, at)
                XCTAssertGreaterThanOrEqual(l.side, OperateLayout.sideMin, at)
                XCTAssertGreaterThanOrEqual(l.bar.key, 18, "\(at): a key a hand can hit")
            }
        }
    }

    /// The operator's word of 2026-12-21: the app is one sheet of glass,
    /// divided only by gaps. So the zones touch, and reach the window's edges.
    func testTheZonesTouchAndReachTheWindowsEdges() {
        for (w, h) in [(1180.0, 760.0), (1280, 800), (1440, 900), (1512, 982), (1920, 1080), (2560, 1440)] {
            let l = OperateLayout.compute(width: w, height: h, switches: 6)
            XCTAssertGreaterThanOrEqual(l.viewWidth, 480, "\(w)x\(h): what the margins took is the View's")
            XCTAssertEqual(l.side + l.centre + l.side, w, accuracy: 0.001, "\(w)x\(h): three columns, edge to edge")
            XCTAssertEqual(OperateLayout.strip + l.body + l.scenes + l.slotsHeight, h, accuracy: 0.001,
                           "\(w)x\(h): the bar, the columns, the scenes and the recall strip, top to bottom")
            XCTAssertEqual(l.tilesFrame, CGRect(x: 0, y: h - l.slotsHeight - l.scenes, width: w - SceneGrid.add, height: l.scenes), "\(w)x\(h): the scenes have the whole width")
            XCTAssertEqual(l.slotsFrame, CGRect(x: 0, y: h - l.slotsHeight, width: w, height: l.slotsHeight), "\(w)x\(h): the recall strip is the foot")
            XCTAssertGreaterThanOrEqual(l.slotsHeight, 34, "\(w)x\(h): a key a hand can hit")
            let spare = l.body - OperateLayout.lane - l.picturesHeight
            XCTAssertGreaterThanOrEqual(spare, 0, "\(w)x\(h)")
            XCTAssertLessThan(spare, 4, "\(w)x\(h): the pictures take all the height the lane and the scenes leave")
            // Four panels, two at each side, each with room for what it is for.
            XCTAssertEqual([l.contentsFrame.minY, l.contentsFrame.maxY], [OperateLayout.strip + l.inputs, l.tilesFrame.minY], "\(w)x\(h)")
            XCTAssertEqual([l.libraryFrame.minY, l.libraryFrame.maxY], [OperateLayout.strip + OutPlan.height(h), l.tilesFrame.minY], "\(w)x\(h)")
            XCTAssertGreaterThanOrEqual(l.contentsFrame.height, 180, "\(w)x\(h): what the scene in hand is made of")
            XCTAssertGreaterThanOrEqual(l.libraryFrame.height, 260, "\(w)x\(h): each side of the library whole, under its keys")
            if l.side < OperateLayout.sideMax {
                XCTAssertLessThan(l.centre - l.viewWidth - 2 * OperateLayout.air, 2.001, "\(w)x\(h): the width the View cannot use is the side columns'")
            }
        }
    }

    func testTheSwitchesStandInOneColumnWhileTheyFitBesideThePreview() {
        // The live show offers six: CUT, MIX, WIPE, MOVE, SLIDE, DIP.
        XCTAssertEqual(OperateLayout.compute(width: 1512, height: 982, switches: 6).bar, .narrow)
        XCTAssertEqual(OperateLayout.compute(width: 1728, height: 1117, switches: 6).bar, .narrow)
        // On a small window one column ran past the Preview, and the scenes'
        // tiles lay over SLATE.
        let small = OperateLayout.compute(width: 1280, height: 800, switches: 6)
        XCTAssertEqual(small.bar.columns, 2)
        XCTAssertEqual(small.bar.key, 28, "two columns, each key its full height")
        XCTAssertEqual(OperateLayout.compute(width: 1280, height: 800, switches: 3).bar, .narrow, "three fit in one")
        // Seven, an odd number: the last has a row of its own.
        XCTAssertEqual(BarPlan.rows(7, columns: 2), 4)
        XCTAssertEqual(BarPlan.height(switches: 7, columns: 2, key: 28) - BarPlan.height(switches: 6, columns: 2, key: 28), 28,
                       "one more row: a key, touching the one over it")
    }

    // MARK: Stream delay (v0.4.46 row 14)

    func testTheDelayChoicesRunFromOffToTheEnginesMinute() {
        XCTAssertEqual(StreamDelay.choices.first, 0, "off is a choice, and the first")
        XCTAssertEqual(StreamDelay.choices.max(), 60, "the engine's most (MAX_DELAY)")
        XCTAssertEqual(StreamDelay.choices.map(StreamDelay.label), ["Off", "5 s", "10 s", "30 s", "60 s"])
    }

    func testTheLiveLineSaysHowFarBehindOnlyWhenBehind() {
        XCTAssertEqual(StreamDelay.behind(7), "audience 7 s behind")
        XCTAssertNil(StreamDelay.behind(0), "live: nothing to say")
        XCTAssertNil(StreamDelay.behind(nil), "a control plane that says nothing")
        XCTAssertEqual(StreamDelay.dumpTitle(7), "DUMP LAST 7 s")
        XCTAssertNil(StreamDelay.endHelp(0))
        XCTAssertTrue(StreamDelay.endHelp(7)?.contains("everything up to your press") == true)
        // v0.4.46 row 15: after END STREAM, while the audience is sent the end.
        XCTAssertEqual(StreamDelay.finishing(4200), "audience seeing the end · 5 s", "rounded up")
        XCTAssertEqual(StreamDelay.finishing(1), "audience seeing the end · 1 s")
        XCTAssertNil(StreamDelay.finishing(0))
        XCTAssertNil(StreamDelay.finishing(nil))
    }

    func testStartStreamCarriesTheDelayOnlyWhenThereIsOne() {
        XCTAssertEqual(ShellCommand.streamStart(outputId: nil, delaySeconds: 7).payload, ["delaySeconds": .number(7)])
        XCTAssertEqual(ShellCommand.streamStart(outputId: nil).payload, [:], "live: the payload is the one it always was")
        XCTAssertEqual(ShellCommand.streamStart(outputId: "yt", delaySeconds: 10).payload,
                       ["outputId": .string("yt"), "delaySeconds": .number(10)])
        XCTAssertEqual(ShellCommand.streamDump.name, "stream.dump")
        XCTAssertEqual(ShellCommand.streamDump.payload, [:])
        XCTAssertFalse(ArmedStops.needsArming(.streamDump), "one press, as FALLBACK: speed is the point")
    }

    func testTheStatusSaysHowFarBehindTheStreamRuns() throws {
        let behind: StatusSnapshot = try decode(#"{"streamState": "live", "streamDelaySeconds": 7}"#)
        XCTAssertEqual(behind.streamDelaySeconds, 7)
        var merged = behind
        let change = try JSONDecoder().decode(StateChange.self, from: Data(
            #"{"v":"0.3","kind":"stateChange","stateVersion":9,"changed":["streamState","streamDelaySeconds"],"state":{"streamState":"idle","streamDelaySeconds":0}}"#.utf8))
        merged.apply(change)
        XCTAssertEqual(merged.streamDelaySeconds, 0, "a stateChange carries it")
    }

    func testASmallerWindowIsLaidOutAsTheSmallest() {
        XCTAssertEqual(OperateLayout.compute(width: 800, height: 500, switches: 6), OperateLayout.compute(width: 1180, height: 760, switches: 6))
    }

    /// v0.4.46 row 92: a guest's row says whether anybody hears them, and shows
    /// their voice arriving in white while nobody does.
    func testAGuestsRowSaysWhetherTheyAreHeard() throws {
        let show: ShowStateView = try decode(#"{"guestIds": ["g1"]}"#)
        let t: Telemetry = try decode(#"{"busPeakDbfs": {"guest:g1": -120, "guestIn:g1": -30}, "liveInputs": [{"source": "guest:g1", "framesIn": 9, "ageMs": 5}]}"#)
        func row(_ guest: String, on: String = "") throws -> InputRow {
            let status: StatusSnapshot = try decode(#"{"guests": [{"guestId": "g1", "displayName": "Ana", \#(guest)}], "viewSources": [\#(on)]}"#)
            return try XCTUnwrap(Inputs.rows(status: status, telemetry: t, show: show).first)
        }
        let back = try row(#""muted": false, "letIn": false"#)
        XCTAssertEqual([back.detail, back.fader], ["backstage", "guest:g1"])
        XCTAssertTrue(back.backstage)
        XCTAssertEqual(back.line, .unheard(bus: "guestIn:g1", dbfs: -30))
        XCTAssertEqual(back.line.meter, [.init(.white, fill: 0.5)], "never the gold of what is on the air")
        XCTAssertTrue(back.line.isLive, "it moves with the voice")
        let mutedToo = try row(#""muted": true, "letIn": false"#)
        XCTAssertEqual(mutedToo.detail, "backstage, muted")
        XCTAssertEqual(mutedToo.line, back.line, "it arrives all the same")
        let inside = try row(#""muted": false, "letIn": true"#)
        XCTAssertEqual([inside.detail, String(inside.backstage)], ["in the show", "false"])
        XCTAssertEqual(inside.line, .sound(bus: "guest:g1", dbfs: -120))
        XCTAssertEqual(try row(#""muted": false, "letIn": true"#, on: #""guest:g1""#).detail, "on air")
        XCTAssertEqual(try row(#""muted": false"#).detail, "here", "a control plane from before says nothing of it")
    }
}

/// Quitting the board turns the session off (the operator's word of
/// 2026-12-21): `QuitGuard` decides, `DownOnQuit` runs the script.
final class QuitTests: XCTestCase {
    func testOnlyTheStreamOrTheRecordingRunningIsOnTheAir() {
        XCTAssertFalse(QuitGuard.isLive(streamState: "idle", recordState: "idle"))
        XCTAssertFalse(QuitGuard.isLive(streamState: nil, recordState: nil), "never heard: nothing to protect")
        XCTAssertFalse(QuitGuard.isLive(streamState: "failed", recordState: "failed"))
        for s in ["live", "starting", "reconnecting", "held"] {
            XCTAssertTrue(QuitGuard.isLive(streamState: s, recordState: "idle"), s)
        }
        for r in ["recording", "starting"] {
            XCTAssertTrue(QuitGuard.isLive(streamState: "idle", recordState: r), r)
        }
    }

    func testOffTheAirTheFirstQuitQuitsOnTheAirItArmsThenStops() {
        let now = Date(timeIntervalSince1970: 1000)
        XCTAssertEqual(QuitGuard.decide(live: false, armedUntil: nil, now: now), .quit)
        XCTAssertEqual(QuitGuard.decide(live: false, armedUntil: now.addingTimeInterval(2), now: now), .quit)
        XCTAssertEqual(QuitGuard.decide(live: true, armedUntil: nil, now: now), .arm, "the first Command-Q on the air arms")
        XCTAssertEqual(QuitGuard.decide(live: true, armedUntil: now.addingTimeInterval(2), now: now), .stopThenQuit, "the second, in time, stops the show and quits")
        XCTAssertEqual(QuitGuard.decide(live: true, armedUntil: now.addingTimeInterval(-0.1), now: now), .arm, "too late: it arms again")
        XCTAssertTrue(QuitGuard.warning.contains("⌘Q again"))
    }

    func testABoardNotOpenedByNbeUpTurnsNothingOff() {
        XCTAssertEqual(DownOnQuit.run(environment: [:]), .notAsked)
        XCTAssertEqual(DownOnQuit.run(environment: ["NBE_DOWN_ON_QUIT": ""]), .notAsked)
        if case .failed = DownOnQuit.run(environment: ["NBE_DOWN_ON_QUIT": "/nonexistent/nbe"]) {} else {
            XCTFail("a script that is not there is a failure, said")
        }
    }

    /// The script is run with `down`, detached (it is still running after
    /// `run` returns: here it waits for a word that comes later), its output
    /// to the log; a path with a space and a quote stays one argument.
    func testItRunsTheSessionsDownDetachedWithItsOutputLogged() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("nbe quit \"\(UUID().uuidString)\"")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let script = dir.appendingPathComponent("nbe")
        let marker = dir.appendingPathComponent("ran"), word = dir.appendingPathComponent("go")
        let log = dir.appendingPathComponent("down-on-quit.log")
        try """
        #!/bin/sh
        cd "$(dirname "$0")" || exit 1
        n=0; while [ ! -e go ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n + 1)); done
        echo "stopped engine"
        printf '%s' "$*" > ran.new && mv ran.new ran

        """.write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        XCTAssertEqual(DownOnQuit.run(environment: ["NBE_DOWN_ON_QUIT": script.path, "NBE_DOWN_ON_QUIT_LOG": log.path]), .started)
        XCTAssertFalse(FileManager.default.fileExists(atPath: marker.path), "detached: the board does not wait for the session to go down")
        try Data().write(to: word)
        let deadline = Date().addingTimeInterval(20)
        while !FileManager.default.fileExists(atPath: marker.path), Date() < deadline { Thread.sleep(forTimeInterval: 0.05) }
        XCTAssertEqual(try String(contentsOf: marker, encoding: .utf8), "down")
        XCTAssertTrue(try String(contentsOf: log, encoding: .utf8).contains("stopped engine"), "its output in the log")
    }
}

/// The library's level in each scene (v0.4.46 row 17; sheet 1 A9).
final class LibraryLevelTests: XCTestCase {
    func testTheFaderMovesTheSceneOnTheAirWhenItHasItsOwnLevelElseEveryScenes() {
        XCTAssertNil(LibraryLevel.ownItem(viewItem: "B2", levels: nil))
        XCTAssertNil(LibraryLevel.ownItem(viewItem: "B2", levels: ["B3": -6]), "another scene's level is not this one's")
        XCTAssertNil(LibraryLevel.ownItem(viewItem: nil, levels: ["B2": -6]), "nothing on the air: every scene's")
        XCTAssertEqual(LibraryLevel.ownItem(viewItem: "B2", levels: ["B2": -6]), "B2")
    }

    func testTheFaderShowsTheLevelHeard() {
        XCTAssertEqual(LibraryLevel.heard(everyScene: -3, viewItem: "B2", levels: nil), -3)
        XCTAssertEqual(LibraryLevel.heard(everyScene: -3, viewItem: "B2", levels: ["B2": -12]), -12)
        XCTAssertEqual(LibraryLevel.heard(everyScene: -3, viewItem: "B2", levels: ["B3": -12]), -3)
    }

    /// Pressed unlit, the scene keeps the level heard (nothing jumps);
    /// pressed lit, it goes back to every scene's.
    func testThisSceneOnlyKeepsTheLevelHeardOrGivesItBack() {
        XCTAssertEqual(LibraryLevel.toggle(everyScene: -3, viewItem: "B2", levels: [:]), .audioSceneLevel(itemId: "B2", gainDb: -3))
        XCTAssertEqual(LibraryLevel.toggle(everyScene: -3, viewItem: "B2", levels: ["B2": -12]), .audioSceneLevel(itemId: "B2", gainDb: nil))
        XCTAssertNil(LibraryLevel.toggle(everyScene: -3, viewItem: nil, levels: [:]), "nothing on the air: nothing to press")
    }

    func testTheCommandSaysTheLibrarysBusAndANullToClear() {
        let set = ShellCommand.audioSceneLevel(itemId: "B2", gainDb: -6)
        XCTAssertEqual(set.name, "audio.sceneLevel.set")
        XCTAssertEqual(set.payload, ["itemId": .string("B2"), "bus": .string("sfx"), "gainDb": .number(-6)])
        XCTAssertEqual(ShellCommand.audioSceneLevel(itemId: "B2", gainDb: nil).payload["gainDb"], .null, "null, not absent: the control plane requires it")
    }

    /// A clear pressed while a drag's level is on its way waits behind it,
    /// and lands last.
    func testAClearAfterADragLandsLast() {
        var q = LatestQueue<Double?>()
        XCTAssertEqual(q.want("B2", -6), .some(-6))
        XCTAssertNil(q.want("B2", -9), "one on its way: kept")
        XCTAssertNil(q.want("B2", Double?.none), "the clear replaces the kept level")
        XCTAssertEqual(q.answered("B2"), .some(Double?.none), "the clear goes next")
        XCTAssertNil(q.answered("B2"), "then the item is free")
    }

    func testTheStatusCarriesEachScenesLevelAndAChangeReplacesThem() throws {
        var s = try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"viewItem":"B2","libraryLevels":{"B2":-12,"B3":-3}}"#.utf8))
        XCTAssertEqual(s.libraryLevels, ["B2": -12, "B3": -3])
        let change = try JSONDecoder().decode(StateChange.self, from: Data(#"{"v":"0.4","type":"stateChange","stateVersion":9,"changed":["libraryLevels"],"state":{"libraryLevels":{"B3":-3}}}"#.utf8))
        s.apply(change)
        XCTAssertEqual(s.libraryLevels, ["B3": -3], "B2 back on every scene's level")
        XCTAssertEqual(s.viewItem, "B2", "the rest kept")
    }

    func testSoundsThatDoNotFitAreCountedAndTheKeysBelowThemStay() {
        XCTAssertEqual([(3, 76.0), (4, 76), (5, 76), (9, 80), (3, 40), (2, 40), (5, -20), (0, 100)].map { SoundTiles.shown($0.0, in: $0.1) },
                       [3, 4, 3, 3, 1, 2, 1, 0])
    }
}
