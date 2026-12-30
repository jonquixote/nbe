import Foundation
import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// The inspector beside the stack (spec v0.4.46 row 23; sheet 1 A17): which
/// scene it holds, how each element reads, what each press sends, and that
/// nothing in it scrolls.
final class ElementInspectorTests: XCTestCase {
    private let show = Fixture.show
    private func inputs(_ names: [String: String] = [:]) -> [InputRow] {
        Inputs.rows(status: Fixture.status, telemetry: Fixture.telemetry(alerts: "[]"), show: show, names: names)
    }
    private func scenes(view: String? = "B2", preview: String? = "B3", previewOn: Bool = true) -> [InspectedScene] {
        ElementInspector.scenes(show: show, viewItem: view, previewItem: preview, previewOn: previewOn)
    }
    private var onAir: InspectedScene { scenes().last! }
    private var next: InspectedScene { scenes().first! }
    private func row(_ id: String, _ scene: String = "SCN_TWO_SHOT") -> ElementRow {
        ElementInspector.rows(show: show, scene: scene, inputs: inputs()).first { $0.id == id }!
    }

    // MARK: Which scene

    func testTheScenesOfferedAreTheMonitorsAndTheNextOneIsHeldFirst() {
        XCTAssertEqual(scenes().map(\.name), ["Guest", "Host and guest"])
        XCTAssertEqual(scenes().map(\.word), ["NEXT", "ON AIR"])
        XCTAssertEqual(scenes().map(\.live), [false, true])
        XCTAssertEqual(ElementInspector.held(scenes(), picked: .next)?.id, "SCN_GUEST")
        XCTAssertEqual(ElementInspector.held(scenes(), picked: .onAir)?.id, "SCN_TWO_SHOT")
    }

    func testWithThePreviewOffOnlyTheSceneOnTheAirIsHeldAndItSaysSo() {
        let off = scenes(previewOn: false)
        XCTAssertEqual(off.map(\.id), ["SCN_TWO_SHOT"])
        XCTAssertEqual(ElementInspector.held(off, picked: .next)?.word, "ON AIR", "held in place of a next there is not, and never called NEXT")
    }

    func testOneSceneOnBothMonitorsIsLive() {
        let same = scenes(view: "B2", preview: "B2")
        XCTAssertEqual(same.map(\.word), ["ON AIR"], "a change to it is seen at once, so it is never offered as NEXT")
    }

    func testNothingOnAMonitorOffersNothing() {
        XCTAssertEqual(scenes(view: nil, preview: nil), [])
        XCTAssertNil(ElementInspector.held([], picked: .next))
        XCTAssertEqual(ElementInspector.scenes(show: nil, viewItem: "B2", previewItem: "B3", previewOn: true), [])
    }

    // MARK: Its rows

    /// v0.4.46 row 64: a still of the show's own is no clip.
    func testAPictureOfTheShowIsAPicture() {
        var show = show
        show.media = [.init(id: "studio_loop", kind: "image")]
        let row = ElementInspector.rows(show: show, scene: "SCN_TWO_SHOT", inputs: inputs()).last
        XCTAssertEqual([row?.name, row?.detail, row?.symbol], ["Studio loop", "picture", "photo.fill"])
    }

    func testTheStackReadsInTheOperatorsWordsTopFirst() {
        let rows = ElementInspector.rows(show: show, scene: "SCN_TWO_SHOT", inputs: inputs(["camera:main": "Desk"]))
        XCTAssertEqual(rows.map(\.name), ["Name box", "Ana", "Desk", "Studio loop"], "a camera and a guest are called what the IN column calls them")
        XCTAssertEqual(rows.map(\.detail), ["graphic", "guest", "camera", "video, looping"])
        XCTAssertEqual(rows.map(\.changed), [false, false, true, true])
        XCTAssertEqual(rows.map(\.movable), [false, true, true, true], "a graphic's box is fixed in this build")
        XCTAssertEqual(ElementInspector.rows(show: show, scene: "NOPE", inputs: []), [])
    }

