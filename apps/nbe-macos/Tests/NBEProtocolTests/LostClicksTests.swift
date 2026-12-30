import Foundation
import Network
import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// No press is lost (spec v0.4.46 row 74), over a socket, with a show that
/// takes its time to answer.
@MainActor
final class LostClicksTests: XCTestCase {
    private var show: SlowShow!
    private var model: ShellModel!

    /// A show that answers each command after `delay`, one after the other.
    private func open(delay: TimeInterval = 0.15, refuse: [String: String] = [:]) async throws {
        show = try SlowShow(delay: delay, refuse: refuse)
        let port = try await show.start()
        model = ShellModel()
        model.connect(url: URL(string: "ws://127.0.0.1:\(port)/nbe/v0.3")!, token: "t", role: .admin)
        try await until("connected") { if case .connected = self.model.connection { true } else { false } }
        XCTAssertEqual(model.monitors.view, "B2")
        // Its scenes, which this one does not send.
        model.show = Fixture.show
    }

    override func tearDown() async throws { show?.stop() }

    private func until(_ what: String, _ seconds: TimeInterval = 8, _ so: () -> Bool) async throws {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            if so() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("never \(what): \(show.heard), \(model.lane)")
    }

    private func done() async throws { try await until("done") { self.model.lane.presses.isEmpty } }

    func testTheSceneClickedLastIsNextWhateverIsBeingAnswered() async throws {
        try await open()
        for item in ["A2", "C1", "C2"] {
            model.press([.previewSet(itemRef: item)])
            XCTAssertEqual(model.ahead.preview, item, "at once")
            XCTAssertEqual(model.next, item)
        }
        XCTAssertEqual(model.monitors.view, "B2", "on air is what the show says")
        try await done()
        XCTAssertEqual(show.heard, ["preview.set A2", "preview.set C2"], "the one between was never wanted")
        XCTAssertEqual(model.monitors.preview, "C2")
    }

    func testASwitchPressedAtOnceTakesTheSceneJustClicked() async throws {
        try await open()
        model.press([.previewSet(itemRef: "A2")])
        model.press([.take(transition: .cut, durationFrames: nil)])
        XCTAssertEqual(model.ahead.view, "A2")
        XCTAssertEqual(model.ahead.preview, "B3", "the one after it that is not on air: never nothing (row 75)")
        XCTAssertEqual(model.next, "A2", "still green: it is not on air yet")
        model.press([.previewSet(itemRef: "C1")])
        try await done()
        XCTAssertEqual(show.heard, ["preview.set A2", "view.take", "preview.set C1"])
        XCTAssertEqual(model.monitors.view, "A2")
        XCTAssertEqual(model.monitors.preview, "C1")
    }

    /// The switch was for that scene: another one is in the Preview.
    func testWhatWaitsBehindARefusedPressIsNotDone() async throws {
        try await open(refuse: ["preview.set A2": "item A2 is MISSING"])
        model.press([.previewSet(itemRef: "A2")])
        model.press([.take(transition: .cut, durationFrames: nil)])
        try await done()
        XCTAssertEqual(show.heard, ["preview.set A2"])
        XCTAssertEqual(model.refused?.command, "preview.set")
        XCTAssertEqual(model.refused?.words, "Host camera is MISSING")
        XCTAssertEqual(model.ahead.view, "B2")
        XCTAssertEqual(model.ahead.preview, "B3")
        model.press([.previewSet(itemRef: "C1")])
        try await done()
        XCTAssertEqual(model.monitors.preview, "C1", "the next press is as good as any")
    }

    /// By then the board may show something else.
    func testAPressThatHasWaitedTooLongIsNotDoneAndSaysSo() async throws {
        try await open(delay: PressLane.patience + 0.4)
        model.press([.previewSet(itemRef: "A2")])
        model.press([.take(transition: .cut, durationFrames: nil)])
        try await done()
        XCTAssertEqual(show.heard, ["preview.set A2"])
        XCTAssertEqual(model.refused?.words, "The show did not answer in time: press again")
    }

