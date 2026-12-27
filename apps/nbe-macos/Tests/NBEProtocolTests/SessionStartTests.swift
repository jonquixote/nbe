import XCTest
@testable import NBEShell

/// nbe.app's start (SPEC v0.4.46 row 49): what it makes of the file
/// `scripts/nbe up --app` writes, and that it joins what runs, starts what
/// does not, and says why when it cannot.
@MainActor
final class SessionStartTests: XCTestCase {
    func testTheStartIsReadLineByLine() {
        let log = StartLog.read("by 71\nstep check\nwarn power: on battery; a show needs AC\nwarn port nonsense\nstep engine\n")
        XCTAssertEqual(log.by, 71)
        XCTAssertEqual(log.step, .engine)
        XCTAssertEqual(log.warnings, ["The Mac is on its battery: plug it in for the show"], "a warning with nothing to do about it stays in the log")
        XCTAssertFalse(log.up || log.ended || log.again)
        XCTAssertEqual(StartLog.read("by 71\nstep nothing-known").step, nil)
        XCTAssertEqual(StartLog.read("ask camera").asking, "camera")
        XCTAssertNil(StartLog.read("ask camera\nstep check").asking, "answered")
        XCTAssertTrue(StartLog.read("denied camera").warnings.first?.contains("System Settings") == true)
        let failed = StartLog.read("fail port 8462 is already in use (scripts/nbe status; scripts/nbe down)\nend fix the FAIL lines above, or pass --force")
        XCTAssertTrue(failed.ended)
        XCTAssertEqual(failed.failures.count, 1, "the end says nothing the failure did not")
        XCTAssertEqual(StartLog.read("end engine build failed").failures, ["engine build failed"], "it does when it is all there is")
    }

    func testTheLineIsLitAsFarAsTheStartIs() throws {
        func lit(_ text: String) throws -> [Double] {
            guard case .segments(let s) = StartLog.read(text).line else { throw XCTSkip("no segments") }
            return s.map(\.strength)
        }
        let none = try lit(""), engine = try lit("step engine"), up = try lit("step show\nup")
        XCTAssertEqual(none.count, 6, "check, media, control, engine, deck, show")
        XCTAssertEqual(Set(none).count, 1)
        XCTAssertEqual(engine.prefix(3), [1, 1, 1])
        XCTAssertTrue(engine[3] < 1 && engine[3] > engine[4], "the one it is at glows")
        XCTAssertEqual(engine[4], none[4])
        XCTAssertEqual(up, Array(repeating: 1, count: 6))
    }

    func testAFailureIsSaidForSomebodyWithoutATerminal() {
        for (words, want) in [
            ("port 8462 is already in use (scripts/nbe status; scripts/nbe down)", "still there"),
            ("disk: 900 MiB free for /x; the engine refuses a recording under 2048 MiB", "900 MB free"),
            ("disk: 1536 MiB free for /x; the engine refuses a recording under 2048 MiB", "1.5 GB free"),
            ("node is not installed", "Part of nbe is not installed"),
            ("engine did not start", "The engine did not start"),
            ("cp did not start", "The show's control did not start"),
            ("the board did not build", "The board did not build"),
        ] {
            let said = StartWords.failure(words)
            XCTAssertTrue(said.contains(want), "\(words) -> \(said)")
            XCTAssertFalse(said.contains("--force"))
        }
    }

    // MARK: - Joining and starting

    /// A home folder, and a Mac that does what the test says.
    private final class Mac {
        let home = FileManager.default.temporaryDirectory.appendingPathComponent("nbe-start-\(UUID().uuidString)")
        var run: URL { home.appendingPathComponent("run") }
        var alive: Set<Int32> = [], answers = false
        var starts = 0, reopened = 0, downs = 0
        var onStart: () throws -> Void = {}

        init() throws { try FileManager.default.createDirectory(at: run, withIntermediateDirectories: true) }
        deinit { try? FileManager.default.removeItem(at: home) }

        func log(_ text: String) throws { try text.write(to: run.appendingPathComponent("start"), atomically: true, encoding: .utf8) }

        /// What `up` leaves when it is done.
        func session() throws {
            let token = home.appendingPathComponent("admin.token")
            try "a-token\n".write(to: token, atomically: true, encoding: .utf8)
            try "NBE_SHELL_URL=ws://127.0.0.1:18999/nbe/v0.3\nNBE_START_TEST=a=b c\nPATH=/nowhere\nNBE_SHELL_TOKEN_FILE=\(token.path)\n"
                .write(to: run.appendingPathComponent("board.env"), atomically: true, encoding: .utf8)
            answers = true
        }

        @MainActor func starter(patience: Duration = .seconds(20)) -> Starter {
            Starter(home: home, hands: .init(start: { self.starts += 1; try self.onStart() }, openAgain: { self.reopened += 1 }, down: { self.downs += 1 },
                                             alive: { self.alive.contains($0) }, answers: { _ in self.answers }),
                    beat: .milliseconds(5), patience: patience)
        }
    }

