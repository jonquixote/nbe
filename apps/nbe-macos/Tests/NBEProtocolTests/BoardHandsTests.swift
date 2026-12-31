import AppKit
import NBEProtocol
import SwiftUI
import XCTest
@testable import NBEOperatorShell
@testable import NBEShell

/// The board under a hand (v0.4.46 row 30): real mouse and key events, sent to
/// the board in a window that is never shown, and what the board then sends.
@MainActor
final class BoardHandsTests: XCTestCase {
    /// The tests' app is not the active one: a first press would only wake it.
    private final class Hosting<V: View>: NSHostingView<V> {
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    }

    private let size = CGSize(width: 1440, height: 900)
    private var model: ShellModel!
    private var window: NSWindow!
    private var before = false
    /// The words of the menu a click has opened, while a test asks for one.
    private var menuWords: [String]?
    /// What the hand then takes from it.
    private var menuPick: String?
    private var menus: NSObjectProtocol?

    override func setUp() async throws {
        before = boardFixture
        boardFixture = true
        UserDefaults.standard.removeObject(forKey: "operate.previewOn")
        UserDefaults.standard.removeObject(forKey: "operate.transition")
        _ = NSApplication.shared
        model = ShellModel()
        // Kept graphics and slots: each test's own, and nobody else's.
        UserDefaults.standard.removePersistentDomain(forName: "nbe.hands")
        model.pageDefaults = UserDefaults(suiteName: "nbe.hands")!
        model.loadFixture()
        let hosting = Hosting(rootView: OperateBoard(model: model).frame(width: size.width, height: size.height))
        hosting.frame = CGRect(origin: .zero, size: size)
        window = NSWindow(contentRect: hosting.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = hosting
        // Far off every screen: in the window list, and never seen.
        window.setFrameOrigin(NSPoint(x: -30_000, y: -30_000))
        window.orderBack(nil)
        hosting.layoutSubtreeIfNeeded()
        // An open menu waits for a hand for ever. It is closed at once, and
        // one that no test asked for is a click that went astray.
        menus = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { [weak self] note in
            guard let menu = note.object as? NSMenu else { return }
            RunLoop.main.perform(inModes: [.eventTracking, .default]) { menu.cancelTrackingWithoutAnimation() }
            MainActor.assumeIsolated {
                guard let self else { return }
                if let i = self.menuPick.map(menu.indexOfItem(withTitle:)), i >= 0 {
                    self.menuPick = nil
                    RunLoop.main.perform(inModes: [.eventTracking, .default]) { menu.performActionForItem(at: i) }
                }
                if self.menuWords == nil { XCTFail("a click opened a menu: \(menu.items.map(\.title))") } else { self.menuWords = menu.items.map(\.title) }
            }
        }
        turn(0.3)
    }

    override func tearDown() async throws {
        menus.map(NotificationCenter.default.removeObserver)
        window.contentView = nil
        window.close()
        window = nil
        UserDefaults.standard.removeObject(forKey: "operate.previewOn")
        boardFixture = before
    }

    private var layout: OperateLayout { .compute(width: size.width, height: size.height, switches: TransitionSwitches.of(model.show).count) }

    private func turn(_ seconds: Double = 0.05) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

    private func mouse(_ type: NSEvent.EventType, _ p: CGPoint) {
        // Some controls keep a press until the hand lets go, and the test would
        // wait for its own hand for ever: a press that went astray.
        let held = Timer(timeInterval: 5, repeats: false) { [window] _ in
            MainActor.assumeIsolated {
                XCTFail("a press was kept by a control at \(p)")
                NSApp.postEvent(NSEvent.mouseEvent(with: .leftMouseUp, location: NSPoint(x: p.x, y: 900 - p.y), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                   windowNumber: window!.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 0)!, atStart: true)
            }
        }
        RunLoop.main.add(held, forMode: .eventTracking)
        window.sendEvent(at(p, type))
        held.invalidate()
        turn(0.02)
    }

    private func at(_ p: CGPoint, _ type: NSEvent.EventType) -> NSEvent {
        NSEvent.mouseEvent(
            with: type, location: NSPoint(x: p.x, y: size.height - p.y), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
    }

    private func click(_ p: CGPoint) {
        mouse(.leftMouseDown, p)
        mouse(.leftMouseUp, p)
        turn(0.1)
    }

    /// The mouse comes to a place, or leaves the board. A window that is not
    /// in front is not told where it goes: the board is told here.
    private func hover(_ p: CGPoint?) {
        if let p { window.contentView!.mouseEntered(with: at(p, .mouseMoved)) } else { window.contentView!.mouseExited(with: at(.zero, .mouseMoved)) }
        turn(0.1)
    }

    private func tile(_ id: String) -> CGPoint {
        let items = model.show!.rundown!.items
        let f = SceneGrid.frame(items.firstIndex { $0.id == id }!, count: items.count, in: layout.tilesFrame)
        return CGPoint(x: f.midX, y: f.midY)
    }

    private func pickUp(_ id: String, to end: CGPoint) {
        let start = tile(id)
        mouse(.leftMouseDown, start)
        for i in 1...6 {
            let t = Double(i) / 6
            mouse(.leftMouseDragged, CGPoint(x: start.x + (end.x - start.x) * t, y: start.y + (end.y - start.y) * t))
        }
    }

    /// When a key goes down: a second after the one before, as a press that is
    /// meant; words are typed faster (`TypingGuard`).
    private var clock = ProcessInfo.processInfo.systemUptime

    private func event(_ characters: String, _ type: NSEvent.EventType = .keyDown, again: Bool = false) -> NSEvent {
        NSEvent.keyEvent(
            with: type, location: .zero, modifierFlags: [], timestamp: clock, windowNumber: window.windowNumber,
            context: nil, characters: characters, charactersIgnoringModifiers: characters, isARepeat: again, keyCode: Self.codes[characters] ?? 0)!
    }

    /// The keys a field knows by their place, not by their letter.
    private static let codes: [String: UInt16] = ["\r": 36, "\t": 48, "\u{1b}": 53]

    private func key(_ characters: String, after seconds: Double = 1) {
        clock += seconds
        press(characters)
    }

    /// As on a Mac: the board hears a key first, and one it leaves alone goes
    /// to the field that has the keyboard. The app hands it on only to a window
    /// that is in front, which this one never is.
    private func press(_ characters: String) {
        let e = event(characters), typing = window.firstResponder is NSText
        NSApp.sendEvent(e)
        if typing { window.sendEvent(e) }
        turn(0.02)
    }

    private func middle(_ r: CGRect) -> CGPoint { CGPoint(x: r.midX, y: r.midY) }

    /// The brightest red, green and blue in a part of the board as drawn.
    private func light(in part: CGRect) -> (r: Double, g: Double, b: Double) {
        turn(0.1)
        let view = window.contentView!
        let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
        view.cacheDisplay(in: view.bounds, to: rep)
        let scale = Double(rep.pixelsWide) / size.width
        var out = (r: 0.0, g: 0.0, b: 0.0)
        for x in stride(from: Int(part.minX * scale), to: Int(part.maxX * scale), by: 1) {
            for y in stride(from: Int(part.minY * scale), to: Int(part.maxY * scale), by: 3) {
                guard let c = rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
                out = (max(out.r, c.redComponent), max(out.g, c.greenComponent), max(out.b, c.blueComponent))
            }
        }
        return out
    }

    private func picture(_ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["NBE_HANDS_PICTURES"] else { return }
        turn(0.1)
        let view = window.contentView!
        let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
        view.cacheDisplay(in: view.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir).appendingPathComponent("hands-\(name).png"))
    }

    private let shut = ShellCommand.audioBusMute(bus: "mic", muted: true), open = ShellCommand.audioBusMute(bus: "mic", muted: false)

    func testMIsTheMicrophonesMuteTappedOrHeld() {
        let m = { (type: NSEvent.EventType, again: Bool) in
            if type == .keyDown, !again { self.clock += 1 }
            NSApp.sendEvent(self.event("m", type, again: again))
            self.turn(0.02)
        }
        m(.keyDown, false)
        m(.keyUp, false)
        XCTAssertEqual(model.fixtureSent, [shut], "a tap: it stays")
        m(.keyDown, false)
        for _ in 0..<5 { m(.keyDown, true) }
        turn(TalkKey.holdSeconds)
        XCTAssertEqual(model.fixtureSent, [shut, shut], "held down it is one press")
        m(.keyUp, false)
        XCTAssertEqual(model.fixtureSent, [shut, shut, open], "let go")
        // The window behind another while the key is down: its release is never heard.
        m(.keyDown, false)
        turn(TalkKey.holdSeconds)
        NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
        turn(0.02)
        XCTAssertEqual(model.fixtureSent.suffix(2), [shut, open])
        m(.keyUp, false)
        XCTAssertEqual(model.fixtureSent.count, 5)
    }

    func testAMuteKeyIsTappedOrHeldUnderTheMouse() {
        let one = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 120, height: 60), styleMask: [.borderless], backing: .buffered, defer: false)
        one.isReleasedWhenClosed = false
        one.contentView = Hosting(rootView: MuteKeyView(model: model, id: MuteHold.mic, name: "the microphone", muted: false, command: shut)
            .frame(width: 120, height: 60))
        one.setFrameOrigin(NSPoint(x: -30_000, y: -30_000))
        one.orderBack(nil)
        defer { one.close() }
        turn(0.2)
        let hand = { (type: NSEvent.EventType) in
            one.sendEvent(NSEvent.mouseEvent(
                with: type, location: NSPoint(x: 60, y: 30), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: one.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!)
            self.turn(0.04)
        }
        hand(.leftMouseDown)
        XCTAssertEqual(model.fixtureSent, [shut], "as it goes down")
        hand(.leftMouseUp)
        XCTAssertEqual(model.fixtureSent, [shut], "a tap: it stays")
        hand(.leftMouseDown)
        turn(TalkKey.holdSeconds)
        hand(.leftMouseUp)
        XCTAssertEqual(model.fixtureSent, [shut, shut, open], "held, and let go")
    }

