import AppKit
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

    /// The Mac's own window for picking files, beside the board and not over
    /// its keys: the show goes on under it.
    @MainActor
    static func pick(_ picked: @escaping ([URL]) -> Void) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.movie, .image]
        panel.allowsMultipleSelection = true
        panel.message = "Videos and pictures to add to the end of the show"
        panel.prompt = "Add"
        panel.begin { if $0 == .OK { picked(panel.urls) } }
    }
}

/// Files in the hand over the board, and the light where they would land.
struct FileDragView: View {
    @ObservedObject var feed: FileDragFeed
    let layout: OperateLayout
    let count: Int
    let previewOn: Bool
    let running: Bool

    var body: some View {
        ZStack(alignment: .topLeading) {
            if let drag = feed.drag {
                let target = drag.target(in: layout, count: count, previewOn: previewOn)
                switch target {
                case .gap(let gap): GapLight(gap: gap, count: count, tiles: layout.tilesFrame)
                case .preview: MonitorLight(frame: layout.previewFrame, lamp: .green, words: FileDrag.words(target)!)
                case .view where running: MonitorLight(frame: layout.viewFrame, lamp: .red, words: FileDrag.words(target)!)
                case .view, .nowhere: EmptyView()
                }
                InHand(name: drag.title, width: drag.cannot == nil ? 190 : 380,
                       lamp: drag.cannot != nil ? .amber : target == .view && running ? .red : target == .preview ? .green : .white, at: drag.at)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .allowsHitTesting(false)
    }
}
