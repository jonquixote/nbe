import Foundation

/// How `scripts/nbe up --app` is getting on (SPEC v0.4.46 row 49, §16.16), as
/// it writes it in `run/start`: one line an event.
public struct StartLog: Equatable, Sendable {
    /// In the order they come.
    public enum Step: String, CaseIterable, Sendable {
        case leftover, check, build, board, media, control, engine, deck, show

        public var words: String {
            switch self {
            case .leftover: "Clearing away the last session"
            case .check: "Looking over the Mac"
            case .build: "Building the engine. After an update this takes some minutes"
            case .board: "Building the board"
            case .media: "Starting the media server"
            case .control: "Starting the show's control"
            case .engine: "Starting the engine"
            case .deck: "Starting the Stream Deck"
            case .show: "Opening the show"
            }
        }
    }

    /// Who is at it: a process that is gone has nothing more to say.
    public var by: Int32?
    public var step: Step?
    /// macOS has a question on the screen, about this.
    public var asking: String?
    public var warnings: [String] = []
    public var failures: [String] = []
    public var ended = false
    public var up = false
    /// The board was built anew: this one is from before.
    public var again = false

    public init() {}

    public static func read(_ text: String) -> StartLog {
        var log = StartLog()
        for line in text.split(separator: "\n") {
            let parts = line.split(separator: " ", maxSplits: 1).map(String.init)
            let words = parts.count > 1 ? parts[1] : ""
            log.asking = nil
            switch parts.first {
            case "by": log.by = Int32(words)
            case "step": log.step = Step(rawValue: words) ?? log.step
            case "ask": log.asking = words
            case "denied": log.warnings.append(StartWords.denied(words))
            case "warn": if let w = StartWords.warning(words) { log.warnings.append(w) }
            case "fail": log.failures.append(words)
            case "end":
                log.ended = true
                if log.failures.isEmpty { log.failures.append(words) }
            case "up": log.up = true
            case "again": log.again = true
            default: break
            }
        }
        return log
    }

    /// Its line: a part for each step, lit as far as it is.
    public var line: LampLine {
        let parts = Step.allCases.filter { ![.leftover, .build, .board].contains($0) }
        let order = Step.allCases
        let at = step.flatMap { order.firstIndex(of: $0) } ?? -1
        return .segments(parts.map { p in
            let i = order.firstIndex(of: p)!
            return .init(.white, strength: up || i < at ? 1 : i == at ? 0.45 : 0.08)
        })
    }
}

/// What the script says for a terminal, for somebody who has none.
public enum StartWords {
    public static func denied(_ what: String) -> String {
        "macOS does not let nbe use the \(what). In System Settings, Privacy & Security, \(what.capitalized), turn nbe on, then quit nbe and open it again"
    }

    /// Nil: nothing for the operator to do about it now.
    static func warning(_ words: String) -> String? {
        if words.hasPrefix("power:") { return "The Mac is on its battery: plug it in for the show" }
        if words.hasPrefix("lid:") { return "The lid is closed: open it for the show" }
        if words.hasPrefix("disk:") { return "Little room on the disk: " + (mib(words).map { "\(Self.room($0)) free" } ?? "a long show will not fit") }
        return nil
    }

    /// Why it did not start, and what helps.
    public static func failure(_ words: String) -> String {
        if words.contains("is already in use") { return "Part of an nbe that was running before is still there, or another program has its place" }
        if words.hasPrefix("disk:") { return "The disk is full: " + (mib(words).map { "\(Self.room($0)) free, and a recording needs 2 GB" } ?? "a recording has no room") }
        if words.hasPrefix("node is not installed") || words.hasPrefix("control plane dependencies") || words.hasPrefix("MediaMTX not found") || words.hasPrefix("engine binary not found") {
            return "Part of nbe is not installed: \(words)"
        }
        if words.hasPrefix("show:") { return "The show is not there: \(words)" }
        for (part, name) in [("mediamtx", "The media server"), ("cp", "The show's control"), ("engine", "The engine"), ("bridge", "The Stream Deck")] where words == "\(part) did not start" {
            return "\(name) did not start"
        }
        return words.prefix(1).uppercased() + words.dropFirst()
    }

    private static func mib(_ words: String) -> Int? {
        words.split(separator: " ").first { Int($0) != nil }.flatMap { Int($0) }
    }

    private static func room(_ mib: Int) -> String {
        mib >= 1024 ? String(format: "%.1f GB", Double(mib) / 1024) : "\(mib) MB"
    }
}

/// Opens nbe.app's window onto the session: joins the one that runs, or starts
/// one and says how it is getting on.
@MainActor
public final class Starter: ObservableObject {
    public enum State: Equatable, Sendable {
        case working(StartLog)
        /// Why, each in a sentence, and whether turning off what is there helps.
        case failed([String], turnOff: Bool)
        /// The session's settings are in the environment, its token here.
        case ready(token: String)
    }

