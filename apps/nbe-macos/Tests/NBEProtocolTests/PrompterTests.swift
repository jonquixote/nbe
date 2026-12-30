import AppKit
import NBEProtocol
import SwiftUI
import XCTest
@testable import NBEOperatorShell
@testable import NBEShell

/// SPEC v0.4.46 row 89: what the presenter reads, under the camera.
@MainActor
final class PrompterTests: XCTestCase {
    private var dir: URL!
    private var store: UserDefaults!

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("prompter-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        UserDefaults.standard.removePersistentDomain(forName: "nbe.prompter")
        store = UserDefaults(suiteName: "nbe.prompter")
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
        UserDefaults.standard.removePersistentDomain(forName: "nbe.prompter")
    }

    // MARK: The script

    func testALineWithAScenesNameBeginsItsWords() {
        let s = Script("Good evening.\n# Host camera\nOne two three.\n\n## guest ##\nFour. #five\n#six\n")
        XCTAssertEqual(s.parts.map(\.name), ["Host camera", "guest"])
        XCTAssertEqual((s.text as NSString).substring(from: s.parts[1].words), "Four. #five\n#six\n")
        XCTAssertEqual(s.count, 8, "a heading is not said")
        XCTAssertEqual(s.part(of: "Guest", reading: 0)?.name, "guest")
        XCTAssertEqual(s.part(of: " HOST  Camera", reading: 0)?.name, "Host camera")
        XCTAssertNil(s.part(of: "Close", reading: 0))
        XCTAssertEqual(Script("").parts, [])
    }

    func testASceneThatComesAgainHasItsNextWords() {
        let s = Script("# Desk\nfirst\n# Clip\nroll\n# Desk\nsecond\n")
        XCTAssertEqual(s.parts.map(\.name), ["Desk", "Clip", "Desk"])
        XCTAssertEqual(s.part(of: "Desk", reading: 0), s.parts[0], "a show that begins with it")
        XCTAssertEqual(s.part(of: "Desk", reading: s.parts[0].words), s.parts[2], "the words of the first are being read already")
        XCTAssertEqual(s.part(of: "Desk", reading: s.parts[1].words), s.parts[2])
        XCTAssertEqual(s.part(of: "Desk", reading: s.parts[2].words), s.parts[0], "after the last the first again")
        // From before the first heading it is the first one.
        let t = Script("Hello.\n" + s.text)
        XCTAssertEqual(t.part(of: "Desk", reading: 0), t.parts[0])
    }

    func testANewScriptHasEverySceneOfTheShow() {
        let model = ShellModel()
        model.loadFixture()
        let s = Script(Script.empty(for: model.show))
        XCTAssertEqual(s.parts.map(\.name), (model.show?.rundown?.items ?? []).map { RunningOrder.name($0.id, show: model.show)! })
        XCTAssertEqual(s.count, 0)
        XCTAssertEqual(Script(Script.empty(for: nil)).parts, [])
    }

    // MARK: The voice

    func testItKnowsAVoiceFromTheRoom() {
        var it = TalkingNow()
        var now = 0.0
        func hears(_ db: Double, for seconds: Double) -> [Bool] {
            (0..<Int(seconds * 10)).map { _ in
                now += 0.1
                return it.hears(db, now: now)
            }
        }
        XCTAssertFalse(hears(-58, for: 5).contains(true), "a quiet room")
        XCTAssertFalse(hears(-51, for: 5).contains(true), "a chair")
        XCTAssertTrue(hears(-24, for: 3).allSatisfy { $0 }, "a soft voice, from its first word")
        XCTAssertTrue(hears(-58, for: 0.5).allSatisfy { $0 }, "a comma")
        XCTAssertEqual(hears(-58, for: 1).last, false, "the end")
        XCTAssertTrue(hears(-20, for: 240).allSatisfy { $0 }, "minutes without a breath")
        XCTAssertEqual(hears(-90, for: 1).last, false, "muted")
    }

