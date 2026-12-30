import NBEProtocol
import XCTest

@testable import NBEShell

/// v0.4.46 row 32: a drag asks far more often than a picture is drawn. The
/// control plane refused what came faster than its limit, the value the hand
/// stopped on among them.
@MainActor
final class HandSenderTests: XCTestCase {
    private func level(_ dB: Double) -> ShellCommand { .level("mic", gainDb: dB) }

    func testADragSendsAValueAFrameAndAlwaysTheLastOne() async throws {
        let hand = HandSender()
        var sent: [ShellCommand] = []
        var away = 0
        let began = ContinuousClock.now
        // A second under a fast hand, answered in a few milliseconds.
        for i in 1...120 {
            hand.move("mic", level(-Double(i) / 10)) { command in
                away += 1
                XCTAssertEqual(away, 1, "never two unanswered")
                sent.append(command)
                try? await Task.sleep(for: .milliseconds(3))
                away -= 1
            }
            try await Task.sleep(for: .milliseconds(8))
        }
        try await Task.sleep(for: .milliseconds(150))
        let frames = (ContinuousClock.now - began) / HandSender.pace
        XCTAssertLessThanOrEqual(Double(sent.count), frames + 1, "no more than one a frame")
        XCTAssertGreaterThan(sent.count, 8, "it follows the hand, it does not wait for the end")
        XCTAssertEqual(sent.last, level(-12), "the value the hand stopped on")

        // At rest: the next touch goes by itself, no other need follow it. How
        // soon is the machine's matter: CI's has stood still for longer than
        // the 20 ms this once gave it.
        let count = sent.count
        hand.move("mic", level(0)) { sent.append($0) }
        for _ in 0..<200 where sent.count == count { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(sent.count, count + 1)
        XCTAssertEqual(sent.last, level(0))
    }

    func testOneControlNeverHoldsUpAnother() async throws {
        let hand = HandSender()
        var sent: [ShellCommand] = []
        hand.move("mic", level(-1)) { _ in try? await Task.sleep(for: .seconds(2)) }
        hand.move("tbar", .viewTbar(position: 0.5, transition: .mix, durationFrames: nil)) { sent.append($0) }
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(sent.map(\.name), ["view.tbar"])
    }
}