    /// v0.4.46 row 54: the name is the operator's, the id is the show's.
    func testAnyElementIsCalledWhatTheOperatorCallsIt() throws {
        let named = { (id: String, names: [String: String], package: String) in
            ElementInspector.rows(show: self.show, scene: "SCN_TWO_SHOT", inputs: self.inputs(names), names: names, package: package).first { $0.id == id }!
        }
        let plain = try XCTUnwrap(ElementInspector.rows(show: show, scene: "SCN_TWO_SHOT", inputs: inputs(), package: "/a").first { $0.name == "Name box" })
        let naming = try XCTUnwrap(plain.naming)
        XCTAssertEqual(naming.plain, "Name box")
        let names = InputNames.renamed([:], id: naming.key, to: "Lower third", defaultName: naming.plain)
        XCTAssertEqual(named(plain.id, names, "/a").name, "Lower third")
        XCTAssertEqual(named(plain.id, names, "/a").naming, naming, "and its plain name is not forgotten")
        XCTAssertEqual(named(plain.id, names, "/b").name, "Name box", "in another show that id is another thing")
        XCTAssertEqual(InputNames.renamed(names, id: naming.key, to: " ", defaultName: naming.plain), [:])
        let desk = try XCTUnwrap(ElementInspector.rows(show: show, scene: "SCN_TWO_SHOT", inputs: inputs()).first { $0.detail == "camera" }?.naming)
        XCTAssertEqual(desk, .init(key: "camera:main", plain: "Camera 1"), "a camera's is its input's: one thing has one name everywhere")
    }

    func testAnOlderControlPlaneOffersAnEmptyStack() {
        var older = show
        older.scenes = [.init(id: "SCN_OPEN", name: "Open")]
        XCTAssertEqual(ElementInspector.rows(show: older, scene: "SCN_OPEN", inputs: []), [])
    }

    // MARK: What a press sends

    func testTheEyeSendsWhatTheHandAskedForNotTheOtherOne() {
        XCTAssertEqual(ElementInspector.eye(row("guest"), in: onAir, everyScene: false),
                       .elementSet(elementId: "guest", scope: "SCN_TWO_SHOT", visible: false))
        XCTAssertEqual(ElementInspector.eye(row("bg"), in: onAir, everyScene: false),
                       .elementSet(elementId: "bg", scope: "SCN_TWO_SHOT", visible: true))
    }

    func testAChangeIsThisScenesUnlessEverySceneIsAsked() {
        let guest = row("guest", "SCN_GUEST")
        XCTAssertEqual(ElementInspector.place(.topRight, guest, in: next, everyScene: false),
                       .elementSet(elementId: "guest", scope: "SCN_GUEST", box: BoxPreset.topRight.box, over: 9), "it glides there")
        XCTAssertEqual(ElementInspector.place(.topRight, guest, in: next, everyScene: true),
                       .elementSet(elementId: "guest", scope: nil, box: BoxPreset.topRight.box, over: 9))
        XCTAssertEqual(ElementInspector.put(BoxPreset.topRight.box, guest, in: next, everyScene: false),
                       .elementSet(elementId: "guest", scope: "SCN_GUEST", box: BoxPreset.topRight.box), "under a hand it is where the hand is")
        XCTAssertEqual(ElementInspector.opacity(0.5, guest, in: next, everyScene: true), .elementSet(elementId: "guest", scope: nil, opacity: 0.5))
        XCTAssertEqual(ElementInspector.eye(guest, in: next, everyScene: true), .elementSet(elementId: "guest", scope: nil, visible: false))
    }

    func testOpacityIsHeldInRangeAndSentInWholePercents() {
        let g = row("guest")
        func sent(_ v: Double) -> ShellCommand { ElementInspector.opacity(v, g, in: onAir, everyScene: false) }
        XCTAssertEqual(sent(1.3), .elementSet(elementId: "guest", scope: "SCN_TWO_SHOT", opacity: 1))
        XCTAssertEqual(sent(-0.2), .elementSet(elementId: "guest", scope: "SCN_TWO_SHOT", opacity: 0))
        XCTAssertEqual(sent(0.33333), .elementSet(elementId: "guest", scope: "SCN_TWO_SHOT", opacity: 0.33))
    }

