import Foundation

/// The wire version (SPEC §5.4: "0.3" through v0.4, deliberately).
public let protocolVersion = "0.3"
/// The endpoint's path (SPEC §5.3).
public let wsPath = "/nbe/v0.3"
/// The default local port (SPEC §5.3).
public let defaultPort = 8462

/// The roles a token can resolve to (SPEC §5.3). `render` is the engine's.
public enum Role: String, Codable, CaseIterable, Sendable {
    case monitor, `operator`, producer, admin, render
}

/// A client-to-server command (SPEC §5.4). Never carries `kind` (§5.4.1 rule 4).
public struct CommandEnvelope: Encodable, Equatable, Sendable {
    public let v: String
    public let id: String
    public let command: String
    public let payload: [String: JSONValue]
    public let baseStateVersion: Int?

    public init(id: String = UUID().uuidString.lowercased(), command: String, payload: [String: JSONValue],
                baseStateVersion: Int? = nil) {
        self.v = protocolVersion
        self.id = id
        self.command = command
        self.payload = payload
        self.baseStateVersion = baseStateVersion
    }

    enum CodingKeys: String, CodingKey { case v, id, command, payload, baseStateVersion }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(v, forKey: .v)
        try c.encode(id, forKey: .id)
        try c.encode(command, forKey: .command)
        try c.encode(payload, forKey: .payload)
        try c.encodeIfPresent(baseStateVersion, forKey: .baseStateVersion)
    }
}

/// A §5.4 error body.
public struct ErrorBody: Decodable, Equatable, Sendable {
    public let code: String
    public let message: String
}

/// A command's response (SPEC §5.4): matched to its command by `requestId`.
public struct CommandResponse: Decodable, Equatable, Sendable {
    public let v: String
    public let requestId: String
    public let status: String
    public let stateVersion: Int
    public let data: JSONValue?
    public let error: ErrorBody?

    public var ok: Bool { status == "ok" }
}

/// A server-push `stateChange` (SPEC §5.4.1): once per accepted command, with
/// the changed top-level keys and their new values (the full snapshot when
/// `changed` is absent).
public struct StateChange: Decodable, Equatable, Sendable {
    public let v: String
    public let stateVersion: Int
    public let changed: [String]?
    public let state: [String: JSONValue]
}

/// A server-push `itemStatus` frame (SPEC §5.4.1, v0.4.21 row 1): one rundown
/// item's state changed. `from` is nil for an item new to the rundown, `to`
/// nil for one that left it.
public struct ItemStatusFrame: Decodable, Equatable, Sendable {
    public let v: String
    public let itemRef: String
    public let from: String?
    public let to: String?
    public let stateVersion: Int
}

/// A server-push `telemetry` frame (SPEC §5.4.1): `data` is the §10.1 shape.
public struct TelemetryFrame: Decodable, Equatable, Sendable {
    public let v: String
    public let data: Telemetry
}

/// A server-push `levels` frame (v0.4.46 row 26), ten a second to a client
/// that subscribed with `levels`: every bus's peak since the last one, dBFS,
/// and the program's spectrum while the analyzer is on.
public struct LevelsFrame: Decodable, Equatable, Sendable {
    public let v: String
    public let busPeakDbfs: [String: Double]
    public let masterSpectrumDb: [Double]?

    public init(v: String = "0.3", busPeakDbfs: [String: Double], masterSpectrumDb: [Double]? = nil) {
        self.v = v
        self.busPeakDbfs = busPeakDbfs
        self.masterSpectrumDb = masterSpectrumDb
    }
}

/// A server-push `heard` frame (v0.4.46 row 85), to a client that subscribed
/// with `levels`: the words the operator has just said, as they were written.
public struct HeardFrame: Decodable, Equatable, Sendable {
    public struct Word: Decodable, Equatable, Sendable {
        public let word: String
        public let frame: Int
    }
    public let words: [Word]
    public let pause: Bool
}

