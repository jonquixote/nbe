import CoreGraphics
import Foundation
import NBEProtocol

// A whole story put into the show in one step (v0.4.46 row 68; sheet 3 A7:
// "item formats as templates … adapt: template = item recipe in plain words").
// A kind of story is what viewers see from first to last. Its parts stand in
// that order on the desk, a headline is typed, the videos are chosen or let go
// on their part, and one press adds every scene of it. A kind is only where it
// begins: a part is added after any other, or taken out. You are seen in the
// scene you read from, as it is, not in one made anew. The view only draws it.

public struct Story: Equatable, Sendable {
    public enum Kind: String, CaseIterable, Sendable, Identifiable {
        case reading, over, said, report, guest

        public var id: String { rawValue }

        public var title: String {
            switch self {
            case .reading: "You, Reading"
            case .over: "You over a Video"
            case .said: "Video, They Speak"
            case .report: "A Report"
            case .guest: "A Guest"
            }
        }

        /// What viewers see, first to last.
        public var words: String {
            switch self {
            case .reading: "You read it, with its headline"
            case .over: "You read it, and go on talking while the video shows with its sound off"
            case .said: "You read it, talk over a video, and then somebody in a video speaks, with their name"
            case .report: "You read it in, and then a finished report plays with its sound"
            case .guest: "You read it in, then you and your guest, then your guest alone with their name"
            }
        }

        public var symbol: String {
            switch self {
            case .reading: "person.wave.2"
            case .over: "film"
            case .said: "quote.bubble"
            case .report: "play.rectangle"
            case .guest: "person.2"
            }
        }

        /// What it begins with.
        public var shape: [Shows] {
            switch self {
            case .reading: [.you]
            case .over: [.you, .over]
            case .said: [.you, .over, .speaks]
            case .report: [.you, .report]
            case .guest: [.you, .both, .guest]
            }
        }
    }

    /// What one part of a story shows.
    public enum Shows: String, CaseIterable, Equatable, Sendable, Identifiable {
        case you
        /// A video, a picture or a chart you talk over.
        case over
        /// A video in which somebody speaks.
        case speaks
        case report
        case both
        case guest

        public var id: String { rawValue }

        /// What it is called where a part is added.
        public var title: String {
            switch self {
            case .you: "You"
            case .over: "A Video You Talk Over"
            case .speaks: "A Video They Speak In"
            case .report: "A Finished Report"
            case .both: "You and Your Guest"
            case .guest: "Your Guest"
            }
        }

        public var symbol: String {
            switch self {
            case .you: "video"
            case .over: "speaker.slash"
            case .speaks, .report: "speaker.wave.2"
            case .both: "person.2"
            case .guest: "person.crop.circle"
            }
        }

        public var takesFiles: Bool { self == .over || self == .speaks || self == .report }
        /// A picture and a chart say nothing and play nothing: only what you talk over
        /// can be one.
        public var takesPictures: Bool { self == .over }
        /// Somebody else is seen in it, whose name is shown.
        public var names: Bool { self == .speaks || self == .guest }
    }

    /// What was chosen for a part: something the show has, or files of the Mac.
    public enum Chosen: Equatable, Sendable {
        case has(AddSource, MediaFiles.Kind)
        case files(Slideshow.Given)

        public var name: String {
            switch self {
            case .has(let s, _): s.name
            case .files(.one(let file)): MediaFiles.name(file)
            case .files(.slideshow(let files)): "\(files.count) pictures"
            }
        }

        var kind: MediaFiles.Kind {
            switch self {
            case .has(_, let kind): kind
            case .files(.one(let file)): MediaFiles.kind(file) ?? .picture
            case .files(.slideshow): .picture
            }
        }
        var isVideo: Bool { kind == .video }
    }

    /// One part, as it is put together.
    public struct Part: Equatable, Sendable {
        public var shows: Shows
        public fileprivate(set) var chosen: Chosen?
        /// Who is seen in it, and after a comma what they do.
        public var name = ""

        init(_ shows: Shows) { self.shows = shows }
    }

    /// Where it began.
    public private(set) var kind: Kind
    /// First to last.
    public var parts: [Part]
    public var headline = ""
    /// The scene you read from, picked by hand; nil for the one it would pick.
    public var scene: String?
    /// The guest picked by hand; nil for the show's first.
    public var guest: String?

    public init(_ kind: Kind = .reading) {
        self.kind = kind
        parts = kind.shape.map(Part.init)
    }

