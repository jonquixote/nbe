import Foundation

/// One guarded key armed on the deck, as the bridge reports it
/// (`GET /armed`, `deck-guard.ts` ArmedKey): its key, the command its second
/// press sends, and how long the window stays open.
public struct ArmedKey: Decodable, Equatable, Sendable {
    public let key: String
    public let command: String
    public let armedAtMs: Double
    public let remainingMs: Double

    public init(key: String, command: String, armedAtMs: Double, remainingMs: Double) {
        self.key = key
        self.command = command
        self.armedAtMs = armedAtMs
        self.remainingMs = remainingMs
    }
}

/// The bridge's `/armed` answer.
public struct ArmedAnswer: Decodable, Equatable, Sendable {
    public let ok: Bool
    public let armed: [ArmedKey]
    public let confirmMaxMs: Double?
}

/// Polls the bridge's `/armed` four times a second, as Companion does for
/// its CONFIRM picture, and hands each answer on. Loopback only: the bridge
/// listens on 127.0.0.1, and a URL off this machine is refused.
public final class ArmedPoller: @unchecked Sendable {
    public static let defaultURL = "http://127.0.0.1:8470/armed"
    public static let interval: Duration = .milliseconds(250)

    private let url: URL
    private var task: Task<Void, Never>?
    private let onAnswer: @Sendable ([ArmedKey]?) -> Void

    /// Nil for a URL that is not http(s) on this machine.
    public init?(url: String?, onAnswer: @escaping @Sendable ([ArmedKey]?) -> Void) {
        guard let u = ArmedPoller.loopbackURL(url ?? Self.defaultURL) else { return nil }
        self.url = u
        self.onAnswer = onAnswer
    }

    public static func loopbackURL(_ text: String) -> URL? {
        guard let u = URL(string: text), ["http", "https"].contains(u.scheme ?? ""),
              let host = u.host, ["127.0.0.1", "localhost", "::1"].contains(host) else { return nil }
        return u
    }

    public static func decode(_ data: Data) -> [ArmedKey]? {
        guard let a = try? JSONDecoder().decode(ArmedAnswer.self, from: data), a.ok else { return nil }
        return a.armed
    }

    public func start() {
        // A second start must not orphan the first loop (hardening N7):
        // overwriting `task` without cancelling it leaves two pollers
        // running, both handing answers on.
        guard task == nil else { return }
        let (url, onAnswer) = (self.url, self.onAnswer)
        task = Task.detached {
            var request = URLRequest(url: url)
            request.timeoutInterval = 1
            while !Task.isCancelled {
                // Nil: no bridge answering (not started, or another deck).
                let answer = try? await URLSession.shared.data(for: request)
                guard !Task.isCancelled else { break }
                onAnswer(answer.flatMap { Self.decode($0.0) })
                try? await Task.sleep(for: Self.interval)
            }
        }
    }

    public func stop() {
        task?.cancel()
        task = nil
    }
}
