import Combine
import Foundation
import NBEClient
import NBEProtocol
import Network
import XCTest

@testable import NBEShell

/// The operator shell's model, now importable (the NBEShell library target).
@MainActor
final class ShellModelTests: XCTestCase {
    /// Every view watches the model, so what it publishes redraws the board.
    /// Its clock moves four times a second: that alone draws nothing until
    /// there is a NO CONTACT curtain to count on.
    func testTheClockRedrawsTheBoardOnlyWhenItSaysSomethingNew() {
        let model = ShellModel()
        model.loadFixture(staleSeconds: 0)
        let t0 = Date()
        model.now = t0
        var redrawn = 0
        let watch = model.objectWillChange.sink { redrawn += 1 }
        defer { watch.cancel() }
        for quarter in 1...4 { model.now = t0.addingTimeInterval(Double(quarter) * 0.25) }
        XCTAssertEqual(redrawn, 0, "in contact, and nothing new to say")
        model.now = t0.addingTimeInterval(ContactAge.limit + 0.3)
        XCTAssertEqual(redrawn, 1, "the curtain goes up")
        XCTAssertTrue(model.noContact)
        for quarter in 1...4 { model.now = t0.addingTimeInterval(ContactAge.limit + 0.3 + Double(quarter) * 0.25) }
        XCTAssertEqual(redrawn, 2, "and counts whole seconds")
        XCTAssertEqual(model.contactAgeSeconds, Int(ContactAge.limit) + 1)
    }

    /// Ten ticks a second, one engine report: a live board is drawn for the
    /// report, not for its nine repeats, and its show clock runs from when
    /// the clock's frame came, not from the newest repeat of it.
    func testATickRedrawsTheBoardOnlyWhenItSaysSomethingNew() {
        let model = ShellModel()
        let t0 = Date()
        model.now = t0
        var tick = Telemetry()
        tick.showState = "RUNNING"
        tick.masterClockFrame = 300
        var redrawn = 0
        let watch = model.objectWillChange.sink { redrawn += 1 }
        defer { watch.cancel() }
        for tenth in 0..<10 {
            tick.ts = 1000 + Double(tenth) * 100
            model.heard(tick, at: t0.addingTimeInterval(Double(tenth) / 10))
        }
        XCTAssertEqual(redrawn, 1, "the first said it all")
        XCTAssertEqual(model.telemetryAt, t0, "the clock's frame came with the first")
        XCTAssertEqual(model.contact.lastReceivedAt, t0.addingTimeInterval(0.9), "each is contact")
        XCTAssertEqual(model.contact.lastTickTs, 1900)

        // Something new, the clock's frame not among it.
        tick.previewItem = "B3"
        model.heard(tick, at: t0.addingTimeInterval(1))
        XCTAssertEqual(redrawn, 2)
        XCTAssertEqual(model.telemetry.previewItem, "B3")
        XCTAssertEqual(model.telemetryAt, t0, "the frame is the one that came at the start")
        tick.masterClockFrame = 330
        model.heard(tick, at: t0.addingTimeInterval(1.1))
        XCTAssertEqual(model.telemetryAt, t0.addingTimeInterval(1.1))
    }

    /// Contact lost, then a repeat of the last tick: the curtain comes down
    /// at once, though the tick itself says nothing new.
    func testARepeatedTickTakesTheCurtainDown() {
        let model = ShellModel()
        let t0 = Date()
        model.now = t0
        var tick = Telemetry()
        tick.masterClockFrame = 300
        model.heard(tick, at: t0)
        model.now = t0.addingTimeInterval(5)
        XCTAssertTrue(model.noContact)
        var redrawn = 0
        let watch = model.objectWillChange.sink { redrawn += 1 }
        defer { watch.cancel() }
        model.heard(tick, at: t0.addingTimeInterval(5.1))
        XCTAssertFalse(model.noContact)
        XCTAssertEqual(redrawn, 1)
    }

