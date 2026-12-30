import AppKit
import NBEProtocol
import NBEShell
import SwiftUI
import UniformTypeIdentifiers

// Files dragged onto the board from the Mac (v0.4.46 row 36). What lights up
// is what lights up under a scene's tile (`SceneDragging.swift`);
// `NBEShell/FileDrag.swift` decides.

struct FileDropping: DropDelegate {
    /// A file in the Finder; what Photos, Messages and a browser hand over is a
    /// video or a picture with no file yet.
    static let types: [UTType] = [.fileURL, .movie, .image]

    let feed: FileDragFeed
    /// Whether anything can be added now.
    let may: () -> Bool
    let target: (FileDrag) -> SceneDrag.Target
    let drop: (SceneDrag.Target, @escaping () async -> [URL]) -> Void

    func validateDrop(info: DropInfo) -> Bool { may() && info.hasItemsConforming(to: Self.types) }

    func dropEntered(info: DropInfo) { feed.move(held(info)) }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        let drag = held(info)
        feed.move(drag)
        return DropProposal(operation: target(drag) == .nowhere ? .forbidden : .copy)
    }

    func dropExited(info: DropInfo) { feed.over() }

    func performDrop(info: DropInfo) -> Bool {
        let drag = held(info)
        feed.over()
        let place = target(drag)
        guard place != .nowhere else { return false }
        let given = info.itemProviders(for: Self.types)
        drop(place) {
            var files: [URL] = []
            for one in given { if let file = await Self.file(one) { files.append(file) } }
            // What can go in goes in; with nothing that can, the first says why.
            let good = files.filter { MediaFiles.kind($0) != nil }
            return good.isEmpty ? Array(files.prefix(1)) : good
        }
        return true
    }

    private func held(_ info: DropInfo) -> FileDrag {
        let files = NSPasteboard(name: .drag).readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]
        return FileDrag(files: info.hasItemsConforming(to: [.fileURL]) ? files ?? [] : [], at: info.location)
    }

    /// The file itself; of something with no file, one of its own, kept where
    /// the Mac clears up after us.
    private static func file(_ given: NSItemProvider) async -> URL? {
        if given.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
            return await withCheckedContinuation { done in _ = given.loadObject(ofClass: URL.self) { url, _ in done.resume(returning: url) } }
        }
        guard let type = given.registeredTypeIdentifiers.first(where: { id in
            UTType(id).map { $0.conforms(to: .movie) || $0.conforms(to: .image) } == true
        }) else { return nil }
        return await withCheckedContinuation { done in
            _ = given.loadFileRepresentation(forTypeIdentifier: type) { url, _ in
                // The file is there until this returns.
                done.resume(returning: url.flatMap { url in
                    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("nbe-drop-\(UUID().uuidString)")
                    let to = folder.appendingPathComponent(url.lastPathComponent)
                    do {
                        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                        try FileManager.default.copyItem(at: url, to: to)
                        return to
                    } catch { return nil }
                })
            }
        }
    }

    /// The files with numbers that the show draws as a chart (v0.4.46 row 70).
    private static let charts: [UTType] = [.json, .commaSeparatedText]

    /// The Mac's own window for picking files, beside the board and not over
    /// its keys: the show goes on under it.
    @MainActor
    static func pick(_ what: String, _ picked: @escaping ([URL]) -> Void) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.movie, .image] + charts
        panel.allowsMultipleSelection = true
        panel.message = "Videos, pictures and charts \(what). A chart is a .json or a .csv with numbers"
        panel.prompt = "Add"
        panel.begin { if $0 == .OK { picked(panel.urls) } }
    }

    /// The same for what is behind `name` (v0.4.46 row 86): one of them.
    @MainActor
    static func behind(_ name: String, _ picked: @escaping ([URL]) -> Void) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.movie, .image]
        panel.message = "The picture or the video behind \(name). It covers the whole picture; a video repeats, without its sound"
        panel.prompt = "Put Behind"
        panel.begin { if $0 == .OK { picked(panel.urls) } }
    }

    /// The same for a part of a story (v0.4.46 row 68): pictures only where
    /// a picture can be.
    @MainActor
    static func part(pictures: Bool, _ picked: @escaping ([URL]) -> Void) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = pictures ? [.movie, .image] + charts : [.movie]
        panel.allowsMultipleSelection = pictures
        panel.message = pictures ? "What shows while you go on talking. Several pictures are a slideshow" : "The video for this part of the story"
        panel.prompt = "Use This"
        panel.begin { if $0 == .OK { picked(panel.urls) } }
    }

    /// The same for the pictures of a slideshow (v0.4.46 row 62).
    @MainActor
    static func pictures(_ what: String, _ picked: @escaping ([URL]) -> Void) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        panel.allowsMultipleSelection = true
        panel.message = "Pictures \(what), one after the other. Hold ⌘ to pick several"
        panel.prompt = "Add"
        panel.begin { if $0 == .OK { picked(panel.urls) } }
    }

    /// The same for the picture a wipe goes by (v0.4.46 row 61).
    @MainActor
    static func picture(_ picked: @escaping (URL) -> Void) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        panel.message = "A picture for the wipe to go by: the new scene shows in its dark parts first"
        panel.prompt = "Use This"
        panel.begin { if $0 == .OK, let url = panel.url { picked(url) } }
    }

    /// The same for a file the show was opened without (v0.4.46 row 44). It is
    /// looked for by its name, in the folder where the show's others are.
    @MainActor
    static func find(_ file: MissingFiles.File, show folder: String?, _ picked: @escaping ([URL]) -> Void) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = file.kind == "audio" ? [.audio] : file.kind == "chart" ? charts : [.movie, .image]
        panel.allowsMultipleSelection = true
        panel.message = "Find \(MissingFiles.name(file)), or a file to use in its place. Others that are missing are found beside it."
        panel.prompt = "Use This"
        if let folder { panel.directoryURL = URL(fileURLWithPath: folder, isDirectory: true) }
        panel.begin { if $0 == .OK { picked(panel.urls) } }
    }
}

/// What a thing on the board does when it is pressed and its file is missing:
/// the board says so, with the key that finds it.
private struct SayMissing: EnvironmentKey {
    static let defaultValue: @MainActor @Sendable (MissingFiles.File) -> Void = { _ in }
}

extension EnvironmentValues {
    var sayMissing: @MainActor @Sendable (MissingFiles.File) -> Void {
        get { self[SayMissing.self] }
        set { self[SayMissing.self] = newValue }
    }
}

/// Files in the hand over the board, and the light where they would land.
struct FileDragView: View {
    @ObservedObject var feed: FileDragFeed
    let layout: OperateLayout
    let show: ShowStateView?
    let viewItem: String?
    let previewItem: String?
    let running: Bool
    /// The story being put together, while its desk is open.
    let story: Story?
    let target: (FileDrag) -> SceneDrag.Target

    var body: some View {
        ZStack(alignment: .topLeading) {
            if let drag = feed.drag {
                let target = target(drag)
                if let cannot = drag.cannot {
                    InHand(name: cannot, width: 380, lamp: .orange, at: drag.at)
                } else {
                    let scene = Loose.scene(target, show: show, viewItem: viewItem, previewItem: previewItem)
                    LooseLight(target: target, name: drag.title, words: scene.map { Loose.words(target, into: $0) } ?? drag.words(target), scene: scene,
                               layout: layout, count: show?.rundown?.items.count ?? 0, running: running, story: story, at: drag.at)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .allowsHitTesting(false)
    }
}