    /// As another kind: what was chosen and typed stays where there is a place for it.
    public mutating func begin(_ kind: Kind) {
        self.kind = kind
        parts = kind.shape.enumerated().map { i, shows in
            var part = Part(shows)
            guard parts.indices.contains(i) else { return part }
            if let was = parts[i].chosen, shows.takes(was) { part.chosen = was }
            part.name = parts[i].name
            return part
        }
    }

    public var shape: [Shows] { parts.map(\.shows) }
    public var title: String { shape == kind.shape ? kind.title : "Your Own Shape" }

    // MARK: Its shape, by hand

    /// The most places there are on the desk: a part each, and one for a name.
    public static let most = 8

    /// Whether there is room for that part, on a desk with that many places.
    public func has(roomFor shows: Shows, of most: Int = Self.most) -> Bool { Self.places(shape + [shows]) <= min(most, Self.most) }
    static func places(_ shape: [Shows]) -> Int { shape.count + shape.filter(\.names).count }

    public mutating func add(_ shows: Shows, after i: Int) {
        guard has(roomFor: shows), parts.indices.contains(i) else { return }
        parts.insert(Part(shows), at: i + 1)
    }

    public mutating func takeOut(_ i: Int) {
        guard parts.count > 1, parts.indices.contains(i) else { return }
        parts.remove(at: i)
    }

    // MARK: What it is made of

    /// Why a story cannot be added to this show; nil when it can.
    public static func not(_ show: ShowStateView?) -> String? { show?.rundown == nil ? "Open a show first" : nil }

    /// The scene you are seen in: the one picked, else the last one picked in
    /// this show, else the first with a camera and no guest. Nil when there is
    /// none: one of the camera alone is made.
    public func home(show: ShowStateView?, last: String?) -> ShowStateView.Scene? {
        let scenes = show?.scenes ?? []
        let has = { (id: String?) in scenes.first { $0.id == id } }
        return has(scene) ?? has(last) ?? scenes.first { Self.sees("camera", $0) && !Self.sees("guest", $0) }
    }

    private static func sees(_ kind: String, _ scene: ShowStateView.Scene, _ id: String? = nil) -> Bool {
        scene.elements?.contains { $0.visible && $0.source?.kind == kind && (id == nil || $0.source?.id == id) } == true
    }

    /// The guest it is with: the one picked, else the show's first, else a new one.
    public func who(show: ShowStateView?, inputs: [InputRow]) -> AddSource {
        let guests = Self.guests(show: show, inputs: inputs)
        return guests.first { $0.source == guest } ?? guests[0]
    }

    public static func guests(show: ShowStateView?, inputs: [InputRow]) -> [AddSource] {
        AddMenu.sources(show: show, inputs: inputs).joined().filter { $0.kind == .guest }
    }

    /// What is on a part: what it shows, or what is to be put there.
    public func words(_ part: Part, show: ShowStateView?, last: String?, inputs: [InputRow]) -> String {
        switch part.shows {
        case .you: home(show: show, last: last).map { $0.name ?? SoundName.of($0.id) } ?? "You"
        case .over: part.chosen?.name ?? "Video"
        case .speaks: part.chosen?.name ?? "They speak"
        case .report: part.chosen?.name ?? "Report"
        case .both: "You and \(who(show: show, inputs: inputs).name)"
        case .guest: who(show: show, inputs: inputs).name
        }
    }

    /// Nothing is missing in it.
    public static func isWhole(_ part: Part) -> Bool { !part.shows.takesFiles || part.chosen != nil }

    /// What it still needs, for the board to say; nil when it is whole.
    public var missing: String? {
        if let part = parts.first(where: { !Self.isWhole($0) }) {
            return part.shows == .over ? "Choose the video, the picture or the chart first" : part.shows == .report ? "Choose the report first" : "Choose the video they speak in first"
        }
        return shape.allSatisfy { $0 == .you } && Self.said(headline).isEmpty ? "Type a headline first" : nil
    }