    /// #122's surviving mutant MC (`may()` ignoring the stale state), killed:
    /// a session last heard 5 s ago is past the 2 s contact limit, so no
    /// command may be sent; heard just now, the same commands may.
    func testNoCommandMayBeSentWhileContactIsStale() {
        let model = ShellModel()
        model.loadFixture(staleSeconds: 5)
        model.now = Date()
        XCTAssertTrue(model.noContact, "5 s without a frame is NO CONTACT")
        for command in ShellCommand.samples {
            XCTAssertFalse(model.may(command), "\(command.name) must be refused while there is no contact")
        }
        model.loadFixture(staleSeconds: 0)
        model.now = Date()
        XCTAssertFalse(model.noContact)
        XCTAssertTrue(
            ShellCommand.samples.allSatisfy { model.may($0) },
            "with contact, the fixture session may send every sample command"
        )
    }

    /// The fixture's sample alerts (`--alerts`): three, by id; none without.
    func testTheFixtureCarriesItsSampleAlertsOnlyWhenAsked() {
        let model = ShellModel()
        model.loadFixture(alerts: true)
        let ids = AlertFeed.current(status: model.status, telemetry: model.telemetry).map(\.id)
        XCTAssertEqual(ids, ["item.failed", "audio.underrun", "sample.unknown"])
        model.loadFixture()
        XCTAssertEqual(AlertFeed.current(status: model.status, telemetry: model.telemetry), [])
    }

    /// Only the costly stops ask for confirmation; TAKE, CUT and the rest
    /// are one press.
    func testOnlyTheCostlyStopsAskForConfirmation() {
        let model = ShellModel()
        let costly: [ShellCommand] = [.showStop(force: false), .showStop(force: true), .recordStop, .streamStop]
        for c in costly {
            XCTAssertNotNil(model.confirmation(for: c), "\(c.name) must ask first")
        }
        for c in ShellCommand.samples where !costly.contains(c) {
            XCTAssertNil(model.confirmation(for: c), "\(c.name) must be one press")
        }
    }

    /// Every fixture state gives its own condition, and only its own.
    func testEachFixtureStateGivesItsCondition() {
        for state in FixtureState.allCases {
            let model = ShellModel()
            model.loadFixture(state: state)
            model.now = Date()
            let alerts = AlertFeed.current(status: model.status, telemetry: model.telemetry)
            XCTAssertEqual(model.noContact, state == .noContact, "\(state): NO CONTACT")
            XCTAssertEqual(model.telemetry.fallbackActive == true, state == .fallback, "\(state): the fallback")
            XCTAssertEqual(alerts.count, state == .alerts ? 3 : 0, "\(state): the alerts")
            switch (state, model.connection) {
            case (.lost, .lost), (.connecting, .connecting), (.failed, .failed): break
            case (.lost, _), (.connecting, _), (.failed, _):
                XCTFail("\(state): the connection reads \(model.connection)")
            case (_, .fixture): break
            default: XCTFail("\(state): the connection reads \(model.connection)")
            }
        }
    }

    /// #120's untested part: the model's `.lost` state. A loopback control
    /// plane answers, sends a tick, then drops the first connection; the
    /// model must pass through `.lost(since:)` and note "lost contact"
    /// before its session reconnects.
    func testTheModelGoesLostWhenTheSocketDrops() async throws {
        let server = try DroppingServer()
        let port = try await server.start()
        defer { server.stop() }
        let model = ShellModel()
        var seen: [ShellModel.Connection] = []
        let watch = model.$connection.sink { seen.append($0) }
        defer { watch.cancel() }
        let url = try XCTUnwrap(URL(string: "ws://127.0.0.1:\(port)/nbe/v0.3"))
        model.connect(url: url, token: "t", role: .operator)
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline, !seen.contains(where: { if case .lost = $0 { true } else { false } }) {
            try await Task.sleep(for: .milliseconds(20))
        }
        let lost = seen.firstIndex { if case .lost = $0 { true } else { false } }
        let connected = seen.firstIndex { if case .connected = $0 { true } else { false } }
        XCTAssertNotNil(connected, "the model connected first: \(seen)")
        XCTAssertNotNil(lost, "the dropped socket must show as .lost: \(seen)")
        if let lost, let connected { XCTAssertLessThan(connected, lost) }
        XCTAssertTrue(model.log.contains { $0.contains("lost contact") }, "the log notes it: \(model.log)")
    }