    func testADoubleClickIsOnePress() async throws {
        try await open(delay: 0)
        model.press([.take(transition: .cut, durationFrames: nil)])
        try await done()
        model.press([.take(transition: .cut, durationFrames: nil)])
        try await done()
        XCTAssertEqual(show.heard, ["view.take"])
        try await Task.sleep(for: .seconds(PressLane.double))
        model.press([.take(transition: .cut, durationFrames: nil)])
        try await until("sent") { self.show.heard.count == 2 }
    }

    /// The next scene is in the Preview by itself after a take (row 75): a
    /// second press in haste must not put that one on the air too, whichever
    /// switch it is; a scene the hand puts there goes at once.
    func testAHastyPressAfterATakeAirsNothingElse() async throws {
        try await open(delay: 0)
        model.press([.takePreset(preset: "wipe")])
        try await done()
        XCTAssertEqual(model.monitors.view, "B3")
        XCTAssertEqual(model.monitors.preview, "C1")
        XCTAssertEqual(model.next, "C1")
        model.press([.take(transition: .mix, durationFrames: 15)])
        try await done()
        XCTAssertEqual(show.heard, ["view.take"], "the wipe is still coming")
        model.press([.previewSet(itemRef: "A2")])
        model.press([.take(transition: .cut, durationFrames: nil)])
        try await done()
        XCTAssertEqual(show.heard, ["view.take", "preview.set A2", "view.take"])
        XCTAssertEqual(model.monitors.view, "A2")
    }

    /// Refused, nothing is coming: the next press counts.
    func testAfterARefusedTakeTheNextPressCounts() async throws {
        try await open(delay: 0, refuse: ["view.take": "the show is not running"])
        model.press([.takePreset(preset: "wipe")])
        try await done()
        model.press([.take(transition: .mix, durationFrames: 15)])
        try await done()
        XCTAssertEqual(show.heard, ["view.take", "view.take"])
    }

    /// What the board shows at once is what the control plane does (`nextUp`).
    func testTheSceneThatFollowsATake() {
        func item(_ id: String, _ state: String = "READY", skipped: Bool = false) -> ShowStateView.Item {
            var i = ShowStateView.Item(id: id, state: state, sceneRef: "SCN_\(id)")
            i.skipped = skipped
            return i
        }
        let items = [item("A", "DONE"), item("B", "LIVE"), item("C"), item("D", skipped: true), item("E", "MISSING"), item("F"), item("G", "DONE")]
        func follows(_ on: String, left: String?, away: Set<String> = []) -> String? { RunningOrder.follows(on, left: left, in: items, away: away) }
        XCTAssertEqual(follows("C", left: "B"), "F", "neither the skipped one nor the missing one")
        XCTAssertEqual(follows("C", left: "B", away: ["F"]), "G", "nor the one whose guest is not there")
        XCTAssertEqual(follows("A", left: "B"), "C", "not the one that just went off")
        XCTAssertEqual(follows("G", left: "F"), "F", "after the last, the one that went off")
        XCTAssertNil(follows("G", left: nil))
        XCTAssertNil(follows("G", left: "E"), "which is missing")
    }

    /// The show was read before the scene was made ready again.
    func testASceneThatIsReadyAlreadyIsNotRefusedForIt() async throws {
        try await open(refuse: ["item.reset A1": "item A1 is READY, nothing to reset"])
        model.press([.itemReset(itemId: "A1"), .previewSet(itemRef: "A1")])
        try await done()
        XCTAssertEqual(show.heard, ["item.reset A1", "preview.set A1"])
        XCTAssertNil(model.refused)
        XCTAssertEqual(model.monitors.preview, "A1")
    }

