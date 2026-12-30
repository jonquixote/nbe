import Foundation
import NBEProtocol

// A slideshow on the board (v0.4.46 row 62; sheet 1 A10: "auto/manual advance,
// transition, loop, hide-when-done"). Its row in the Scene list says which of
// its pictures is up and takes it one on or back; open, it has them all to
// look at, to press and to put in another order. The views only draw it.

public enum Slideshow {
    /// What the monitor has of it.
    public enum Now: Equatable, Sendable {
        /// It is not on a monitor, or is hidden there.
        case away
        /// This one of its pictures, from 0.
        case picture(Int)
        /// None: it is done and hides, or its pictures are not there yet.
        case none
    }

    public static func now(_ row: ElementRow, in scene: InspectedScene, show: ShowStateView?) -> Now {
        guard let slides = row.slides, let at = show?.slides?.first(where: { $0.on == (scene.live ? "view" : "preview") && $0.sceneId == scene.id && $0.elementId == row.id })
        else { return .away }
        return slides.pictures.firstIndex { $0.id == at.assetId }.map(Now.picture) ?? .none
    }

    /// "2 of 7", and what its row says when it is on no monitor.
    public static func words(_ now: Now, _ slides: ShowStateView.Slides) -> String {
        let count = slides.pictures.count
        return switch now {
        case .away: count == 1 ? "1 picture" : "\(count) pictures"
        case .picture(let i): "\(i + 1) of \(count)"
        case .none: slides.hideWhenDone ? "done" : "– of \(count)"
        }
    }

    // MARK: On and back

    public static func step(_ by: Int, _ row: ElementRow, in scene: InspectedScene) -> ShellCommand {
        .slidesStep(elementId: row.id, scope: scene.id, .by(by))
    }

    public static func go(to picture: String, _ row: ElementRow, in scene: InspectedScene) -> ShellCommand {
        .slidesStep(elementId: row.id, scope: scene.id, .picture(picture))
    }

    // MARK: Its pictures

