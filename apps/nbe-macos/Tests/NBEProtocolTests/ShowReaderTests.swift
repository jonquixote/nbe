import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// When the board reads the show again (v0.4.46 row 40).
@MainActor
final class ShowReaderTests: XCTestCase {
    /// The show, as a number that goes up with each change, and a board that
    /// reads it: `takes` is how long an answer is on its way.
    private final class Show {
        var version = 0
        var onBoard = -1
        var atOnce = 0
        var mostAtOnce = 0
        let takes: Duration
        init(takes: Duration) { self.takes = takes }

        func read() async {
            atOnce += 1
            mostAtOnce = max(mostAtOnce, atOnce)
            let answer = version
            try? await Task.sleep(for: takes)
            onBoard = answer
            atOnce -= 1
        }
    }

    /// A second and a half of a drag: a few readings, one at a time, and the
    /// board ends with the show as it is.
    func testADragIsReadAFewTimesAndToItsEnd() async throws {
        let show = Show(takes: .milliseconds(5))
        let reader = ShowReader { await show.read() }
        let began = ContinuousClock.now
        for _ in 0..<45 {
            show.version += 1
            reader.soon()
            try await Task.sleep(for: .milliseconds(33))
        }
        let took = ContinuousClock.now - began
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertEqual(show.onBoard, show.version, "the last change is on the board")
        XCTAssertEqual(show.mostAtOnce, 1)
        XCTAssertGreaterThan(reader.count, 3)
        XCTAssertLessThanOrEqual(reader.count, Int(took / ShowReader.pace) + 2)
    }

    /// The first change after a quiet moment is on the board at once.
    func testAChangeAfterAQuietMomentIsReadAtOnce() async throws {
        let show = Show(takes: .zero)
        let pace = Duration.seconds(2)
        let reader = ShowReader(pace: pace) { await show.read() }
        await reader.now()
        try await Task.sleep(for: pace)
        show.version = 7
        let began = ContinuousClock.now
        reader.soon()
        while show.onBoard != 7, ContinuousClock.now - began < pace { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertEqual(show.onBoard, 7, "without another wait")
    }

    /// Whoever asks after a command has the show with that command in it, also
    /// when an older answer is still on its way; and all who wait share one.
    func testACommandIsInWhatIsReadAfterIt() async {
        let show = Show(takes: .milliseconds(50))
        let reader = ShowReader { await show.read() }
        async let first: Void = reader.now()
        while show.atOnce == 0 { await Task.yield() }
        show.version = 1
        let seen = await withTaskGroup(of: Int.self) { group in
            for _ in 0..<8 {
                group.addTask { @MainActor in
                    await reader.now()
                    return show.onBoard
                }
            }
            return await group.reduce(into: [Int]()) { $0.append($1) }
        }
        await first
        XCTAssertEqual(seen, Array(repeating: 1, count: 8))
        XCTAssertEqual(reader.count, 2)
        XCTAssertEqual(show.mostAtOnce, 1)
    }

    /// A change just before a reading begins is in it: it is not read twice.
    func testAReadingTakesInTheChangesBeforeIt() async throws {
        let show = Show(takes: .zero)
        let reader = ShowReader { await show.read() }
        await reader.now()
        show.version = 1
        reader.soon()
        await reader.now()
        XCTAssertEqual(show.onBoard, 1)
        try await Task.sleep(for: ShowReader.pace * 3)
        XCTAssertEqual(reader.count, 2)
    }

    /// The board itself: thirty changes and items ended at once are not thirty
    /// readings.
    func testTheBoardReadsTheShowSoonAfterChanges() async throws {
        let model = ShellModel()
        let change = try JSONDecoder().decode(StateChange.self, from: Data(#"{"v":"0.3","stateVersion":3,"state":{},"changed":["elementPatches"]}"#.utf8))
        let ended = try JSONDecoder().decode(ItemStatusFrame.self, from: Data(#"{"v":"0.3","itemRef":"A1","from":"PLAYING","to":"DONE","stateVersion":3}"#.utf8))
        for _ in 0..<30 {
            model.fold(.stateChange(change))
            model.fold(.itemStatus(ended))
        }
        let until = ContinuousClock.now + .seconds(5)
        while model.reader.count == 0, ContinuousClock.now < until { try await Task.sleep(for: .milliseconds(5)) }
        try await Task.sleep(for: ShowReader.pace * 3)
        XCTAssertEqual(model.reader.count, 1)
    }
}