    func testTheSlateWaitsForNothingAndWhatWaitedIsNotWantedOverIt() async throws {
        try await open(delay: 0.4)
        model.press([.previewSet(itemRef: "A2")])
        model.press([.take(transition: .cut, durationFrames: nil)])
        model.run(.viewFallback())
        XCTAssertEqual(model.ahead.view, "B2")
        try await until("the slate") { self.show.heard.contains("view.fallback") }
        try await done()
        try await Task.sleep(for: .milliseconds(500))
        XCTAssertEqual(show.heard, ["preview.set A2", "view.fallback"])
    }

    /// Two guests muted one after the other: until row 74 the second press was
    /// thrown away while the first was being answered.
    func testTwoPressesOfOneKindAreTwoAndTheSameOneIsOne() async throws {
        try await open()
        let hide = { (id: String) in ShellCommand.overlayHide(overlayId: id) }
        model.run(hide("lt1"))
        model.run(hide("bug"))
        model.run(hide("bug"))
        XCTAssertFalse(model.may(hide("bug")))
        XCTAssertTrue(model.may(hide("ol_ticker")), "another is not greyed by it")
        // Each press of these does more.
        model.run(.soundboardPlay(assetId: "hit_soft"))
        model.run(.soundboardPlay(assetId: "hit_soft"))
        XCTAssertTrue(model.may(.soundboardPlay(assetId: "hit_soft")))
        try await until("answered") { self.model.inFlight.isEmpty }
        XCTAssertEqual(show.heard, ["overlay.hide", "overlay.hide", "soundboard.play", "soundboard.play"])
    }

    /// A tick comes ten times a second, a change at once: the scene was shown
    /// where it had been until the next tick.
    func testTheNewestWordOfTheMonitorsCounts() {
        model = ShellModel()
        model.loadFixture()
        XCTAssertEqual(model.monitors.preview, "B3")
        model.status.previewItem = "C1"
        XCTAssertEqual(model.monitors.preview, "C1")
        // The tick before it, again.
        model.telemetry.masterClockFrame = 1
        XCTAssertEqual(model.monitors.preview, "C1")
        model.telemetry.previewItem = "C2"
        XCTAssertEqual(model.monitors.preview, "C2")
        model.status.previewItem = nil
        XCTAssertNil(model.monitors.preview)
    }

    func testAPressThatSlidesIsAPressStill() {
        let tile = CGRect(x: 100, y: 600, width: 150, height: 78)
        let from = CGPoint(x: 170, y: 640)
        func carries(_ x: Double, _ y: Double, _ seconds: Double, left: Bool = false, _ frame: CGRect? = nil) -> Bool {
            Slip.carries(from: from, to: CGPoint(x: x, y: y), frame: frame ?? tile, seconds: seconds, left: left)
        }
        XCTAssertFalse(carries(240, 640, 2), "along the tile, however long")
        XCTAssertFalse(carries(170, 682, 2), "a hair over its edge")
        XCTAssertTrue(carries(170, 700, 0.6), "off it")
        let small = CGRect(x: 160, y: 630, width: 20, height: 20)
        XCTAssertFalse(carries(196, 640, 0.1, small), "a quick slip off a small thing")
        XCTAssertTrue(carries(196, 640, 0.4, small))
        XCTAssertTrue(carries(300, 640, 0.1, small), "thrown")
        XCTAssertTrue(carries(171, 641, 1, left: true), "carried off and back again: no click")
    }

    func testARefusalSaysTheScenesNames() {
        XCTAssertEqual(Refusal.words("item B2 is LIVE", show: Fixture.show), "Host and guest is LIVE")
        XCTAssertEqual(Refusal.words("A2 is on air already", show: Fixture.show), "Host camera is on air already")
        XCTAssertEqual(Refusal.words("nothing is on the Preview", show: Fixture.show), "Nothing is on the Preview")
        XCTAssertEqual(Refusal.words("no such item: X9", show: nil), "No such item: X9")
    }
}

