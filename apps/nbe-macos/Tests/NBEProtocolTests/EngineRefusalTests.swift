import Foundation
import XCTest

@testable import NBEProtocol

/// The engine's refusal reason (2026-12-02) reaches the shell, and the shell
/// stays compatible with a control plane on either side of the change.
final class EngineRefusalTests: XCTestCase {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try JSONDecoder().decode(type, from: Data(json.utf8))
    }

    func testANewControlPlanesRefusalDecodes() throws {
        let t = try decode(Telemetry.self, #"""
        {"ts":1,"recordState":"failed","recordFailure":"the engine refused record.start: E_DISK: only 900 MiB free",
         "engineRefusal":{"command":"record.start","stateVersion":7,"code":"E_DISK","reason":"only 900 MiB free","at":1768000000000}}
        """#)
        XCTAssertEqual(t.engineRefusal, EngineRefusal(command: "record.start", stateVersion: 7, code: "E_DISK", reason: "only 900 MiB free", at: 1768000000000))
        let s = try decode(StatusSnapshot.self, #"{"recordState":"failed","engineRefusal":{"command":"stream.start","stateVersion":3,"code":"E_BAD_PAYLOAD","reason":"no url"}}"#)
        XCTAssertEqual(s.engineRefusal?.code, "E_BAD_PAYLOAD")
    }

    /// An older control plane sends no `engineRefusal` (nor the failure
    /// fields): the shell decodes as before, the fields nil.
    func testAnOlderControlPlaneDecodesWithoutIt() throws {
        let t = try decode(Telemetry.self, #"{"ts":1,"recordState":"recording","streamState":"live"}"#)
        XCTAssertNil(t.engineRefusal)
        XCTAssertNil(t.recordFailure)
        XCTAssertEqual(t.recordState, "recording")
    }

    /// A newer control plane's fields this shell does not know are ignored:
    /// an older shell reading today's frames works the same way.
    func testUnknownFieldsAreIgnored() throws {
        let t = try decode(Telemetry.self, #"{"ts":1,"recordState":"recording","someFutureField":{"x":1},"engineRefusal":{"command":"a","stateVersion":1,"code":"E_X","reason":"r","futureKey":true}}"#)
        XCTAssertEqual(t.engineRefusal?.command, "a")
    }
}