    /// What it asks of the Mac.
    public struct Hands {
        /// Opens the helper that runs `scripts/nbe up --app`.
        public var start: () throws -> Void
        /// Opens this app again once it is gone, as built now.
        public var openAgain: () -> Void
        /// `scripts/nbe down`, to its end.
        public var down: () async -> Void
        public var alive: (Int32) -> Bool
        /// Whether a control plane answers at this address.
        public var answers: (URL) async -> Bool

        public init(start: @escaping () throws -> Void, openAgain: @escaping () -> Void, down: @escaping () async -> Void, alive: @escaping (Int32) -> Bool, answers: @escaping (URL) async -> Bool) {
            self.start = start
            self.openAgain = openAgain
            self.down = down
            self.alive = alive
            self.answers = answers
        }
    }

    @Published public private(set) var state = State.working(StartLog())
    public let run: URL
    private let hands: Hands
    private let beat: Duration
    /// How long macOS may take to open the helper.
    private let patience: Duration
    private var working = false

    public init(home: URL, hands: Hands, beat: Duration = .milliseconds(200), patience: Duration = .seconds(20)) {
        run = home.appendingPathComponent("run")
        self.hands = hands
        self.beat = beat
        self.patience = patience
    }

    private var log: URL { run.appendingPathComponent("start") }

    private func read() -> StartLog? { (try? String(contentsOf: log, encoding: .utf8)).map(StartLog.read) }

    /// Joins, or starts and joins. Again after a failure, by TRY AGAIN.
    public func begin() async {
        guard !working else { return }
        working = true
        defer { working = false }
        state = .working(StartLog())
        if await join() { return }
        // One that is at it already: this window was opened again meanwhile.
        let before = read()
        // This board is the one built anew, when that is told already.
        let anew = underway(before) && before?.again == true
        if !underway(before) {
            try? FileManager.default.removeItem(at: log)
            do { try hands.start() } catch { return state = .failed(["macOS did not start it: \(error.localizedDescription)"], turnOff: false) }
        }
        let opened = ContinuousClock.now
        while !Task.isCancelled {
            let now = read()
            if let now {
                if now != current { state = .working(now) }
                if now.up {
                    if await !join() { state = .failed(["It started, and does not answer"], turnOff: true) }
                    return
                }
                if now.ended || (now.by != nil && !underway(now)) {
                    // Its last lines may have come between the two.
                    let last = read() ?? now
                    if last.up { continue }
                    return state = .failed(last.failures.isEmpty ? ["It stopped before it was ready"] : last.failures.map(StartWords.failure).uniqued(),
                                           turnOff: last.failures.contains { $0.contains("is already in use") })
                }
                if now.again, !anew { return hands.openAgain() }
            }
            if now?.by == nil, ContinuousClock.now - opened > patience { return state = .failed(["macOS did not start it"], turnOff: false) }
            try? await Task.sleep(for: beat)
        }
    }

    /// Turns off what stands in the way, and starts.
    public func clearAndBegin() async {
        state = .working(StartLog.read("step leftover"))
        await hands.down()
        await begin()
    }

    private var current: StartLog? { if case .working(let l) = state { l } else { nil } }

    private func underway(_ l: StartLog?) -> Bool {
        guard let l, !l.up, !l.ended, let by = l.by else { return false }
        return hands.alive(by)
    }

    /// The process to stop when the operator quits meanwhile.
    public var starting: Int32? { read().flatMap { underway($0) ? $0.by : nil } }

    private func join() async -> Bool {
        guard let env = SessionFile.read(run.appendingPathComponent("board.env")), let url = ShellModel.connectionURL(env["NBE_SHELL_URL"]), await hands.answers(url),
              let token = env["NBE_SHELL_TOKEN_FILE"].flatMap({ try? String(contentsOfFile: $0, encoding: .utf8) })?.trimmingCharacters(in: .whitespacesAndNewlines), !token.isEmpty
        else { return false }
        for (k, v) in env { setenv(k, v, 1) }
        state = .ready(token: token)
        return true
    }
}

/// `run/board.env`: what a board is told of the session that runs.
enum SessionFile {
    static func read(_ file: URL) -> [String: String]? {
        guard let text = try? String(contentsOf: file, encoding: .utf8) else { return nil }
        var out: [String: String] = [:]
        for line in text.split(separator: "\n") {
            guard let eq = line.firstIndex(of: "="), line.hasPrefix("NBE_") else { continue }
            out[String(line[..<eq])] = String(line[line.index(after: eq)...])
        }
        return out
    }
}

private extension Array where Element: Hashable {
    /// Each once, where it first was.
    func uniqued() -> [Element] {
        var seen = Set<Element>()
        return filter { seen.insert($0).inserted }
    }
}