    override func setUp() async throws {
        let kept = ProcessInfo.processInfo.environment["NBE_SHELL_URL"]
        addTeardownBlock {
            if let kept { setenv("NBE_SHELL_URL", kept, 1) } else { unsetenv("NBE_SHELL_URL") }
            unsetenv("NBE_SHELL_TOKEN_FILE")
            unsetenv("NBE_START_TEST")
        }
    }

    func testARunningSessionIsJoinedAndNothingIsStarted() async throws {
        let mac = try Mac(), path = ProcessInfo.processInfo.environment["PATH"]
        try mac.session()
        let starter = mac.starter()
        await starter.begin()
        XCTAssertEqual(starter.state, .ready(token: "a-token"))
        XCTAssertEqual(mac.starts, 0)
        XCTAssertEqual(ProcessInfo.processInfo.environment["NBE_START_TEST"], "a=b c", "the board finds the session's settings where it looks for them")
        XCTAssertEqual(ProcessInfo.processInfo.environment["PATH"], path, "and nothing else is changed by it")
    }

    func testWhatASessionLeftBehindIsNotJoined() async throws {
        let mac = try Mac()
        try mac.session()
        mac.answers = false
        try mac.log("by 5\nstep show\nup\n")
        mac.onStart = {
            XCTAssertFalse(FileManager.default.fileExists(atPath: mac.run.appendingPathComponent("start").path), "the last start's file is not read for this one's")
            mac.alive = [7]
            mac.answers = true
            try mac.log("by 7\nstep show\nup\n")
        }
        let starter = mac.starter()
        await starter.begin()
        XCTAssertEqual(mac.starts, 1)
        XCTAssertEqual(starter.state, .ready(token: "a-token"))
    }

    func testAStartThatIsUnderWayIsFollowedNotStartedAgain() async throws {
        let mac = try Mac()
        mac.alive = [9]
        try mac.log("by 9\nstep build\n")
        let starter = mac.starter()
        let begun = Task { await starter.begin() }
        try await eventually { starter.state == .working(StartLog.read("by 9\nstep build")) }
        XCTAssertEqual(starter.starting, 9, "quitting now stops it")
        try mac.session()
        try mac.log("by 9\nstep show\nup\n")
        await begun.value
        XCTAssertEqual(starter.state, .ready(token: "a-token"))
        XCTAssertEqual(mac.starts, 0)
        XCTAssertNil(starter.starting)
    }

    func testABoardBuiltAnewIsOpenedAgainOnce() async throws {
        let mac = try Mac()
        mac.onStart = {
            mac.alive = [9]
            try mac.log("by 9\nstep board\nagain\n")
        }
        await mac.starter().begin()
        XCTAssertEqual(mac.reopened, 1)
        // The one that was opened reads the same file.
        let next = mac.starter()
        let begun = Task { await next.begin() }
        try await eventually { next.state == .working(StartLog.read("by 9\nstep board\nagain")) }
        try mac.session()
        try mac.log("by 9\nstep board\nagain\nstep show\nup\n")
        await begun.value
        XCTAssertEqual(mac.reopened, 1, "it is the new one already")
        XCTAssertEqual(mac.starts, 1)
        XCTAssertEqual(next.state, .ready(token: "a-token"))
    }

    func testAStartThatFailsSaysWhyAndMayBeTriedAgain() async throws {
        let mac = try Mac()
        mac.onStart = {
            mac.alive = [9]
            try mac.log("by 9\nfail port 1 is already in use (x)\nfail port 2 is already in use (x)\nend fix the FAIL lines above\n")
        }
        let starter = mac.starter()
        await starter.begin()
        guard case .failed(let why, let turnOff) = starter.state else { return XCTFail("\(starter.state)") }
        XCTAssertEqual(why.count, 1, "said once: \(why)")
        XCTAssertTrue(turnOff)
        mac.onStart = {
            XCTAssertEqual(mac.downs, 1, "what was in the way is turned off first")
            try mac.session()
            try mac.log("by 9\nup\n")
        }
        await starter.clearAndBegin()
        XCTAssertEqual(starter.state, .ready(token: "a-token"))
    }

    func testAStartThatDiesOrNeverComesIsAFailure() async throws {
        let mac = try Mac()
        mac.onStart = { try mac.log("by 9\nstep engine\n") }
        let starter = mac.starter()
        await starter.begin()
        XCTAssertEqual(starter.state, .failed(["It stopped before it was ready"], turnOff: false))
        mac.onStart = {}
        let silent = mac.starter(patience: .milliseconds(30))
        await silent.begin()
        XCTAssertEqual(silent.state, .failed(["macOS did not start it"], turnOff: false))
        mac.onStart = { throw CocoaError(.executableLoad) }
        await starter.begin()
        guard case .failed(let why, _) = starter.state else { return XCTFail("\(starter.state)") }
        XCTAssertTrue(why.first?.hasPrefix("macOS did not start it: ") == true)
    }

    private func eventually(_ holds: () -> Bool) async throws {
        for _ in 0..<600 where !holds() { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertTrue(holds())
    }
}
