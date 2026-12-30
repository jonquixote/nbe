import Foundation
import NBEProtocol

// Where the stream goes (v0.4.46 row 42; sheet 4 A1): YouTube, Twitch and a
// server of the operator's own, a key each in the STREAM panel, any of them at
// once. The views only draw it. A stream key goes one way, from the field to
// the control plane: nothing here has one to show.

public enum StreamPlaces {
    /// One place's key: its name, a word for how it is, and its light.
    public struct Line: Equatable, Sendable, Identifiable {
        public let id: String
        public let title: String
        public let word: String
        public let role: BoardRole
        public let light: LampLine
        public let on: Bool
        /// It has a stream key, or the address of its server.
        public let ready: Bool
        /// The stream is arriving there now: taking it away is an audience's end.
        public let live: Bool
        /// The operator's own server, by its name.
        public let host: String?
    }

    /// What a press of a place's key does.
    public enum Press: Equatable, Sendable {
        /// It has no key yet: the fields open.
        case keys
        case send(ShellCommand)
        /// Its audience would lose the picture: as END STREAM, twice.
        case arm(ShellCommand)
    }

    public static func title(_ id: String) -> String {
        switch id {
        case "youtube": "YouTube"
        case "twitch": "Twitch"
        default: "Custom"
        }
    }

    /// Nil from a control plane without places, and for a role that has no say
    /// in them.
    public static func lines(_ kept: [ShowStateView.StreamPlace]?, _ now: [StreamPlaceLine]?, stream: String?) -> [Line]? {
        kept?.map { p in
            let (word, role, light) = state(p, now ?? [], stream)
            return Line(id: p.place, title: title(p.place), word: word, role: role, light: light, on: p.on, ready: p.ready,
                        live: word == "live", host: p.host)
        }
    }

    /// Each place's own colour, while the show goes out there.
    static func lamp(_ place: String) -> Lamp {
        switch place {
        case "youtube": .red
        case "twitch": .purple
        default: .blue
        }
    }

    private static func state(_ p: ShowStateView.StreamPlace, _ now: [StreamPlaceLine], _ stream: String?) -> (String, BoardRole, LampLine) {
        guard p.ready else { return (p.place == "custom" ? "no address" : "no key", .neutral, .dark) }
        guard p.on else { return ("off", .neutral, .dark) }
        guard ["live", "starting", "reconnecting"].contains(stream ?? "") else { return ("ready", .neutral, .on(.gold)) }
        guard let it = now.first(where: { $0.id == p.place }) else {
            // Live with no place at all: started for an address of its own.
            return stream == "live" && now.isEmpty ? ("not used", .neutral, .dark) : ("starting", .neutral, .bead(.white))
        }
        if it.state == "live" { return ("live", .live, .running(lamp(p.place))) }
        switch it.trouble {
        case "refused": return ("refused", .warning, .on(.orange))
        case "unreachable": return ("no contact", .warning, .on(.orange))
        case "lost": return ("lost", .warning, .on(.orange))
        default: return ("starting", .neutral, .bead(.white))
        }
    }

    public static func press(_ line: Line) -> Press {
        guard line.ready else { return .keys }
        let command = ShellCommand.streamPlaceSet(place: line.id, on: !line.on)
        return line.live ? .arm(command) : .send(command)
    }

    public static func help(_ line: Line) -> String {
        let name = line.host ?? (line.id == "custom" ? "your own server" : line.title)
        guard line.ready else { return line.id == "custom" ? "Stream to a server of your own: press to give its address" : "Stream to \(name): press to paste its stream key" }
        if line.live { return "The stream is live at \(name). Press twice to end it there; the others go on" }
        return line.on ? "The stream goes to \(name). Press to leave it out" : "Press to stream to \(name) too"
    }

    /// Beside OFF with no place on, so that nobody waits for an audience that
    /// is not there: START STREAM goes to this Mac's own server, or is refused.
    public static func nowhere(_ lines: [Line]?, own: ShowStateView.StreamOwn?) -> String? {
        guard let lines, !lines.contains(where: \.on) else { return nil }
        return own?.thisMac == true ? "stays on this Mac" : "no place is on"
    }

    // MARK: The fields

    /// What saving a place's fields sends; nil with nothing to save. It is
    /// switched on with it, but never into a stream that runs: that is a
    /// press of its own.
    public static func save(_ id: String, address: String = "", key: String, streaming: Bool) -> ShellCommand? {
        let key = key.trimmingCharacters(in: .whitespacesAndNewlines), address = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty || !address.isEmpty else { return nil }
        // A new address without a key does not send the last one's key to it.
        return .streamPlaceSet(place: id, on: streaming ? nil : true, key: address.isEmpty || !key.isEmpty ? key : "",
                               url: address.isEmpty ? nil : address)
    }

