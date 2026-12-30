import XCTest
@testable import NBEShell
@testable import NBEProtocol

/// SPEC v0.4.46 row 72: routines, on the board.
final class RoutineDeskTests: XCTestCase {
    private typealias Routine = ShowStateView.Routine
    private typealias Step = Routine.Step
    private typealias When = Routine.When
    private let show = Fixture.show
    private let inputs = Inputs.rows(status: Fixture.status, telemetry: Fixture.telemetry, show: Fixture.show)
    private let us = Locale(identifier: "en_US"), uk = Locale(identifier: "en_GB")

    private func words(_ c: ShellCommand) -> String { RoutineDesk.words(Step(c), show: show, inputs: inputs) }

    func testTheyAreReadAsTheControlPlaneSendsThem() throws {
        let read = try JSONDecoder().decode(ShowStateView.self, from: Data(#"""
        {"routines":{"held":true,"watching":{"routineId":null,"steps":[{"command":"marker.add","payload":{"name":"x"}}]},"list":[
          {"id":"1","name":"Break","when":{"kind":"ended","itemRef":"A1","off":true},"now":{"step":1,"by":"itself","untilMs":5000},"stopped":null,
           "steps":[{"command":"preview.set","payload":{"itemRef":"A1"}},{"command":"view.take","payload":{},"afterMs":500}]},
          {"id":"2","name":"Two","when":null,"now":null,"stopped":{"step":0,"why":"it is gone"},"steps":[]}]}}
        """#.utf8)).routines
        XCTAssertEqual(read, .init(list: [
            Routine(id: "1", name: "Break", steps: [Step("preview.set", ["itemRef": "A1"]), Step("view.take", afterMs: 500)], when: When(.ended, itemRef: "A1", off: true), now: .init(step: 1, by: .itself, untilMs: 5000)),
            Routine(id: "2", name: "Two", stopped: .init(step: 0, why: "it is gone")),
        ], watching: .init(steps: [Step("marker.add", ["name": "x"])]), held: true))
        XCTAssertNil(try JSONDecoder().decode(ShowStateView.self, from: Data(#"{"routines":null}"#.utf8)).routines, "no show")
    }

    /// Every step there can be reads as the operator would say it.
    func testAStepIsSaidInPlainWords() {
        XCTAssertEqual(words(.previewSet(itemRef: "B3")), "Preview: Guest")
        XCTAssertEqual(words(.previewSet(itemRef: "ZZ")), "Preview: a scene that is gone")
        XCTAssertEqual(words(.cut(itemRef: "A2")), "Cut to Host camera")
        XCTAssertEqual(words(.take(transition: .mix, durationFrames: 15)), "MIX 0.5 s to the View")
        XCTAssertEqual(words(.take(transition: .cut, durationFrames: nil)), "CUT to the View")
        XCTAssertEqual(words(.takePreset(preset: "wipe")), "The scene\u{2019}s own transition to the View")
        XCTAssertEqual(words(.viewFtb(on: true)), "Fade to black")
        XCTAssertEqual(words(.viewFtb(on: false)), "Back from black")
        XCTAssertEqual(words(.graphicShow(templateId: "tpl_name", fields: ["role": "Reporter", "name": "Ana Ruiz"])), "Graphic: Ana Ruiz")
        XCTAssertEqual(words(.graphicHide(templateId: "tpl_name")), "Graphic away: Name")
        XCTAssertEqual(words(.breakingShow(headline: "Port shut", subhead: nil)), "BREAKING: Port shut")
        XCTAssertEqual(words(.overlayShow(overlayId: "ol_ticker")), "TICKER on")
        XCTAssertEqual(words(.overlayHide(overlayId: "bug")), "BUG off")
        XCTAssertEqual(words(.soundboardPlay(assetId: "bed_news")), "Sound: Bed news")
        XCTAssertEqual(words(.soundboardStopAll), "Every sound stops")
        XCTAssertEqual(words(.audioBusMute(bus: "mic", muted: true)), "Microphone muted")
        XCTAssertEqual(words(.audioBusMute(bus: "music", muted: false)), "Music open")
        XCTAssertEqual(words(.guestMute(guestId: "g1", muted: true)), "Ana muted")
        XCTAssertEqual(words(.guestBackstage(guestId: "g1", backstage: false)), "Let Ana in")
        XCTAssertEqual(words(.guestBackstage(guestId: "g1", backstage: true)), "Ana backstage")
        XCTAssertEqual(words(.guestMessage(guestId: "g1", text: "Please wrap up")), "To Ana: Please wrap up")
        XCTAssertEqual(words(.guestMessage(guestId: "g1", text: "")), "Nothing on Ana\u{2019}s screen")
        XCTAssertEqual(words(.tickerSource(.rss)), "Ticker: the news")
        XCTAssertEqual(words(.tickerSet(.paused(true))), "Ticker stands")
        XCTAssertEqual(words(.recordStart(outputId: nil)), "Start recording")
        XCTAssertEqual(RoutineDesk.words(Step("audio.bus.set", ["bus": "mic", "gainDb": -6]), show: show, inputs: inputs), "Microphone to -6 dB")
        XCTAssertEqual(RoutineDesk.words(Step("element.toggle", ["elementId": "bug", "visible": false]), show: show, inputs: inputs), "Hide Bug")
        XCTAssertEqual(RoutineDesk.words(Step("element.set", ["elementId": "cam", "patch": .object(["visible": true])]), show: show, inputs: inputs,
                                         names: [InputNames.element("cam", show: "/shows/dress"): "Me"], package: "/shows/dress"), "Show Me")
    }

    /// Nothing that is offered is said by its command, and all of it says
    /// something else.
    func testWhatCanBeAddedIsSaidPlainlyAndOnce() {
        let page = GraphicPage(templateId: "tpl_name", values: ["name": "Ana Ruiz", "role": "Reporter"])
        let groups = RoutineDesk.choices(show: show, pages: [page], inputs: inputs)
        XCTAssertEqual(groups.map(\.title), ["Scene to the Preview", "Preview to the View", "Cut to a Scene", "Graphic", "Overlay", "Sound", "Mute and Open", "Ticker", "Captions", "The Show"])
        for g in groups {
            XCTAssertEqual(Set(g.choices.map(\.words)).count, g.choices.count, g.title)
            for c in g.choices { XCTAssertFalse(c.words.isEmpty || c.words.contains(c.step.command), "\(c)") }
        }
        XCTAssertEqual(groups[0].choices.map(\.words), ["Open", "Host camera", "Host and guest", "Guest", "Field report", "Close"])
        XCTAssertEqual(groups[0].choices[3].step, Step("preview.set", ["itemRef": "B3"]))
        XCTAssertEqual(groups[1].choices.map(\.words), ["CUT", "MIX 0.5 s", "WIPE 0.7 s", "MOVE 0.7 s", "SLIDE 0.7 s", "DIP 1.0 s"])
        XCTAssertEqual(groups[3].choices.map(\.words), ["Graphic: Ana Ruiz", "Graphic away: Name", "Graphic away: Headline", "Breaking away"])
        let door = { (bySelf: Bool) in RoutineDesk.choices(show: self.show, pages: [], inputs: self.inputs, bySelf: bySelf).flatMap(\.choices).map(\.words).filter { $0.contains("Ana") } }
        XCTAssertEqual(door(false), ["Ana muted", "Ana open", "Let Ana in", "Ana backstage"])
        XCTAssertEqual(door(true), ["Ana muted", "Ana open", "Ana backstage"], "what begins by itself lets nobody in")
        XCTAssertEqual(RoutineDesk.choices(show: nil, pages: [], inputs: []).map(\.title), ["Preview to the View", "Sound", "Mute and Open", "Captions", "The Show"])
    }

    func testAKeySaysWhereItIsAndWhenItBegins() {
        var r = Routine(id: "1", name: "Break", steps: [Step(.viewFtb(on: true)), Step(.viewFtb(on: false), afterMs: 5000)])
        let line = { (r: Routine, now: Double) in RoutineDesk.line(r, show: self.show, inputs: self.inputs, now: Date(timeIntervalSince1970: now), locale: self.us) }
        XCTAssertEqual(line(r, 0), "2 steps")
        XCTAssertEqual(line(Routine(id: "1", name: "x", steps: [Step(.viewFtb(on: true))]), 0), "1 step")
        XCTAssertEqual(line(Routine(id: "1", name: "x"), 0), "Nothing in it yet")
        XCTAssertEqual(RoutineDesk.press(r), .routineRun(id: "1"))
        r.when = When(.onAir, itemRef: "B3")
        XCTAssertEqual(line(r, 0), "With Guest")
        r.when?.off = true
        XCTAssertEqual(line(r, 0), "Not now: With Guest")
        r.stopped = .init(step: 1, why: "no")
        XCTAssertEqual(line(r, 0), "Stopped at step 2")
        r.now = .init(step: 1, untilMs: 103_000)
        XCTAssertEqual(line(r, 100.2), "2 of 2, waits 0:03")
        XCTAssertEqual(line(r, 104), "2 of 2")
        XCTAssertEqual(RoutineDesk.press(r), .routineStop(id: "1"))
    }

    func testWhenItBeginsIsSaidAndTyped() {
        let said = { (w: When, l: Locale) in RoutineDesk.when(w, show: self.show, inputs: self.inputs, locale: l).replacingOccurrences(of: "\u{202F}", with: " ") }
        XCTAssertEqual(said(When(.clock, at: "20:00"), us), "At 8:00 PM")
        XCTAssertEqual(said(When(.clock, at: "20:00"), uk), "At 20:00")
        XCTAssertEqual(said(When(.started, afterMs: 90_000), us), "1:30 after START")
        XCTAssertEqual(said(When(.ended, itemRef: "A1"), us), "After Open")
        XCTAssertEqual(said(When(.guest, guestId: "g1"), us), "When Ana joins")
        XCTAssertEqual(said(When(.guest), us), "When a guest joins")
        for (typed, at) in ["20:00": "20:00", "8:30 pm": "20:30", "8pm": "20:00", "12 AM": "00:00", "12:15 p.m.": "12:15", "2030": "20:30", "930": "09:30", "7:05": "07:05"] {
            XCTAssertEqual(RoutineDesk.clock(typed), at, typed)
        }
        for typed in ["", "8", "24:00", "12:60", "13 pm", "0 am", "soon", "1:2", "8:30:10", "-1:30"] { XCTAssertNil(RoutineDesk.clock(typed), typed) }
        // What it is shown as is typed back as the same.
        for l in [us, uk] { XCTAssertEqual(RoutineDesk.clock(RoutineDesk.time("00:07", locale: l)), "00:07", l.identifier) }
        XCTAssertEqual(RoutineDesk.after("5"), 300_000)
        XCTAssertEqual(RoutineDesk.after("1:30"), 90_000)
        XCTAssertEqual(RoutineDesk.after("1:00:00"), 3_600_000)
        for typed in ["", "0", "x", "-1", "1:", "2000"] { XCTAssertNil(RoutineDesk.after(typed), typed) }
        XCTAssertEqual(RoutineDesk.notNow(When(.guest)), When(.guest, off: true))
        XCTAssertEqual(RoutineDesk.notNow(When(.guest, off: true)), When(.guest))
    }

    func testAStepIsAddedMovedTimedAndTakenOut() {
        let a = Step(.cut(itemRef: "A2")), b = Step(.viewFtb(on: true), afterMs: 1000), c = Step(.viewFtb(on: false))
        let r = Routine(id: "4", name: "x", steps: [a, b])
        XCTAssertEqual(RoutineDesk.add(c, to: r), .routineSet(id: "4", steps: [a, b, c]))
        XCTAssertNil(RoutineDesk.add(c, to: Routine(id: "4", name: "x", steps: Array(repeating: a, count: 30))))
        XCTAssertEqual(RoutineDesk.out(0, of: r), .routineSet(id: "4", steps: [b]))
        XCTAssertEqual(RoutineDesk.move(0, by: 1, of: r), .routineSet(id: "4", steps: [b, a]))
        XCTAssertNil(RoutineDesk.move(0, by: -1, of: r))
        XCTAssertNil(RoutineDesk.move(1, by: 1, of: r))
        XCTAssertEqual(RoutineDesk.wait(2000, 0, of: r), .routineSet(id: "4", steps: [Step(.cut(itemRef: "A2"), afterMs: 2000), b]))
        XCTAssertEqual(RoutineDesk.wait(0, 1, of: r), .routineSet(id: "4", steps: [a, Step(.viewFtb(on: true))]))
        XCTAssertEqual(RoutineDesk.waits.prefix(4).map { RoutineDesk.wait($0) } + [RoutineDesk.wait(60_000)], ["at once", "after 0.5 s", "after 1 s", "after 2 s", "after 1:00"])
        XCTAssertEqual([RoutineDesk.short(nil), RoutineDesk.short(0), RoutineDesk.short(500), RoutineDesk.short(120_000)], [nil, nil, "0.5 s", "2:00"])
    }

    /// The row under the library is there while something begins by itself,
    /// runs or is watched, and what it says is what its key ends.
    func testTheRowThatIsAlwaysThere() {
        typealias Foot = RoutineDesk.Foot
        let foot = { (r: ShowStateView.Routines?) in RoutineDesk.foot(r, show: self.show, inputs: self.inputs) }
        var one = Routine(id: "1", name: "Break", steps: [Step(.viewFtb(on: true)), Step(.viewFtb(on: false))])
        XCTAssertNil(foot(nil))
        XCTAssertNil(foot(.init(list: [one])), "one a hand begins")
        one.now = .init(step: 0)
        XCTAssertEqual(foot(.init(list: [one])), Foot(itself: nil, words: "Break, 1 of 2", end: .stop(.routineStop(id: "1"))))
        let two = Routine(id: "2", name: "Hour", steps: one.steps, when: When(.clock, at: "20:00"), now: .init(step: 1, by: .itself))
        XCTAssertEqual(foot(.init(list: [one, two])), Foot(itself: true, words: "2 routines run", end: .stop(.routineStop())))
        one.now = nil
        var still = two
        still.now = nil
        XCTAssertEqual(foot(.init(list: [one, still])), Foot(itself: true, words: "Hour", end: nil))
        XCTAssertEqual(foot(.init(list: [one, still], held: true)), Foot(itself: false, words: "Nothing begins by itself", end: nil))
        XCTAssertEqual(foot(.init(held: true)), Foot(itself: false, words: "Nothing begins by itself", end: nil), "held is said, whatever there is")
        still.when?.off = true
        XCTAssertNil(foot(.init(list: [still])))
        XCTAssertEqual(foot(.init(list: [one], watching: .init())), Foot(itself: nil, words: "Watching: do it once", end: .done))
        XCTAssertEqual(foot(.init(watching: .init(steps: [Step(.cut(itemRef: "A2")), Step(.soundboardStopAll)]))), Foot(itself: nil, words: "Step 2. Every sound stops", end: .done))
    }
}