/// A server-push `chat` frame (v0.4.46 row 48), to a client that subscribed
/// with `chat`: what the viewers wrote and what a moderator took away.
public struct ChatFrame: Decodable, Equatable, Sendable {
    public struct Message: Codable, Equatable, Sendable, Identifiable {
        public let id: String
        /// Its place among the messages and what was taken away.
        public let n: Int
        public let place: String
        public let author: String
        public let name: String
        public let text: String
        /// `host`, `moderator`, `vip` or `member`.
        public let role: String?
        /// What the viewer paid to say it, as the platform writes it.
        public let paid: String?

        public init(id: String, n: Int, place: String = "twitch", author: String, name: String, text: String, role: String? = nil, paid: String? = nil) {
            self.id = id
            self.n = n
            self.place = place
            self.author = author
            self.name = name
            self.text = text
            self.role = role
            self.paid = paid
        }
    }

    public struct Room: Decodable, Equatable, Sendable {
        public let place: String
        public let channel: String
        /// `joining`, `open` or `away`.
        public let state: String
        public let why: String?

        public init(place: String = "twitch", channel: String, state: String, why: String? = nil) {
            self.place = place
            self.channel = channel
            self.state = state
            self.why = why
        }
    }

    /// Taken away: a message, an author's, or a whole place's (`twitch:*`),
    /// as far as they came before it.
    public struct Gone: Decodable, Equatable, Sendable {
        public let key: String
        public let n: Int

        public init(key: String, n: Int) {
            self.key = key
            self.n = n
        }

        public func takes(_ m: Message) -> Bool { m.n < n && [m.id, m.author, m.place + ":*"].contains(key) }
    }

    public let v: String
    /// `add` is all there is.
    public let fresh: Bool
    public let rooms: [Room]
    /// The key for YouTube's chat is kept, and need not be given again.
    public let keyed: Bool
    public let add: [Message]
    public let gone: [Gone]

    public init(v: String = "0.3", fresh: Bool = false, rooms: [Room], keyed: Bool = false, add: [Message] = [], gone: [Gone] = []) {
        self.v = v
        self.fresh = fresh
        self.rooms = rooms
        self.keyed = keyed
        self.add = add
        self.gone = gone
    }

    public func takes(_ m: Message) -> Bool { gone.contains { $0.takes(m) } }
}

/// Everything the server sends a client, told apart as §5.4.1 says: a frame
/// with a `requestId` is a response; a server-initiated frame has a `kind`.
public enum InboundFrame: Equatable, Sendable {
    case response(CommandResponse)
    case stateChange(StateChange)
    case telemetry(TelemetryFrame)
    case itemStatus(ItemStatusFrame)
    case levels(LevelsFrame)
    case chat(ChatFrame)
    case heard(HeardFrame)
    /// A server-initiated frame of a kind this shell does not read yet.
    case unknown(kind: String)

    public static func decode(_ data: Data) throws -> InboundFrame {
        let any = try JSONDecoder().decode(JSONValue.self, from: data)
        if any["requestId"] != nil {
            return .response(try JSONDecoder().decode(CommandResponse.self, from: data))
        }
        switch any["kind"]?.string {
        case "stateChange"?: return .stateChange(try JSONDecoder().decode(StateChange.self, from: data))
        case "telemetry"?: return .telemetry(try JSONDecoder().decode(TelemetryFrame.self, from: data))
        case "itemStatus"?: return .itemStatus(try JSONDecoder().decode(ItemStatusFrame.self, from: data))
        case "levels"?: return .levels(try JSONDecoder().decode(LevelsFrame.self, from: data))
        case "chat"?: return .chat(try JSONDecoder().decode(ChatFrame.self, from: data))
        case "heard"?: return .heard(try JSONDecoder().decode(HeardFrame.self, from: data))
        case let kind?: return .unknown(kind: kind)
        case nil:
            throw DecodingError.dataCorrupted(
                .init(codingPath: [], debugDescription: "a frame with neither requestId nor kind"))
        }
    }
}