    /// A command in flight is pending: may() refuses it, why() says so, and a
    /// second press sends nothing. The server answers show.start after 0.5 s.
    func testACommandInFlightIsPendingAndIsNotSentTwice() async throws {
        let server = try DelayingServer(slow: "show.start", delay: 0.5)
        let port = try await server.start()
        defer { server.stop() }
        let model = ShellModel()
        let url = try XCTUnwrap(URL(string: "ws://127.0.0.1:\(port)/nbe/v0.3"))
        model.connect(url: url, token: "t", role: .admin)
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline {
            if case .connected = model.connection { break }
            try await Task.sleep(for: .milliseconds(20))
        }
        guard case .connected = model.connection else { return XCTFail("never connected: \(model.connection)") }
        model.now = Date()
        XCTAssertTrue(model.may(.showStart), "admin, in contact, nothing pending: \(model.why(.showStart))")
        model.run(.showStart)
        XCTAssertFalse(model.may(.showStart), "show.start is in flight")
        XCTAssertTrue(model.why(.showStart).contains("pending"), model.why(.showStart))
        model.run(.showStart)
        let until = Date().addingTimeInterval(3)
        while Date() < until, !model.inFlight.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertTrue(model.inFlight.isEmpty, "the answer came: \(model.inFlight)")
        XCTAssertEqual(server.count("show.start"), 1, "the second press sent nothing")
        model.now = Date()
        XCTAssertTrue(model.may(.showStart), "answered, it may be sent again: \(model.why(.showStart))")
    }

    /// v0.4.46 row 13: the words of a graphic the control plane accepted are
    /// recorded, whichever control sent it; a refused one's are not.
    func testAnAcceptedGraphicIsRecordedAndARefusedOneIsNot() async throws {
        let server = try DelayingServer(slow: "none", delay: 0, refuse: ["breaking.show"])
        let port = try await server.start()
        defer { server.stop() }
        let model = ShellModel()
        let url = try XCTUnwrap(URL(string: "ws://127.0.0.1:\(port)/nbe/v0.3"))
        model.connect(url: url, token: "t", role: .admin)
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline {
            if case .connected = model.connection { break }
            try await Task.sleep(for: .milliseconds(20))
        }
        guard case .connected = model.connection else { return XCTFail("never connected: \(model.connection)") }
        func answered() async throws {
            let until = Date().addingTimeInterval(3)
            while Date() < until, !model.inFlight.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
            XCTAssertTrue(model.inFlight.isEmpty, "answered: \(model.inFlight)")
        }
        model.run(.graphicShow(templateId: "tpl_name", fields: ["name": "Ana"]))
        try await answered()
        XCTAssertEqual(model.shownPages["tpl_name"], GraphicPage(templateId: "tpl_name", values: ["name": "Ana"]).id)
        model.show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"{"templates": [{"id": "tpl_banner", "kind": "breakingBanner"}]}"#.utf8))
        model.run(.breakingShow(headline: "Storm", subhead: nil))
        try await answered()
        XCTAssertEqual(server.count("breaking.show"), 1, "sent, and refused")
        XCTAssertNil(model.shownPages["tpl_banner"], "a refused graphic did not go up")
    }

