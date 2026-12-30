import CoreText
import Foundation
import NBEProtocol

/// What the viewers write (v0.4.46 row 48), kept apart from `ShellModel` so
/// that a busy chat redraws its own pane and nothing else.
@MainActor
public final class ChatLog: ObservableObject {
    /// Oldest first.
    @Published public private(set) var messages: [ChatFrame.Message] = []
    @Published public private(set) var rooms: [ChatFrame.Room] = []
    /// The key for YouTube's chat is kept by the control plane.
    @Published public private(set) var keyed = false
    public nonisolated static let held = 200
    /// What was taken away, for the messages that are no longer listed.
    private(set) var gone: [ChatFrame.Gone] = []
    private nonisolated static let goneHeld = 500

    public init() {}

    /// Whether a moderator took it away.
    func took(_ m: ChatFrame.Message) -> Bool { gone.contains { $0.takes(m) } }

    /// Where each place's part of the list was last told anew. What was
    /// written before it and is not in it may have been taken away unheard.
    private var since: [String: Int] = [:]
    private var anew = 0
    /// The highest number heard of.
    private var newest = 0

    /// Whether it may be put on the air, listed still or not.
    func mayUse(_ m: ChatFrame.Message) -> Bool { !took(m) && m.n >= since[m.place] ?? anew }

    /// The message lined up: the next press on it puts it on the air (row 78).
    /// A stranger's words are looked at once more before everybody reads them.
    @Published public private(set) var ready: String?
    private var readySince = Date.distantPast
    /// Two presses quicker than this are one, by a hand used to double-clicks.
    nonisolated static let again = 0.4

    /// A press on `m`: true when it goes on the air, else it is lined up.
    public func press(_ m: ChatFrame.Message, now: Date = Date()) -> Bool {
        guard ready == m.id else {
            (ready, readySince) = (m.id, now)
            return false
        }
        guard now.timeIntervalSince(readySince) >= Self.again else { return false }
        ready = nil
        return true
    }

    /// True when there was one.
    @discardableResult
    public func letGo() -> Bool {
        guard ready != nil else { return false }
        ready = nil
        return true
    }

    /// True when it brought something not read before.
    @discardableResult
    public func heard(_ frame: ChatFrame) -> Bool {
        gone = (gone + frame.gone.filter { !gone.contains($0) }).suffix(Self.goneHeld)
        let last = messages.last?.n ?? 0
        if frame.fresh {
            // A gap in one place says nothing for the other's messages.
            var first: [String: Int] = [:]
            for m in frame.add where first[m.place] == nil { first[m.place] = m.n }
            let before = since, last = anew
            anew = max(anew, newest + 1)
            since = first.reduce(into: [:]) { $0[$1.key] = max(before[$1.key] ?? last, $1.value) }
        }
        newest = max(newest, frame.add.map(\.n).max() ?? 0, frame.gone.map(\.n).max() ?? 0)
        let known = Set(messages.map(\.id))
        let new = frame.add.filter { !known.contains($0.id) && !frame.takes($0) }
        let next = ((frame.fresh ? frame.add : messages + new).filter { !frame.takes($0) }).suffix(Self.held)
        if Array(next) != messages { messages = Array(next) }
        if let ready, !messages.contains(where: { $0.id == ready }) { self.ready = nil }
        if frame.rooms != rooms { rooms = frame.rooms }
        if frame.keyed != keyed { keyed = frame.keyed }
        return new.contains { $0.n > last }
    }
}

/// The chat as the top bar has it.
public struct ChatGlance: Equatable, Sendable {
    public var rooms: [ChatFrame.Room]
    /// Something was written since the operator last had the chat open.
    public var new = false

    public init(rooms: [ChatFrame.Room] = [], new: Bool = false) {
        self.rooms = rooms
        self.new = new
    }
}

/// The places whose chat can be read, and what the operator is told of them.
public enum ChatPlaces {
    public static let all = ["youtube", "twitch"]

    public static func title(_ place: String) -> String { place == "youtube" ? "YouTube" : place == "twitch" ? "Twitch" : place }

    /// Before a message, while more than one place is read.
    public static func short(_ place: String) -> String { place == "youtube" ? "YT" : place == "twitch" ? "TW" : place }

    /// The one to speak of: a chat that is away, then one that is not there yet.
    public static func telling(_ rooms: [ChatFrame.Room]) -> ChatFrame.Room? {
        rooms.first { $0.state != "open" && $0.state != "joining" } ?? rooms.first { $0.state == "joining" }
    }

    /// How it is, when there is something to say.
    public static func words(_ room: ChatFrame.Room?) -> String? {
        guard let room, room.state != "open" else { return nil }
        if room.state == "joining" { return room.why ?? "Joining \(title(room.place))\u{2026}" }
        return (room.why ?? "\(title(room.place))'s chat is away") + ". It is tried again"
    }