    /// The key under the hand goes away: what it held open is shut all the same.
    func testAMuteKeyThatGoesAwayUnderTheHandIsStillLetGo() {
        final class Under: ObservableObject { @Published var there = true }
        struct One: View {
            @ObservedObject var under: Under
            let model: ShellModel
            let command: ShellCommand
            var body: some View {
                if under.there { MuteKeyView(model: model, id: MuteHold.mic, name: "the microphone", muted: false, command: command) }
            }
        }
        let under = Under()
        let one = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 120, height: 60), styleMask: [.borderless], backing: .buffered, defer: false)
        one.isReleasedWhenClosed = false
        one.contentView = Hosting(rootView: One(under: under, model: model, command: shut).frame(width: 120, height: 60))
        one.setFrameOrigin(NSPoint(x: -30_000, y: -30_000))
        one.orderBack(nil)
        defer { one.close() }
        turn(0.2)
        one.sendEvent(NSEvent.mouseEvent(
            with: .leftMouseDown, location: NSPoint(x: 60, y: 30), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: one.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!)
        turn(TalkKey.holdSeconds + 0.1)
        XCTAssertEqual(model.fixtureSent, [shut])
        under.there = false
        turn(0.2)
        XCTAssertEqual(model.fixtureSent, [shut, open])
    }

    /// Row 59: with more inputs than there is room for, a line's arrow opens
    /// it, and what was open closes.
    func testAnInputsArrowOpensItAndClosesTheOneThatWasOpen() throws {
        model.loadFixture(state: .panel)
        turn(0.3)
        let rows = Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show)
        let guest = try XCTUnwrap(rows.firstIndex { $0.kind == .guest && $0.fader != nil })
        XCTAssertEqual(rows[0].fader, "mic")
        let page = try XCTUnwrap(rows.firstIndex { $0.kind == .page })
        func height(_ row: InputRow) -> Double { InputFold.height(row, width: layout.side) }
        /// Where the row at `row` begins while the one named is open.
        func top(_ row: Int, open: Int?) -> Double {
            let id = open.map { rows[$0].id }, line = InputFold.lines(rows, open: id, width: layout.side, height: layout.inputs)
            return rows[..<row].reduce(OperateLayout.strip + 24) { $0 + (InputFold.row($1, tight: true, open: id) == .line ? line : height($1)) }
        }
        func arrow(_ row: Int, open: Int?) -> CGPoint { CGPoint(x: layout.side - 20, y: top(row, open: open) + 18) }
        /// A hand on a fader there: whose level it moved.
        func moves(_ y: Double) -> [String] {
            let sent = model.fixtureSent.count
            // Left of a line's device field: a press on that opens its menu.
            mouse(.leftMouseDown, CGPoint(x: 60, y: y))
            for x in stride(from: 64.0, through: 90, by: 6) { mouse(.leftMouseDragged, CGPoint(x: x, y: y)) }
            mouse(.leftMouseUp, CGPoint(x: 90, y: y))
            return Array(Set(model.fixtureSent[sent...].map { sent in
                if case .audioBusGain(let bus, _, let guest) = sent { guest.map { "guest:\($0)" } ?? bus } else { "\(sent)" }
            }))
        }
        let ofMic = top(0, open: nil) + InputFold.height(rows[0], width: layout.side) - 22
        /// Under a guest's fader is the field for the words on their screen: 24 high, 6 below it.
        func fader(_ row: Int) -> Double { top(row, open: row) + height(rows[row]) - 22 - (rows[row].kind == .guest ? 30 : 0) }
        XCTAssertEqual(moves(ofMic), ["mic"], "the microphone never folds")
        XCTAssertEqual(moves(fader(guest)), [], "a line has no fader")
        click(arrow(guest, open: nil))
        picture("line-open")
        XCTAssertEqual(moves(fader(guest)), [rows[guest].fader!], "opened, it has")
        click(arrow(page, open: guest))
        XCTAssertEqual(moves(fader(guest)), [], "another opened: this one is a line again")
        click(arrow(guest, open: page))
        XCTAssertEqual(moves(fader(guest)), [rows[guest].fader!], "and back")
        click(arrow(guest, open: guest))
        XCTAssertEqual(moves(fader(guest)), [], "its own arrow closes it")
        XCTAssertEqual(moves(ofMic), ["mic"])
    }

    // MARK: The T-bar (v0.4.46 rows 9 and 80)

    /// The slot the T-bar runs in: beside the switches, between the bar's name
    /// and what ends the picture.
    private var tbar: CGRect {
        let bar = layout.bar, stops = bar.columns == 1 ? 2 * BarPlan.stop + BarPlan.split : BarPlan.stop
        let left = layout.previewFrame.maxX + OperateLayout.air
        let top = layout.previewFrame.minY + BarPlan.title + 9
        let bottom = layout.previewFrame.minY + layout.barHeight - stops - BarPlan.split - 9
        return CGRect(x: left + bar.width - 29, y: top, width: 28, height: bottom - top)
    }

    /// What the bar has sent: where to, and whether the hand let go there.
    private var barMoves: [(at: Double, letGo: Bool)] {
        model.fixtureSent.compactMap { if case .viewTbar(let at, _, _, let letGo) = $0 { (at, letGo) } else { nil } }
    }

    func testTheBarGoesBothWaysAndLetGoItNeverStaysHalfWay() throws {
        let slot = tbar
        func at(_ part: Double) -> CGPoint { CGPoint(x: slot.midX, y: slot.minY + 4 + slot.height * part) }
        drag(from: at(0), to: at(0.3), letGo: false)
        turn(0.1)
        picture("tbar-back")
        XCTAssertEqual(try XCTUnwrap(barMoves.last).at, 0.3, accuracy: 0.03)
        XCTAssertFalse(barMoves.contains { $0.letGo }, "still in the hand")
        mouse(.leftMouseDragged, at(0.7))
        turn(0.1)
        picture("tbar-on-air")
        mouse(.leftMouseDragged, at(0.2))
        XCTAssertEqual(try XCTUnwrap(barMoves.last).at, 0.2, accuracy: 0.03, "back with the hand")
        mouse(.leftMouseUp, at(0.2))
        let left = try XCTUnwrap(barMoves.last)
        XCTAssertTrue(left.letGo)
        XCTAssertEqual(left.at, 0.2, accuracy: 0.03, "the hand left it there: it goes back")
        turn(0.8)

        // To the bottom: it is through, and letting go adds nothing.
        let before = barMoves.count
        drag(from: at(0), to: at(1.2))
        XCTAssertEqual(barMoves.last?.at, 1)
        XCTAssertFalse(barMoves.dropFirst(before).contains { $0.letGo })
    }

    func testUnderTheSlateTheBarIsStill() {
        slate(["held"])
        let slot = tbar
        drag(from: CGPoint(x: slot.midX, y: slot.minY + 4), to: CGPoint(x: slot.midX, y: slot.midY))
        XCTAssertTrue(barMoves.isEmpty, "there is one picture, and a mix is of two")
    }

    // MARK: The slate (v0.4.46 row 73)

    /// SLATE, the last key of the bar.
    private var slateKey: CGPoint {
        // Under TO BLACK in a bar of one column, beside it in one of two.
        CGPoint(x: layout.previewFrame.maxX + OperateLayout.air + layout.bar.width * (layout.bar.columns == 1 ? 0.5 : 0.75), y: layout.previewFrame.maxY + OperateLayout.air - BarPlan.stop / 2 - 2)
    }

    private func slate(_ by: [String]?) {
        model.status.fallbackActive = by == ["held"]
        model.telemetry.fallbackActive = by != nil
        model.telemetry.fallbackBy = by
        turn(0.1)
    }

    func testSlateGoesUpAndComesOffByTheSameKeyAndADoubleClickIsOnePress() {
        click(slateKey)
        slate(["held"])
        click(slateKey)
        XCTAssertEqual(model.fixtureSent, [.viewFallback(reason: "operator")], "the second click of a double one does not take it off again")
        picture("slate")
        turn(0.7)
        click(slateKey)
        XCTAssertEqual(model.fixtureSent, [.viewFallback(reason: "operator"), .viewFallback(on: false)])
        slate(nil)
        turn(0.7)
        key("s")
        slate(["held"])
        turn(0.7)
        key("s")
        XCTAssertEqual(Array(model.fixtureSent.dropFirst(2)), [.viewFallback(reason: "operator"), .viewFallback(on: false)], "and so does S")
    }

    func testTheSceneUnderTheSlateIsGoneBackToByItsTileTheViewOrItsKey() {
        slate(["held"])
        click(tile("B2"))
        XCTAssertEqual(model.fixtureSent, [.viewFallback(on: false)])
        let view = layout.viewFrame
        // The key on the View: right of the middle, over its foot.
        click(CGPoint(x: view.midX + 90, y: view.maxY - 32))
        XCTAssertEqual(model.fixtureSent.count, 2)
        XCTAssertEqual(model.fixtureSent.last, .viewFallback(on: false))
        turn(0.7)
        click(mark(.safety))
        XCTAssertEqual(model.fixtureSent.count, 2, "the bar says how it comes off, and takes nothing off")
        click(slateKey)
        XCTAssertEqual(model.fixtureSent.count, 3)
    }

    /// Where a mark of the top bar is.
    private func mark(_ kind: TopBarCell.Kind) -> CGPoint {
        let rows = Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show)
        let cells = TopBar.cells(status: model.status, telemetry: model.telemetry, show: model.show, rows: rows, previewOn: true)
        let plan = TopBar.plan(cells, width: size.width, nameLeast: 100, globeLeast: 72), i = cells.firstIndex { $0.kind == kind }!
        return CGPoint(x: plan.x(i) + plan.widths[i] / 2, y: OperateLayout.strip / 2)
    }

    /// Row 79: whatever is pressed on the bar, twice and all, nothing is sent
    /// but the look at the spectrum; what a mark knows stays open.
    func testTheBarAlongTheTopChangesNothing() {
        for state in [FixtureState.running, .noShow] {
            model.loadFixture(state: state)
            turn(0.3)
            for kind in TopBarCell.Kind.allCases where kind != .sound {
                click(mark(kind))
                click(mark(kind))
                XCTAssertEqual(model.fixtureSent, [], "\(kind)")
            }
        }
        model.loadFixture(state: .running)
        click(mark(.stream))
        hover(CGPoint(x: size.width / 2, y: size.height / 2))
        picture("bar-stream")
        click(mark(.sound))
        XCTAssertEqual(model.fixtureSent, [.analyzerSet(active: true)])
        click(mark(.sound))
        XCTAssertEqual(model.fixtureSent, [.analyzerSet(active: true), .analyzerSet(active: false)])
    }

    /// The slate that is there for a reason says it, and no press sends anything.
    func testASlateThatGoesByItselfSaysWhyAndStays() {
        slate(["live:guest:g1"])
        picture("slate-guest")
        click(slateKey)
        click(tile("B2"))
        key("s")
        XCTAssertEqual(model.fixtureSent, [])
    }

    func testASceneWithNobodyThereSaysSoAndGoesOnAtTheSecondPress() {
        model.loadFixture(state: .guestAway)
        turn(0.3)
        picture("guest-away")
        // Its own way on air, by the space bar.
        key(" ")
        XCTAssertEqual(model.fixtureSent, [], "asked first")
        picture("guest-away-asked")
        turn(0.4)
        key(" ")
        XCTAssertEqual(model.fixtureSent, [.takePreset(preset: "wipe", anyway: true)])
        click(tile("A2"))
        XCTAssertEqual(model.fixtureSent.last, .previewSet(itemRef: "A2"), "another goes at one press")
    }

    func testAClickOnATileIsAClickStill() {
        mouse(.leftMouseDown, tile("C1"))
        mouse(.leftMouseUp, tile("C1"))
        turn()
        XCTAssertEqual(model.fixtureSent, [.previewSet(itemRef: "C1")])
    }

    func testATileDraggedAlongTheRowMovesTheSceneAndLightsTheGapFirst() {
        // The gap in front of the host's camera, the second tile.
        let gap = SceneGrid.frame(1, count: 6, in: layout.tilesFrame)
        let end = CGPoint(x: gap.minX + 9, y: gap.midY)
        let seam = CGRect(x: gap.minX - 2, y: gap.minY + 20, width: 4, height: 20)
        XCTAssertLessThan(light(in: seam).g, 0.7, "no light in the gap before")
        pickUp("C1", to: end)
        picture("gap")
        XCTAssertGreaterThan(light(in: seam).g, 0.9, "the gap it would go into is lit")
        XCTAssertEqual(model.fixtureSent, [], "nothing until the hand lets go")
        mouse(.leftMouseUp, end)
        turn()
        XCTAssertEqual(model.fixtureSent, [.rundownMove(itemId: "C1", before: "A2")], "moved, and not clicked as well")
        XCTAssertLessThan(light(in: seam).g, 0.7, "and the light is out")
    }

    func testATileDroppedOnThePreviewIsStagedAndOnTheViewGoesOnAir() {
        pickUp("A2", to: middle(layout.previewFrame))
        mouse(.leftMouseUp, middle(layout.previewFrame))
        turn()
        XCTAssertEqual(model.fixtureSent, [.previewSet(itemRef: "A2")])

        let view = layout.viewFrame
        let words = CGRect(x: view.midX - 100, y: view.maxY - 60, width: 200, height: 44)
        XCTAssertLessThan(light(in: words).r, 0.6, "the picture, and nothing over it")
        pickUp("C1", to: middle(view))
        picture("view")
        XCTAssertGreaterThan(light(in: words).r, 0.9, "the View says, in red, that letting go goes on air")
        mouse(.leftMouseUp, middle(view))
        turn()
        XCTAssertEqual(Array(model.fixtureSent.dropFirst()), [
            .previewSet(itemRef: "C1"), .takePreset(preset: "wipe"), .previewSet(itemRef: "B3"),
        ], "with its own way from the two-shot, and the guest waits in the Preview still")
    }

    func testEscapePutsTheTileBackAndTheNextDragWorks() {
        let end = CGPoint(x: layout.tilesFrame.minX + 6, y: tile("C1").y)
        pickUp("C1", to: middle(layout.viewFrame))
        key("\u{1b}")
        mouse(.leftMouseDragged, end)
        mouse(.leftMouseUp, end)
        turn()
        XCTAssertEqual(model.fixtureSent, [], "Escape: the drag means nothing, wherever the hand goes after")
        pickUp("C1", to: end)
        mouse(.leftMouseUp, end)
        turn()
        XCTAssertEqual(model.fixtureSent, [.rundownMove(itemId: "C1", before: "A1")])
    }

    func testATileLetGoWhereNothingIsLitDoesNothing() {
        for p in [CGPoint(x: 60, y: 400), tile("C1"), CGPoint(x: tile("C1").x + 30, y: tile("C1").y + 5)] {
            pickUp("C1", to: p)
            mouse(.leftMouseUp, p)
            turn()
        }
        XCTAssertEqual(model.fixtureSent.filter { $0 != .previewSet(itemRef: "C1") }, [], "beside the board's targets, or back in its own place")
    }

    /// Spec v0.4.46 row 74: a hand that is not quite still.
    func testAClickThatSlidesIsAClickStillAndOneCarriedBackIsNone() {
        let at = tile("C1")
        drag(from: at, to: CGPoint(x: at.x + 34, y: at.y + 12))
        turn()
        XCTAssertEqual(model.fixtureSent, [.previewSet(itemRef: "C1")], "one click")
        // Off the tile, over the View, and back again.
        pickUp("C1", to: middle(layout.viewFrame))
        turn(0.3)
        mouse(.leftMouseDragged, at)
        mouse(.leftMouseUp, at)
        turn()
        XCTAssertEqual(model.fixtureSent.count, 1, "put back: nothing")
    }

    /// The soundboard's window in front of the board's: a key is the same key.
    func testTheBoardsKeysWorkInFrontOfTheSoundboardToo() {
        let one = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.titled], backing: .buffered, defer: false)
        one.isReleasedWhenClosed = false
        one.setFrameOrigin(NSPoint(x: -30_000, y: -30_000))
        one.orderBack(nil)
        defer { one.close() }
        let press = { (characters: String) in
            NSApp.sendEvent(NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: one.windowNumber,
                context: nil, characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: 0)!)
            self.turn(0.05)
        }
        press("5")
        XCTAssertEqual(model.fixtureSent, [.previewSet(itemRef: "C1")])
        let field = NSTextField(frame: CGRect(x: 10, y: 10, width: 100, height: 24))
        one.contentView!.addSubview(field)
        one.makeFirstResponder(field)
        press("2")
        XCTAssertEqual(model.fixtureSent.count, 1, "typed, not pressed")
    }

    func testTheFirstClickFromAnotherWindowActs() throws {
        guard #available(macOS 15, *) else { throw XCTSkip("macOS 14 cannot") }
        // As the app's window has it, without this test's own help.
        let plain = NSHostingView(rootView: OperateBoard(model: model).frame(width: size.width, height: size.height))
        plain.frame = CGRect(origin: .zero, size: size)
        window.contentView = plain
        plain.layoutSubtreeIfNeeded()
        turn(0.3)
        let p = tile("C1")
        let hit = plain.hitTest(NSPoint(x: p.x, y: plain.isFlipped ? p.y : size.height - p.y))
        XCTAssertTrue(try XCTUnwrap(hit).acceptsFirstMouse(for: at(p, .leftMouseDown)))
    }

    /// The words of the menu that a plain click at `p` opens, closed again at
    /// once; none where it opens none.
    private func opens(_ p: CGPoint) -> [String] {
        menuWords = []
        defer { menuWords = nil }
        click(p)
        turn(0.2)
        return menuWords ?? []
    }

    /// A key that opens a menu, and `title` taken from it.
    private func take(_ title: String, at p: CGPoint) {
        menuPick = title
        let words = opens(p)
        XCTAssertNil(menuPick, "\(title) is not in \(words)")
        menuPick = nil
    }

    /// Row 74: "Choosing the camera took far longer than it should have." Its
    /// name is a field, and any click on it opens the cameras; the row is
    /// carried by its mark, and not by the field.
    func testTheCameraIsChosenOnItsField() throws {
        picture("devices")
        let field = CGPoint(x: 260, y: try input("camera:main").y)
        let cameras = opens(field)
        XCTAssertTrue(cameras.contains("Automatic") && cameras.contains("Mirror the Picture"), "\(cameras)")
        try choose("Automatic", at: field)
        XCTAssertEqual(model.fixtureSent, [.inputSet(input: "camera:main", device: "auto")])
        // The microphone's is a line of its own, under its name.
        let mic = CGPoint(x: 200, y: try input("mic").y + 36)
        XCTAssertTrue(opens(mic).contains("No Microphone"))
    }

    // MARK: The switches are never dead (row 75)

    /// Where the Preview says how it goes on air.
    private var putOnAir: CGPoint { CGPoint(x: layout.previewFrame.maxX - 90, y: layout.previewFrame.minY + 13) }

    func testThePreviewGoesOnAirByItsOwnKeyAsByTheSpaceBar() {
        picture("put-on-air")
        click(putOnAir)
        XCTAssertEqual(model.fixtureSent, [.takePreset(preset: "wipe")])
        key(" ")
        XCTAssertEqual(model.fixtureSent.count, 2)
        XCTAssertEqual(model.fixtureSent.last, model.fixtureSent.first)
    }

    func testWithNothingInThePreviewTheSwitchesSayWhatToDo() {
        model.status.previewItem = nil
        model.telemetry.previewItem = nil
        turn(0.3)
        let words = CGRect(x: layout.previewFrame.minX + 10, y: layout.tilesFrame.minY - 34, width: 300, height: 24)
        let before = light(in: words)
        click(toAir(1))
        XCTAssertEqual(model.fixtureSent, [])
        XCTAssertGreaterThan(light(in: words).r, before.r + 0.3, "said where the hand is")
        picture("preview-empty")
        click(tile("A2"))
        XCTAssertEqual(model.fixtureSent, [.previewSet(itemRef: "A2")])
    }

    /// The same click does two things: the board says which, for as long as it
    /// goes straight to air, and only the Preview's own key makes it so.
    func testWithThePreviewOffTheStripSaysThatAClickAirs() {
        let words = CGRect(x: layout.previewFrame.minX + 10, y: layout.tilesFrame.minY - 30, width: 140, height: 20)
        let before = light(in: words)
        turnThePreviewOff()
        picture("click-airs")
        XCTAssertGreaterThan(light(in: words).r, max(0.8, before.r + 0.2), "in red, over the scenes")
        click(middle(layout.previewFrame))
        turn(0.2)
        XCTAssertEqual(UserDefaults.standard.object(forKey: "operate.previewOn") as? Bool, true, "pressed where it was, it is back")
    }

    func testAScenesMenuBeginsWithWhatItIsThereFor() throws {
        try choose("Preview", at: tile("A2"))
        XCTAssertEqual(model.fixtureSent, [.previewSet(itemRef: "A2")])
        try choose("Put on Air", at: tile("C1"))
        XCTAssertEqual(Array(model.fixtureSent.dropFirst()), [
            .previewSet(itemRef: "C1"), .takePreset(preset: "wipe"), .previewSet(itemRef: "B3"),
        ], "as if carried onto the View")
    }

    func testTheSceneOnAirCanBeMovedButNotDroppedOnAMonitor() {
        pickUp("B2", to: middle(layout.previewFrame))
        mouse(.leftMouseUp, middle(layout.previewFrame))
        turn()
        XCTAssertEqual(model.fixtureSent, [], "on air already")
        let end = CGPoint(x: layout.tilesFrame.maxX - 4, y: tile("B2").y)
        pickUp("B2", to: end)
        mouse(.leftMouseUp, end)
        turn()
        XCTAssertEqual(model.fixtureSent, [.rundownMove(itemId: "B2", before: nil)], "after the last")
    }

    func testASkippedSceneIsPassedOverByTheSpaceBarAndCanStillBeClicked() {
        UserDefaults.standard.set(false, forKey: "operate.previewOn")
        model.loadFixture(state: .reordered)
        turn(0.2)
        // On air B2, then C1, then the skipped B3, then the added B2-2.
        XCTAssertEqual(model.show!.rundown!.items.map(\.id), ["A1", "A2", "B2", "C1", "B3", "B2-2", "C2"])
        model.status.viewItem = "C1"; model.telemetry.viewItem = "C1"
        turn(0.1)
        key(" ")
        turn()
        XCTAssertEqual(model.fixtureSent.first, .previewSet(itemRef: "B2-2"), "past the skipped guest")
        let before = model.fixtureSent.count
        mouse(.leftMouseDown, tile("B3"))
        mouse(.leftMouseUp, tile("B3"))
        turn()
        XCTAssertEqual(model.fixtureSent[before], .previewSet(itemRef: "B3"), "skipped is not locked")
    }

    // MARK: A picture on the monitor (row 33)

    /// A place on a monitor's picture, in parts of its frame.
    private func on(_ monitor: CGRect, _ x: Double, _ y: Double) -> CGPoint {
        let h = monitor.width * 9 / 16
        return CGPoint(x: monitor.minX + x * monitor.width, y: monitor.maxY - h + y * h)
    }

    private func drag(from start: CGPoint, to end: CGPoint, letGo: Bool = true) {
        mouse(.leftMouseDown, start)
        for i in 1...6 {
            let t = Double(i) / 6
            mouse(.leftMouseDragged, CGPoint(x: start.x + (end.x - start.x) * t, y: start.y + (end.y - start.y) * t))
        }
        if letGo { mouse(.leftMouseUp, end) }
    }

    private func boxes() -> [(id: String, scope: String?, box: ShowStateView.Box?, crop: ShowStateView.Crop?)] {
        model.fixtureSent.compactMap { if case .elementSet(let id, let scope, _, _, let box, let crop, _, _, _, _, _, _, _, _) = $0 { (id, scope, box, crop) } else { nil } }
    }

    private func turnThePreviewOff() {
        UserDefaults.standard.set(false, forKey: "operate.previewOn")
        turn(0.2)
    }

    func testAPictureInThePreviewIsMadeSmallerByItsCornerThenMoved() throws {
        let p = layout.previewFrame
        drag(from: on(p, 0.99, 0.99), to: on(p, 0.42, 0.42))
        turn()
        let small = try XCTUnwrap(boxes().last)
        XCTAssertEqual([small.id, small.scope], ["guest", "SCN_GUEST"], "this scene's own picture")
        let box = try XCTUnwrap(small.box)
        XCTAssertEqual([box.x, box.y], [0, 0], "the corner across stays")
        XCTAssertEqual(box.w, 0.43, accuracy: 0.02)
        XCTAssertEqual(box.w, box.h, accuracy: 0.0002, "its shape is kept")
        XCTAssertEqual(boxes().count, model.fixtureSent.count, "and nothing else was sent")

        // Smaller now, it can be carried, from where the hand left it.
        let before = boxes().count
        drag(from: on(p, 0.2, 0.2), to: on(p, 0.4, 0.45))
        picture("moved")
        let moved = try XCTUnwrap(boxes().last?.box)
        XCTAssertGreaterThan(boxes().count, before + 2, "it follows the hand")
        XCTAssertEqual([moved.w, moved.h], [box.w, box.h])
        XCTAssertEqual(moved.x, 0.2, accuracy: 0.03)
        XCTAssertEqual(moved.y, 0.25, accuracy: 0.03)
    }

    func testAPicturesEdgeIsPulledOverItAndTheColourBehindItTakenOut() throws {
        let p = layout.previewFrame
        drag(from: on(p, 0.997, 0.5), to: on(p, 0.6, 0.5))
        picture("cropped")
        let cropped = try XCTUnwrap(boxes().last)
        XCTAssertEqual([cropped.id, cropped.scope], ["guest", "SCN_GUEST"])
        let (box, crop) = (try XCTUnwrap(cropped.box), try XCTUnwrap(cropped.crop))
        XCTAssertEqual([box.x, box.y, box.h, crop.u, crop.v, crop.h], [0, 0, 1, 0, 0, 1])
        XCTAssertEqual(box.w, 0.603, accuracy: 0.02)
        XCTAssertEqual(crop.w, box.w, "the picture is as large as it was")

        turn(1.7)
        let before = model.fixtureSent.count
        turn(0.3)
        picture("wall")
        // The first colour of the open row: under the fader of how solid it is.
        let dot = CGPoint(x: 99, y: try open("guest").places - 16 - 8 - 13)
        mouse(.leftMouseDown, dot)
        mouse(.leftMouseUp, dot)
        XCTAssertEqual(Array(model.fixtureSent[before...]), [.elementSet(elementId: "guest", scope: "SCN_GUEST", wall: .init(enabled: true, color: "green"))])
    }

    /// Row 86: the wall is out, and one key more puts something there.
    func testAPictureIsPutBehindSomebodyWhereTheWallWas() throws {
        _ = try mediaTiles()
        let guest = try XCTUnwrap(model.show?.scenes?.first { $0.id == "SCN_GUEST" }?.elements?.first { $0.id == "guest" })
        model.show?.scenes = model.show?.scenes?.map { s in
            .init(id: s.id, name: s.name, elements: s.elements?.map { e in e.id == "guest" && s.id == "SCN_GUEST" ? Self.keyed(guest) : e })
        }
        click(contents(100, 0))
        turn(0.3)
        let line = try open("guest").places - 16 - 8 - 13
        let behind = CGPoint(x: layout.side - 19 - 30, y: line)
        picture("behind")
        XCTAssertEqual(opens(behind).filter { !$0.isEmpty }, ["Behind Ana", "Nothing", "Storm", "Map", "Picture or Video…"], "what is lost cannot be there")
        let was = try XCTUnwrap(model.show?.scenes?.first { $0.id == "SCN_GUEST" }?.elements).reversed().map(\.id)
        // The key's body, at its left end, clear of its word and its bright edge.
        let body = CGRect(x: behind.x - 25, y: line - 2, width: 3, height: 4)
        XCTAssertLessThan(light(in: body).r, 0.6)
        take("Storm", at: behind)
        turn(0.4)
        XCTAssertGreaterThan(light(in: body).r, 0.8, "gold: something is there")
        XCTAssertEqual(contents?.elements, ["storm behind, round and round"] + was)
        picture("behind-there")
        take("Map", at: behind)
        turn(0.4)
        XCTAssertEqual(contents?.elements, ["map behind"] + was, "in the place of the other")
        take("Nothing", at: behind)
        turn(0.4)
        XCTAssertEqual(contents?.elements, was)
        XCTAssertLessThan(light(in: body).r, 0.6)
    }

    private static func keyed(_ e: ShowStateView.SceneElement) -> ShowStateView.SceneElement {
        .init(id: e.id, kind: e.kind, source: e.source, group: e.group, visible: e.visible, opacity: e.opacity, box: e.box, crop: e.crop, wall: .init(color: "green", tolerance: 0.3),
              effects: e.effects, sound: e.sound, entrance: e.entrance, boxFixed: false, declared: e.declared)
    }

    func testTheViewsPicturesMoveOnlyWithThePreviewOff() throws {
        let start = (0.7, 0.4), end = (0.6, 0.6)
        drag(from: on(layout.viewFrame, start.0, start.1), to: on(layout.viewFrame, end.0, end.1))
        XCTAssertEqual(model.fixtureSent, [], "the Preview is on: what is on the air is not under the hand")
        turnThePreviewOff()
        drag(from: on(layout.viewFrame, start.0, start.1), to: on(layout.viewFrame, end.0, end.1))
        let moved = try XCTUnwrap(boxes().last)
        XCTAssertEqual([moved.id, moved.scope], ["guest", "SCN_TWO_SHOT"])
        XCTAssertEqual(try XCTUnwrap(moved.box).x, 0.41, accuracy: 0.02)
    }

    // MARK: The scene on the air is locked (row 78)

    /// With the Preview on, the list of the scene on the air takes no press
    /// until it is unlocked, and locks again when another scene comes on.
    func testTheSceneOnTheAirIsLockedUntilItIsUnlocked() throws {
        let onAir = contents(size.width * 0.14, -42), lock = contents(layout.side - 34, -42), eye = contents(28, 0)
        click(onAir)
        picture("locked")
        click(eye)
        drag(from: try input("camera:main"), to: eye)
        XCTAssertEqual(model.fixtureSent, [], "nothing that strays there is seen")
        click(lock)
        picture("unlocked")
        click(eye)
        guard case .elementSet(_, "SCN_TWO_SHOT", false, _, _, _, _, _, _, _, _, _, _, _)? = model.fixtureSent.last else { return XCTFail("\(model.fixtureSent)") }
        // A press on its key locks it again.
        let changes = model.fixtureSent.count
        click(onAir)
        click(eye)
        XCTAssertEqual(model.fixtureSent.count, changes)
        click(lock)
        click(eye)
        XCTAssertEqual(model.fixtureSent.count, changes + 1)
        // Another scene, and this one again.
        for item in ["A2", "B2"] {
            model.status.viewItem = item
            model.telemetry.viewItem = item
            turn(0.3)
        }
        let sent = model.fixtureSent.count
        click(eye)
        XCTAssertEqual(model.fixtureSent.count, sent)
        // With the Preview off there is nothing to unlock.
        turnThePreviewOff()
        click(contents(28, 0))
        XCTAssertEqual(model.fixtureSent.count, sent + 1)
    }

    func testAClickPicksThePictureAndASecondPutsItBackAsPlanned() throws {
        turnThePreviewOff()
        let cam = on(layout.viewFrame, 0.15, 0.15)
        mouse(.leftMouseDown, cam)
        mouse(.leftMouseUp, cam)
        XCTAssertEqual(model.fixtureSent, [], "a click moves nothing")
        mouse(.leftMouseDown, cam)
        mouse(.leftMouseUp, cam)
        XCTAssertEqual(model.fixtureSent, [
            .elementSet(elementId: "cam", scope: "SCN_TWO_SHOT", visible: true, opacity: 1, box: .init(x: 0.03, y: 0.2, w: 0.46, h: 0.46), wall: .init(enabled: false), over: 9),
        ])
    }

    func testEscapePutsThePictureInTheHandBack() throws {
        turnThePreviewOff()
        drag(from: on(layout.viewFrame, 0.7, 0.4), to: on(layout.viewFrame, 0.6, 0.6), letGo: false)
        picture("held")
        key("\u{1b}")
        XCTAssertEqual(boxes().last?.box, .init(x: 0.51, y: 0.2, w: 0.46, h: 0.46), "where it was")
        let sent = model.fixtureSent.count
        mouse(.leftMouseDragged, on(layout.viewFrame, 0.5, 0.5))
        mouse(.leftMouseUp, on(layout.viewFrame, 0.5, 0.5))
        XCTAssertEqual(model.fixtureSent.count, sent, "and the rest of the drag means nothing")
    }

    // MARK: Graphics (row 34) and breaking news (row 35)

    /// So far into the library, under its keys; so far from its foot; and so
    /// far from the middle of the first row of what a scene is made of.
    private func library(_ x: Double, _ y: Double) -> CGPoint {
        CGPoint(x: layout.libraryFrame.minX + x, y: layout.libraryFrame.minY + OutPlan.libraryKeys(layout.side) + y)
    }
    private func foot(_ x: Double, _ up: Double) -> CGPoint { CGPoint(x: layout.libraryFrame.minX + x, y: layout.libraryFrame.maxY - up) }
    private func contents(_ x: Double, _ y: Double) -> CGPoint { CGPoint(x: x, y: layout.contentsFrame.minY + 72 + y) }

    /// The library on its Graphics, with three kept.
    private func keptGraphics() -> (ana: CGPoint, cy: CGPoint) {
        UserDefaults.standard.set("graphics", forKey: "operate.library")
        model.loadFixture(state: .kept)
        turn(0.3)
        return (library(150, 27), library(150, 91))
    }

    func testAKeptGraphicIsPressedOffTheAirAndDraggedOntoTheSceneItComesWith() {
        defer { UserDefaults.standard.removeObject(forKey: "operate.library") }
        let at = keptGraphics()
        mouse(.leftMouseDown, at.ana)
        mouse(.leftMouseUp, at.ana)
        turn()
        XCTAssertEqual(model.fixtureSent, [.graphicHide(templateId: "tpl_name")], "Ana is up: a press takes her down")

        let cy = ["name": "Cy Laurent", "role": "Live from the harbour"]
        drag(from: at.cy, to: middle(layout.previewFrame), letGo: false)
        picture("graphic-preview")
        XCTAssertEqual(model.fixtureSent.count, 1, "nothing until the hand lets go")
        mouse(.leftMouseUp, middle(layout.previewFrame))
        turn()
        drag(from: at.cy, to: tile("C1"), letGo: false)
        picture("graphic-tile")
        mouse(.leftMouseUp, tile("C1"))
        turn()
        drag(from: at.cy, to: middle(layout.viewFrame), letGo: false)
        picture("graphic-view")
        mouse(.leftMouseUp, middle(layout.viewFrame))
        turn()
        XCTAssertEqual(Array(model.fixtureSent.dropFirst()), [
            .rundownGraphic(itemId: "B3", templateId: "tpl_name", fields: cy),
            .rundownGraphic(itemId: "C1", templateId: "tpl_name", fields: cy),
            .graphicShow(templateId: "tpl_name", fields: cy),
        ])

        drag(from: at.cy, to: middle(layout.viewFrame), letGo: false)
        key("\u{1b}")
        mouse(.leftMouseUp, middle(layout.viewFrame))
        turn()
        XCTAssertEqual(model.fixtureSent.count, 4, "Escape puts it back")

        // Breaking news is typed in the library's place: the scenes stay where
        // they are, and so do its words when one is pressed.
        key("b")
        turn(0.3)
        XCTAssertTrue(window.firstResponder is NSText)
        type("Harbour closed")
        click(tile("C1"))
        XCTAssertEqual(model.fixtureSent.last, .previewSet(itemRef: "C1"))
        picture("breaking-scenes")
        window.makeFirstResponder(nil)
        key("\u{1b}")
        turn(0.3)
        drag(from: at.cy, to: tile("C1"))
        turn()
        XCTAssertEqual(model.fixtureSent.last, .rundownGraphic(itemId: "C1", templateId: "tpl_name", fields: cy), "Escape puts the library back")
    }

    /// v0.4.46 row 48: the newest message is at the foot of the library's
    /// Chat, over the row with the channel's name.
    func testAViewersMessageIsPressedOntoTheAirAndDraggedOntoAScene() throws {
        UserDefaults.standard.set("chat", forKey: "operate.library")
        defer { UserDefaults.standard.removeObject(forKey: "operate.library") }
        model.loadFixture(state: .chatting)
        turn(0.5)
        picture("chat")
        let theo = foot(150, 88)
        let page = try XCTUnwrap(ChatGraphic.of(try XCTUnwrap(model.chat.messages.last), show: model.show, letters: nil).page)
        XCTAssertEqual(page.values, ["headline": "better now, thanks", "subhead": "Theo"])
        click(theo)
        XCTAssertEqual(model.fixtureSent, [], "the first press lines it up")
        // The chat goes on; what is lined up stays where it is.
        hover(nil)
        model.heard(ChatFrame(rooms: model.chat.rooms, add: [.init(id: "twitch:later", n: 150, author: "twitch:@u8", name: "Ada", text: "later")]))
        turn(0.5)
        picture("chat-ready")
        key("\u{1b}")
        XCTAssertNil(model.chat.ready, "Escape lets it go")
        turn(0.5)
        click(foot(150, 88))
        let ada = try XCTUnwrap(ChatGraphic.of(try XCTUnwrap(model.chat.messages.last), show: model.show, letters: nil).page)
        turn(0.5)
        click(foot(150, 88))
        XCTAssertEqual(model.fixtureSent, [.graphicShow(templateId: ada.templateId, fields: ada.values)])
        model.heard(ChatFrame(rooms: model.chat.rooms, gone: [.init(key: "twitch:@u8", n: 151)]))
        turn(0.2)
        let sofar = model.fixtureSent

        drag(from: theo, to: tile("C1"), letGo: false)
        // The chat goes on while the hand has one of its messages.
        model.heard(ChatFrame(rooms: model.chat.rooms, add: (0..<30).map { .init(id: "twitch:n\($0)", n: 200 + $0, author: "twitch:@u9", name: "Lia", text: "hello \($0)") }))
        turn(0.1)
        picture("chat-tile")
        XCTAssertEqual(model.fixtureSent, sofar, "nothing until the hand lets go")
        mouse(.leftMouseUp, tile("C1"))
        turn()
        XCTAssertEqual(Array(model.fixtureSent.dropFirst(sofar.count)), [.rundownGraphic(itemId: "C1", templateId: page.templateId, fields: page.values)])

        // The hand over the list holds it still too, and it goes on when it leaves.
        turn(0.2)
        let newest = try XCTUnwrap(model.chat.messages.last)
        hover(theo)
        model.heard(ChatFrame(rooms: model.chat.rooms, add: [.init(id: "twitch:kim", n: 300, author: "twitch:@u10", name: "Kim", text: "last")]))
        turn(0.1)
        picture("chat-hand")
        func pressed() -> String? {
            let before = model.fixtureSent.count
            click(theo)
            turn(0.5)
            click(theo)
            turn(0.1)
            guard case .graphicShow(_, let fields, _)? = model.fixtureSent.dropFirst(before).first else { return nil }
            return fields["headline"]
        }
        XCTAssertEqual(pressed(), newest.text, "what was under the hand is what is pressed")
        hover(nil)
        XCTAssertEqual(pressed(), "last")

        // Taken away while the hand has it: it is not given to the scene.
        turn(0.2)
        let (kim, sent) = (try XCTUnwrap(model.chat.messages.last), model.fixtureSent.count)
        drag(from: theo, to: tile("C1"), letGo: false)
        model.heard(ChatFrame(rooms: model.chat.rooms, gone: [.init(key: kim.author, n: 900)]))
        mouse(.leftMouseUp, tile("C1"))
        turn(0.1)
        XCTAssertEqual(model.fixtureSent.count, sent, "\(model.fixtureSent.dropFirst(sent))")
    }

    /// Into the field in use, past the app: it hands a key to the window in
    /// front, and this one never is.
    private func type(_ words: String) {
        for c in words {
            XCTAssertTrue(window.firstResponder is NSText, "typed into a field")
            press(String(c))
        }
    }

    func testBreakingNewsIsAKeyAHeadlineAndReturn() throws {
        key("b")
        turn(0.3)
        XCTAssertTrue(window.firstResponder is NSText, "ready to type")
        type("Storm 2 b")
        picture("breaking")
        XCTAssertEqual(model.fixtureSent, [], "what is typed is the headline's, not the board's keys")
        type("\r")
        turn(0.3)
        XCTAssertEqual(model.fixtureSent, [
            .rundownAdd(.scene("SCN_HOST"), before: "B3", graphic: .init(templateId: "tpl_banner", fields: ["headline": "Storm 2 b"])),
            .previewSet(itemRef: "SCN_HOST-2"),
        ], "over the show's first scene with a camera, next in the show, and in the Preview")
        // The scenes are back, one more of them, and so are the board's keys.
        key("6")
        turn()
        XCTAssertEqual(model.fixtureSent.last, .previewSet(itemRef: "C1"))
    }

    func testWithThePreviewOffBreakingNewsGoesStraightToTheAir() throws {
        turnThePreviewOff()
        key("b")
        turn(0.3)
        type("Storm\r")
        turn(0.3)
        XCTAssertEqual(model.fixtureSent.map(\.name), ["rundown.add", "preview.set", "view.take"], "as a click on its tile does")
        XCTAssertEqual(model.fixtureSent[1], .previewSet(itemRef: "SCN_HOST-2"))
    }

    func testEscapePutsTheScenesBackAndKeepsTheWords() throws {
        key("b")
        turn(0.3)
        type("Storm")
        type("\u{1b}")
        turn(0.2)
        XCTAssertFalse(window.firstResponder is NSText)
        // The same with the hand elsewhere and nothing being typed.
        key("b")
        turn(0.3)
        window.makeFirstResponder(nil)
        key("\u{1b}")
        turn(0.2)
        mouse(.leftMouseDown, tile("C1"))
        mouse(.leftMouseUp, tile("C1"))
        turn()
        XCTAssertEqual(model.fixtureSent, [.previewSet(itemRef: "C1")], "the scenes are where they were")
        key("b")
        turn(0.3)
        type("\r")
        turn(0.3)
        guard case .rundownAdd(_, _, let banner)? = model.fixtureSent.dropLast().last else { return XCTFail("\(model.fixtureSent)") }
        XCTAssertEqual(banner?.fields, ["headline": "Storm"])
    }

    // MARK: A whole story (v0.4.46 row 68)

    /// The middle of a part of the story on the desk.
    private func part(_ i: Int, _ kind: Story.Kind) -> CGPoint { middle(StoryDeskPlan.parts(kind.shape, in: layout.contentsFrame).parts[i]) }

    /// NEXT and AT END, at the desk's foot.
    private func storyKey(next: Bool) -> CGPoint { middle(StoryDeskPlan.key(next: next, in: layout.contentsFrame)) }

    /// The board drawn anew, with the desk of that kind of story open.
    private func openStory(_ kind: Story.Kind) {
        UserDefaults.standard.set(kind.rawValue, forKey: "fixture.story")
        defer { UserDefaults.standard.removeObject(forKey: "fixture.story") }
        let hosting = Hosting(rootView: OperateBoard(model: model).frame(width: size.width, height: size.height))
        hosting.frame = CGRect(origin: .zero, size: size)
        window.contentView = hosting
        hosting.layoutSubtreeIfNeeded()
        turn(0.6)
    }

    func testAStoryIsAKeyAHeadlineAndReturn() throws {
        key("t")
        turn(0.3)
        XCTAssertTrue(window.firstResponder is NSText, "ready to type")
        click(storyKey(next: false))
        XCTAssertEqual(model.fixtureSent, [], "with no headline there is nothing to read")
        window.makeFirstResponder(nil)
        key("t")
        key("t")
        turn(0.3)
        type("Fire b 2")
        picture("story-reading")
        type("\r")
        turn(0.3)
        XCTAssertEqual(model.fixtureSent, [
            .rundownAdd(.story([.has("SCN_HOST", graphic: .init(templateId: "tpl_headline", fields: ["headline": "Fire b 2"]))]), before: nil),
        ], "what is typed is the headline's, and the story is at the end of the show")
        // The scenes are back, one more of them.
        XCTAssertEqual(model.show?.rundown?.items.count, 7)
        key("7")
        turn()
        guard case .previewSet? = model.fixtureSent.last else { return XCTFail("\(model.fixtureSent)") }
    }

    func testVideosAreCarriedOntoTheirPartsOfAStoryAndItIsNext() throws {
        let tile = try mediaTiles()
        openStory(.said)
        // A picture says nothing: it is not taken where somebody speaks.
        drag(from: tile(1), to: part(2, .said), letGo: true)
        turn(0.2)
        drag(from: tile(0), to: part(1, .said), letGo: false)
        picture("story-carried")
        mouse(.leftMouseUp, part(1, .said))
        turn(0.2)
        click(storyKey(next: true))
        XCTAssertEqual(model.fixtureSent, [], "one part of it is still open")
        drag(from: tile(0), to: part(2, .said), letGo: true)
        turn(0.2)
        picture("story-whole")
        XCTAssertEqual(model.fixtureSent, [], "nothing is in the show until its key is pressed")
        click(storyKey(next: true))
        turn(0.4)
        XCTAssertEqual(model.fixtureSent, [
            .rundownAdd(.story([
                .has("SCN_HOST", graphic: nil),
                .made(name: "Video", [.quiet(.source(.media, "storm", box: nil))], graphic: nil),
                .made(name: "They speak", [.source(.media, "storm", box: nil)], graphic: nil),
            ]), before: "B3"),
        ])
        picture("story-in")
    }

    func testAStoryIsGivenAnotherShapeWithARightClick() throws {
        let tile = try mediaTiles()
        openStory(.said)
        drag(from: tile(0), to: part(1, .said), letGo: true)
        drag(from: tile(0), to: part(2, .said), letGo: true)
        turn(0.2)
        try choose("A Video You Talk Over", from: "Then", at: part(2, .said))
        let four: [Story.Shows] = [.you, .over, .speaks, .over]
        let at = { (i: Int) in self.middle(StoryDeskPlan.parts(four, in: self.layout.contentsFrame).parts[i]) }
        picture("story-shape")
        click(storyKey(next: false))
        XCTAssertEqual(model.fixtureSent, [], "the new part is still empty")
        drag(from: tile(1), to: at(3), letGo: true)
        turn(0.2)
        try choose("Take Out of the Story", at: at(0))
        picture("story-shaped")
        click(storyKey(next: false))
        turn(0.4)
        guard case .rundownAdd(.story(let scenes), nil, _)? = model.fixtureSent.last else { return XCTFail("\(model.fixtureSent)") }
        XCTAssertEqual(scenes, [
            .made(name: "Video", [.quiet(.source(.media, "storm", box: nil))], graphic: nil),
            .made(name: "They speak", [.source(.media, "storm", box: nil)], graphic: nil),
            .made(name: "Picture", [.source(.media, "map", box: nil)], graphic: nil),
        ])
    }

    func testAFileOfTheMacIsDroppedOnItsPartAndTheScenesAreInSight() throws {
        let files = try someFiles()
        openStory(.report)
        let (no, never) = carry([files.picture], to: part(1, .report))
        XCTAssertEqual(never, [], "a report is a video")
        letGo(no, goesIn: false)
        let (drag, does) = carry([files.clip], to: part(1, .report))
        XCTAssertEqual(does, .copy)
        picture("story-file")
        letGo(drag, goesIn: false)
        XCTAssertEqual(model.fixtureSent, [])
        click(storyKey(next: false))
        for _ in 0..<60 where model.fixtureSent.isEmpty { turn() }
        guard case .rundownAdd(.story(let scenes), nil, _)? = model.fixtureSent.last, scenes.count == 2,
              case .made("Report", let inside, nil) = scenes[1], case .file(let file, "Storm surge", nil)? = inside.first else { return XCTFail("\(model.fixtureSent)") }
        XCTAssertTrue(file.hasPrefix("storm"), file)

        // The story takes no scene's place, and the library is Media with it;
        // any other side of it is a press away.
        let at = keptGraphics()
        key("t")
        turn(0.3)
        XCTAssertEqual(UserDefaults.standard.string(forKey: "operate.library"), "media")
        UserDefaults.standard.set("graphics", forKey: "operate.library")
        turn(0.3)
        self.drag(from: at.cy, to: tile("C1"), letGo: false)
        turn(0.2)
        picture("story-graphic")
        mouse(.leftMouseUp, tile("C1"))
        turn(0.3)
        XCTAssertEqual(model.fixtureSent.last?.name, "rundown.graphic")
        window.makeFirstResponder(nil)
        key("\u{1b}")
        turn(0.2)
        click(tile("C1"))
        XCTAssertEqual(model.fixtureSent.last, .previewSet(itemRef: "C1"))
    }

    // MARK: Files from the Mac (v0.4.46 row 36)

    /// What the Mac hands a window while a file is dragged over it.
    private final class Dragged: NSObject, NSDraggingInfo {
        var draggingDestinationWindow: NSWindow?
        var draggingSourceOperationMask: NSDragOperation = [.copy, .generic]
        var draggingLocation: NSPoint = .zero
        var draggedImageLocation: NSPoint = .zero
        var draggedImage: NSImage?
        let draggingPasteboard = NSPasteboard(name: .drag)
        var draggingSource: Any?
        var draggingSequenceNumber = Int.random(in: 1...1_000_000)
        var draggingFormation: NSDraggingFormation = .none
        var animatesToDestination = false
        var numberOfValidItemsForDrop = 1
        var springLoadingHighlight: NSSpringLoadingHighlight = .none
        /// What the window said last; SwiftUI asks AppKit's own drags for it.
        @objc(_lastDragDestinationOperation) var said: NSDragOperation = []
        func slideDraggedImage(to screenPoint: NSPoint) {}
        func resetSpringLoading() {}
        func enumerateDraggingItems(options: NSDraggingItemEnumerationOptions = [], for view: NSView?, classes: [AnyClass],
                                    searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:],
                                    using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {}
    }

    /// The view the Mac hands a drag at `p` to: the last one there that takes
    /// drags.
    private func taker(at p: CGPoint) -> NSView {
        func all(_ v: NSView) -> [NSView] { [v] + v.subviews.flatMap(all) }
        let there = NSPoint(x: p.x, y: size.height - p.y)
        return all(window.contentView!).last { !$0.registeredDraggedTypes.isEmpty && $0.convert($0.bounds, to: nil).contains(there) }!
    }

    /// Files over the board at `p`: the drag, and what the board would do.
    private func carry(_ files: [URL], to p: CGPoint) -> (Dragged, NSDragOperation) {
        let view = taker(at: p)
        let drag = Dragged()
        drag.draggingPasteboard.clearContents()
        drag.draggingPasteboard.writeObjects(files as [NSURL])
        drag.draggingDestinationWindow = window
        drag.draggingLocation = NSPoint(x: p.x, y: size.height - p.y - 40)
        drag.said = view.draggingEntered(drag)
        turn()
        drag.draggingLocation = NSPoint(x: p.x, y: size.height - p.y)
        let does = view.draggingUpdated(drag)
        drag.said = does
        turn()
        return (drag, does)
    }

    /// `goesIn`: wait until something of it is sent.
    private func letGo(_ drag: Dragged, goesIn: Bool = true) {
        let sent = model.fixtureSent.count
        let view = taker(at: CGPoint(x: drag.draggingLocation.x, y: size.height - drag.draggingLocation.y))
        if view.prepareForDragOperation(drag) { _ = view.performDragOperation(drag) }
        view.concludeDragOperation(drag)
        for _ in 0..<60 where goesIn && model.fixtureSent.count == sent { turn() }
        turn(0.2)
    }

    /// A clip and a picture in a folder of their own, and the show's folder.
    private func someFiles() throws -> (clip: URL, picture: URL) {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("nbe-hands-\(UUID().uuidString)")
        addTeardownBlock { try? FileManager.default.removeItem(at: root) }
        let folder = root.appendingPathComponent("show")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        model.show?.mediaFolder = folder.path
        let clip = root.appendingPathComponent("Storm surge.mp4")
        let clips = URL(fileURLWithPath: #filePath).appendingPathComponent("../../../../../tests/fixtures/media").standardizedFileURL
        try FileManager.default.copyItem(at: clips.appendingPathComponent("vfr.mp4"), to: clip)
        let picture = root.appendingPathComponent("Map.png")
        try NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 40, pixelsHigh: 30, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                             colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!.representation(using: .png, properties: [:])!.write(to: picture)
        return (clip, picture)
    }

    /// What was sent, with a file's name in the show's folder cut to its start.
    private var sent: [String] {
        model.fixtureSent.map { c in
            guard case .rundownAdd(.file(let file, let name), let before, _) = c else { return c.name }
            return "\(name) as \(file.prefix { $0 != "-" }) before \(before ?? "nothing")"
        }
    }

    func testFilesDroppedBetweenTwoScenesGoInThereInTheirOrder() throws {
        let files = try someFiles()
        let gap = SceneGrid.frame(1, count: 6, in: layout.tilesFrame)
        let seam = CGRect(x: gap.minX - 2, y: gap.minY + 20, width: 4, height: 20)
        // The tiles beside it are about 0.5 at their edges, a little more or
        // less by the Mac that draws them.
        XCTAssertLessThan(light(in: seam).g, 0.7)
        let (drag, does) = carry([files.clip, files.picture], to: CGPoint(x: gap.minX + 9, y: gap.midY))
        XCTAssertEqual(does, .copy)
        picture("file-gap")
        XCTAssertGreaterThan(light(in: seam).g, 0.9, "the gap they would go into is lit")
        letGo(drag)
        turn(0.5)
        XCTAssertEqual(sent, ["Storm surge as storm before A2", "Map as map before A2"])
        XCTAssertEqual(model.show!.rundown!.items.map { $0.media?.name ?? $0.id }.prefix(4), ["A1", "Storm surge", "Map", "A2"])
        XCTAssertLessThan(light(in: seam).g, 0.7, "and the light is out")
        picture("file-in")
    }

    func testAFileDroppedOnThePreviewIsNext() throws {
        let files = try someFiles()
        let (drag, does) = carry([files.picture], to: middle(layout.previewFrame))
        XCTAssertEqual(does, .copy)
        letGo(drag)
        let id = try XCTUnwrap(model.show?.rundown?.items.first { $0.media != nil }?.id)
        XCTAssertEqual(model.fixtureSent.last, .previewSet(itemRef: id), "not ready yet, it can wait there")
        XCTAssertEqual(sent.count, 2)
    }

    func testAFileDroppedOnTheViewGoesOnTheAirOnceItIsReady() throws {
        let files = try someFiles()
        let view = layout.viewFrame
        let words = CGRect(x: view.midX - 100, y: view.maxY - 60, width: 200, height: 44)
        let (drag, does) = carry([files.clip], to: middle(view))
        XCTAssertEqual(does, .copy)
        picture("file-view")
        XCTAssertGreaterThan(light(in: words).r, 0.9, "the View says, in red, that letting go goes on air")
        letGo(drag)
        XCTAssertEqual(sent.count, 1, "in the show, and not on the air yet: \(sent)")
        let item = try XCTUnwrap(model.show?.rundown?.items.first { $0.media != nil })
        model.show?.come(item.id, .init(name: "Storm surge", file: item.media!.file, state: "ready"))
        for _ in 0..<60 where sent.count == 1 { turn() }
        XCTAssertGreaterThan(sent.count, 1, "ready: it goes")
        XCTAssertTrue(model.fixtureSent.contains(.previewSet(itemRef: item.id)) || model.fixtureSent.contains(.cut(itemRef: item.id)), "\(sent)")
    }

    func testAFileThatWillNotGoInSaysWhyOnTheBoard() throws {
        let files = try someFiles()
        let broken = files.clip.deletingLastPathComponent().appendingPathComponent("Broken.mp4")
        try Data("not a video".utf8).write(to: broken)
        // Over the left end of the row, on the Preview's foot, is where a word
        // about the scenes stands; at the right are SLATE and TO BLACK. The box
        // keeps off the Preview's own edge, which is lit while a file is held
        // over it, and as red as the screen's colours make it.
        let words = CGRect(x: layout.previewFrame.minX + 12, y: layout.tilesFrame.minY - 27, width: 200, height: 12)
        let slate = CGRect(x: layout.previewFrame.maxX + 12, y: words.minY, width: 120, height: 18)
        XCTAssertTrue(layout.previewFrame.insetBy(dx: 4, dy: 4).contains(words))
        let (drag, does) = carry([broken], to: middle(layout.previewFrame))
        XCTAssertEqual(does, .copy, "a video by its name")
        let (before, button) = (light(in: words), light(in: slate))
        letGo(drag, goesIn: false)
        // The words stay for a while only, and a picture of the board takes one.
        let now = light(in: words)
        picture("file-broken")
        XCTAssertGreaterThan(now.r, before.r + 0.4, "why, in amber: \(before) \(now)")
        XCTAssertEqual(light(in: slate).r, button.r, accuracy: 0.02, "SLATE is not covered")
        XCTAssertEqual(model.fixtureSent, [])
    }

    func testAFileThatCannotBeShownIsRefusedInTheHand() throws {
        _ = try someFiles()
        let (drag, does) = carry([URL(fileURLWithPath: "/tmp/notes.pdf")], to: middle(layout.viewFrame))
        XCTAssertEqual(does, [], "the pointer says no")
        picture("file-refused")
        letGo(drag)
        XCTAssertEqual(model.fixtureSent, [])
        let (over, no) = carry([URL(fileURLWithPath: "/tmp/storm.mp4")], to: CGPoint(x: size.width - 60, y: 120))
        XCTAssertEqual(no, [], "nowhere to put it there")
        taker(at: CGPoint(x: size.width - 60, y: 120)).draggingExited(over)
    }

    // MARK: Carried from the left (v0.4.46 row 64)

    /// The mark of an input's row, where a hand takes hold of it.
    private func input(_ id: String) throws -> CGPoint {
        let rows = Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show)
        let at = try XCTUnwrap(rows.firstIndex { $0.id == id })
        let tight = InputFold.isTight(rows, width: layout.side, height: layout.inputs), line = InputFold.lines(rows, open: nil, width: layout.side, height: layout.inputs)
        let above = rows[..<at].reduce(0) { $0 + (InputFold.row($1, tight: tight, open: nil) == .line ? line : InputFold.height($1, width: layout.side)) }
        return CGPoint(x: 24, y: OperateLayout.strip + 24 + above + 18)
    }

    func testACameraCarriedOntoThePreviewWaitsThereAsASceneOfItsOwn() throws {
        // The made-up show has a scene of the camera alone: that one waits.
        drag(from: try input("camera:main"), to: middle(layout.previewFrame))
        turn(0.4)
        XCTAssertEqual(model.fixtureSent, [.previewSet(itemRef: "A2")])
        model.show?.set(scene: "SCN_HOST", name: nil, elements: [])
        turn(0.3)
        drag(from: try input("camera:main"), to: middle(layout.previewFrame), letGo: false)
        picture("camera-preview")
        mouse(.leftMouseUp, middle(layout.previewFrame))
        turn(0.4)
        let made = model.show?.scenes?.first { $0.name == "Camera 1" }?.id
        let item = try XCTUnwrap(model.show?.rundown?.items.first { $0.sceneRef == made }, "\(model.fixtureSent)")
        XCTAssertEqual(Array(model.fixtureSent.dropFirst()), [.rundownAdd(.made(name: "Camera 1", [.source(.camera, "main", box: nil)]), before: "B3"), .previewSet(itemRef: item.id)])
    }

    func testInACornerOfThePreviewItGoesIntoTheSceneThatIsThere() throws {
        model.show?.set(scene: "SCN_GUEST", name: nil, elements: [.has("guest")])
        let picture = layout.picture(.next), box = BoxPreset.bottomRight.box
        let corner = CGPoint(x: picture.minX + picture.width * (box.x + box.w / 2), y: picture.minY + picture.height * (box.y + box.h / 2))
        let edge = CGRect(x: picture.minX + picture.width * box.x, y: picture.minY + picture.height * box.y + 8, width: 3, height: 20)
        let before = light(in: edge)
        drag(from: try input("camera:main"), to: corner, letGo: false)
        self.picture("camera-corner")
        XCTAssertGreaterThan(light(in: edge).g, max(0.7, before.g + 0.3), "the corner is lit, as large as it will be")
        mouse(.leftMouseUp, corner)
        turn(0.4)
        XCTAssertEqual(contents?.scene, "SCN_GUEST")
        XCTAssertEqual(contents?.elements, ["guest", "camera main"], "over what is there")
    }

    func testOnTheSceneListItGoesIntoItsSceneAndEscapePutsItBack() throws {
        let row = sceneList()
        model.show?.set(scene: "SCN_GUEST", name: nil, elements: [.has("guest")])
        turn(0.2)
        drag(from: try input("camera:main"), to: row(3), letGo: false)
        picture("camera-list")
        key("\u{1b}")
        mouse(.leftMouseUp, row(3))
        turn(0.3)
        XCTAssertEqual(model.fixtureSent, [], "put back")
        drag(from: try input("camera:main"), to: row(3))
        turn(0.3)
        XCTAssertEqual(contents?.elements, ["guest", "camera main"])
    }

    // MARK: The library's Media side (v0.4.46 row 64)

    /// The middle of its `n`th tile in the first row; the first is a video, the second a picture.
    private func mediaTiles() throws -> (Int) -> CGPoint {
        let (clip, picture) = try someFiles()
        model.show?.media = [.init(id: "storm", kind: "video", path: clip.path, durationFrames: 300), .init(id: "map", kind: "image", path: picture.path), .init(id: "lost", kind: "video", state: "missing")]
        UserDefaults.standard.set("media", forKey: "operate.library")
        addTeardownBlock { UserDefaults.standard.removeObject(forKey: "operate.library") }
        turn(0.6)
        return { self.library(72 + Double($0) * 124, 49) }
    }

    func testAVideoIsPressedIntoThePreviewAndCarriedIntoACorner() throws {
        let tile = try mediaTiles()
        picture("media")
        click(tile(0))
        turn(0.4)
        let made = model.show?.scenes?.first { $0.name == "Storm" }?.id
        let item = try XCTUnwrap(model.show?.rundown?.items.first { $0.sceneRef == made }, "\(model.fixtureSent)")
        XCTAssertEqual(model.fixtureSent, [.rundownAdd(.made(name: "Storm", [.source(.media, "storm", box: nil)]), before: "B3"), .previewSet(itemRef: item.id)])
        // Onto what is on the air, in its corner.
        let box = BoxPreset.topLeft.box, view = layout.picture(.onAir)
        drag(from: tile(1), to: CGPoint(x: view.minX + view.width * (box.x + box.w / 2), y: view.minY + view.height * (box.y + box.h / 2)), letGo: false)
        picture("media-corner")
        mouse(.leftMouseUp, CGPoint(x: view.minX + view.width * (box.x + box.w / 2), y: view.minY + view.height * (box.y + box.h / 2)))
        turn(0.3)
        XCTAssertEqual(contents?.scene, "SCN_TWO_SHOT")
        XCTAssertEqual(contents?.elements.last, "media map")
    }

    func testAMissingOneIsNotCarriedAndAPressSaysWhatToDo() throws {
        let tile = try mediaTiles()
        // Known to be missing by its state alone, then with where it was.
        for missing in [[], [ShowStateView.Missing(id: "lost", kind: "video", source: "media/lost.mp4")]] {
            model.show?.missing = missing
            turn(0.2)
            click(tile(2))
            drag(from: tile(2), to: middle(layout.previewFrame))
            turn(0.3)
            XCTAssertEqual(model.fixtureSent, [])
        }
        picture("media-missing")
    }

    func testFilesLetGoOverItGoIntoTheShowAtItsEnd() throws {
        let tile = try mediaTiles()
        let (clip, _) = try someFiles()
        let (drag, does) = carry([clip], to: tile(1))
        picture("media-file")
        XCTAssertEqual(does, .copy)
        letGo(drag)
        guard case .rundownAdd(.file(_, let name), let before, _)? = model.fixtureSent.first else { return XCTFail("\(model.fixtureSent)") }
        XCTAssertEqual(name, "Storm surge")
        XCTAssertNil(before)
    }

    // MARK: The Scene list (v0.4.46 row 37)

    /// The Scene list, holding the Preview's scene, a camera over the guest:
    /// the middle of its `n`th row.
    private func sceneList() -> (Int) -> CGPoint {
        model.show?.set(scene: "SCN_GUEST", name: nil, elements: [.has("guest"), .source(.camera, "main", box: BoxPreset.topLeft.box)])
        turn(0.3)
        return { self.contents(130, Double($0) * (ElementInspector.rowHeight + ElementInspector.gap)) }
    }

    /// Where the lines of an open element are, by the room it has (row 79). It
    /// is at the head of the list where the others have given way to it.
    private struct OpenRow {
        let settings: [RowDial], across: Int, top: Double, fader: Double, places: Double, plan: Double
        let width: ClosedRange<Double>

        func key(_ word: String) throws -> CGPoint {
            let i = try XCTUnwrap(settings.firstIndex { $0.word == word }, "\(settings.map(\.word))")
            let wide = (width.upperBound - width.lowerBound) / Double(across)
            return CGPoint(x: width.lowerBound + (Double(i % across) + 0.5) * wide, y: top + Double(i / across) * 24 + 11)
        }
    }

    private func open(_ id: String, in scene: String = "SCN_GUEST") throws -> OpenRow {
        let rows = ElementInspector.rows(show: model.show, scene: scene, inputs: [])
        let i = try XCTUnwrap(rows.firstIndex { $0.id == id }), row = rows[i]
        let height = layout.contentsFrame.height - 68, room = ElementInspector.room(row, height: height)
        let alone = ElementInspector.isAlone(row, height: height, count: rows.count)
        let settings = ElementInspector.settings(row, room), across = ElementInspector.settingsAcross(room)
        let own = (row.wears == nil ? 0 : 26.0 + 8 + 38 + 8) + ChartLook.height(row) + (row.slides == nil ? 0 : ElementInspector.slidesHeight)
        let head: Double = Double(contents(0, 0).y) + (alone ? 0.0 : Double(i) * 34)
        let top: Double = head + 15 + 8 + own
        let named = settings.count < 2 ? 0 : Double((settings.count + across - 1) / across) * 24 - 2 + 8
        let below = room == .whole && (row.hasWall || row.slides != nil || row.chart != nil) ? 26.0 + 8 : 0
        let fader = top + named + 8, places = fader + 8 + 8 + below + 16
        return OpenRow(settings: settings, across: across, top: top, fader: fader, places: places, plan: places + 16 + 8 + 13, width: 21...(layout.side - 19))
    }

    /// What was last asked to be in a scene, the lowest first.
    private var contents: (scene: String, elements: [String])? {
        guard case .sceneSet(let scene, nil, let elements?)? = model.fixtureSent.last else { return nil }
        return (scene, elements.map { e in
            switch e {
            case .has(let id): id
            case .holds(let id, let children): "\(id) of \(children.joined(separator: " and "))"
            case .group(let children): "group of \(children.joined(separator: " and "))"
            case .source(let kind, let id, _): "\(kind.rawValue) \(id)"
            case .slideshow(let pictures, _): "slideshow of \(pictures.map(Self.said).joined(separator: " and "))"
            case .slides(let id, let change): "\(id) with \(change.pictures?.map(Self.said).joined(separator: " and ") ?? "its pictures")"
            case .file(let file, let name, let box): "\(name) as \(file.prefix { $0 != "-" })\(box == nil ? "" : " in a corner")"
            case .quiet: "a quiet one"
            case .behind(.source(_, let id, _), let video): "\(id) behind\(video ? ", round and round" : "")"
            case .behind: "something behind"
            case .framed(.source(_, let id, _), _): "\(id) in a frame"
            case .framed: "something in a frame"
            case .card: "words"
            }
        })
    }

    private static func said(_ p: ShellCommand.Picture) -> String {
        switch p {
        case .has(let id): id
        case .file(let file, _): String(file.prefix { $0 != "-" })
        }
    }

    /// The Scene list with a slideshow of three over the guest, the second of
    /// them in the Preview.
    private func slideshow() -> (Int) -> CGPoint {
        model.show?.set(scene: "SCN_GUEST", name: nil, elements: [.has("guest"), .slideshow([.has("one"), .has("two"), .has("three")], box: nil)])
        model.show?.slides = [.init(on: "preview", sceneId: "SCN_GUEST", elementId: "slideshow", assetId: "two")]
        turn(0.3)
        return { self.contents(130, Double($0) * (ElementInspector.rowHeight + ElementInspector.gap)) }
    }

    /// Row 62: on its row it goes on and back; open, a press shows a picture
    /// and a drag puts it elsewhere.
    func testASlideshowGoesOnByItsRowAndItsPicturesAreInTheHand() throws {
        let row = slideshow()
        click(CGPoint(x: layout.side - 49, y: row(0).y))
        XCTAssertEqual(model.fixtureSent.last, .slidesStep(elementId: "slideshow", scope: "SCN_GUEST", .by(1)))
        click(CGPoint(x: layout.side - 109, y: row(0).y))
        XCTAssertEqual(model.fixtureSent.last, .slidesStep(elementId: "slideshow", scope: "SCN_GUEST", .by(-1)))
        XCTAssertEqual(model.fixtureSent.count, 2, "and its row stays shut")

        click(row(0))
        picture("slides-open")
        let at = { (i: Int) in CGPoint(x: 43 + Double(i) * Slideshow.pictureWidth, y: row(0).y + 36) }
        let under = { (i: Int) in CGRect(x: at(i).x - 15, y: at(i).y + 10, width: 30, height: 2) }
        XCTAssertGreaterThan(light(in: under(1)).g, 0.8, "the one that is up has a light under it")
        XCTAssertLessThan(light(in: under(0)).g, 0.5)
        click(at(2))
        XCTAssertEqual(model.fixtureSent.last, .slidesStep(elementId: "slideshow", scope: "SCN_GUEST", .picture("three")))

        // The first behind the last; the place it would go to is lit first.
        let end = CGPoint(x: at(2).x + 20, y: at(2).y)
        drag(from: at(0), to: end, letGo: false)
        picture("slides-held")
        XCTAssertGreaterThan(light(in: CGRect(x: at(2).x + 21, y: at(2).y - 6, width: 4, height: 8)).g, 0.9)
        XCTAssertEqual(model.fixtureSent.count, 3)
        mouse(.leftMouseUp, end)
        turn()
        XCTAssertEqual(contents?.elements, ["guest", "slideshow with two and three and one"])

        try choose("Take Out of the Slideshow", at: at(0))
        XCTAssertEqual(contents?.elements, ["guest", "slideshow with three and one"])
    }

    /// Row 62: pictures let go on a slideshow go into it; several of them let
    /// go where one thing is wanted are a new one.
    func testPicturesLetGoTogetherAreASlideshow() throws {
        let files = try someFiles()
        let other = files.picture.deletingLastPathComponent().appendingPathComponent("Flood.png")
        try FileManager.default.copyItem(at: files.picture, to: other)
        let row = slideshow()
        let (video, _) = carry([files.clip], to: row(0))
        picture("slides-no-video")
        letGo(video, goesIn: false)
        XCTAssertEqual(model.fixtureSent, [], "a video is no picture")
        let (one, does) = carry([files.picture], to: row(0))
        XCTAssertEqual(does, .copy)
        picture("slides-over")
        letGo(one)
        XCTAssertEqual(contents?.elements, ["guest", "slideshow with one and two and three and map"])

        let (two, _) = carry([files.picture, other], to: CGPoint(x: row(0).x, y: row(5).y))
        picture("slides-list")
        letGo(two)
        XCTAssertEqual(contents?.elements, ["guest", "slideshow", "slideshow of map and flood"])

        let before = model.fixtureSent.count
        let (next, _) = carry([files.picture, other], to: middle(layout.previewFrame))
        picture("slides-preview")
        letGo(next)
        guard case .rundownAdd(.made(let name, let elements), _, _)? = model.fixtureSent.dropFirst(before).first else { return XCTFail("\(model.fixtureSent)") }
        XCTAssertEqual(name, "Slideshow")
        XCTAssertEqual(elements.count, 1)
        XCTAssertEqual(model.fixtureSent.count, before + 2, "in the show, and in the Preview")
    }

    func testARowOfTheSceneListGoesWhereTheHandPutsIt() throws {
        let row = sceneList()
        picture("scene-list")
        let ids = try XCTUnwrap(model.show?.scenes?.first { $0.id == "SCN_GUEST" }?.elements).map(\.id)
        XCTAssertGreaterThan(ids.count, 1)
        // The first under the second; first the light between, then the change.
        let under = CGPoint(x: 130, y: row(1).y + 10)
        let seam = CGRect(x: 260, y: row(1).y + 13, width: 40, height: 8)
        XCTAssertLessThan(light(in: seam).g, 0.6)
        drag(from: row(0), to: under, letGo: false)
        picture("row-held")
        XCTAssertGreaterThan(light(in: seam).g, 0.9, "the place it would go to is lit")
        XCTAssertEqual(model.fixtureSent, [])
        mouse(.leftMouseUp, under)
        turn()
        var now = ids
        now.swapAt(0, 1)
        XCTAssertEqual(contents?.scene, "SCN_GUEST")
        XCTAssertEqual(contents?.elements, now.reversed())
        XCTAssertEqual(model.show?.scenes?.first { $0.id == "SCN_GUEST" }?.elements?.map(\.id), now)

        let sent = model.fixtureSent.count
        drag(from: row(0), to: under, letGo: false)
        key("\u{1b}")
        mouse(.leftMouseUp, under)
        turn()
        XCTAssertEqual(model.fixtureSent.count, sent, "Escape puts it back")
        drag(from: row(0), to: middle(layout.viewFrame))
        XCTAssertEqual(model.fixtureSent.count, sent, "and let go elsewhere it stays")
    }

    func testAFileDroppedOnTheSceneListIsInThatScene() throws {
        let files = try someFiles()
        let row = sceneList()
        let (drag, does) = carry([files.picture], to: row(0))
        XCTAssertEqual(does, .copy)
        picture("file-scene")
        letGo(drag)
        XCTAssertEqual(contents?.scene, "SCN_GUEST")
        XCTAssertEqual(contents?.elements.last, "Map as map in a corner", "on top, where what is there stays in sight")
        XCTAssertEqual(sent, ["scene.set"], "and no scene of its own")
    }

    /// The menu of a right-click at `p`, and what is chosen from it, or from
    /// its menu `inner`.
    private func choose(_ title: String, from inner: String? = nil, at p: CGPoint) throws {
        let event = NSEvent.mouseEvent(
            with: .rightMouseDown, location: NSPoint(x: p.x, y: size.height - p.y), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!
        let root = window.contentView!
        var menu = try XCTUnwrap((root.hitTest(root.convert(event.locationInWindow, from: nil)) ?? root).menu(for: event))
        menu.update()
        if let inner {
            menu = try XCTUnwrap(menu.item(withTitle: inner)?.submenu, "\(menu.items.map(\.title))")
            menu.delegate?.menuNeedsUpdate?(menu)
            menu.update()
        }
        let i = menu.indexOfItem(withTitle: title)
        XCTAssertGreaterThanOrEqual(i, 0, "\(menu.items.map(\.title))")
        guard i >= 0 else { return }
        // Up for a moment and then closed, as under a hand: a field gets no
        // keys while SwiftUI thinks that a menu is up.
        menu.delegate?.menuWillOpen?(menu)
        turn(0.1)
        menu.delegate?.menuDidClose?(menu)
        menu.performActionForItem(at: i)
        turn(0.3)
    }

    /// The middle of a TO AIR key, by its place.
    private func toAir(_ i: Int) -> CGPoint {
        let l = layout, preview = l.previewFrame
        // The keys and what the space bar does, one under the other, share the height.
        let columns = l.bar.columns, rows = BarPlan.rows(TransitionSwitches.of(model.show).count, columns: columns)
        let room = l.barHeight - BarPlan.title - BarPlan.split - (columns == 1 ? 2 : 1) * BarPlan.stop
        let key = min(BarPlan.mostKey, room / Double(rows + 1)), wide = (l.bar.width - 34) / Double(columns)
        return CGPoint(x: preview.maxX + OperateLayout.air + 5 + (Double(i % columns) + 0.5) * wide, y: preview.minY + BarPlan.title + (Double(i / columns) + 0.5) * key)
    }

    /// Row 61: how a key goes is set by a right-click, and nothing airs by it.
    func testHowATransitionGoesIsSetOnItsKey() throws {
        let wipe = try XCTUnwrap(TransitionSwitches.of(model.show).firstIndex { $0.kind == .wipe })
        picture("keys")
        try choose("Circle", at: toAir(wipe))
        try choose("From the Top", from: "Which Way", at: toAir(wipe))
        try choose("Soft", from: "Its Edge", at: toAir(wipe))
        try choose("Leaf", from: "A Picture", at: toAir(wipe))
        try choose("1.0 s", from: "How Long", at: toAir(wipe - 1))
        try choose("To White", at: toAir(wipe + 3))
        XCTAssertEqual(model.fixtureSent, [
            .transitionSet(kind: .wipe, [.shape(.circle), .direction(.right)]), .transitionSet(kind: .wipe, [.direction(.down)]),
            .transitionSet(kind: .wipe, [.softness(0.1)]), .transitionSet(kind: .wipe, [.picture("leaf"), .direction(.right)]),
            .transitionSet(kind: .mix, [.durationFrames(30)]), .transitionSet(kind: .dip, [.color("#ffffff")]),
        ])
        model.show?.switches?[1] = .init(kind: "wipe", durationFrames: 20, direction: "down", shape: "doors", softness: 0.1, changed: true)
        picture("keys-set")
    }

    /// Row 79: what the space bar goes with is a field under the keys. It has
    /// the other ways, and how long, none of which goes on the air by it.
    func testWhatTheSpaceBarDoesIsAFieldThatIsPressed() throws {
        let l = layout, columns = l.bar.columns, rows = BarPlan.rows(TransitionSwitches.of(model.show).count, columns: columns)
        let last = toAir((rows - 1) * columns), first = toAir(0)
        let high = rows > 1 ? (last.y - first.y) / Double(rows - 1) : BarPlan.mostKey
        let field = CGPoint(x: last.x, y: last.y + high / 2 + BarPlan.note / 2 - 1)
        let words = opens(field)
        XCTAssertTrue(words.contains("How Long") && words.contains("CUT"), "\(words)")
        XCTAssertEqual(model.fixtureSent, [])
        try choose("1.0 s", from: "How Long", at: field)
        XCTAssertEqual(model.fixtureSent, [.transitionSet(kind: .mix, [.durationFrames(30)])], "of the one that it goes with")
        // The next scene has a way of its own; without it, it is the one chosen here.
        try choose("CUT", at: field)
        XCTAssertEqual(model.fixtureSent.count, 1, "nothing airs by it")
        model.status.previewItem = "A2"
        model.telemetry.previewItem = "A2"
        turn(0.3)
        picture("space")
        key(" ")
        XCTAssertEqual(model.fixtureSent.last, .take(transition: .cut, durationFrames: nil))
    }

    /// Row 79: how the operator sounds is a key beside the microphone, with
    /// all three settings in sight behind it.
    func testHowYouSoundHasAKeyBesideTheMicrophone() throws {
        let voice = CGPoint(x: layout.side - 34, y: try input("mic").y + 36)
        XCTAssertEqual(opens(voice), [], "keys and no menu")
        XCTAssertFalse(opens(CGPoint(x: 200, y: voice.y)).contains { $0.hasPrefix("Tone") }, "the field has the microphones alone")
        XCTAssertEqual(model.fixtureSent, [])
    }

    /// Row 79: a guest is invited by one press: the show listens for them and
    /// the invite is made. Until they are here the row says for whom it waits,
    /// and one who was here keeps the keys that a hand may be on.
    func testAGuestIsInvitedByOnePress() throws {
        model.show?.guestIds = ["g1", "g4"]
        turn(0.3)
        picture("invite")
        // Its key stands before the arrow that has the other way.
        click(CGPoint(x: layout.side - 87, y: try input("guest:g4").y))
        turn(0.3)
        XCTAssertEqual(model.fixtureSent, [.guestConnect(guestId: "g4", whipUrl: GuestJoin.whipURL(guestId: "g4", port: GuestJoin.port())), .guestLink(guestId: "g4")])
        model.status.guests = [try JSONDecoder().decode(StatusSnapshot.Guest.self, from: Data(#"{"guestId":"g4","muted":false}"#.utf8))]
        turn(0.3)
        picture("invited")
        let row = try input("guest:g4")
        click(CGPoint(x: layout.side - 65, y: row.y))
        XCTAssertEqual(model.fixtureSent.last, .guestDisconnect(guestId: "g4"), "it need not be waited for")
    }

    /// Row 92: LET IN stands where MUTE is once they are in the show, and a
    /// second click on it does not mute whom the first let in.
    func testAGuestIsLetInByOnePressAndMutedOnlyByAnother() throws {
        func ana(_ letIn: Bool) throws {
            model.status.guests = [try JSONDecoder().decode(StatusSnapshot.Guest.self, from: Data(#"{"guestId":"g1","displayName":"Ana","muted":false,"letIn":\#(letIn)}"#.utf8))]
        }
        model.status.viewSources = []
        try ana(false)
        turn(0.3)
        picture("backstage")
        let key = CGPoint(x: layout.side - 62, y: try input("guest:g1").y)
        click(key)
        XCTAssertEqual(model.fixtureSent, [.guestBackstage(guestId: "g1", backstage: false)])
        try ana(true)
        turn(0.05)
        picture("let-in")
        click(key)
        XCTAssertEqual(model.fixtureSent.count, 1, "the hand's second click is not for the key that comes next")
        turn(0.8)
        picture("in-the-show")
        click(key)
        XCTAssertEqual(model.fixtureSent.last, .guestMute(guestId: "g1", muted: true))
    }

    /// Row 93: a card on the guest's own screen in two presses, the row says
    /// that it is there, and it comes off again.
    func testACardIsHeldUpToAGuest() throws {
        let name = CGPoint(x: 60, y: try input("guest:g1").y - 6), menu = "Words for Ana\u{2019}s Screen"
        try choose("Please wrap up", from: menu, at: name)
        XCTAssertEqual(model.fixtureSent, [.guestMessage(guestId: "g1", text: "Please wrap up")])
        model.status.guests = [try JSONDecoder().decode(StatusSnapshot.Guest.self, from: Data(#"{"guestId":"g1","displayName":"Ana","muted":false,"letIn":true,"message":"Please wrap up"}"#.utf8))]
        turn(0.3)
        picture("words")
        let away = ShellCommand.guestMessage(guestId: "g1", text: "")
        try choose("Take It Off Their Screen", from: menu, at: name)
        XCTAssertEqual(model.fixtureSent.dropFirst(), [away])
        // Opened, the row has what stands there under the level, with a cross.
        click(CGPoint(x: layout.side - 20, y: name.y + 6))
        turn(0.4)
        picture("words-open")
        click(CGPoint(x: layout.side - 23, y: name.y + 68))
        XCTAssertEqual(model.fixtureSent.dropFirst(2), [away])
    }

    /// Row 88: a page's background goes by a press on its row, and comes back.
    func testAPagesBackgroundIsTakenAwayByOnePress() throws {
        click(CGPoint(x: layout.side - 20, y: try input("browser:web").y))
        turn(0.4)
        picture("page-keys")
        let y = try input("browser:web").y
        click(CGPoint(x: layout.side - 100, y: y))
        XCTAssertEqual(model.fixtureSent, [.browserControl(browserId: "web", action: .seeThrough)])
        picture("page-clear")
    }

    /// Row 79: a fader that is not where it usually stands goes back by a press
    /// on what it says.
    func testAFaderGoesBackToNothingAddedByAPressOnItsNumber() throws {
        let number = CGPoint(x: layout.side - 44, y: try input("mic").y + 68)
        click(number)
        XCTAssertEqual(model.fixtureSent, [], "it is there")
        model.status.audioBuses?["mic"] = try JSONDecoder().decode(StatusSnapshot.Bus.self, from: Data(#"{"muted":false,"gainDb":-8}"#.utf8))
        turn(0.3)
        picture("fader-away")
        click(number)
        XCTAssertEqual(model.fixtureSent.last, .level("mic", gainDb: 0))
    }

    /// Row 79: a tile under the hand has its menu in sight; the press on the
    /// dots opens it, and is not a press on the tile.
    func testATileUnderTheHandHasItsMenuInItsCorner() throws {
        let t = tile("A2"), items = model.show!.rundown!.items
        let f = SceneGrid.frame(items.firstIndex { $0.id == "A2" }!, count: items.count, in: layout.tilesFrame)
        let dots = CGPoint(x: f.maxX - 17, y: f.minY + 13)
        mouse(.mouseMoved, t)
        hover(t)
        picture("dots")
        let words = opens(dots)
        XCTAssertTrue(words.contains("Put on Air") && words.contains("Rename…"), "\(words)")
        XCTAssertEqual(model.fixtureSent, [])
    }

    /// Row 61: the drawing on a key says how it goes: no two ways look alike.
    func testEachWayOfGoingHasItsOwnDrawing() throws {
        typealias Setting = ShellCommand.TransitionSetting
        let four = Setting.Side.allCases.map(\.rawValue), two = ["right", "left"]
        let ways = Setting.Shape.allCases.flatMap { shape in ([.circle, .clock].contains(shape) ? two : four).map { ShowStateView.TransitionKey(kind: "wipe", direction: $0, shape: shape.rawValue) } }
            + two.map { .init(kind: "wipe", direction: $0, matteAssetId: "leaf") }
            + ["slide", "swipe"].flatMap { kind in four.map { .init(kind: kind, direction: $0) } }
        let drawn = { (way: ShowStateView.TransitionKey) in
            TransitionGlyph(kind: ShellCommand.Transition(rawValue: way.kind)!, way: way).frame(width: 17, height: 11).foregroundStyle(.white)
        }
        var seen: [Data: ShowStateView.TransitionKey] = [:]
        for way in ways {
            let r = ImageRenderer(content: drawn(way))
            r.scale = 2
            let bits = try XCTUnwrap(r.cgImage?.dataProvider?.data as Data?)
            XCTAssertNil(seen[bits], "\(way) looks like \(String(describing: seen[bits]))")
            seen[bits] = way
        }
        guard let dir = ProcessInfo.processInfo.environment["NBE_HANDS_PICTURES"] else { return }
        let sheet = ImageRenderer(content: LazyVGrid(columns: Array(repeating: GridItem(.fixed(30)), count: 8), spacing: 12) {
            ForEach(Array(ways.enumerated()), id: \.offset) { _, way in drawn(way) }
        }.padding(12).frame(width: 320).background(.black))
        sheet.scale = 3
        let image = try XCTUnwrap(sheet.cgImage)
        try NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: dir).appendingPathComponent("hands-glyphs.png"))
    }

    func testASceneIsNamedOnItsTile() throws {
        try choose("Rename…", at: tile("C1"))
        picture("rename")
        XCTAssertTrue(window.firstResponder is NSText, "ready to type")
        type("Coast\r")
        turn(0.3)
        let scene = try XCTUnwrap(model.show?.rundown?.items.first { $0.id == "C1" }?.sceneRef)
        XCTAssertEqual(model.fixtureSent, [.sceneSet(sceneId: scene, name: "Coast")])
        picture("renamed")
    }

    func testAnElementIsTakenOutByARightClick() throws {
        let row = sceneList()
        let ids = try XCTUnwrap(model.show?.scenes?.first { $0.id == "SCN_GUEST" }?.elements).map(\.id)
        try choose("Take Out of the Scene", at: row(0))
        XCTAssertEqual(contents?.elements, ids.dropFirst().reversed())
    }

    /// Row 65: how a picture comes and goes is set by a right-click on its
    /// row, for the scenes that the open row says.
    func testHowAPictureComesAndGoesIsSetOnItsRow() throws {
        let row = sceneList()
        try choose("Slide", from: "Comes and Goes", at: row(0))
        try choose("0.5 s", from: "Comes and Goes", at: row(1))
        XCTAssertEqual(model.fixtureSent, [
            .elementSet(elementId: "camera-main", scope: "SCN_GUEST", entrance: .init(kind: .slide)),
            .elementSet(elementId: "guest", scope: "SCN_GUEST", entrance: .init(durationFrames: 15)),
        ])
    }

    /// Row 66, and 79: open, every setting is a key with its name; a press puts
    /// the fader on it, and the hand draws it. One that is not as it came says
    /// how much, and goes back by a press on that.
    func testHowAPictureLooksIsDrawnOnItsRow() throws {
        let row = sceneList()
        click(row(0))
        turn(0.4)
        let camera = try open("camera-main"), y = camera.fader
        XCTAssertEqual(camera.settings.prefix(8).map(\.word), ["Solid", "Light", "Contrast", "Color", "Warmth", "Sharp", "Blur", "Corners"])
        click(try camera.key("Blur"))
        turn(0.3)
        picture("blur")
        drag(from: CGPoint(x: 87, y: y), to: CGPoint(x: 147, y: y))
        guard case .elementSet("camera-main", "SCN_GUEST", nil, nil, nil, nil, nil, let blur?, nil, nil, nil, nil, nil, nil) = try XCTUnwrap(model.fixtureSent.last) else {
            return XCTFail("\(model.fixtureSent)")
        }
        XCTAssertEqual(Array(blur.keys), [.blur])
        XCTAssertGreaterThan(try XCTUnwrap(blur[.blur]), 0.15)
        click(CGPoint(x: layout.side - 40, y: y))
        guard case .elementSet(_, _, _, _, _, _, _, let none?, _, _, _, _, _, _)? = model.fixtureSent.last else { return XCTFail("\(model.fixtureSent)") }
        XCTAssertEqual(none, [.blur: 0], "a press on how much puts it back")
        // One that goes both ways stands in the middle until it is moved.
        try choose("Warmth", from: "Colors and Edges", at: row(0))
        turn(0.3)
        picture("warmth")
        let before = model.fixtureSent.count
        drag(from: CGPoint(x: 160, y: y), to: CGPoint(x: 110, y: y))
        guard model.fixtureSent.count > before, case .elementSet(_, _, _, _, _, _, _, let warmth?, _, _, _, _, _, _) = model.fixtureSent.last else {
            return XCTFail("\(model.fixtureSent)")
        }
        XCTAssertLessThan(try XCTUnwrap(warmth[.warmth]), -0.2)
        // The same press as opened it has all of them there again.
        click(row(0))
        turn(0.3)
        click(row(1))
        turn(0.4)
        picture("guest-open")
        click(CGPoint(x: 80, y: try open("guest").places))
        XCTAssertEqual(model.fixtureSent.last?.payload["elementId"], "guest", "\(model.fixtureSent.suffix(1))")
    }

    /// Row 67: a video's speaker is on its row, and how loud it is is one of
    /// the things its fader can be on.
    func testAVideoIsHeardOrNotByTheSpeakerOnItsRow() throws {
        let row = sceneList()
        model.show?.set(scene: "SCN_GUEST", name: nil, elements: [.has("guest"), .source(.media, "open_titles", box: nil)])
        turn(0.3)
        picture("speaker")
        let last = { (m: ShellModel) -> (String, String?, SoundChange)? in
            guard case .elementSet(let id, let scope, nil, nil, nil, nil, nil, nil, let sound?, nil, nil, nil, nil, nil)? = m.fixtureSent.last else { return nil }
            return (id, scope, sound)
        }
        // The list is 250 to 480 wide: the speaker stands before the arrow.
        let end = layout.side
        let speaker = CGPoint(x: end - 48, y: row(0).y)
        click(speaker)
        XCTAssertEqual(last(model)?.0, "asset-open_titles")
        XCTAssertEqual(last(model)?.1, "SCN_GUEST")
        XCTAssertEqual(last(model)?.2, .init(muted: true))
        try choose("How Loud", from: "Sound, Colors and Edges", at: row(0))
        turn(0.3)
        picture("loud")
        let y = try open("asset-open_titles").fader
        drag(from: CGPoint(x: end - 120, y: y), to: CGPoint(x: end - 190, y: y))
        XCTAssertLessThan(try XCTUnwrap(last(model)?.2.gainDb), -1, "\(model.fixtureSent)")
    }

    /// Row 69: a picture is put in a frame on its row, and taken out of it by
    /// the same key.
    func testAPictureIsPutInAFrame() throws {
        let row = sceneList()
        try choose("Put in a Frame", at: row(1))
        XCTAssertEqual(model.fixtureSent, [.elementSet(elementId: "guest", scope: "SCN_GUEST", frame: .init(look: FrameLook.first))])
        click(row(1))
        turn(0.3)
        picture("frame-off")
        // The first of the places' keys, at the foot of the open row.
        click(CGPoint(x: 38, y: try open("guest").places))
        XCTAssertEqual(model.fixtureSent.count, 2)
        XCTAssertEqual(model.fixtureSent.last, model.fixtureSent.first)
    }

    /// A click into a line to type in. The line itself waits for the button to
    /// come up, so that is on its way before the press.
    private func clickInto(_ p: CGPoint) {
        let up = NSEvent.mouseEvent(
            with: .leftMouseUp, location: NSPoint(x: p.x, y: size.height - p.y), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 0)!
        NSApp.postEvent(up, atStart: false)
        mouse(.leftMouseDown, p)
        turn(0.2)
        XCTAssertTrue(window.firstResponder is NSText, "ready to type")
    }

    /// Row 71: whose lines the ticker says is a press, a line of one's own is
    /// typed, and each line has a key that takes it out.
    func testTheTickerIsTypedChosenAndPressed() throws {
        UserDefaults.standard.set("overlays", forKey: "operate.library")
        addTeardownBlock { UserDefaults.standard.removeObject(forKey: "operate.library") }
        turn(0.4)
        picture("ticker")
        click(library(119, 61))
        XCTAssertEqual(model.fixtureSent, [.tickerSource(.rss)])
        let end = layout.side - 24, field = library(100, 94), (keys, first) = (library(end, 128).x, library(end, 128).y)
        clickInto(field)
        type("Ships are in")
        picture("ticker-typed")
        XCTAssertEqual(model.fixtureSent.count, 1, "not while it is typed")
        type("\r")
        XCTAssertEqual(model.fixtureSent.last, .tickerOverride(items: [.init("Ships are in")], mode: .append))
        // The field is empty again, and what is typed next can go alone, in red.
        clickInto(field)
        type("Shut")
        click(library(end - 4, 94))
        XCTAssertEqual(model.fixtureSent.last, .tickerOverride(items: [.init("Shut", breaking: true)], mode: .prepend))
        // The headlines, each with its key; and one that was left out, back again.
        click(CGPoint(x: keys, y: first + 27))
        XCTAssertEqual(model.fixtureSent.last, .tickerSkip(id: "post:1", skipped: true))
        click(CGPoint(x: keys, y: first + 3 * 27))
        XCTAssertEqual(model.fixtureSent.last, .tickerSkip(id: "post:2", skipped: false))
        // One's own is taken out, and is in the field to be changed.
        click(CGPoint(x: keys, y: first))
        XCTAssertEqual(model.fixtureSent.last, .tickerOverride(items: []))
        clickInto(field)
        type("\r")
        XCTAssertEqual(model.fixtureSent.last, .tickerOverride(items: [.init("Tonight at nine: the harbour, one year on")], mode: .append))

        // How it goes: it stands, it is faster, one at a time.
        click(library(end - 4, 61))
        XCTAssertEqual(model.fixtureSent.last, .tickerSet(.paused(true)))
        drag(from: foot(123, 54), to: foot(200, 54))
        guard case .tickerSet(.speed(let speed?))? = model.fixtureSent.last else { return XCTFail("\(model.fixtureSent.suffix(1))") }
        XCTAssertGreaterThan(speed, 7)
        click(foot(end - 4, 54))
        XCTAssertEqual(model.fixtureSent.last, .tickerSet(.way(.flip)))
    }

    /// Routines (v0.4.46 row 72): a press runs one and stops it, the pencil
    /// opens it, a step is taken out, timed and added; and the row at the foot
    /// is there whatever the library shows.
    func testARoutineIsRunStoppedOpenedAndChanged() throws {
        UserDefaults.standard.set("routines", forKey: "operate.library")
        addTeardownBlock { UserDefaults.standard.removeObject(forKey: "operate.library") }
        turn(0.4)
        picture("routines")
        click(routineKeys[0])
        XCTAssertEqual(model.fixtureSent, [.routineRun(id: "1")])
        model.show?.routines?.list[0].now = .init(step: 1)
        turn(0.3)
        picture("routines-run")
        click(routineKeys[0])
        XCTAssertEqual(model.fixtureSent.last, .routineStop(id: "1"))
        click(self.footEnd)
        XCTAssertEqual(model.fixtureSent.last, .routineStop(id: "1"), "STOP at the foot")
        XCTAssertEqual(model.fixtureSent.count, 3)
        model.show?.routines?.list[0].now = nil
        turn(0.3)
        click(self.itself)
        XCTAssertEqual(model.fixtureSent.last, .automationHold(true))
        model.show?.routines?.held = true
        turn(0.3)
        picture("routines-held")
        click(self.itself)
        XCTAssertEqual(model.fixtureSent.last, .automationHold(false))
        model.show?.routines?.held = false

        // Opened: named, a step out, a step's time, and one more.
        let steps = try XCTUnwrap(model.show?.routines?.list.first).steps
        click(self.pencil)
        turn(0.3)
        picture("routine-open")
        clickInto(self.routineName)
        type(" now\r")
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "1", name: "Go to the break now"))
        click(self.stepOut(1))
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "1", steps: [steps[0], steps[2], steps[3]]))
        try choose("After 2 s", from: "It Goes", at: self.step(0))
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "1", steps: [.init(.previewSet(itemRef: "A1"), afterMs: 2000)] + steps[1...]))
        try choose("Later", at: self.step(0))
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "1", steps: [steps[1], steps[0], steps[2], steps[3]]))
        try choose("Every sound stops", from: "Sound", at: self.addStep)
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "1", steps: steps + [.init(.soundboardStopAll)]))
        click(self.watchStep)
        XCTAssertEqual(model.fixtureSent.last, .routineWatch(on: true, id: "1"))

        click(self.remove)
        XCTAssertEqual(model.fixtureSent.last, .routineRemove(id: "1"))

        // It is watched: the row says so under every side of the library.
        model.show?.routines?.watching = .init(routineId: "1", steps: [.init(.soundboardPlay(assetId: "bed_news"))])
        UserDefaults.standard.set("sounds", forKey: "operate.library")
        turn(0.4)
        picture("routine-watched")
        click(self.footEnd)
        XCTAssertEqual(model.fixtureSent.last, .routineWatch(on: false))
    }

    private var routineKeys: [CGPoint] { [library(90, 68)] }
    private var pencil: CGPoint { library(182, 68) }
    private var footEnd: CGPoint { foot(layout.side - 40, 20) }
    private var itself: CGPoint { foot(67, 20) }
    private var routineName: CGPoint { library(200, 27) }
    private var addStep: CGPoint { foot(41, 54) }
    private var watchStep: CGPoint { foot(118, 54) }
    private var remove: CGPoint { foot(layout.side - 32, 54) }
    private func step(_ i: Int) -> CGPoint { library(150, 61 + 27 * Double(i)) }
    private func stepOut(_ i: Int) -> CGPoint { library(layout.side - 24, 61 + 27 * Double(i)) }

    /// WHEN: by hand, at a time, so long after the start, with a scene, when a
    /// guest joins; and not now.
    func testWhenARoutineBeginsIsPressedOrTyped() {
        let board = window.contentView
        defer { window.contentView = board }
        window.contentView = NSHostingView(rootView: WhenFields(model: model, routineId: "3", inputs: []).padding(14).frame(width: 340, alignment: .leading)
            .frame(width: size.width, height: size.height, alignment: .topLeading).background(Color.black).environment(\.colorScheme, .dark))
        turn(0.4)
        picture("routine-when")
        let line = { (i: Int) in CGPoint(x: 70, y: 28 + 36 * Double(i)) }
        click(line(0))
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "3", when: .byHand))
        clickInto(CGPoint(x: 190, y: line(1).y))
        window.firstResponder?.tryToPerform(#selector(NSText.selectAll(_:)), with: nil)
        type("9:30 pm\r")
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "3", when: .itself(.init(.clock, at: "21:30"))))
        clickInto(CGPoint(x: 170, y: line(2).y))
        type("1:30\r")
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "3", when: .itself(.init(.started, afterMs: 90_000))))
        click(line(3))
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "3", when: .itself(.init(.onAir, itemRef: "A1"))))
        click(line(4))
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "3", when: .itself(.init(.ended, itemRef: "A1"))))
        click(line(5))
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "3", when: .itself(.init(.guest))))
        let sent = model.fixtureSent.count
        clickInto(CGPoint(x: 190, y: line(1).y))
        window.firstResponder?.tryToPerform(#selector(NSText.selectAll(_:)), with: nil)
        type("soon\r")
        XCTAssertEqual(model.fixtureSent.count, sent, "that is no time")
        picture("routine-when-wrong")
        click(CGPoint(x: 70, y: line(6).y + 10))
        XCTAssertEqual(model.fixtureSent.last, .routineSet(id: "3", when: .itself(.init(.clock, at: "20:00", off: true))))
    }

    /// The feeds are behind the key FEEDS: each on or off, one taken out,
    /// another by its address.
    func testAFeedIsGivenByItsAddressAndIsAKey() {
        let board = window.contentView
        defer { window.contentView = board }
        model.show?.feeds = [.init(id: "post", url: "https://post.example/rss", name: "The Post", readAt: Date().timeIntervalSince1970 * 1000, headlines: 20),
                             .init(id: "city", url: "https://city.example/atom", name: "City Desk", state: "away", why: "it cannot be reached", headlines: 0)]
        window.contentView = NSHostingView(rootView: FeedFields(model: model).padding(14).frame(width: 340, alignment: .leading)
            .frame(width: size.width, height: size.height, alignment: .topLeading).background(Color.black).environment(\.colorScheme, .dark))
        turn(0.4)
        picture("feeds")
        click(CGPoint(x: 38, y: 29))
        XCTAssertEqual(model.fixtureSent, [.tickerFeedSet(url: "https://post.example/rss", on: false)])
        click(CGPoint(x: 300, y: 22))
        XCTAssertEqual(model.fixtureSent.last, .tickerFeedRemove(url: "https://post.example/rss"))
        clickInto(CGPoint(x: 100, y: 124))
        type("news.example/rss\r")
        picture("feeds-typed")
        XCTAssertEqual(model.fixtureSent.last, .tickerFeedSet(url: "news.example/rss"))
    }

    /// A picture over a shoulder, as it is in the show, its row open.
    private func shoulder(live: Bool = false) -> CGPoint {
        let row = sceneList()
        var frame = FrameLook.first
        (frame.heading, frame.text) = ("Harbour reopens", "The first ship is in.")
        let scene = live ? "SCN_TWO_SHOT" : "SCN_GUEST"
        model.show?.set(scene: scene, name: nil, elements: [.has("guest"), .framed(.source(.media, "leaf", box: BoxPreset.topRight.framed), .init(frame))])
        if live { turnThePreviewOff() }
        turn(0.3)
        click(row(0))
        turn(0.4)
        return row(0)
    }

    /// Its words are typed on its row, and are in it with Return or, for what
    /// is next, by leaving the line.
    func testTheWordsOfAFrameAreTypedOnItsRow() throws {
        let row = shoulder()
        picture("frame")
        let heading = CGPoint(x: 90, y: row.y + 15 + 8 + 13), text = CGPoint(x: 90, y: heading.y + 13 + 8 + 19)
        clickInto(heading)
        type(" today")
        picture("frame-typed")
        XCTAssertEqual(model.fixtureSent, [], "not while it is typed")
        type("\r")
        guard case .elementSet("asset-leaf", "SCN_GUEST", nil, nil, nil, nil, nil, nil, nil, nil, let first?, nil, nil, nil) = try XCTUnwrap(model.fixtureSent.last) else { return XCTFail("\(model.fixtureSent)") }
        XCTAssertTrue(first.heading?.contains(" today") == true, "\(first)")
        XCTAssertNil(first.text, "the other line is as it was")
        let before = model.fixtureSent.count
        clickInto(text)
        type("New")
        clickInto(heading)
        XCTAssertEqual(model.fixtureSent.count, before, "from one line to the other it is still being typed")
        window.makeFirstResponder(nil)
        turn(0.2)
        guard case .elementSet(_, _, _, _, _, _, _, _, _, _, let then?, _, _, _)? = model.fixtureSent.last else { return XCTFail("\(model.fixtureSent)") }
        XCTAssertTrue(then.text?.contains("New") == true, "\(then)")
    }

    /// The one fader of its row is for the parts of its frame too, each with
    /// its colour beside it; and one place's key takes it to the full screen.
    func testThePartsOfAFrameAreOnTheFaderAndAPlaceTakesItToTheFullScreen() throws {
        let row = shoulder()
        try choose("Panel Behind It  92%", from: "Colors and Edges", at: row)
        turn(0.3)
        picture("frame-panel")
        // Under the words: the fader, then the places.
        let leaf = try open("asset-leaf"), fader = leaf.fader
        drag(from: CGPoint(x: 290, y: fader), to: CGPoint(x: 200, y: fader))
        guard case .elementSet("asset-leaf", "SCN_GUEST", nil, nil, nil, nil, nil, nil, nil, nil, let panel?, nil, nil, nil)? = model.fixtureSent.last else { return XCTFail("\(model.fixtureSent)") }
        XCTAssertLessThan(try XCTUnwrap(panel.opacity), 0.9)
        XCTAssertEqual(panel, .init(opacity: panel.opacity))
        try choose("Band Under the Headline", from: "Colors and Edges", at: row)
        turn(0.3)
        picture("frame-band")
        click(CGPoint(x: 85, y: leaf.places))
        XCTAssertEqual(model.fixtureSent.last, .elementSet(elementId: "asset-leaf", scope: "SCN_GUEST", box: .full, over: ElementInspector.boxGlide), "\(model.fixtureSent.suffix(1))")
    }

    /// Row 84: on the air a video's row says how much is left of it, and then
    /// has a key that plays it again. What it does at its end is a key too.
    func testAVideoSaysHowMuchIsLeftAndPlaysAgainByOnePress() throws {
        let row = sceneList(), id = "asset-open_titles", scene = "SCN_TWO_SHOT"
        model.show?.set(scene: scene, name: nil, elements: [.has("guest"), .source(.media, "open_titles", box: nil)])
        turnThePreviewOff()
        let now = try XCTUnwrap(model.telemetry.masterClockFrame)
        model.show?.clips = [.init(sceneId: scene, elementId: id, sinceFrame: now - 60, frames: 450)]
        turn(0.3)
        picture("clip-left")
        let again = CGPoint(x: layout.side - 78, y: row(0).y)
        click(row(0))
        turn(0.4)
        picture("clip-open")
        take("Hide the Video", at: CGPoint(x: 240, y: try open(id, in: scene).plan))
        XCTAssertEqual(model.fixtureSent, [.elementSet(elementId: id, scope: scene, atEnd: .hide)])
        click(row(0))
        model.show?.clips = [.init(sceneId: scene, elementId: id, sinceFrame: now - 450, frames: 450)]
        turn(0.4)
        picture("clip-over")
        click(again)
        XCTAssertEqual(model.fixtureSent.last, .elementSet(elementId: id, scope: scene, visible: true))
        XCTAssertEqual(model.fixtureSent.count, 2)
    }

    /// Row 70: a chart's lines are keys on its row, and how it is shown two
    /// keys under them.
    func testAChartsLinesAreKeysOnItsRowAndItIsShownInOneOrInPanels() throws {
        let row = sceneList()
        let lines = [("people", "World population"), ("industry", "Factory and industry output"), ("left", "Non-renewable resources left"), ("pollution", "Long-lasting pollution")]
        model.show?.media?.append(.init(id: "world", kind: "chart", chart: .init(title: "The world", lines: lines.map { .init(id: $0.0, name: $0.1) }, cases: ["As usual", "Double"])))
        model.show?.set(scene: "SCN_GUEST", name: nil, elements: [.has("guest"), .framed(.source(.media, "world", box: BoxPreset.topRight.framed), .init(look: FrameLook.first))])
        turn(0.3)
        click(row(0))
        turn(0.4)
        picture("chart")
        let chart = { (m: ShellModel) -> ChartChange? in
            guard case .elementSet("asset-world", "SCN_GUEST", nil, nil, nil, nil, nil, nil, nil, nil, nil, let chart?, _, _)? = m.fixtureSent.last else { return nil }
            return chart
        }
        let keys = row(0).y + 15 + 8 + 14
        click(CGPoint(x: 40, y: keys))
        XCTAssertEqual(chart(model), .init(lines: .only(["industry", "left", "pollution"])), "\(model.fixtureSent)")
        try choose("Show Only Long-lasting pollution", at: CGPoint(x: 300, y: keys))
        XCTAssertEqual(chart(model), .init(lines: .only(["pollution"])))
        // Under the two lines of its frame's words, before how solid it is.
        let shown = keys + 14 + 8 + 26 + 8 + 38 + 8 + 9
        click(CGPoint(x: 300, y: shown))
        XCTAssertEqual(chart(model), .init(look: .combined))
        click(CGPoint(x: 150, y: shown))
        XCTAssertEqual(chart(model), .init(look: .panels))
        try choose("How Solid", from: "Colors and Edges", at: row(0))
        turn(0.3)
        picture("chart-solid")
        drag(from: CGPoint(x: 290, y: shown), to: CGPoint(x: 200, y: shown))
        guard case .elementSet("asset-world", "SCN_GUEST", nil, let solid?, nil, nil, nil, nil, nil, nil, nil, nil, nil, _)? = model.fixtureSent.last else { return XCTFail("\(model.fixtureSent.suffix(1))") }
        XCTAssertLessThan(solid, 0.9)
    }

    /// On the air a line half typed stays on the board.
    func testWordsHalfTypedAreNotPutOnTheAir() throws {
        let row = shoulder(live: true)
        clickInto(CGPoint(x: 90, y: row.y + 15 + 8 + 13))
        type(" today")
        window.makeFirstResponder(nil)
        turn(0.2)
        picture("frame-waits")
        XCTAssertEqual(model.fixtureSent, [])
    }

    /// Row 60: two things made one by a right-click, the third dragged in
    /// among them, and the group carried off on the monitor.
    func testThingsAreOneGroupAndMoveAsOne() throws {
        let row = sceneList()
        try choose("Ana", from: "Group With", at: row(0))
        XCTAssertEqual(contents?.elements, ["guest", "camera-main", "group of guest and camera-main"])
        let its = { ElementInspector.rows(show: self.model.show, scene: "SCN_GUEST", inputs: []) }
        XCTAssertEqual(its().map(\.id), ["group", "camera-main", "guest"])
        XCTAssertEqual(its().map(\.depth), [0, 1, 1])
        hover(row(0))
        picture("group")

        model.show?.set(scene: "SCN_GUEST", name: nil, elements: [.source(.browser, "page1", box: BoxPreset.bottomLeft.box), .has("guest"), .has("camera-main"), .has("group")])
        turn(0.2)
        let between = CGPoint(x: 130, y: row(2).y - 12)
        drag(from: row(3), to: between, letGo: false)
        picture("into-group")
        mouse(.leftMouseUp, between)
        turn()
        XCTAssertEqual(contents?.elements, ["guest", "browser-page1", "camera-main", "group of guest and browser-page1 and camera-main"])
        try choose("Ungroup", at: row(0))
        XCTAssertEqual(contents?.elements, ["guest", "browser-page1", "camera-main"])
    }

    // MARK: Fast recall (v0.4.46 row 77)

    private func slotAt(_ i: Int) -> CGPoint { middle(layout.slots.slots[i]) }
    private let anasName = GraphicPage(templateId: "tpl_name", values: ["name": "Ana Ruiz", "role": "Reporter, Lisbon"])
    /// Two presses of one key that are both meant are this far apart.
    private func pause() { turn(0.75) }

    func testASlotGoesByItsKeyAndByAClickAndADoublePressIsOne() {
        model.putInSlot(.sound("hit_soft"), 0)
        model.putInSlot(.media("field_report"), 7)
        turn(0.2)
        key("q")
        XCTAssertEqual(model.fixtureSent, [.soundboardPlay(assetId: "hit_soft")])
        key("q", after: 0.4)
        XCTAssertEqual(model.fixtureSent.count, 1, "a fast double press counts once")
        pause()
        click(slotAt(0))
        XCTAssertEqual(model.fixtureSent.count, 2, "a click is a press")
        let before = model.fixtureSent.count
        key("p")
        XCTAssertEqual(model.fixtureSent.last, .previewSet(itemRef: "C1"), "a video waits in the Preview: the scene that is it alone")
        XCTAssertEqual(model.fixtureSent.count, before + 1)
        picture("slots-pressed")
    }

    func testAnEmptySlotSaysWhatToDoAndIsFilledByItsMenu() throws {
        key("w")
        XCTAssertEqual(model.fixtureSent, [])
        XCTAssertGreaterThan(light(in: CGRect(x: layout.previewFrame.minX, y: layout.tilesFrame.minY - 32, width: 200, height: 24)).r, 0.8, "said over the scenes")
        XCTAssertEqual(opens(slotAt(1)).filter { !$0.isEmpty }, ["Find by Name\u{2026}", "Media", "Sounds", "Routines", "Overlays", "Scenes"], "no graphic is kept yet")
        XCTAssertEqual(model.slots[1], nil)
    }

    func testWhatIsCarriedToASlotStaysThereAndTwoChangePlaces() throws {
        let tiles = try mediaTiles()
        drag(from: tiles(0), to: slotAt(2), letGo: false)
        turn(0.1)
        picture("slots-carried")
        mouse(.leftMouseUp, slotAt(2))
        XCTAssertEqual(model.slots[2], .media("storm"))
        pickUp("A2", to: slotAt(3))
        mouse(.leftMouseUp, slotAt(3))
        XCTAssertEqual(model.slots[3], .scene("A2"))
        XCTAssertEqual(model.fixtureSent, [], "nothing goes on the air and no scene moves")
        turn(0.2)
        drag(from: slotAt(2), to: slotAt(3))
        XCTAssertEqual([model.slots[2], model.slots[3]], [.scene("A2"), .media("storm")])
        turn(0.2)
        try choose("Empty Slot E", at: slotAt(2))
        XCTAssertNil(model.slots[2])
        XCTAssertEqual(SlotStore.load(packagePath: model.status.package?.path, from: model.pageDefaults), model.slots, "kept on this Mac")
    }

    func testASoundIsPutInASlotFromItsMenuAndByHand() throws {
        UserDefaults.standard.set("sounds", forKey: "operate.library")
        defer { UserDefaults.standard.removeObject(forKey: "operate.library") }
        turn(0.3)
        try choose("U", from: "Put in Slot", at: library(80, 28))
        XCTAssertEqual(model.slots[4], .sound("hit_soft"))
        drag(from: library(80, 28), to: slotAt(0))
        XCTAssertEqual(model.slots[0], .sound("hit_soft"))
        XCTAssertEqual(model.fixtureSent, [], "carried, not played")
    }

    // MARK: Captions in the stream (v0.4.46 row 83)

    func testCaptionsAreOneKeyBesideTheStreamsOwn() {
        let cc = CGPoint(x: size.width - 83, y: 127), side = CGPoint(x: size.width - 158, y: 127)
        click(cc)
        XCTAssertEqual(model.fixtureSent, [.captionsSet(on: true)])
        click(side)
        XCTAssertEqual(model.fixtureSent.count, 1, "nothing beside it while they are off")
        model.status.captions = .init(on: true, at: "foot")
        turn(0.2)
        picture("captions-on")
        click(side)
        XCTAssertEqual(model.fixtureSent.last, .captionsSet(at: "top"), "clear of a lower third")
        model.status.captions = .init(on: true, at: "top")
        turn(0.2)
        click(side)
        XCTAssertEqual(model.fixtureSent.last, .captionsSet(at: "foot"))
        click(cc)
        XCTAssertEqual(model.fixtureSent.last, .captionsSet(on: false), "the key stays where it is")
        XCTAssertEqual(model.fixtureSent.count, 4)
    }

    /// Row 85: what is said is written down by one press, and the key says
    /// whether it is heard.
    func testWhatISayIsWrittenDownByOneKey() {
        // `body`: of the key, beside its picture and clear of its bright edge.
        let mic = CGPoint(x: size.width - 118, y: 127), body = CGRect(x: mic.x - 11, y: mic.y + 4, width: 3, height: 3)
        click(mic)
        XCTAssertEqual(model.fixtureSent, [.captionsSet(hear: true)])
        model.status.captions = .init(on: true, at: "foot", hear: true, hears: "on")
        turn(0.2)
        picture("captions-hear")
        let gold = light(in: body)
        XCTAssertGreaterThan(gold.r, gold.b + 0.2, "\(gold)")
        model.status.captions = .init(on: true, at: "foot", hear: true, hears: "stopped")
        turn(0.2)
        picture("captions-hear-stopped")
        XCTAssertLessThan(light(in: body).g, gold.g - 0.08, "it needs a look")
        click(mic)
        XCTAssertEqual(model.fixtureSent.last, .captionsSet(hear: false), "the key stays where it is")
    }

    // MARK: By its name (v0.4.46 row 82)

    func testSomethingIsFoundByAFewLettersAndGoesOnAKeyOrIntoThePreview() {
        key("/")
        turn(0.3)
        XCTAssertTrue(window.firstResponder is NSText, "ready to type")
        picture("find")
        type("hit")
        picture("find-hit")
        XCTAssertEqual(model.slots, Array(repeating: nil, count: 8), "nothing before Return")
        type("\r")
        turn(0.2)
        XCTAssertEqual(model.slots[0], .sound("hit_soft"), "on the first key that is empty")
        XCTAssertTrue(window.firstResponder is NSText, "and the next can be typed")
        picture("find-next")
        type("bug\r")
        turn(0.2)
        XCTAssertEqual(model.slots[1], .overlay("bug"))
        XCTAssertEqual(model.fixtureSent, [], "nothing is played and nothing goes on the air")
        // A scene, by its number, waits in the Preview; the search is done.
        type("5\r")
        turn(0.3)
        XCTAssertEqual(model.fixtureSent, [.previewSet(itemRef: "C1")])
        XCTAssertFalse(window.firstResponder is NSText, "the board has its keys again")
        let sent = model.fixtureSent.count
        key("/", after: 1)
        turn(0.3)
        type("open")
        picture("find-open")
        type("\t")
        picture("find-tab")
        XCTAssertTrue(window.firstResponder is NSText, "Tab goes on in the list, and leaves the field alone")
        key("\u{1b}")
        turn(0.3)
        XCTAssertFalse(window.firstResponder is NSText)
        XCTAssertEqual(model.fixtureSent.count, sent, "Escape changes nothing")
        key("s", after: 0.2)
        XCTAssertEqual(model.fixtureSent.count, sent + 1, "Escape, then S: the slate, at once")
    }

    func testASlotsOwnMenuLooksForWhatGoesOnThatKey() throws {
        pickUp("A2", to: slotAt(5))
        mouse(.leftMouseUp, slotAt(5))
        turn()
        XCTAssertEqual(model.slots[5], .scene("A2"))
        try choose("Find by Name\u{2026}", from: "Change To", at: slotAt(5))
        turn(0.3)
        XCTAssertTrue(window.firstResponder is NSText)
        type("leaf")
        picture("find-slot")
        type("\r")
        turn(0.3)
        XCTAssertEqual(model.slots[5], .media("leaf"), "a picture too: it was looked for this key")
        XCTAssertEqual(model.fixtureSent, [])
        XCTAssertFalse(window.firstResponder is NSText, "done")
    }

    func testWithThePreviewOffWhatIsFoundGoesOnAKey() {
        turnThePreviewOff()
        let sent = model.fixtureSent.count
        model.findInShow()
        turn(0.3)
        type("leaf\r")
        turn(0.3)
        XCTAssertEqual(model.slots[0], .media("leaf"))
        XCTAssertEqual(model.fixtureSent.count, sent, "nothing on the air")
    }

    func testGAndCOnTheKeyboard() {
        model.show?.graphics = []
        model.show?.give([.init(templateId: "tpl_name", fields: anasName.values)], to: "B2")
        turn(0.2)
        XCTAssertGreaterThan(light(in: layout.slots.graphic).r, 0.9, "it is up")
        picture("slots-graphic")
        key("g")
        XCTAssertEqual(model.fixtureSent, [.rundownGraphic(itemId: "B2", templateId: "tpl_name", fields: nil)])
        model.show?.give([], to: "B2")
        pause()
        key("g")
        XCTAssertEqual(model.fixtureSent.last, .rundownGraphic(itemId: "B2", templateId: "tpl_name", fields: anasName.values))
        // C: nothing is up by hand once G's own is seen to be gone.
        model.show?.give([.init(templateId: "tpl_name", fields: anasName.values)], to: "B2")
        turn(0.2)
        key("c")
        XCTAssertEqual(model.fixtureSent.last, .rundownGraphic(itemId: "B2", templateId: "tpl_name", fields: nil), "G put it up: C takes it down")
        model.show?.give([], to: "B2")
        let sent = model.fixtureSent.count
        pause()
        key("c")
        XCTAssertEqual(model.fixtureSent.count, sent, "nothing is up by hand")
    }

    func testTheBoardSaysThatTheKeysAreTypingAndLettersThenDoNothing() {
        model.putInSlot(.sound("hit_soft"), 0)
        model.show?.graphics = []
        turn(0.2)
        let g = layout.slots.graphic, line = CGRect(x: g.minX + 30, y: g.midY + 2, width: 120, height: 14)
        XCTAssertLessThan(light(in: line).r, 0.75, "THIS SCENE, faint")
        key("b")
        turn(0.4)
        XCTAssertTrue(window.firstResponder is NSText)
        let lit = light(in: line)
        XCTAssertGreaterThan(lit.r - lit.b, 0.3, "KEYS ARE TYPING, orange")
        picture("slots-typing")
        type("Quake")
        XCTAssertEqual(model.fixtureSent, [])
        // The field goes away under the hand, and the hand types on.
        window.makeFirstResponder(nil)
        turn(0.2)
        key("q", after: 0.1)
        XCTAssertEqual(model.fixtureSent, [], "the rest of the word is no press")
        key("q", after: 2)
        XCTAssertEqual(model.fixtureSent, [.soundboardPlay(assetId: "hit_soft")])
        key("w", after: 0.05)
        XCTAssertEqual(model.fixtureSent.count, 1, "a letter on another's heels is typing")
    }
}