    func testAFanIsTheRoomAfterAWhile() {
        var it = TalkingNow()
        _ = it.hears(-70, now: 0)
        var last = true
        for n in 1...400 { last = it.hears(-46, now: Double(n) / 10) }
        XCTAssertFalse(last)
        XCTAssertTrue(it.hears(-22, now: 40.1), "and a voice is still one over it")
    }

    // MARK: How it goes

    func testItStartsAndStopsSoftlyAndAtItsPace() {
        var r = Rolling()
        r.step(1 / 30, speed: 60, end: 1_000)
        XCTAssertLessThan(r.at, 1)
        for _ in 0..<60 { r.step(1 / 30, speed: 60, end: 1_000) }
        let from = r.at
        for _ in 0..<30 { r.step(1 / 30, speed: 60, end: 1_000) }
        XCTAssertEqual(r.at - from, 60, accuracy: 1)
        for _ in 0..<60 { r.step(1 / 30, speed: 0, end: 1_000) }
        XCTAssertTrue(r.isStill)
        r.go(to: 400)
        for _ in 0..<45 { r.step(1 / 30, speed: 60, end: 1_000) }
        XCTAssertGreaterThanOrEqual(r.at, 400)
        XCTAssertLessThan(r.at, 440, "there softly, then on")
        for _ in 0..<900 { r.step(1 / 30, speed: 60, end: 500) }
        XCTAssertEqual(r.at, 500, "the last line is where it ends")
        var look = PrompterLook()
        look.pace = 120
        XCTAssertEqual(look.speed(words: 60, height: 900), 30, "a minute has 120 of them: half a minute for all")
        XCTAssertEqual(look.speed(words: 0, height: 900), 0)
        XCTAssertEqual((0..<40).reduce(look) { l, _ in l.paced(10) }.pace, 240)
        XCTAssertEqual((0..<40).reduce(look) { l, _ in l.sized(-4) }.letters, 20)
    }

    // MARK: Its file

    func testWhatAnotherProgramWritesIsReadAndNothingIsLost() throws {
        let url = dir.appendingPathComponent("tonight.md")
        try "one\r\ntwo".write(to: url, atomically: true, encoding: .utf8)
        let file = try ScriptFile(url)
        XCTAssertEqual(file.text, "one\ntwo")
        XCTAssertNil(file.news())
        try touch(url, "one\ntwo\nthree", 10)
        XCTAssertEqual(file.news(), "one\ntwo\nthree")
        XCTAssertNil(file.news())
        XCTAssertNil(try file.write("mine"))
        XCTAssertEqual(try String(contentsOf: url, encoding: .utf8), "mine")
        XCTAssertNil(file.news(), "its own")
        // Changed by somebody else while something was typed: both are kept.
        try touch(url, "theirs", 20)
        XCTAssertEqual(try file.write("mine again"), "tonight 2.md")
        XCTAssertEqual(try String(contentsOf: url, encoding: .utf8), "theirs")
        XCTAssertEqual(try String(contentsOf: file.url, encoding: .utf8), "mine again")
    }

    func testAFilmIsNoScript() throws {
        let url = dir.appendingPathComponent("film.txt")
        try Data([0x00, 0x01, 0xFF, 0xD8]).write(to: url)
        XCTAssertThrowsError(try ScriptFile(url)) { XCTAssertEqual($0 as? ScriptFile.Not, .notText) }
        try Data(count: ScriptFile.most + 1).write(to: url)
        XCTAssertThrowsError(try ScriptFile(url)) { XCTAssertEqual($0 as? ScriptFile.Not, .tooLarge) }
        XCTAssertEqual(ScriptFile.own(home: dir, package: "/Users/x/shows/first-show").path, dir.path + "/scripts/first-show.md")
    }

