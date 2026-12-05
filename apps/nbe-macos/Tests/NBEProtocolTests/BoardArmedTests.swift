import Foundation
import Network
import NBEProtocol
import XCTest

@testable import NBEClient
@testable import NBEShell

/// The deck's armed stops on the board: the bridge's `/armed`, as an amber
/// bar above everything else while the second press is still due.
final class BoardArmedTests: XCTestCase {
    /// The bridge's own answer (`companion-bridge.ts`: `{ ok, confirmMinMs,
    /// confirmMaxMs, armed }`, each `deck-guard.ts` ArmedKey).
    func testTheBridgesAnswerDecodes() {
        let json = #"{"ok":true,"confirmMinMs":15,"confirmMaxMs":3000,"armed":[{"key":"0/1/rec-stop","command":"record.stop","armedAtMs":1796420000000,"remainingMs":2412}]}"#
        XCTAssertEqual(ArmedPoller.decode(Data(json.utf8)), [ArmedKey(key: "0/1/rec-stop", command: "record.stop", armedAtMs: 1796420000000, remainingMs: 2412)])
        XCTAssertEqual(ArmedPoller.decode(Data(#"{"ok":true,"confirmMinMs":15,"confirmMaxMs":3000,"armed":[]}"#.utf8)), [])
        XCTAssertNil(ArmedPoller.decode(Data(#"{"ok":false,"armed":[]}"#.utf8)))
        XCTAssertNil(ArmedPoller.decode(Data("not json".utf8)))
    }

    func testOnlyALoopbackBridgeIsPolled() {
        XCTAssertNotNil(ArmedPoller.loopbackURL(ArmedPoller.defaultURL))
        XCTAssertEqual(ArmedPoller.defaultURL, "http://127.0.0.1:8470/armed")
        XCTAssertNil(ArmedPoller.loopbackURL("http://192.168.1.9:8470/armed"))
        XCTAssertNil(ArmedPoller.loopbackURL("ftp://127.0.0.1/armed"))
        XCTAssertNil(ArmedPoller(url: "http://example.com/armed") { _ in })
    }

    /// Armed comes first, amber, in the deck's words, with the time left.
    func testAnArmedStopBreaksThroughFirst() throws {
        var t = try JSONDecoder().decode(
            Telemetry.self,
            from: Data(#"{"alerts":[{"id":"item.failed","severity":"critical","reason":"x","since":1,"auditEvent":null}]}"#.utf8))
        t.audioDevice = nil
        let keys = [ArmedKey(key: "0/1/stream-stop", command: "stream.stop", armedAtMs: 0, remainingMs: 2449)]
        let bars = BoardBanners.of(status: StatusSnapshot(), telemetry: t, fallback: true, armed: keys)
        XCTAssertEqual(bars.map(\.id), ["armed.0/1/stream-stop", "fallback", "item.failed"])
        XCTAssertEqual(bars[0].role, .armed)
        XCTAssertEqual(bars[0].title, "STOP STREAM ARMED")
        XCTAssertEqual(bars[0].detail, "Press STOP STREAM again within 2.4 s to confirm. One press alone sends nothing.")
        XCTAssertEqual(stopName("record.stop"), "STOP REC")
        XCTAssertEqual(BoardBanners.of(status: StatusSnapshot(), telemetry: Telemetry(), armed: []), [])
    }

    /// Live: a loopback HTTP server answering as the bridge does; the poller
    /// hands on its armed key.
    func testThePollerReadsALoopbackBridge() throws {
        let body = #"{"ok":true,"confirmMinMs":15,"confirmMaxMs":3000,"armed":[{"key":"0/1/rec-stop","command":"record.stop","armedAtMs":1,"remainingMs":2000}]}"#
        let listener = try NWListener(using: .tcp, on: .any)
        listener.newConnectionHandler = { conn in
            conn.start(queue: .global())
            conn.receive(minimumIncompleteLength: 1, maximumLength: 4096) { _, _, _, _ in
                let reply = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n\(body)"
                conn.send(content: Data(reply.utf8), completion: .contentProcessed { _ in conn.cancel() })
            }
        }
        let ready = expectation(description: "listening")
        listener.stateUpdateHandler = { if case .ready = $0 { ready.fulfill() } }
        listener.start(queue: .global())
        wait(for: [ready], timeout: 5)
        let port = try XCTUnwrap(listener.port?.rawValue)
        let got = expectation(description: "an armed key")
        let lock = NSLock()
        var keys: [ArmedKey] = []
        let poller = try XCTUnwrap(ArmedPoller(url: "http://127.0.0.1:\(port)/armed") { answer in
            guard let a = answer, !a.isEmpty else { return }
            lock.lock(); defer { lock.unlock() }
            if keys.isEmpty { keys = a; got.fulfill() }
        })
        poller.start()
        wait(for: [got], timeout: 10)
        poller.stop()
        listener.cancel()
        lock.lock(); defer { lock.unlock() }
        XCTAssertEqual(keys.first?.command, "record.stop")
    }
}