    /// Answers every command ok with a tick beside it (so contact stays
    /// fresh), the `slow` one after `delay`; records each command it
    /// receives, per connection. A `system.status` answer names its
    /// connection as `viewItem` ("session-1", "session-2", ...), so a test
    /// can tell which connection's hello the model took; each tick's
    /// `masterClockFrame` is its connection's number. It keeps reading
    /// after a close frame (to see the socket's end) and never cancels a
    /// connection before `stop()`; ends after `stop()` are not recorded.
    private final class DelayingServer: @unchecked Sendable {
        /// What one connection did, as this server saw it.
        struct Seen {
            var commands: [String] = []
            var closeFrame = false
            /// The close frame carried 1000, a normal closure.
            var normalClose = false
            var ended = false
            var log: [String] = []
        }

        let listener: NWListener
        private let queue = DispatchQueue(label: "nbe-test-model-pending")
        private var connections: [NWConnection] = []
        private var seen: [Seen] = []
        private var stopping = false
        private let t0 = Date()
        private let slow: String
        private let delay: TimeInterval
        /// Commands answered with an error instead of ok.
        private let refuse: Set<String>

        init(slow: String, delay: TimeInterval, refuse: Set<String> = []) throws {
            self.slow = slow
            self.delay = delay
            self.refuse = refuse
            let params = NWParameters.tcp
            params.defaultProtocolStack.applicationProtocols.insert(NWProtocolWebSocket.Options(), at: 0)
            params.requiredLocalEndpoint = NWEndpoint.hostPort(host: "127.0.0.1", port: .any)
            listener = try NWListener(using: params)
        }

        func count(_ command: String) -> Int {
            queue.sync { seen.reduce(0) { $0 + $1.commands.filter { $0 == command }.count } }
        }
        func connectionCount() -> Int { queue.sync { seen.count } }
        /// Connection `n`, counted from 1 in the order accepted (an empty
        /// record if there is no such connection yet).
        func seen(_ n: Int) -> Seen { queue.sync { n >= 1 && n <= seen.count ? seen[n - 1] : Seen() } }
        /// Every connection's log, for a failure message.
        func report() -> String {
            queue.sync {
                seen.isEmpty ? "  no connection" : seen.enumerated()
                    .map { "  connection \($0.offset + 1): \($0.element.log.joined(separator: "; "))" }
                    .joined(separator: "\n")
            }
        }

        // The rest runs on `queue` (the listener's and every connection's).

        private func note(_ i: Int, _ what: String) {
            seen[i].log.append("+\(Int(Date().timeIntervalSince(t0) * 1000))ms \(what)")
        }

        private func end(_ i: Int, _ why: String) {
            guard !stopping, !seen[i].ended else { return }
            seen[i].ended = true
            note(i, "ended (\(why))")
        }

        func start() async throws -> UInt16 {
            listener.newConnectionHandler = { [weak self] conn in
                guard let self else { return }
                let i = self.connections.count
                self.connections.append(conn)
                self.seen.append(Seen())
                self.note(i, "accepted")
                conn.stateUpdateHandler = { [weak self] state in
                    switch state {
                    case .failed(let e): self?.end(i, "failed: \(e)")
                    case .cancelled: self?.end(i, "cancelled")
                    default: break
                    }
                }
                conn.start(queue: self.queue)
                self.serve(conn, i)
            }
            let box = Once()
            return try await withCheckedThrowingContinuation { cont in
                listener.stateUpdateHandler = { [listener] state in
                    switch state {
                    case .ready: box.run { cont.resume(returning: listener.port?.rawValue ?? 0) }
                    case .failed(let e): box.run { cont.resume(throwing: e) }
                    default: break
                    }
                }
                listener.start(queue: queue)
            }
        }

        private func send(_ conn: NWConnection, _ text: String) {
            let meta = NWProtocolWebSocket.Metadata(opcode: .text)
            let ctx = NWConnection.ContentContext(identifier: "msg", metadata: [meta])
            conn.send(content: Data(text.utf8), contentContext: ctx, isComplete: true, completion: .idempotent)
        }