    /// What is typed, as a command; nil when nothing was. A key alone keeps
    /// the channel there is.
    public static func save(_ place: String, typed: String, key: String, room: ChatFrame.Room?) -> ShellCommand? {
        let channel = typed.trimmingCharacters(in: .whitespacesAndNewlines), key = key.trimmingCharacters(in: .whitespacesAndNewlines)
        if channel.isEmpty, key.isEmpty { return nil }
        return .chatSet(place: place, channel: channel.isEmpty ? room?.channel ?? "" : channel, key: key.isEmpty ? nil : key)
    }

    /// Why it could not be set, in the operator's words. `keyed`: with a key.
    public static func refused(_ place: String, _ e: ErrorBody?, keyed: Bool) -> String {
        switch (e?.code, place) {
        case ("E_BAD_PAYLOAD", "youtube") where !keyed: "YouTube's chat takes a key of your own as well: see below"
        case ("E_BAD_PAYLOAD", "youtube"): "Not a YouTube channel: its name begins with @, or give its address"
        case ("E_BAD_PAYLOAD", _): "Not a Twitch channel: its name is what follows twitch.tv/"
        default: e?.message ?? "It could not be set"
        }
    }

    public static func help(_ place: String) -> String {
        place == "youtube"
            ? "The key is from Google, and free: console.cloud.google.com, a new project, switch on \u{201C}YouTube Data API v3\u{201D}, then Credentials, Create credentials, API key. It reads about five hours of chat a day, and can write nothing. A stream that is not public is read by its own address"
            : "Nothing else is needed: Twitch's chat is read without an account"
    }
}

/// Which messages a pane has room for: no scrolling, the newest at the foot.
public enum ChatRows {
    /// The last ones before `end` that fit whole; one at least.
    public static func fit(_ heights: [Double], in height: Double, end: Int) -> Range<Int> {
        var from = min(end, heights.count), left = height
        let end = from
        while from > 0, heights[from - 1] <= left || from == end {
            from -= 1
            left -= heights[from]
        }
        return from..<end
    }

    /// Where the page after the one that ends at `end` ends.
    public static func later(_ heights: [Double], in height: Double, end: Int) -> Int {
        var to = min(end, heights.count), left = height
        let first = to
        while to < heights.count, heights[to] <= left || to == first {
            left -= heights[to]
            to += 1
        }
        return to
    }

    /// Where a list that stands still at message `n` ends: at the oldest there
    /// is when `n` is held no more.
    public static func end(_ messages: [ChatFrame.Message], upTo n: Int?) -> Int {
        n.flatMap { n in messages.firstIndex { $0.n > n } }.map { max(1, $0) } ?? messages.count
    }
}

/// The letters the show's own fonts can draw. The render node draws with no
/// other (SPEC §6.5): what they lack would be an empty box on the air.
public enum ShowLetters {
    public static func of(packagePath: String?) -> CharacterSet? {
        struct Manifest: Decodable {
            struct Asset: Decodable { let kind: String?, source: String? }
            let assets: [Asset]?
        }
        guard let packagePath else { return nil }
        let root = URL(fileURLWithPath: packagePath).standardizedFileURL.resolvingSymlinksInPath()
        guard let data = try? Data(contentsOf: root.appendingPathComponent("manifest.json")),
              let manifest = try? JSONDecoder().decode(Manifest.self, from: data) else { return nil }
        var all: CharacterSet?
        for a in manifest.assets ?? [] where a.kind == "font" {
            guard let source = a.source else { continue }
            let file = root.appendingPathComponent(source).standardizedFileURL.resolvingSymlinksInPath()
            // A show can come from anyone: only its own files are opened.
            guard file.path.hasPrefix(root.path + "/"),
                  let faces = CTFontManagerCreateFontDescriptorsFromURL(file as CFURL) as? [CTFontDescriptor] else { continue }
            for face in faces {
                let set = CTFontCopyCharacterSet(CTFontCreateWithFontDescriptor(face, 12, nil)) as CharacterSet
                all = all?.union(set) ?? set
            }
        }
        return all
    }
}

/// Somebody's words made ready for the air.
public enum AirWords {
    /// More is not read in the time a graphic is up.
    public static let most = 200

    /// Without the pictures in it, which the show's letters do not have; nil
    /// when that leaves nothing, or when letters would be missing too: it
    /// would no longer be what they wrote.
    public static func of(_ text: String, letters: CharacterSet?) -> String? {
        var out = ""
        for c in text.precomposedStringWithCanonicalMapping {
            if let drawn = drawn(c, letters) { out += drawn } else if isPicture(c) || !(c.isLetter || c.isNumber) { out += " " } else { return nil }
        }
        let words = out.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        guard words.contains(where: { $0.isLetter || $0.isNumber || $0.isPunctuation || $0.isSymbol }) else { return nil }
        guard words.count > most else { return words }
        let head = words.prefix(most - 1)
        let cut = head.lastIndex(of: " ").map { head[..<$0] } ?? head
        return (cut.count > most / 2 ? cut : head) + "…"
    }