    private func touch(_ url: URL, _ text: String, _ ahead: Double) throws {
        try text.write(to: url, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSinceNow: ahead)], ofItemAtPath: url.path)
    }

    // MARK: The window

    private func turn(_ s: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: s)) }

    func testItIsAtTheScenesWordsAndGoesOnWhileThePresenterTalks() throws {
        let fixture = boardFixture
        boardFixture = true
        defer { boardFixture = fixture }
        _ = NSApplication.shared
        let model = ShellModel()
        model.loadFixture()
        let long = (1...60).map { "word\($0)" }.joined(separator: " ")
        let names = (model.show?.rundown?.items ?? []).map { RunningOrder.name($0.id, show: model.show)! }
        let home = dir!
        let p = Prompter(model, store: store, home: home, turns: false)
        p.open()
        defer { p.close() }
        XCTAssertNil(p.file, "none yet")
        turn(0.1)
        picture(p, "prompter-none")

        // A new one has the scenes in it, and is saved as it is typed.
        p.begin()
        XCTAssertTrue(p.isEdited)
        p.text.words.string = names.map { "# \($0)\n\(long)\n" }.joined(separator: "\n")
        p.text.textDidChange(Notification(name: NSText.didChangeNotification))
        p.edit(false)
        let url = ScriptFile.own(home: home, package: model.status.package?.path)
        XCTAssertEqual(try String(contentsOf: url, encoding: .utf8), p.text.words.string)

        var now = 100.0
        func go(_ seconds: Double, mic: Double?) {
            for _ in 0..<Int(seconds * 30) {
                now += 1 / 30
                if let mic { model.sound.heard(LevelsFrame(busPeakDbfs: ["mic": mic]), at: Date(timeIntervalSinceReferenceDate: now)) }
                p.tick(now)
            }
        }
        func name() -> String? { p.text.script.parts.last { $0.words <= p.text.reading }?.name }
        let onAir = RunningOrder.name(model.monitors.view!, show: model.show)
        go(2, mic: -70)
        XCTAssertEqual(name(), onAir)
        let waits = p.text.rolling.at
        go(3, mic: -70)
        XCTAssertEqual(p.text.rolling.at, waits, "nobody talks")
        XCTAssertFalse(p.isGoing)
        go(3, mic: -20)
        XCTAssertTrue(p.isGoing)
        let speed = p.look.speed(words: p.text.script.count, height: p.text.height)
        XCTAssertEqual(p.text.rolling.at - waits, speed * 3, accuracy: speed * 0.5, "at its pace")
        turn(0.1)
        picture(p, "prompter")
        XCTAssertEqual(p.text.window?.frame.size, Prompter.size, "a long script makes no larger window")

        // Held, it waits whoever talks; and larger letters keep the line.
        p.isHeld = true
        go(1, mic: -20)
        let held = p.text.rolling.at
        go(1, mic: -20)
        XCTAssertEqual(p.text.rolling.at, held)
        let line = p.text.reading
        p.look = p.look.sized(8)
        XCTAssertEqual(p.text.reading, line, accuracy: 12)
        p.isHeld = false

        // Another scene goes on air.
        let other = model.show!.rundown!.items.first { $0.id != model.monitors.view }!.id
        model.status.viewItem = other
        go(1.5, mic: -70)
        XCTAssertEqual(name(), RunningOrder.name(other, show: model.show))

        // Written elsewhere, above what is read: the same words stay.
        let words = (p.text.script.text as NSString).substring(with: NSRange(location: p.text.reading, length: 12))
        try touch(url, "# Before\nSomething new above it all.\n" + p.text.script.text, 30)
        go(1.2, mic: -70)
        XCTAssertEqual((p.text.script.text as NSString).substring(with: NSRange(location: p.text.reading, length: 12)), words)

        // Typing: the panel takes the keys only then.
        XCTAssertFalse(p.text.words.isEditable)
        p.edit(true)
        XCTAssertTrue(p.text.words.isEditable)
        p.text.words.cancelOperation(nil)
        XCTAssertFalse(p.isEdited)
    }

    private func picture(_ p: Prompter, _ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["NBE_HANDS_PICTURES"], let view = NSApp.windows.last(where: { $0 is PrompterPanel && $0.isVisible })?.contentView else { return }
        let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
        view.cacheDisplay(in: view.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir).appendingPathComponent("hands-\(name).png"))
    }
}