    /// `picture` in front of the one at `gap`; nil where it is there already.
    public static func move(_ picture: String, to gap: Int, _ row: ElementRow, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand? {
        guard var ids = row.slides?.pictures.map(\.id), let at = ids.firstIndex(of: picture), (0...ids.count).contains(gap), gap != at, gap != at + 1 else { return nil }
        ids.remove(at: at)
        ids.insert(picture, at: gap > at ? gap - 1 : gap)
        return set(.init(pictures: ids.map { .has($0) }), row, rows: rows, in: scene)
    }

    /// Without `picture`; its last one takes the slideshow with it.
    public static func takeOut(_ picture: String, _ row: ElementRow, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand {
        let left = (row.slides?.pictures ?? []).map(\.id).filter { $0 != picture }
        return left.isEmpty ? Layers.takeOut(row.id, rows: rows, in: scene) : set(.init(pictures: left.map { .has($0) }), row, rows: rows, in: scene)
    }

    /// More of them after the ones it has.
    public static func add(_ files: [ShellCommand.Picture], to row: ElementRow, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand {
        set(.init(pictures: (row.slides?.pictures ?? []).map { .has($0.id) } + files), row, rows: rows, in: scene)
    }

    /// What a right-click on one of its pictures offers.
    public static func menu(_ picture: String, _ row: ElementRow, rows: [ElementRow], in scene: InspectedScene) -> [SceneMenu.Choice] {
        let ids = (row.slides?.pictures ?? []).map(\.id)
        guard let at = ids.firstIndex(of: picture) else { return [] }
        let to = { (title: String, gap: Int, not: String) in
            let command = move(picture, to: gap, row, rows: rows, in: scene)
            return SceneMenu.Choice(title: title, command: command ?? go(to: picture, row, in: scene), not: command == nil ? not : nil)
        }
        return [
            to("Move Earlier", at - 1, "it is the first"),
            to("Move Later", at + 2, "it is the last"),
            to("Make It the First", 0, "it is the first"),
            .init(title: "Take Out of the Slideshow", command: takeOut(picture, row, rows: rows, in: scene)),
        ]
    }

    private static func set(_ slides: ShellCommand.SlidesChange, _ row: ElementRow, rows: [ElementRow], in scene: InspectedScene) -> ShellCommand {
        .sceneSet(sceneId: scene.id, elements: Layers.contents(rows).map { $0 == .has(row.id) ? .slides(row.id, slides) : $0 })
    }

    // MARK: How it goes

    /// One of the keys under its pictures: a word, and what it can be instead.
    public struct Setting: Equatable, Sendable, Identifiable {
        public let word: String
        /// Over its choices.
        public let title: String
        public let choices: [Choice]
        public var id: String { title }
        public struct Choice: Equatable, Sendable, Identifiable {
            public let title: String
            public let on: Bool
            public let command: ShellCommand
            public var id: String { title }
        }
    }

    /// How long a picture stays, for a press.
    static let times = [3.0, 5, 8, 10, 15, 30, 60]

    public static func settings(_ row: ElementRow, rows: [ElementRow], in scene: InspectedScene) -> [Setting] {
        guard let s = row.slides else { return [] }
        let choice = { (title: String, on: Bool, change: ShellCommand.SlidesChange) in
            Setting.Choice(title: title, on: on, command: set(change, row, rows: rows, in: scene))
        }
        // One the show was written with is among them.
        let times = Set(times + [s.seconds]).sorted()
        let ways: [(String, String, String)] = [("cut", "CUT", "Cut"), ("mix", "MIX", "Mix"), ("slide", "SLIDE", "Slide in from the Right")]
        return [
            Setting(word: s.byHand ? "BY HAND" : "\(say(s.seconds)) SEC", title: "Each Picture Stays",
                    choices: times.map { choice("\(say($0)) Seconds", !s.byHand && $0 == s.seconds, .init(seconds: $0, byHand: false)) }
                        + [choice("Until You Press ›", s.byHand, .init(byHand: true))]),
            Setting(word: ways.first { $0.0 == s.change }?.1 ?? s.change.uppercased(), title: "The Next One Comes By",
                    choices: ways.map { way in choice(way.2, way.0 == s.change, .init(change: way.0)) }),
            Setting(word: s.loop ? "REPEATS" : s.hideWhenDone ? "HIDES" : "STOPS", title: "After the Last One", choices: [
                choice("Start Again with the First", s.loop, .init(loop: true)),
                choice("Stay on the Last One", !s.loop && !s.hideWhenDone, .init(loop: false, hideWhenDone: false)),
                choice("Hide the Slideshow", !s.loop && s.hideWhenDone, .init(loop: false, hideWhenDone: true)),
            ]),
            Setting(word: s.fill ? "FILLED" : "WHOLE", title: "A Picture of Another Shape", choices: [
                choice("Is Seen Whole", !s.fill, .init(fill: false)),
                choice("Fills the Place, Cut Off at the Edges", s.fill, .init(fill: true)),
            ]),
        ]
    }

    private static func say(_ seconds: Double) -> String {
        seconds == seconds.rounded() ? String(Int(seconds)) : String((seconds * 10).rounded() / 10)
    }

    // MARK: The room its pictures have

    public static let pictureWidth = 46.0, pictureHeight = 26.0

    /// Which of `count` pictures are drawn in `width`, a page at a time, with
    /// `at` among them; `turned` pages on from there by hand.
    public static func page(count: Int, at: Int?, width: Double, turned: Int) -> ElementInspector.Page {
        let all = Int(width / pictureWidth)
        let capacity = count <= all ? all : Int((width - 2 * turnWidth) / pictureWidth)
        return ElementInspector.page(count: count, capacity: capacity, asked: (at ?? 0) / max(1, capacity) + turned)
    }

    public static let turnWidth = 16.0

    /// What files let go together make: one after the other each, or, where
    /// one thing is wanted, the pictures among them one slideshow.
    public enum Given: Equatable, Sendable {
        case one(URL)
        case slideshow([URL])
    }

    public static func given(_ files: [URL]) -> [Given] {
        let pictures = files.filter { MediaFiles.kind($0) == .picture }
        guard pictures.count > 1 else { return files.map(Given.one) }
        return files.compactMap { f in
            if f == pictures[0] { return .slideshow(pictures) }
            return pictures.contains(f) ? nil : .one(f)
        }
    }

    /// What it is for that files are brought to the Scene list.
    public enum Use: Equatable, Sendable {
        /// Into the scene: a video by itself, several pictures as a slideshow.
        case scene
        case slideshow
        /// Into this slideshow of it.
        case into(String)
        /// Over a shoulder, in a frame (v0.4.46 row 69).
        case shoulder
        /// Behind this element of it, whose wall is taken out (v0.4.46 row 86).
        case behind(String)
    }

    /// What a new one's scene is called.
    public static func name(in show: ShowStateView?) -> String {
        let names = Set((show?.scenes ?? []).compactMap(\.name))
        return (1...).lazy.map { $0 == 1 ? "Slideshow" : "Slideshow \($0)" }.first { !names.contains($0) }!
    }
}