/// A control plane that takes `delay` for each command, one at a time, and
/// says what changed as the real one does: the `stateChange`, then the answer.
private final class SlowShow: @unchecked Sendable {
    private let listener: NWListener
    private let queue = DispatchQueue(label: "nbe-test-slow-show")
    private let delay: TimeInterval
    /// "command item" and why not.
    private let refuse: [String: String]
    private var connections: [NWConnection] = []
    private var log: [String] = []
    private var view: String? = "B2", preview: String? = "B3"
    private var version = 1
    private var free = DispatchTime.now()

    init(delay: TimeInterval, refuse: [String: String]) throws {
        (self.delay, self.refuse) = (delay, refuse)
        let params = NWParameters.tcp
        params.defaultProtocolStack.applicationProtocols.insert(NWProtocolWebSocket.Options(), at: 0)
        params.requiredLocalEndpoint = NWEndpoint.hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: params)
    }

    /// What was asked, but for the reading.
    var heard: [String] { queue.sync { log } }

    func start() async throws -> UInt16 {
        listener.newConnectionHandler = { [weak self] conn in
            guard let self else { return }
            self.connections.append(conn)
            conn.start(queue: self.queue)
            self.serve(conn)
        }
        listener.start(queue: queue)
        for _ in 0..<200 {
            if let port = queue.sync(execute: { listener.state == .ready ? listener.port?.rawValue : nil }) { return port }
            try await Task.sleep(for: .milliseconds(10))
        }
        throw XCTSkip("no port")
    }

    func stop() {
        queue.sync { for c in connections { c.cancel() } }
        listener.cancel()
    }

    private func send(_ conn: NWConnection, _ body: [String: Any]) {
        let data = try! JSONSerialization.data(withJSONObject: body.merging(["v": "0.3"]) { a, _ in a })
        let ctx = NWConnection.ContentContext(identifier: "msg", metadata: [NWProtocolWebSocket.Metadata(opcode: .text)])
        conn.send(content: data, contentContext: ctx, isComplete: true, completion: .idempotent)
    }

    private var monitors: [String: Any] { ["viewItem": view ?? NSNull(), "previewItem": preview ?? NSNull()] }

    private func serve(_ conn: NWConnection) {
        conn.receiveMessage { [weak self] data, _, _, error in
            guard let self, error == nil else { return }
            defer { self.serve(conn) }
            guard let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let id = obj["id"] as? String, let command = obj["command"] as? String else { return }
            switch command {
            case "system.status":
                return self.answer(conn, id, self.monitors.merging(["stateVersion": self.version]) { a, _ in a })
            case "show.getState", "system.telemetry.subscribe": return self.answer(conn, id, why: "not here")
            default: break
            }
            let payload = obj["payload"] as? [String: Any]
            let item = (payload?["itemRef"] ?? payload?["itemId"]) as? String
            let what = [command, item].compactMap { $0 }.joined(separator: " ")
            self.log.append(what)
            self.free = max(self.free, .now()) + self.delay
            self.queue.asyncAfter(deadline: self.free) {
                if let why = self.refuse[what] { return self.answer(conn, id, why: why) }
                self.version += 1
                switch command {
                case "preview.set": self.preview = item
                case "view.take":
                    // As the control plane has it, for a show whose scenes are all there.
                    let left = self.view, order = Fixture.show.rundown!.items.map(\.id)
                    self.view = self.preview
                    self.preview = payload?["ready"] as? String == "next" ? order.drop { $0 != self.view }.dropFirst().first { $0 != left } : nil
                default: break
                }
                self.send(conn, ["kind": "stateChange", "stateVersion": self.version, "changed": ["viewItem", "previewItem"], "state": self.monitors])
                self.answer(conn, id, [:])
            }
        }
    }

    private func answer(_ conn: NWConnection, _ id: String, _ data: [String: Any] = [:], why: String? = nil) {
        var body: [String: Any] = ["requestId": id, "status": why == nil ? "ok" : "error", "stateVersion": version, "data": data]
        if let why { body["error"] = ["code": "E_FORBIDDEN_STATE", "message": why] }
        send(conn, body)
    }
}
