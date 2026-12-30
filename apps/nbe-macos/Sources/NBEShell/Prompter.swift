import Foundation
import NBEProtocol

// What the presenter reads, under the camera (v0.4.46 row 89; sheet 3 A9). It
// is one text file. A line that begins with # and a scene's name begins that
// scene's words, so the text is at the right place when the scene goes on air.

public struct Script: Equatable, Sendable {
    public struct Part: Equatable, Sendable {
        public let name: String
        /// Where its heading begins, and where its words do: characters as
        /// NSString counts them, since a text view is asked by them.
        public let heading: Int
        public let words: Int
    }

    public let text: String
    public let parts: [Part]
    /// How many words there are to say; a heading is not said.
    public let count: Int

    public init(_ text: String) {
        self.text = text
        var (parts, count, at) = ([Part](), 0, 0)
        let all = text as NSString
        while at < all.length {
            let line = all.lineRange(for: NSRange(location: at, length: 0))
            at = NSMaxRange(line)
            let words = all.substring(with: line)
            if let name = Self.heading(words) {
                parts.append(Part(name: name, heading: line.location, words: at))
            } else {
                count += words.split(whereSeparator: \.isWhitespace).count
            }
        }
        (self.parts, self.count) = (parts, count)
    }

    /// "## Guest ##" names Guest, as in Markdown; "#hashtag" names nothing.
    static func heading(_ line: String) -> String? {
        let marks = line.prefix { $0 == "#" }
        guard (1...6).contains(marks.count), line.dropFirst(marks.count).first?.isWhitespace == true else { return nil }
        var name = line.dropFirst(marks.count).trimmingCharacters(in: .whitespacesAndNewlines)
        while name.hasSuffix("#") { name.removeLast() }
        name = name.trimmingCharacters(in: .whitespaces)
        return name.isEmpty ? nil : name
    }

    /// The part of a scene that has gone on air, read last at `reading`. One
    /// that comes more than once in the show has its own words each time: the
    /// next of that name is meant, and after the last the first again. One
    /// whose words are not begun yet is the next.
    public func part(of scene: String, reading: Int) -> Part? {
        let wanted = Self.plain(scene)
        let its = parts.filter { Self.plain($0.name) == wanted }
        return its.first { $0.words > reading } ?? its.first
    }

    private static func plain(_ name: String) -> String {
        name.split(whereSeparator: \.isWhitespace).joined(separator: " ").folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
    }

    /// A new one for a show: every scene's name, with room under it.
    public static func empty(for show: ShowStateView?) -> String {
        let names = (show?.rundown?.items ?? []).map { "# \(RunningOrder.name($0, show: show))\n\n" }
        return names.isEmpty ? "\n" : names.joined(separator: "\n")
    }
}

/// How fast the words go, and how large they are.
public struct PrompterLook: Equatable, Codable, Sendable {
    /// Words a minute. News is read at 150 to 170; most people talk at less.
    public var pace = 140
    public var letters = 34
    /// The text goes on while the presenter talks and waits while they do not.
    public var withVoice = true

    public static let paces = 60...240
    public static let sizes = 20...64

    public init() {}

    public func paced(_ by: Int) -> Self { with { $0.pace = (pace + by).clamped(to: Self.paces) } }
    public func sized(_ by: Int) -> Self { with { $0.letters = (letters + by).clamped(to: Self.sizes) } }
    private func with(_ change: (inout Self) -> Void) -> Self {
        var it = self
        change(&it)
        return it
    }

    /// Points a second: at the pace, all the words take all the height.
    public func speed(words: Int, height: Double) -> Double {
        words == 0 ? 0 : height * Double(pace) / 60 / Double(words)
    }
}

private extension Int {
    func clamped(to r: ClosedRange<Int>) -> Int { Swift.min(Swift.max(self, r.lowerBound), r.upperBound) }
}

/// Whether the presenter is talking, by the microphone's level as the mix has
/// it: a muted one is not talking. Every room has its own quiet, and it is
/// learned: the lowest level lately. A voice is well above it.
public struct TalkingNow: Equatable, Sendable {
    /// dB a voice is above the room; and the least that is ever a voice.
    static let above = 12.0
    static let least = -50.0
    /// A room is never taken to be louder than this: somebody who talks on
    /// and on without a breath is not the room.
    static let loudest = -40.0
    /// How fast it is learned that a room has become louder, dB a second.
    static let learns = 0.5
    /// Between two words, and at a comma, one is still talking.
    static let breath = 0.6

    private var room = -90.0
    private var last: Double?
    private var heard: Double?

    public init() {}

    /// `now` in seconds of any clock that only goes on.
    public mutating func hears(_ dbfs: Double, now: Double) -> Bool {
        let gone = last.map { max(0, now - $0) } ?? 0
        room = min(dbfs, Self.loudest, last == nil ? dbfs : room + Self.learns * gone)
        last = now
        if dbfs >= max(Self.least, room + Self.above) { heard = now }
        return heard.map { now - $0 <= Self.breath } ?? false
    }
}

