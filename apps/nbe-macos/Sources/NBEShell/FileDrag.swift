import CoreGraphics
import Foundation
import NBEProtocol

// A video, a picture or a chart dragged onto the board from the Mac (v0.4.46 rows 36 and 70).
// It lands where a scene's tile would (`SceneDrag`), and does there what that
// tile would do: among the scenes it is in the show, on the Preview it is next,
// on the View it goes on air.

/// Files in the hand.
public struct FileDrag: Equatable, Sendable {
    /// What they are called; none when the app they come from does not say.
    public let names: [String]
    /// Nothing among them can go in: why.
    public let cannot: String?
    /// How many of them are pictures: several, let go where one thing is
    /// wanted, are a slideshow (v0.4.46 row 62).
    public let pictures: Int
    /// A picture is among them, as far as is known.
    public var hasPictures: Bool { pictures > 0 || (names.isEmpty && cannot == nil) }
    /// The pointer, in the board's own coordinates.
    public var at: CGPoint

    public init(files: [URL], at: CGPoint) {
        let good = files.filter { MediaFiles.kind($0) != nil }
        names = good.map(MediaFiles.name)
        pictures = good.filter { MediaFiles.kind($0) == .picture }.count
        cannot = files.isEmpty || !good.isEmpty ? nil : files.count == 1 ? MediaFiles.cannot(files[0]).words : "None of these is a video, a picture or a chart"
        self.at = at
    }

    /// What the hand carries, in a few words.
    public var title: String {
        guard let first = names.first else { return cannot ?? "A video, a picture or a chart" }
        return names.count == 1 ? first : "\(first) and \(names.count - 1) more"
    }

    public func target(in layout: OperateLayout, show: ShowStateView?, viewItem: String?, previewItem: String?, previewOn: Bool) -> SceneDrag.Target {
        guard cannot == nil else { return .nowhere }
        let items = show?.rundown?.items ?? []
        if items.isEmpty, layout.tilesFrame.contains(at) { return .gap(0) }
        // On the tile of a scene whose file is missing, it is that file.
        if let i = items.indices.first(where: { SceneGrid.frame($0, count: items.count, in: layout.tilesFrame).contains(at) }),
           MissingFiles.of(items[i].media?.id, show).map(MissingFiles.canFind) == true { return .missing(i) }
        return Loose.target(at, in: layout, show: show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn)
    }

    /// The item they go in front of: where the light is, and from a monitor
    /// straight after what is on the air, as breaking news does.
    public static func before(_ target: SceneDrag.Target, items: [ShowStateView.Item], viewItem: String?) -> String? {
        let at: Int = if case .gap(let gap) = target { gap } else { items.firstIndex { $0.id == viewItem }.map { $0 + 1 } ?? 0 }
        return items.indices.contains(at) ? items[at].id : nil
    }

    /// What a lit monitor says, before the hand lets go.
    public func words(_ target: SceneDrag.Target) -> String? {
        switch target {
        case .view: pictures > 1 ? "Let go: a slideshow ON AIR as soon as it is ready" : "Let go: ON AIR as soon as it is ready"
        case .preview: pictures > 1 ? "Let go: a slideshow into the Preview" : "Let go: into the Preview"
        case .missing: "Let go: this is the missing file"
        case .part: "Let go: in the story"
        case .gap, .corner, .tile, .list, .nowhere: nil
        }
    }

    // MARK: Dropped on the View

    /// How long a hand's drop on the View still means "now".
    public static let now = 5.0

    public enum Step: Equatable, Sendable { case wait, go, stop(String?) }

    /// What a drop on the View does next. It goes on once the show has it
    /// ready; never late, and never over something put on since: then it is in
    /// the show, and waits for a click.
    public static func onAir(_ item: ShowStateView.Item?, name: String, viewItem: String?, aired: String?, running: Bool, seconds: Double) -> Step {
        guard let item else { return .stop(nil) }
        if item.media?.state == "failed" { return .stop(RunningOrder.notYet(item)) }
        guard running, viewItem == aired, seconds < now else { return .stop("\(name) is in the show: click it to put it on air") }
        return item.media?.state == "loading" ? .wait : .go
    }
}