    private static func said(_ s: String) -> String { s.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// The part under a hand at `at` while the desk is open in `tiles`: the
    /// scenes are out of sight, so nothing lands among them. Nil elsewhere.
    public func target(_ at: CGPoint, in tiles: CGRect, else other: SceneDrag.Target, takes: (Int) -> Bool) -> SceneDrag.Target {
        if tiles.contains(at) {
            return StoryDeskPlan.part(at: at, shape, in: tiles).flatMap { takes($0) ? .part($0) : nil } ?? .nowhere
        }
        return switch other {
        case .gap, .tile, .missing: .nowhere
        default: other
        }
    }

    /// Whether files in the hand can be that part, as far as they are known.
    public func takes(_ drag: FileDrag, at part: Int) -> Bool {
        guard drag.cannot == nil, parts.indices.contains(part), parts[part].shows.takesFiles else { return false }
        return parts[part].shows.takesPictures || drag.names.isEmpty || drag.names.count > drag.pictures
    }

    // MARK: Putting something into a part

    /// Whether `what` can be that part.
    public func takes(_ what: Chosen, at part: Int) -> Bool { parts.indices.contains(part) && parts[part].shows.takes(what) }

    @discardableResult
    public mutating func put(_ what: Chosen, at part: Int) -> Bool {
        guard takes(what, at: part) else { return false }
        parts[part].chosen = what
        return true
    }

    /// The same of something of the show in the hand; a guest is let go on
    /// a part a guest is in.
    public func with(_ source: AddSource, at part: Int, show: ShowStateView?) -> Story? {
        guard parts.indices.contains(part) else { return nil }
        var next = self
        switch (source.kind, parts[part].shows) {
        case (.guest, .both), (.guest, .guest): next.guest = source.source
        case (.media, _):
            guard next.put(.has(source, Self.kind(source, show)), at: part) else { return nil }
        default: return nil
        }
        return next
    }

    static func kind(_ source: AddSource, _ show: ShowStateView?) -> MediaFiles.Kind {
        MediaLibrary.tiles(show, rate: 1).first { $0.id == source.source }?.kind ?? .picture
    }

    /// What the show has that can be that part.
    public func choices(at part: Int, show: ShowStateView?) -> [AddSource] {
        MediaLibrary.sources(show).filter { takes(.has($0, Self.kind($0, show)), at: part) }
    }

    /// The files of the Mac it needs in the show's media folder, by part.
    public var files: [Int: Slideshow.Given] {
        Dictionary(uniqueKeysWithValues: parts.enumerated().compactMap { i, part in if case .files(let given)? = part.chosen { (i, given) } else { nil } })
    }

    // MARK: Adding it

    /// Every scene of it in front of `before` (nil: at the end of the show).
    /// `brought` is what became of `files`; nil when something is missing.
    public func add(show: ShowStateView?, last: String?, inputs: [InputRow], before: String?, brought: [Int: ShellCommand.SceneContent] = [:], seconds: Double? = nil) -> ShellCommand? {
        guard missing == nil, show?.rundown != nil else { return nil }
        let headline = Self.said(headline)
        let you = show?.cameraIds?.first ?? "cam1"
        let who = who(show: show, inputs: inputs)
        var scenes: [ShellCommand.StoryScene] = []
        for (i, part) in parts.enumerated() {
            let title = { (what: String) in headline.isEmpty ? what : "\(what): \(headline)" }
            var content = brought[i]
            if case .has(let source, _)? = part.chosen { content = .source(.media, source.source, box: nil) }
            if part.shows.takesFiles, content == nil { return nil }
            // The headline is up where the story begins, once.
            let graphic = i == parts.firstIndex { $0.shows == .you } ? headlineGraphic(show, seconds) : nil
            let named = part.shows.names ? Self.nameGraphic(part.name, show, seconds) : nil
            switch part.shows {
            case .you:
                if let home = home(show: show, last: last) {
                    scenes.append(.has(home.id, graphic: graphic))
                } else {
                    scenes.append(.made(name: title("You"), [.source(.camera, you, box: nil)], graphic: graphic))
                }
            case .over:
                let what = switch part.chosen?.kind {
                case .video: "Video"
                case .chart: "Chart"
                default: "Picture"
                }
                scenes.append(.made(name: title(what), [part.chosen?.isVideo == true ? .quiet(content!) : content!], graphic: nil))
            case .speaks:
                let speaker = Self.said(part.name.split(separator: ",").first.map(String.init) ?? "")
                scenes.append(.made(name: title(speaker.isEmpty ? "They speak" : speaker), [content!], graphic: named))
            case .report:
                scenes.append(.made(name: title("Report"), [content!], graphic: nil))
            case .both:
                if let own = show?.scenes?.first(where: { Self.sees("camera", $0) && Self.sees("guest", $0, who.source) }) {
                    scenes.append(.has(own.id, graphic: nil))
                } else {
                    scenes.append(.made(name: "You and \(who.name)", [.source(.camera, you, box: BoxPreset.left.box), .source(.guest, who.source, box: BoxPreset.right.box)], graphic: nil))
                }
            case .guest:
                if let own = show?.scenes?.first(where: { Self.sees("guest", $0, who.source) && !Self.sees("camera", $0) }) {
                    scenes.append(.has(own.id, graphic: named))
                } else {
                    scenes.append(.made(name: who.name, [.source(.guest, who.source, box: nil)], graphic: named))
                }
            }
        }
        return .rundownAdd(.story(scenes), before: before)
    }

    /// What goes in front of it, to be next: what comes after the one on the air.
    public static func next(show: ShowStateView?, viewItem: String?) -> String? {
        let items = show?.rundown?.items ?? []
        let after = items.firstIndex { $0.id == viewItem }.map { $0 + 1 } ?? 0
        return items.indices.contains(after) ? items[after].id : nil
    }

    private func headlineGraphic(_ show: ShowStateView?, _ seconds: Double?) -> ShellCommand.ItemGraphic? {
        Self.graphic("lowerThirdHeadline", [headline], show, seconds)
    }

    /// "Ana Ruiz, harbour master" is a name and what they do.
    private static func nameGraphic(_ name: String, _ show: ShowStateView?, _ seconds: Double?) -> ShellCommand.ItemGraphic? {
        let parts = name.split(separator: ",", maxSplits: 1).map(String.init)
        return graphic("lowerThirdName", parts, show, seconds)
    }

    private static func graphic(_ kind: String, _ words: [String], _ show: ShowStateView?, _ seconds: Double?) -> ShellCommand.ItemGraphic? {
        guard let t = show?.templates?.first(where: { $0.kind == kind }) else { return nil }
        let names = GraphicControl.fields(t).map(\.name)
        // With one field to fill, all of it is in that one.
        let given = names.count == 1 ? [words.joined(separator: ",")] : words
        guard let typed = GraphicControl.words(t, Dictionary(zip(names, given)) { a, _ in a }) else { return nil }
        return .init(templateId: t.id, fields: typed, seconds: seconds)
    }
}

/// Where things are on the desk: a line with the kind and the headline over
/// the story's parts, in the order they are seen, and the two keys that add it.
public enum StoryDeskPlan {
    /// NEXT and AT THE END.
    public static let key = 66.0
    public static let edge = 8.0
    public static let line = 28.0
    /// Between two parts, with the mark that one comes after the other; a long
    /// story stands closer together.
    public static func gap(_ shape: [Story.Shows]) -> Double { Story.places(shape) > 5 ? 8 : 16 }