/// Where the text is, as it goes by.
public struct Rolling: Equatable, Sendable {
    /// Points from the top of the text to the line that is read.
    public private(set) var at = 0.0
    /// Points a second, now: it starts and stops as a hand would do it.
    private var speed = 0.0
    /// Where it is being taken: another scene's words.
    public private(set) var target: Double?

    static let easing = 0.25
    static let jump = 0.35

    public init() {}

    public mutating func go(to y: Double) { target = max(0, y) }
    /// Put there by the hand.
    public mutating func put(_ y: Double) { (at, target, speed) = (max(0, y), nil, 0) }

    /// `dt` seconds on. `speed` is what it goes at while it goes; 0 to wait.
    public mutating func step(_ dt: Double, speed wanted: Double, end: Double) {
        guard dt > 0 else { return }
        if let target {
            // Most of the way at once, and softly there.
            at += (target - at) * min(1, dt / Self.jump * 3)
            if abs(target - at) < 0.5 { (at, self.target) = (target, nil) }
            speed = 0
            return
        }
        speed += (wanted - speed) * min(1, dt / Self.easing)
        if wanted == 0, speed < 0.5 { speed = 0 }
        at = min(at + speed * dt, max(end, at))
    }

    public var isStill: Bool { speed == 0 && target == nil }
}

/// The script's file. What is typed is in it at once; what another program
/// writes into it is read at once.
public final class ScriptFile {
    public private(set) var url: URL
    /// As it is in the file, as far as this knows.
    private var kept: String
    private var changed: Date?

    /// A script is words: a film picked by mistake is not read into memory.
    static let most = 2_000_000

    public enum Not: Error, Equatable, LocalizedError {
        case tooLarge, notText
        public var errorDescription: String? {
            switch self {
            case .tooLarge: "That file is too large for a script"
            case .notText: "That file is not text"
            }
        }
    }

    public init(_ url: URL) throws {
        self.url = url
        kept = try Self.read(url)
        changed = Self.date(url)
    }

    /// A new one with `text` in it, in a folder that is made if need be. One
    /// that is there already is opened as it is.
    public static func make(_ url: URL, _ text: String) throws -> ScriptFile {
        if !FileManager.default.fileExists(atPath: url.path) {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try text.write(to: url, atomically: true, encoding: .utf8)
        }
        return try ScriptFile(url)
    }

    public var text: String { kept }

    /// The new text when somebody else has changed it, else nil.
    public func news() -> String? {
        let now = Self.date(url)
        guard now != changed else { return nil }
        changed = now
        guard let text = try? Self.read(url), text != kept else { return nil }
        kept = text
        return text
    }

    /// Write what was typed. Where somebody else has changed the file in the
    /// meantime both are kept: this one goes on in a file beside it, whose
    /// name is returned.
    @discardableResult
    public func write(_ text: String) throws -> String? {
        guard text != kept else { return nil }
        var beside: String?
        if FileManager.default.fileExists(atPath: url.path), try Self.read(url) != kept {
            url = Self.free(url)
            beside = url.lastPathComponent
        }
        try text.write(to: url, atomically: true, encoding: .utf8)
        (kept, changed) = (text, Self.date(url))
        return beside
    }

    private static func free(_ url: URL) -> URL {
        let (folder, name, kind) = (url.deletingLastPathComponent(), url.deletingPathExtension().lastPathComponent, url.pathExtension)
        for n in 2... {
            let other = folder.appendingPathComponent(kind.isEmpty ? "\(name) \(n)" : "\(name) \(n).\(kind)")
            if !FileManager.default.fileExists(atPath: other.path) { return other }
        }
        return url
    }

    private static func date(_ url: URL) -> Date? {
        (try? FileManager.default.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date
    }

    private static func read(_ url: URL) throws -> String {
        let size = (try FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int) ?? 0
        guard size <= most else { throw Not.tooLarge }
        let data = try Data(contentsOf: url)
        guard let text = String(data: data, encoding: .utf8) ?? (data.starts(with: [0xFF, 0xFE]) || data.starts(with: [0xFE, 0xFF]) ? String(data: data, encoding: .utf16) : nil),
              !text.contains("\0") else { throw Not.notText }
        return text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
    }

    /// Where the script of a show is that has been given none: in NBE's own
    /// folder, which needs nobody's permission, by the show's folder's name.
    public static func own(home: URL, package: String?) -> URL {
        let show = package.map { URL(fileURLWithPath: $0).lastPathComponent }.flatMap { $0.isEmpty || $0 == "/" ? nil : $0 } ?? "Script"
        return home.appendingPathComponent("scripts", isDirectory: true).appendingPathComponent(show + ".md")
    }
}