        private func serve(_ conn: NWConnection, _ i: Int) {
            conn.receiveMessage { [weak self] data, context, isComplete, error in
                guard let self else { return }
                if let error { return self.end(i, "receive: \(error)") }
                let meta = context?.protocolMetadata(definition: NWProtocolWebSocket.definition) as? NWProtocolWebSocket.Metadata
                if meta?.opcode == .close {
                    self.seen[i].closeFrame = true
                    self.seen[i].normalClose = meta?.closeCode == .protocolCode(.normalClosure)
                    self.note(i, "close frame \(meta.map { "\($0.closeCode)" } ?? "")")
                    return self.serve(conn, i)  // keep reading: the socket's end comes next
                }
                guard let data else {
                    // No message and nothing more: the client's stream ended.
                    if isComplete, meta == nil { return self.end(i, "end of stream") }
                    return self.serve(conn, i)
                }
                guard let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let id = obj["id"] as? String, let command = obj["command"] as? String
                else { return self.serve(conn, i) }
                self.seen[i].commands.append(command)
                self.note(i, command)
                let body = command == "system.status" ? #"{"viewItem":"session-\#(i + 1)"}"# : "{}"
                let refused = self.refuse.contains(command)
                let answer = {
                    if refused {
                        self.send(conn, #"{"v":"0.3","requestId":"\#(id)","status":"error","stateVersion":1,"error":{"code":"E_REFUSED","message":"refused by the test"}}"#)
                    } else {
                        self.send(conn, #"{"v":"0.3","requestId":"\#(id)","status":"ok","stateVersion":1,"data":\#(body)}"#)
                    }
                    self.send(conn, #"{"v":"0.3","kind":"telemetry","data":{"masterClockFrame":\#(i + 1)}}"#)
                }
                if command == self.slow {
                    self.queue.asyncAfter(deadline: .now() + self.delay, execute: answer)
                } else {
                    answer()
                }
                self.serve(conn, i)
            }
        }

        func stop() {
            queue.sync {
                stopping = true
                for c in connections { c.cancel() }
            }
            listener.cancel()
        }
    }

    /// Fail-closed startup (hardening N7): a model with no catalog loaded
    /// refuses to connect at all, rather than sending unchecked.
    func testAConnectionWithNoCatalogFailsClosed() throws {
        let model = ShellModel(catalog: nil)
        let url = try XCTUnwrap(URL(string: "ws://127.0.0.1:8462/nbe/v0.3"))
        model.connect(url: url, token: "t", role: .operator)
        guard case .failed(let why) = model.connection else {
            return XCTFail("expected .failed, got \(model.connection)")
        }
        XCTAssertTrue(why.contains("catalog"), why)
    }

    /// `NBE_SHELL_URL` parsing (hardening N7): unset is the default local
    /// endpoint, a valid value parses, garbage is nil (handled as
    /// `.failed` by the app, never force-unwrapped into a crash).
    func testTheShellURLComesFromTheEnvironmentOrIsNil() {
        XCTAssertEqual(ShellModel.connectionURL(nil)?.absoluteString, "ws://127.0.0.1:8462/nbe/v0.3")
        XCTAssertEqual(ShellModel.connectionURL("ws://127.0.0.1:9999/nbe/v0.3")?.absoluteString, "ws://127.0.0.1:9999/nbe/v0.3")
        XCTAssertNil(ShellModel.connectionURL("ws://ho st/x"))
        XCTAssertNil(ShellModel.connectionURL("http://127.0.0.1:8462/nbe/v0.3"), "plain http is not a shell endpoint")
        XCTAssertNil(ShellModel.connectionURL("ws:///nbe/v0.3"), "a URL with no host is not a shell endpoint")
    }

    /// Reconnecting the model stops the previous session (hardening N7).
    /// The model's connection is the second session's: the hello that set
    /// it carried connection 2's marker, so the first session's `.connected`
    /// cannot stand in for it. The first socket ends, with a server that
    /// never cancels it. A command the model sends afterwards goes over the
    /// second connection.
    func testConnectingAgainStopsThePreviousSession() async throws {
        let server = try DelayingServer(slow: "", delay: 0)
        let port = try await server.start()
        defer { server.stop() }
        let model = ShellModel()
        let url = try XCTUnwrap(URL(string: "ws://127.0.0.1:\(port)/nbe/v0.3"))
        /// Wait at most 5 s for `done`; on timeout, fail with what the
        /// server saw on every connection.
        func waitUntil(_ what: String, _ done: () -> Bool) async throws -> Bool {
            let deadline = Date().addingTimeInterval(5)
            while Date() < deadline {
                if done() { return true }
                try await Task.sleep(for: .milliseconds(20))
            }
            if done() { return true }
            XCTFail("\(what): not within 5 s (model: \(model.connection), viewItem \(model.status.viewItem ?? "nil")); the server saw:\n\(server.report())")
            return false
        }
        func connected(to marker: String) -> Bool {
            if case .connected = model.connection { return model.status.viewItem == marker }
            return false
        }

        model.connect(url: url, token: "t", role: .operator)
        guard try await waitUntil("the first session connected", { connected(to: "session-1") }) else { return }

        model.connect(url: url, token: "t", role: .operator)
        guard try await waitUntil("the second session connected", { connected(to: "session-2") }) else { return }
        XCTAssertEqual(server.connectionCount(), 2, "one connection per session:\n\(server.report())")

        // The socket's end is what a server can rely on. How it ends varies
        // by machine: here a close frame then a reset; on the CI runner an
        // end of stream with no close frame delivered. A close frame that
        // does arrive must say normal closure.
        guard try await waitUntil("the first session's socket ended", { server.seen(1).ended }) else { return }
        try await Task.sleep(for: .milliseconds(50))  // a frame and an end can be delivered in either order
        if server.seen(1).closeFrame {
            XCTAssertTrue(server.seen(1).normalClose, "the first session's close frame was not a normal closure (1000):\n\(server.report())")
        }
        XCTAssertFalse(server.seen(2).ended, "the second session's socket ended too:\n\(server.report())")

        // The connect's own show.getState first, so the count below moves
        // only for the command sent here.
        func gets() -> Int { server.seen(2).commands.filter { $0 == "show.getState" }.count }
        guard try await waitUntil("the second session's refresh reached the server", { gets() >= 1 }) else { return }
        let before = gets()
        model.run(.getState)
        guard try await waitUntil("a command sent now went over the second connection", { gets() > before }) else { return }
    }

    /// One client connected twice (hardening N7): the first connection
    /// closes and a request still unanswered on it fails at once (not at
    /// the 10 s response guard); its failing read must not fail the second
    /// connection's requests or end the push stream, which carries on with
    /// the second connection's ticks.
    func testASecondConnectOnOneClientKeepsTheNewConnection() async throws {
        let server = try DelayingServer(slow: "show.start", delay: 3)
        let port = try await server.start()
        defer { server.stop() }
        let url = try XCTUnwrap(URL(string: "ws://127.0.0.1:\(port)/nbe/v0.3"))
        let client = ControlPlaneClient(config: .init(url: url, token: "t", role: .admin))
        var ticks: [Int] = []  // each tick's connection number, as the pushes deliver them
        let reader = Task { @MainActor in
            for await frame in client.pushes {
                if case .telemetry(let t) = frame { ticks.append(t.data.masterClockFrame ?? 0) }
            }
        }
        defer { reader.cancel() }

        _ = try await client.connect()
        let stale = Task { () -> Error? in
            do { _ = try await client.send(.showStart); return nil } catch { return error }
        }
        let asked = Date().addingTimeInterval(5)
        while Date() < asked, !server.seen(1).commands.contains("show.start") { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertTrue(server.seen(1).commands.contains("show.start"), server.report())

        let reconnected = Date()
        _ = try await client.connect()
        let staleError = await stale.value
        XCTAssertNotNil(staleError, "a request on the replaced connection was answered")
        XCTAssertLessThan(Date().timeIntervalSince(reconnected), 1.0, "the replaced connection's unanswered request waited instead of failing at the second connect: \(String(describing: staleError))")
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline, !server.seen(1).ended { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertTrue(server.seen(1).ended, "the first connection did not end:\n\(server.report())")
        // Time for the first connection's read to fail on the client.
        try await Task.sleep(for: .milliseconds(300))

        let seen = ticks.filter { $0 == 2 }.count
        let answer = try await client.send(.getState)
        XCTAssertTrue(answer.ok, "the second connection's request: \(answer)")
        let until = Date().addingTimeInterval(3)
        while Date() < until, ticks.filter({ $0 == 2 }).count <= seen { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertGreaterThan(ticks.filter { $0 == 2 }.count, seen, "no tick reached the pushes after the first connection's read failed (ticks: \(ticks)):\n\(server.report())")
        XCTAssertEqual(server.connectionCount(), 2, server.report())
        await client.disconnect()
    }

    /// Answers every command ok, sends one tick after the subscription, and
    /// drops the FIRST connection 0.3 s after that tick (ReconnectTests'
    /// scripted server, cut down).
    private final class DroppingServer: @unchecked Sendable {
        let listener: NWListener
        private let queue = DispatchQueue(label: "nbe-test-model-lost")
        private var connections: [NWConnection] = []
        private var accepted = 0

        init() throws {
            let params = NWParameters.tcp
            params.defaultProtocolStack.applicationProtocols.insert(NWProtocolWebSocket.Options(), at: 0)
            params.requiredLocalEndpoint = NWEndpoint.hostPort(host: "127.0.0.1", port: .any)
            listener = try NWListener(using: params)
        }

        func start() async throws -> UInt16 {
            listener.newConnectionHandler = { [weak self] conn in
                guard let self else { return }
                self.accepted += 1
                let index = self.accepted
                self.connections.append(conn)
                conn.start(queue: self.queue)
                self.serve(conn, index: index)
            }
            let box = Once()
            return try await withCheckedThrowingContinuation { cont in
                listener.stateUpdateHandler = { [listener] state in
                    switch state {
                    case .ready: box.run { cont.resume(returning: listener.port?.rawValue ?? 0) }
                    case .failed(let e): box.run { cont.resume(throwing: e) }
                    default: break
                    }
                }
                listener.start(queue: queue)
            }
        }

        private func send(_ conn: NWConnection, _ text: String, then: (() -> Void)? = nil) {
            let meta = NWProtocolWebSocket.Metadata(opcode: .text)
            let ctx = NWConnection.ContentContext(identifier: "msg", metadata: [meta])
            conn.send(content: Data(text.utf8), contentContext: ctx, isComplete: true,
                      completion: .contentProcessed { _ in then?() })
        }

        private func serve(_ conn: NWConnection, index: Int) {
            conn.receiveMessage { [weak self] data, _, _, error in
                guard let self else { return }
                guard error == nil, let data,
                      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let id = obj["id"] as? String, let command = obj["command"] as? String
                else { return }
                let reply = #"{"v":"0.3","requestId":"\#(id)","status":"ok","stateVersion":\#(index),"data":{}}"#
                self.send(conn, reply) {
                    if command == "system.telemetry.subscribe" {
                        let tick = #"{"v":"0.3","kind":"telemetry","data":{"masterClockFrame":\#(index)}}"#
                        self.send(conn, tick) {
                            if index == 1 {
                                self.queue.asyncAfter(deadline: .now() + 0.3) { conn.cancel() }
                            }
                        }
                    }
                }
                self.serve(conn, index: index)
            }
        }

        func stop() {
            for c in connections { c.cancel() }
            listener.cancel()
        }
    }

    /// Resumes a continuation once, whichever listener state comes first.
    private final class Once: @unchecked Sendable {
        private let lock = NSLock()
        private var done = false
        func run(_ body: () -> Void) {
            lock.lock()
            defer { lock.unlock() }
            guard !done else { return }
            done = true
            body()
        }
    }
}