    /// How many places a desk this wide has: each shows a mark and the
    /// beginning of a name.
    public static func most(in frame: CGRect) -> Int {
        let (narrowest, between) = (38.0, 8.0)
        let room: Double = frame.width - 2 * key - 2 * edge + between
        return min(Story.most, Int(room / (narrowest + between)))
    }

    /// The parts, each with the field for a name after it where it has one,
    /// in the scenes' place.
    public static func parts(_ shape: [Story.Shows], in frame: CGRect) -> (parts: [CGRect], names: [Int: CGRect]) {
        let (count, gap) = (Story.places(shape), gap(shape))
        let inner = frame.width - 2 * key - 2 * edge
        let width = max(0, (inner - Double(count - 1) * gap) / Double(max(1, count)))
        let height = max(0, frame.height - line - 3 * edge + 4)
        var x = frame.minX + edge
        func next() -> CGRect {
            defer { x += width + gap }
            return CGRect(x: x, y: frame.maxY - edge - height, width: width, height: height)
        }
        var (parts, names): ([CGRect], [Int: CGRect]) = ([], [:])
        for (i, shows) in shape.enumerated() {
            parts.append(next())
            if shows.names { names[i] = next() }
        }
        return (parts, names)
    }

    /// The part under the hand.
    public static func part(at p: CGPoint, _ shape: [Story.Shows], in frame: CGRect) -> Int? {
        parts(shape, in: frame).parts.firstIndex { $0.insetBy(dx: -gap(shape) / 2, dy: -edge).contains(p) }
    }
}

extension Story.Shows {
    func takes(_ what: Story.Chosen) -> Bool { takesFiles && (what.isVideo || takesPictures) }
}