    public static func forget(_ id: String) -> ShellCommand {
        .streamPlaceSet(place: id, on: false, key: "", url: id == "custom" ? "" : nil)
    }

    /// Where the platform keeps it.
    public static func whereToFind(_ id: String) -> String {
        switch id {
        case "youtube": "YouTube Studio, Go live, Stream: Stream key"
        case "twitch": "Twitch, Creator Dashboard, Settings, Stream: Primary Stream key"
        default: "rtmp:// or rtmps://, the server and its path. The key may be in it, or beside it"
        }
    }

    // MARK: Captions (v0.4.46 row 83)

    /// Beside a place's key while the captions go out: what it needs of the
    /// operator before the broadcast, for nobody else can see to it.
    public static func captionsNote(_ id: String, _ captions: StatusSnapshot.Captions?) -> String? {
        guard captions?.on == true, id == "youtube" else { return nil }
        return "For captions, before each broadcast: YouTube Studio, Stream settings, Closed captions on, Embedded 608/708, normal latency"
    }

    public static func captionsHelp(_ captions: StatusSnapshot.Captions) -> String {
        captions.on ? "Viewers can turn the show's captions on. Press to leave them out of the stream"
            : "Send the show's captions in the stream, for viewers to turn on. YouTube has to be told before the broadcast: see KEYS"
    }

    // MARK: Captions of what is said (v0.4.46 row 85)

    public enum Hearing: Equatable, Sendable {
        case off, starting, on
        /// It ended and is started again, or it is not on this Mac.
        case trouble(String)
    }

    public static func hearing(_ captions: StatusSnapshot.Captions, running: Bool) -> Hearing {
        guard captions.hear == true else { return .off }
        return switch captions.hears {
        case "on": .on
        case "missing": .trouble("It is not on this Mac yet. Fetch it once, in Terminal: ~/.nbe/bin/nbe-latest fetch-scribe")
        case "stopped": .trouble("It stopped, and is being started again. The show goes on without its captions")
        default: running ? .starting : .on
        }
    }

    public static func hearingHelp(_ hearing: Hearing) -> String {
        switch hearing {
        case .off: "Write down what you say, for the captions. It stays on this Mac"
        case .starting: "It is getting ready to hear you"
        case .on: "What you say becomes captions, in the stream and beside the recording. Press to stop. KEYS shows the last words"
        case .trouble(let why): why
        }
    }

    // MARK: Trouble

    /// Each place that is not taking the stream, in the notices; the others
    /// go on.
    static func notices(_ now: [StreamPlaceLine]?) -> [BoardBanner] {
        (now ?? []).compactMap { p in
            guard p.id != Self.thisMac, p.state != "live", let t = trouble(p) else { return nil }
            return BoardBanner(id: "stream.place.\(p.id)", role: .warning, title: "\(title(p.id).uppercased()): NO STREAM", detail: t)
        }
    }

    /// For the top bar: the first of them.
    static func trouble(_ now: [StreamPlaceLine]?) -> String? {
        (now ?? []).first { $0.id != thisMac && $0.state != "live" && trouble($0) != nil }.map { p in
            "\(p.id == "custom" ? "your server" : title(p.id)) \(p.trouble == "refused" ? "did not take it" : p.trouble == "lost" ? "was lost" : "is out of reach")"
        }
    }

    /// The show's own address, beside the places (§9.4): not the operator's to
    /// switch, and no trouble of theirs.
    static let thisMac = "show"

    private static func trouble(_ p: StreamPlaceLine) -> String? {
        let own = p.id == "custom"
        let name = own ? "Your server" : title(p.id)
        switch p.trouble {
        case "refused": return "\(name) did not take the stream. Check its \(own ? "address and its key" : "stream key"): KEYS, in STREAM."
        case "unreachable": return "\(name) cannot be reached. It is tried again and again."
        case "lost": return "The connection to \(own ? "your server" : name) was lost. It is tried again and again."
        default: return nil
        }
    }
}

/// The last words that were written down, for a line or two of the board.
@MainActor
public final class Spoken: ObservableObject {
    public nonisolated static let letters = 90
    @Published public private(set) var words = ""

    public init() {}

    public func heard(_ frame: HeardFrame) { words = Self.after(words, frame.words.map(\.word)) }

    nonisolated static func after(_ before: String, _ more: [String]) -> String {
        let all = ([before] + more).filter { !$0.isEmpty }.joined(separator: " ")
        guard all.count > letters else { return all }
        let tail = all.suffix(letters)
        return String(tail.firstIndex(of: " ").map { tail[tail.index(after: $0)...] } ?? tail)
    }
}