    /// A name with what can be drawn of it: Twitch puts the login, plain
    /// letters, beside one in letters of its own.
    public static func name(_ name: String, letters: CharacterSet?) -> String {
        let kept = name.precomposedStringWithCanonicalMapping.compactMap { drawn($0, letters) }.joined().trimmingCharacters(in: .whitespaces)
        return kept.hasPrefix("(") && kept.hasSuffix(")") ? String(kept.dropFirst().dropLast()) : kept
    }

    private static func isPicture(_ c: Character) -> Bool {
        c.unicodeScalars.first.map { !$0.isASCII && $0.properties.isEmoji } ?? false
    }

    /// `c` as it can be drawn: with no mark it has no letter for.
    private static func drawn(_ c: Character, _ letters: CharacterSet?) -> String? {
        if c.isWhitespace { return " " }
        let scalars = Array(c.unicodeScalars)
        guard let letters else { return isPicture(c) ? nil : String(scalars[0]) + String(String.UnicodeScalarView(scalars.dropFirst().filter { !$0.properties.isVariationSelector })) }
        guard letters.contains(scalars[0]) else { return nil }
        return String(String.UnicodeScalarView(scalars.filter { letters.contains($0) && !$0.properties.isVariationSelector }))
    }
}

/// A message as a graphic: the show's headline, the words in it and who wrote
/// them under it. A press, a drag and KEEP then do what they do with any
/// other kept graphic.
public enum ChatGraphic: Equatable, Sendable {
    case page(GraphicPage)
    /// Why it cannot go on the air.
    case cannot(String)

    public static func of(_ m: ChatFrame.Message, show: ShowStateView?, letters: CharacterSet?) -> ChatGraphic {
        guard let t = show?.templates?.first(where: { $0.kind == "lowerThirdHeadline" }) else {
            return .cannot("This show has no headline graphic to show it in")
        }
        guard let words = AirWords.of(m.text, letters: letters) else { return .cannot("The show's font has no letters for it") }
        let name = AirWords.name(m.name, letters: letters)
        let fields = GraphicControl.fields(t).map(\.name)
        return .page(GraphicPage(templateId: t.id, values: fields.count > 1 ? [fields[0]: words, fields[1]: name]
            : [fields[0]: name.isEmpty ? words : "\(name): \(words)"]))
    }

    public var page: GraphicPage? { if case .page(let p) = self { p } else { nil } }
}

/// A message the operator put up, gave to a scene or kept, and the graphic it
/// is. Saved beside the kept graphics, so that a board that was closed
/// meanwhile still takes away what a moderator did.
struct ChatUse: Codable, Equatable {
    let message: ChatFrame.Message
    let page: GraphicPage
    /// A moderator took the message away.
    var gone = false

    private static func key(_ packagePath: String?) -> String? { packagePath.map { "nbe.chatGraphics." + $0 } }

    static func load(packagePath: String?, from defaults: UserDefaults) -> [ChatUse] {
        guard let key = key(packagePath), let data = defaults.data(forKey: key) else { return [] }
        return (try? JSONDecoder().decode([ChatUse].self, from: data)) ?? []
    }

    static func save(_ uses: [ChatUse], packagePath: String?, to defaults: UserDefaults) {
        guard let key = key(packagePath) else { return }
        if uses.isEmpty { defaults.removeObject(forKey: key) } else if let data = try? JSONEncoder().encode(uses) { defaults.set(data, forKey: key) }
    }
}

enum TakeDown {
    /// How often one command is sent before the others go on without it, and
    /// how often it may find its way taken: ten seconds and more.
    static let tries = 5, waits = 50

    /// Sends what `commands` names, one at a time, until it names nothing.
    /// `send` is false when it was not sent at all: another of its name is on
    /// its way, or it cannot be. The others come in between. False when
    /// something is still named in the end.
    @MainActor
    static func until(_ commands: () -> [ShellCommand], pause: Duration = .milliseconds(200), send: (ShellCommand) async -> Bool) async -> Bool {
        var sent: [ShellCommand] = [], held: [ShellCommand] = []
        func count(_ c: ShellCommand, _ list: [ShellCommand]) -> Int { list.filter { $0 == c }.count }
        func turns(_ c: ShellCommand) -> Int { count(c, sent) + count(c, held) }
        while let command = commands().filter({ count($0, sent) < tries && count($0, held) < waits }).min(by: { turns($0) < turns($1) }) {
            if turns(command) > 0 { try? await Task.sleep(for: pause) }
            if await send(command) { sent.append(command) } else { held.append(command) }
        }
        return commands().isEmpty
    }
}

extension GraphicPage {
    /// What takes these words off the air and out of the scenes they come with.
    func takeAway(_ show: ShowStateView?) -> [ShellCommand] {
        let over = isOverEveryScene(show) ? show?.templates?.first { $0.id == templateId }.map { [GraphicControl.hide($0)] } ?? [] : []
        return over + (show?.rundown?.items ?? []).filter { isWith($0.id, show) }.map { .rundownGraphic(itemId: $0.id, templateId: templateId, fields: nil) }
    }
}
