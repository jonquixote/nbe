import XCTest
@testable import NBEClient
@testable import NBEProtocol
@testable import NBEShell

/// The operating board's notices (v0.4.46 row 24).
final class NoticesTests: XCTestCase {
    private func telemetry(_ alerts: [(String, String)]) throws -> Telemetry {
        let list = alerts.map { #"{"id":"\#($0.0)","severity":"\#($0.1)","reason":"r","since":1,"auditEvent":null}"# }.joined(separator: ",")
        return try JSONDecoder().decode(Telemetry.self, from: Data(#"{"alerts":[\#(list)]}"#.utf8))
    }

    func testWhatIsBrokenComesBeforeARefusalAndARefusalBeforeAWarning() throws {
        let t = try telemetry([("record.lowSpace", "warning"), ("item.failed", "critical")])
        let n = Notices.of(status: StatusSnapshot(), telemetry: t, slate: Slate(on: true, by: ["held"]), armed: [], problem: "take: E_INVALID_STATE nothing is staged")
        XCTAssertEqual(n.map(\.id), ["fallback", "item.failed", Notices.refusal, "record.lowSpace"])
        XCTAssertEqual(n[0].title, "SLATE ON AIR", "the word on this board's key")
        XCTAssertEqual(n[2].detail, "Nothing is staged")
        let warned = Notices.of(status: StatusSnapshot(), telemetry: try telemetry([("record.lowSpace", "warning")]), slate: .off, armed: [],
                                problem: "x")
        XCTAssertEqual(warned.map(\.id), [Notices.refusal, "record.lowSpace"], "the answer to the last press leads a warning")
        XCTAssertEqual(Notices.of(status: StatusSnapshot(), telemetry: Telemetry(), slate: .off, armed: [], problem: nil), [], "quiet")
    }

    func testAStopArmedOnTheDeckLeadsTheSlate() throws {
        let keys = [ArmedKey(key: "k", command: "record.stop", armedAtMs: 0, remainingMs: 2000)]
        let n = Notices.of(status: StatusSnapshot(), telemetry: Telemetry(), slate: Slate(on: true, by: ["held"]), armed: keys, problem: nil)
        XCTAssertEqual(n.map(\.role), [.armed, .fallback])
    }

    func testARefusalLosesItsMachineWordsAndNothingElse() {
        XCTAssertEqual(Notices.words("guest.connect: E_NOT_FOUND no guest g9"), "No guest g9")
        XCTAssertEqual(Notices.words("take: the connection closed"), "take: the connection closed", "not a refusal: as it came")
        XCTAssertEqual(Notices.words("show.start: E_LOADING"), "show.start: E_LOADING", "a code with no words is kept: it is all there is")
    }

    func testWhatIsNotShownIsCounted() {
        XCTAssertNil(Notices.rest(0))
        XCTAssertEqual(Notices.rest(2), "and 2 more")
    }
}