/// Brings files into the show, and says how far a slow one has come.
@MainActor
public final class MediaDesk: ObservableObject {
    /// A copy that takes a while to make.
    public struct Making: Equatable, Identifiable, Sendable {
        public let id: UUID
        public let name: String
        public var part: Double
        public var words: String { "Making a lighter copy of \(name): \(Int((part * 100).rounded(.down))) %" }
    }

    @Published public private(set) var making: [Making] = []
    private var work: [UUID: Task<String, Error>] = [:]

    public init() {}

    public func stop(_ id: UUID) { work[id]?.cancel() }

    /// `file` in the running order in front of `before` (nil: at the end): the
    /// new item, or why there is none; no word when the control plane has said
    /// it already.
    public func bring(_ file: URL, before: String?, model: ShellModel) async -> (item: ShowStateView.Item?, why: String?) {
        let (there, why) = await fetch(file, model: model)
        guard let there else { return (nil, why) }
        // It may have taken a while: the place may be gone.
        let still = model.show?.rundown?.items.contains { $0.id == before } == true
        return (await model.addScene(.rundownAdd(.file(there, name: MediaFiles.name(file)), before: still ? before : nil)).item, nil)
    }

    /// The same of pictures, as one slideshow (v0.4.46 row 62). `why` can be
    /// said of one of them while the others are in.
    public func bring(slideshow files: [URL], before: String?, model: ShellModel) async -> (item: ShowStateView.Item?, why: String?) {
        let (pictures, why) = await self.pictures(files, model: model)
        guard !pictures.isEmpty else { return (nil, why) }
        let still = model.show?.rundown?.items.contains { $0.id == before } == true
        return (await model.addScene(AddMenu.scene(slideshow: pictures, show: model.show, before: still ? before : nil)).item, why)
    }

    /// The pictures among `files`, in the show's media folder.
    public func pictures(_ files: [URL], model: ShellModel) async -> (pictures: [ShellCommand.Picture], why: String?) {
        var out: [ShellCommand.Picture] = []
        var why = files.contains { MediaFiles.kind($0) == .video } ? "A slideshow shows pictures, not videos" : files.contains { MediaFiles.kind($0) == .chart } ? "A slideshow shows pictures, not charts" : nil
        for file in files where MediaFiles.kind(file) == .picture {
            let (there, not) = await fetch(file, model: model)
            if let there { out.append(.file(there, name: MediaFiles.name(file))) }
            why = why ?? not
        }
        return (out, why)
    }

    /// `file` in the show's media folder: its name there, or why it is not.
    /// `sound`: for a sound's place.
    public func fetch(_ file: URL, sound: Bool = false, model: ShellModel) async -> (there: String?, why: String?) {
        guard let folder = model.show?.mediaFolder else { return (nil, "Open a show first") }
        let id = UUID()
        let name = MediaFiles.name(file)
        let copy = Task.detached(priority: .userInitiated) {
            try await MediaFiles.bring(file, into: URL(fileURLWithPath: folder, isDirectory: true), sound: sound) { part in
                Task { @MainActor [weak self] in self?.heard(id, name, part) }
            }
        }
        work[id] = copy
        defer {
            work[id] = nil
            making.removeAll { $0.id == id }
        }
        do {
            let there = try await copy.value
            // It may have taken a while: the show it was for.
            guard model.show?.mediaFolder == folder else { return (nil, "\(name) was for another show") }
            return (there, nil)
        } catch let refusal as MediaRefusal {
            return (nil, refusal.words)
        } catch {
            return (nil, "\(name) was not put in")
        }
    }

    private func heard(_ id: UUID, _ name: String, _ part: Double) {
        guard work[id] != nil else { return }
        if let i = making.firstIndex(where: { $0.id == id }) { making[i].part = part } else { making.append(.init(id: id, name: name, part: part)) }
    }
}