    func testAsPlannedPutsBackWhatTheShowHasInThisSceneAndIsQuietWhenItIsThere() {
        XCTAssertEqual(ElementInspector.asPlanned(row("cam"), in: onAir),
                       .elementSet(elementId: "cam", scope: "SCN_TWO_SHOT", visible: true, opacity: 1, box: .init(x: 0.03, y: 0.2, w: 0.46, h: 0.46), wall: .init(enabled: false), over: 9))
        XCTAssertNil(ElementInspector.asPlanned(row("guest"), in: onAir))
    }

    func testAsPlannedNeverSendsAGraphicsBox() throws {
        // A graphic hidden on air: its box is refused in this build (row 5),
        // and a refused patch would keep none of it.
        let json = """
        {"scenes":[{"id":"S","name":"S","elements":[{"id":"gfx","kind":"graphic","source":null,"visible":false,"opacity":1,
          "box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":true,"declared":{"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1}},
          "changedHere":["visible"],"changedEverywhere":[]}]}]}
        """
        let s = try JSONDecoder().decode(ShowStateView.self, from: Data(json.utf8))
        let gfx = try XCTUnwrap(ElementInspector.rows(show: s, scene: "S", inputs: []).first)
        XCTAssertEqual(ElementInspector.asPlanned(gfx, in: InspectedScene(place: .onAir, id: "S", item: "A", name: "S", live: true)),
                       .elementSet(elementId: "gfx", scope: "S", visible: true, opacity: 1, box: nil, over: 9))
    }

    // MARK: Places

    func testAPlaceNeverStretchesAPictureAndStaysInTheFrame() {
        for p in BoxPreset.allCases {
            XCTAssertEqual(p.box.w, p.box.h, "\(p): the same part of the frame each way, so the picture keeps its shape")
            XCTAssertGreaterThanOrEqual(min(p.box.x, p.box.y), 0, "\(p)")
            XCTAssertLessThanOrEqual(max(p.box.x + p.box.w, p.box.y + p.box.h), 1, "\(p)")
            XCTAssertEqual(BoxPreset.of(guest(at: p.box)), p, "a box on a place lights that place and no other")
        }
        XCTAssertNil(BoxPreset.of(guest(at: .init(x: 0.1, y: 0.1, w: 0.5, h: 0.5))))
        XCTAssertLessThanOrEqual(BoxPreset.left.box.x + BoxPreset.left.box.w, BoxPreset.right.box.x, "side by side, never over each other")
    }

    private func guest(at box: ShowStateView.Box, _ crop: ShowStateView.Crop = .all) -> ElementRow { row("guest").at(box, crop) }

    func testAPictureOfAnotherShapeGoesInTheMiddleOfItsPlace() throws {
        // The left half of a guest is twice as high as it is wide.
        let half = guest(at: .init(x: 0, y: 0, w: 0.5, h: 1), .init(u: 0, v: 0, w: 0.5, h: 1))
        XCTAssertEqual(BoxPreset.full.box(for: half), .init(x: 0.25, y: 0, w: 0.5, h: 1))
        XCTAssertEqual(BoxPreset.topRight.box(for: half), .init(x: 0.76, y: 0.04, w: 0.14, h: 0.28))
        for p in BoxPreset.allCases { XCTAssertEqual(BoxPreset.of(half.at(p.box(for: half), half.crop)), p) }
        XCTAssertEqual(ElementInspector.place(.full, half, in: onAir, everyScene: false),
                       .elementSet(elementId: "guest", scope: "SCN_TWO_SHOT", box: .init(x: 0.25, y: 0, w: 0.5, h: 1), over: 9), "and the same part of it is shown")
        // A file has the shape the show gave it: here a picture on its side.
        let json = """
        {"scenes":[{"id":"S","name":"S","elements":[{"id":"pic","kind":"clip","source":{"kind":"asset","id":"a"},"visible":true,"opacity":1,
          "box":{"x":0.1,"y":0.1,"w":0.1,"h":0.4},"boxFixed":false,"crop":{"u":0,"v":0,"w":0.5,"h":1},"wall":{"color":"#000000","tolerance":0.4},
          "declared":{"visible":true,"opacity":1,"box":{"x":0.4,"y":0.1,"w":0.2,"h":0.8},"crop":{"u":0,"v":0,"w":1,"h":1},"wall":null},
          "changedHere":["crop"],"changedEverywhere":[]}]}]}
        """
        let s = try JSONDecoder().decode(ShowStateView.self, from: Data(json.utf8))
        let pic = try XCTUnwrap(ElementInspector.rows(show: s, scene: "S", inputs: []).first)
        XCTAssertEqual(BoxPreset.full.box(for: pic), .init(x: 0.4375, y: 0, w: 0.125, h: 1), "an eighth as wide as it is high")
        XCTAssertTrue(pic.changed)
        XCTAssertEqual(ElementInspector.asPlanned(pic, in: onAir), .elementSet(
            elementId: "pic", scope: "SCN_TWO_SHOT", visible: true, opacity: 1, box: .init(x: 0.4, y: 0.1, w: 0.2, h: 0.8), crop: .all, wall: .init(enabled: false), over: 9))
    }

