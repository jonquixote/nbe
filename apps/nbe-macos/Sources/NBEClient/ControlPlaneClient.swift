import Foundation
import NBEProtocol

/// A session on the control plane's one endpoint (SPEC §5.3): the handshake
/// headers a browser cannot send, a command matched to its response by
/// `requestId` (§5.4), and the server's pushes (§5.4.1) as a stream.
///
/// The client keeps no state of the show. After every connect it asks
/// `system.status` (§5.4.1 rule 3: a client that missed a `stateChange`
/// recovers with it), and the shell's model folds what arrives.
public actor ControlPlaneClient {
    public struct Config: Sendable {
        public var url: URL
        public var token: String
        public var role: Role
        /// Past this a command with no response is reported as unanswered:
        /// a hang guard, not a measurement (R39); the command may still apply.
        public var responseGuard: Duration

        public init(url: URL, token: String, role: Role, responseGuard: Duration = .seconds(10)) {
            self.url = url
            self.token = token
            self.role = role
            self.responseGuard = responseGuard
        }

        /// `ws://127.0.0.1:8462/nbe/v0.3`, the default local endpoint.
        public static func local(token: String, role: Role, port: Int = defaultPort) -> Config {
            Config(url: URL(string: "ws://127.0.0.1:\(port)\(wsPath)")!, token: token, role: role)
        }
    }

    public enum ClientError: Error, Equatable {
        /// A bearer token over `ws://` to a host that is not this machine:
        /// refused. SPEC §5.3 puts remote use on the TLS endpoint (`wss://`).
        case cleartextToRemoteHost(String)
        case notConnected
        case unanswered(command: String)
        case refusedByCatalog([String])
        case closed
    }

    public let config: Config
    private let catalog: CommandCatalog?
    private var task: URLSessionWebSocketTask?
    /// The URL session that carries `task`, one per connection (hardening
    /// N7): `disconnect()` invalidates it after the close frame, a bound on
    /// how long the socket can outlive the session whatever the server does
    /// with the close. This connection no longer rides `URLSession.shared`.
    private var transport: URLSession?
    /// How long a closed connection's close frame has to go out before its
    /// transport is torn down regardless.
    static let closeGrace: Duration = .milliseconds(250)
    private var pending: [String: CheckedContinuation<CommandResponse, Error>] = [:]
    private var pushContinuation: AsyncStream<InboundFrame>.Continuation?
    public nonisolated let pushes: AsyncStream<InboundFrame>

    public init(config: Config, catalog: CommandCatalog? = try? .bundled()) {
        self.config = config
        self.catalog = catalog
        var cont: AsyncStream<InboundFrame>.Continuation!
        self.pushes = AsyncStream { cont = $0 }
        self.pushContinuation = cont
    }

    /// The upgrade request, with §5.3's two headers.
    public nonisolated static func handshake(_ config: Config) -> URLRequest {
        var req = URLRequest(url: config.url)
        req.setValue("Bearer \(config.token)", forHTTPHeaderField: "Authorization")
        req.setValue(config.role.rawValue, forHTTPHeaderField: "X-NBE-Role")
        return req
    }

    /// Whether a token may travel to `url`: `wss://` anywhere, `ws://` only
    /// to a literal loopback address (SPEC §5.3's default local endpoint is
    /// `127.0.0.1`). A name such as `localhost` is refused: what it resolves
    /// to is the resolver's, not this check's.
    public nonisolated static func checkTransport(_ url: URL) throws {
        guard url.scheme?.lowercased() == "ws" else { return }
        let host = (url.host ?? "").lowercased()
        let loopback = ["127.0.0.1", "::1", "[::1]"]
        if !loopback.contains(host) { throw ClientError.cleartextToRemoteHost(host) }
    }

    public func connect() async throws -> CommandResponse {
        // Fail closed before the socket opens (hardening N7): with no
        // catalog the `system.status` hello could only refuse anyway.
        guard catalog != nil else {
            throw ClientError.refusedByCatalog(["command catalog unavailable: refusing to send unchecked (SPEC §16)"])
        }
        try Self.checkTransport(config.url)
        // Should a second connect() come on one client, the first
        // connection is closed and its unanswered requests fail; the push
        // stream carries on with the new connection.
        if task != nil || transport != nil {
            tearDown()
            failAll(ClientError.closed)
        }
        let transport = URLSession(configuration: .ephemeral)
        let task = transport.webSocketTask(with: Self.handshake(config))
        self.transport = transport
        self.task = task
        task.resume()
        Task { await self.receiveLoop(task) }
        return try await send(.status)
    }

    /// Close this connection (hardening N7: a replaced session must not
    /// linger): a close frame (1000, normal closure) to the server, and,
    /// `closeGrace` later, the transport is invalidated, so the socket ends
    /// then at the latest even if the server never answers the close. The
    /// grace lets the frame go out before the teardown.
    public func disconnect() {
        tearDown()
        failAll(ClientError.closed)
        endPushes()
    }

    private func tearDown() {
        task?.cancel(with: .normalClosure, reason: nil)
        task = nil
        if let transport {
            Task {
                try? await Task.sleep(for: Self.closeGrace)
                transport.invalidateAndCancel()
            }
        }
        transport = nil
    }

    /// The push stream ends when the session does: a `for await` over
    /// `pushes` returns, so a caller learns the socket is gone instead of
    /// waiting on a stream that will never yield again (operator failure
    /// design, build step 1).
    private func endPushes() {
        pushContinuation?.finish()
        pushContinuation = nil
    }

    /// Send one bound command and await its response. The catalog check runs
    /// first: a command §16 would refuse by shape or by role never leaves.
    /// Fail closed (hardening N7): with no catalog loaded the check cannot
    /// run, and skipping it would send unchecked — so nothing is sent.
    public func send(_ command: ShellCommand, baseStateVersion: Int? = nil) async throws -> CommandResponse {
        guard let catalog else {
            throw ClientError.refusedByCatalog(["command catalog unavailable: refusing to send unchecked (SPEC §16)"])
        }
        let problems = catalog.problems(command: command.name, payload: command.payload, role: config.role)
        if !problems.isEmpty { throw ClientError.refusedByCatalog(problems) }
        return try await send(command.envelope(baseStateVersion: baseStateVersion))
    }

    /// Internal, not public: the catalog-checked `send(_:baseStateVersion:)`
    /// above is the only supported way to send. This raw path exists for
    /// that check (and `@testable` probes); leaving it public would be an
    /// unchecked sending door around the catalog (hardening N7 review).
    func send(_ envelope: CommandEnvelope) async throws -> CommandResponse {
        guard let task else { throw ClientError.notConnected }
        let text = String(decoding: try JSONEncoder().encode(envelope), as: UTF8.self)
        let id = envelope.id
        let command = envelope.command
        return try await withCheckedThrowingContinuation { cont in
            // Registered on the actor before the frame leaves, so a response
            // can never arrive ahead of its continuation.
            Task { await self.begin(id: id, command: command, text: text, task: task, cont: cont) }
        }
    }

    private func begin(id: String, command: String, text: String, task: URLSessionWebSocketTask,
                       cont: CheckedContinuation<CommandResponse, Error>) {
        pending[id] = cont
        task.send(.string(text)) { error in
            if let error { Task { await self.resolve(id, with: .failure(error)) } }
        }
        let guardTime = config.responseGuard
        Task {
            try? await Task.sleep(for: guardTime)
            await self.resolve(id, with: .failure(ClientError.unanswered(command: command)))
        }
    }

    private func resolve(_ id: String, with result: Result<CommandResponse, Error>) {
        guard let cont = pending.removeValue(forKey: id) else { return }
        cont.resume(with: result)
    }

    private func failAll(_ error: Error) {
        let all = pending
        pending = [:]
        for (_, cont) in all { cont.resume(throwing: error) }
    }

    private func receiveLoop(_ task: URLSessionWebSocketTask) async {
        while true {
            let message: URLSessionWebSocketTask.Message
            do { message = try await task.receive() } catch {
                // Only the current connection's end fails what is pending
                // and ends the pushes. A connection already replaced or
                // closed (disconnect() or a second connect() set `task`
                // first) ends quietly: its failure must not reach the
                // requests and pushes of the connection that replaced it.
                guard self.task === task else { return }
                self.task = nil
                transport?.invalidateAndCancel()
                transport = nil
                failAll(error)
                endPushes()
                return
            }
            let data: Data
            switch message {
            case .string(let s): data = Data(s.utf8)
            case .data(let d): data = d
            @unknown default: continue
            }
            guard let frame = try? InboundFrame.decode(data) else { continue }
            if case .response(let r) = frame {
                resolve(r.requestId, with: .success(r))
            } else {
                pushContinuation?.yield(frame)
            }
        }
    }
}
