@testable import NBEProtocol
@testable import NBEShell
import XCTest

/// SPEC v0.4.46 row 93: words on a guest's own page.
final class GuestWordsTests: XCTestCase {
    func testWordsAreSentAsTheyAreMeantAndNothingIsNotSent() {
        XCTAssertEqual(GuestWords.send("  Please wrap up\n", to: "g1"), .guestMessage(guestId: "g1", text: "Please wrap up"))
        XCTAssertNil(GuestWords.send(" \n", to: "g1"), "nothing said is no word that takes another away")
        XCTAssertEqual(GuestWords.away("g1"), .guestMessage(guestId: "g1", text: ""))
        guard case .guestMessage(_, let text)? = GuestWords.send(String(repeating: "a", count: 300), to: "g1") else { return XCTFail("sent") }
        XCTAssertEqual(text.count, GuestWords.longest, "what the control plane takes")
        XCTAssertEqual(Set(GuestWords.cards).count, GuestWords.cards.count)
        XCTAssertTrue(GuestWords.cards.allSatisfy { $0.count <= 40 }, "a card is read at a glance")
    }

    func testTheRowSaysWhatStandsOnTheirPage() throws {
        let status = try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"guests":[{"guestId":"g1","muted":false,"letIn":true,"message":"Please wrap up"},{"guestId":"g2","muted":false}]}"#.utf8))
        XCTAssertEqual(GuestWords.now("g1", status: status), "Please wrap up")
        XCTAssertNil(GuestWords.now("g2", status: status))
        XCTAssertNil(GuestWords.now("g9", status: status))
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"{"guestIds":["g1","g2"]}"#.utf8))
        let t = try JSONDecoder().decode(Telemetry.self, from: Data(#"{"liveInputs":[{"source":"guest:g1","framesIn":9,"ageMs":5},{"source":"guest:g2","framesIn":9,"ageMs":5}]}"#.utf8))
        XCTAssertEqual(Inputs.rows(status: status, telemetry: t, show: show).map(\.detail), ["in the show, reads \u{201C}Please wrap up\u{201D}", "here"])
    }
}