    /// v0.4.46 row 65.
    func testHowAThingComesAndGoesIsOneOfAFewWaysAndTimes() throws {
        let guest = row("guest")
        func menu(_ r: ElementRow, everyScene: Bool = false) -> [[TransitionMenu.Choice]] { ElementInspector.entrance(r, in: onAir, everyScene: everyScene, rate: 30) }
        XCTAssertEqual(menu(guest).map { $0.map(\.title) }, [["Cut", "Fade", "Slide", "Grow"], ["0.2 s", "0.3 s", "0.5 s", "1.0 s", "2.0 s"]])
        XCTAssertEqual(menu(guest).flatMap { $0 }.filter(\.on).map(\.title), ["Fade", "0.3 s"])
        XCTAssertEqual(menu(row("name_box"))[0].map(\.title), ["Cut", "Fade", "Slide"], "words do not grow")
        // Each press says one thing, and the rest stays.
        XCTAssertEqual(menu(guest)[0][2].command.payload, ["elementId": "guest", "scope": "SCN_TWO_SHOT", "patch": .object(["entrance": .object(["kind": "slide"])])])
        XCTAssertEqual(menu(guest, everyScene: true)[1][2].command.payload, ["elementId": "guest", "patch": .object(["entrance": .object(["durationFrames": 15])])])
        // As it is on the air: a cut takes no time, and one of its own length has it in the list.
        let json = { (way: String) in """
            {"scenes":[{"id":"S","name":"S","elements":[{"id":"pic","kind":"clip","source":{"kind":"asset","id":"a"},"visible":true,"opacity":1,
              "box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":false,"entrance":\(way),
              "declared":{"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1},"entrance":{"kind":"grow","durationFrames":12}},
              "changedHere":["entrance"],"changedEverywhere":[]}]}]}
            """ }
        func pic(_ way: String) throws -> ElementRow {
            let s = try JSONDecoder().decode(ShowStateView.self, from: Data(json(way).utf8))
            return try XCTUnwrap(ElementInspector.rows(show: s, scene: "S", inputs: []).first)
        }
        let cut = try pic(#"{"kind":"cut"}"#), slow = try pic(#"{"kind":"grow","durationFrames":36}"#), plan = try pic(#"{"kind":"grow","durationFrames":12}"#)
        XCTAssertEqual(menu(cut).count, 1)
        XCTAssertEqual(menu(slow)[1].filter(\.on).map(\.title), ["1.2 s"])
        XCTAssertEqual([cut.changed, slow.changed, plan.changed], [true, true, false])
        XCTAssertEqual(ElementInspector.asPlanned(cut, in: onAir), .elementSet(
            elementId: "pic", scope: "SCN_TWO_SHOT", visible: true, opacity: 1, box: .full, entrance: .init(kind: .grow, durationFrames: 12), over: 9))
        // From a control plane that does not say: nothing is offered.
        XCTAssertEqual(menu(try pic("null")), [])
    }

    /// v0.4.46 row 66.
    func testAPicturesLookIsOneFaderOnOneThingAtATime() throws {
        let guest = row("guest")
        func words(_ r: ElementRow, low: Bool = false) -> [[String]] { ElementInspector.dials(r, low: low).map { $0.map { ElementInspector.title($0, r) } } }
        let colors = ["Light", "Contrast", "Color", "Warmth"], edges = ["Sharpness", "Blur", "Round Corners"]
        XCTAssertEqual(words(guest), [["How Solid"], colors, edges])
        XCTAssertEqual(words(guest, low: true), [["How Solid"], colors, edges, ["Remove a Color"]], "in a low window the line below is one of them")
        XCTAssertEqual(words(row("name_box"), low: true), [["How Solid"]], "words have no picture")
        let json = #"{"scenes":[{"id":"S","name":"S","elements":[{"id":"two","kind":"group","source":null,"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":false,"declared":{"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1}},"changedHere":[],"changedEverywhere":[]}]}]}"#
        let s = try JSONDecoder().decode(ShowStateView.self, from: Data(json.utf8))
        XCTAssertEqual(words(try XCTUnwrap(ElementInspector.rows(show: s, scene: "S", inputs: []).first)), [["How Solid"], colors, ["Sharpness", "Blur"]],
                       "a group is as large as the frame: its corners are not those of what is in it")
        func sent(_ e: ShowStateView.Effect, _ v: Double) -> JSONValue? { ElementInspector.effect(e, v, guest, in: onAir, everyScene: false).payload["patch"] }
        XCTAssertEqual(sent(.warmth, -0.2049), .object(["effects": .object(["warmth": -0.2])]), "the others stay as they are")
        XCTAssertEqual(sent(.saturation, -3), .object(["effects": .object(["saturation": -1])]))
        XCTAssertEqual(sent(.blur, -3), .object(["effects": .object(["blur": 0])]))
        XCTAssertEqual([0.2, -0.2, 0].map { ElementInspector.percent($0, bothWays: true) }, ["+20%", "-20%", "0%"])
        XCTAssertEqual(ElementInspector.percent(0.2, bothWays: false), "20%")
    }

    func testALookThatIsNotAsPlannedIsPutBackWhole() throws {
        let json = { (now: String) in """
            {"scenes":[{"id":"S","name":"S","elements":[{"id":"pic","kind":"clip","source":{"kind":"asset","id":"a"},"visible":true,"opacity":1,
              "box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":false,"effects":\(now),
              "declared":{"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1},"effects":{"corners":1,"contrast":0.1}},
              "changedHere":["effects"],"changedEverywhere":[]}]}]}
            """ }
        func pic(_ now: String) throws -> ElementRow {
            let s = try JSONDecoder().decode(ShowStateView.self, from: Data(json(now).utf8))
            return try XCTUnwrap(ElementInspector.rows(show: s, scene: "S", inputs: []).first)
        }
        let other = try pic(#"{"warmth":-0.4,"contrast":0.1,"glow":1}"#)
        XCTAssertEqual(other.effects, [.warmth: -0.4, .contrast: 0.1], "one this board does not know is not shown")
        XCTAssertEqual(ElementInspector.title(.effect(.warmth), other), "Warmth  -40%")
        XCTAssertTrue(other.changed)
        XCTAssertEqual(ElementInspector.asPlanned(other, in: onAir), .elementSet(
            elementId: "pic", scope: "SCN_TWO_SHOT", visible: true, opacity: 1, box: .full, effects: [.warmth: 0, .corners: 1], over: 9))
        XCTAssertFalse(try pic(#"{"contrast":0.1,"corners":1,"blur":0}"#).changed)
        // From a control plane that does not say, nothing is.
        XCTAssertEqual(row("guest").effects, [:])
    }

    /// v0.4.46 row 67.
    func testAVideosSoundIsOffAndOnAndAsLoudAsItIsPut() throws {
        func video(_ now: String, _ plan: String = #"{"gainDb":0,"muted":false}"#) throws -> ElementRow {
            let json = """
                {"scenes":[{"id":"S","name":"S","elements":[{"id":"v","kind":"clip","source":{"kind":"asset","id":"a"},"visible":true,"opacity":1,
                  "box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":false,"sound":\(now),
                  "declared":{"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1},"sound":\(plan)},"changedHere":[],"changedEverywhere":[]}]}]}
                """
            let s = try JSONDecoder().decode(ShowStateView.self, from: Data(json.utf8))
            return try XCTUnwrap(ElementInspector.rows(show: s, scene: "S", inputs: []).first)
        }
        func sent(_ c: ShellCommand?) -> JSONValue? { c?.payload["patch"] }
        func press(_ r: ElementRow) -> JSONValue? { sent(ElementInspector.speaker(r, in: onAir, everyScene: false)) }
        func put(_ v: Double, _ r: ElementRow) -> JSONValue? { sent(ElementInspector.sound(v, r, in: onAir, everyScene: false)) }
        func audio(_ of: [String: JSONValue]) -> JSONValue { .object(["audio": .object(of)]) }
        let on = try video(#"{"gainDb":0,"muted":false}"#), off = try video(#"{"gainDb":-12,"muted":true}"#)
        XCTAssertEqual([on, off].map(ElementInspector.loudness), [1, 0])
        XCTAssertEqual([on.changed, off.changed], [false, true])
        // The speaker: off, and on again as loud as it was; what a hand left
        // at next to nothing comes on as it came.
        XCTAssertEqual(press(on), audio(["muted": true]))
        XCTAssertEqual(press(off), audio(["muted": false]))
        XCTAssertEqual(press(try video(#"{"gainDb":-52,"muted":true}"#)), audio(["muted": false, "gainDb": 0]))
        // The fader: at nothing it is off; an off one that is moved up is on.
        XCTAssertEqual(put(0.5, on), audio(["gainDb": -6]))
        XCTAssertEqual(put(0, on), audio(["muted": true]))
        XCTAssertEqual(put(0.25, off), audio(["gainDb": -12, "muted": false]))
        XCTAssertEqual(put(2, on), audio(["gainDb": 0]))
        XCTAssertEqual(ElementInspector.dials(on, low: false)[0], [.solid, .sound])
        XCTAssertEqual([on, off].map { ElementInspector.title(.sound, $0) }, ["How Loud", "How Loud  0%"])
        XCTAssertEqual(ElementInspector.asPlanned(off, in: onAir), .elementSet(
            elementId: "v", scope: "SCN_TWO_SHOT", visible: true, opacity: 1, box: .full, sound: .init(gainDb: 0, muted: false), over: 9))
        // What has no sound has no speaker, nor from a control plane that does not say.
        for r in [row("guest"), try video("null", "null")] {
            XCTAssertNil(press(r))
            XCTAssertEqual(ElementInspector.dials(r, low: false)[0], [.solid])
        }
    }

    func testAColourIsTakenOutAndASecondPressLeavesItIn() throws {
        let plain = row("guest")
        func sent(_ c: WallColor, _ r: ElementRow) -> ShellCommand { ElementInspector.wall(c, r, in: onAir, everyScene: false) }
        func patch(_ c: ShellCommand) -> JSONValue? { c.payload["patch"] }
        XCTAssertEqual(patch(sent(.green, plain)), .object(["chromaKey": .object(["enabled": true, "color": "green"])]))
        XCTAssertEqual(patch(sent(.black, plain)), .object(["chromaKey": .object(["enabled": true, "color": "custom", "customColorHex": "#000000"])]))
        var green = plain
        green.wall = .init(color: "green", tolerance: 0.3)
        XCTAssertEqual(patch(sent(.green, green)), .object(["chromaKey": .object(["enabled": false])]))
        XCTAssertEqual(patch(sent(.blue, green)), .object(["chromaKey": .object(["enabled": true, "color": "blue"])]), "another colour, as much of it")
        XCTAssertEqual(patch(ElementInspector.wall(much: 1.234, green, in: onAir, everyScene: true)),
                       .object(["chromaKey": .object(["enabled": true, "tolerance": 1])]))
    }

    // MARK: Nothing scrolls

    func testEveryElementIsOnExactlyOnePage() {
        for count in 0...23 {
            for capacity in 0...6 {
                var seen: [Int] = []
                let pages = ElementInspector.page(count: count, capacity: capacity, asked: 0).of
                for n in 0..<pages { seen += Array(ElementInspector.page(count: count, capacity: capacity, asked: n).range) }
                XCTAssertEqual(seen, Array(0..<count), "\(count) elements, \(capacity) to a page")
            }
        }
        XCTAssertEqual(ElementInspector.page(count: 5, capacity: 2, asked: 9).number, 2, "a page past the last is the last")
        XCTAssertEqual(ElementInspector.page(count: 5, capacity: 2, asked: -1).number, 0)
    }

    func testAPageOfClosedRowsFitsItsRoom() {
        for height in stride(from: 100.0, through: 700, by: 7) {
            for count in 1...24 {
                let c = ElementInspector.capacity(height: height, count: count), shown = Double(min(c, count)), paged = count > c
                let used = shown * ElementInspector.rowHeight + (shown - 1) * ElementInspector.gap + (paged ? ElementInspector.rowHeight + ElementInspector.gap : 0)
                XCTAssertLessThanOrEqual(used, height, "\(count) elements in \(height) pt, \(c) to a page")
            }
        }
        XCTAssertEqual(ElementInspector.capacity(height: 203, count: 6), 6, "six are in sight in the smallest window")
    }

    /// Row 79: an open one has every setting named at once, wherever that fits.
    func testAnOpenElementHasAllOfItsSettingsNamedAtOnce() {
        let camera = row("cam"), words = row("name_box"), smallest = 203.0
        XCTAssertEqual(ElementInspector.room(camera, height: 300), .whole)
        XCTAssertEqual(ElementInspector.settings(camera, .whole).map(\.word), ["Solid", "Light", "Contrast", "Color", "Warmth", "Sharp", "Blur", "Corners"])
        XCTAssertEqual(ElementInspector.room(camera, height: smallest), .turns, "in the smallest window what goes of it is one of them")
        XCTAssertEqual(ElementInspector.settings(camera, .turns).last, .background)
        XCTAssertEqual(ElementInspector.settings(camera, .menu), [], "a window lower than any has the menu")
        XCTAssertEqual(ElementInspector.room(camera, height: 150), .menu)
        XCTAssertEqual(ElementInspector.settings(words, .whole), [.solid], "words have one, on its line")
        // The others stay in sight where they fit with it.
        XCTAssertTrue(ElementInspector.isAlone(camera, height: 300, count: 4))
        XCTAssertFalse(ElementInspector.isAlone(camera, height: 420, count: 4))
        XCTAssertFalse(ElementInspector.isAlone(camera, height: 150, count: 1), "there is nobody to put away")
        for r in [camera, words] {
            for height in stride(from: 160.0, through: 700, by: 7) {
                let room = ElementInspector.room(r, height: height)
                if room != .menu { XCTAssertLessThanOrEqual(ElementInspector.height(r, room), height) }
            }
        }
    }

    func testASettingSaysHowMuchOnlyWhereItIsNotAsItCame() throws {
        let camera = row("cam")
        XCTAssertEqual(ElementInspector.value(.solid, camera), "80%")
        XCTAssertNil(ElementInspector.value(.effect(.warmth), camera))
        XCTAssertNil(ElementInspector.value(.solid, row("guest")))
    }

    // MARK: The board follows

    func testAnElementChangedOnTheDeckIsReadAgain() {
        XCTAssertTrue(ShellModel.showChanged(["elementPatches"]))
        XCTAssertTrue(ShellModel.showChanged(["audioBuses", "itemStates"]))
        XCTAssertTrue(ShellModel.showChanged(nil), "a change that does not say what it is counts")
        XCTAssertFalse(ShellModel.showChanged(["audioBuses"]), "a fader's level is not the show's picture")
    }
}
