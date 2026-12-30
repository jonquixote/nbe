import NBEProtocol
import NBEShell
import SwiftUI

/// The library's Media side (v0.4.46 row 64): the show's videos, pictures and charts.
/// A press puts one where a press on a scene's tile puts that scene; carried,
/// it goes wherever a camera or a guest can be carried. `MediaLibrary` decides,
/// this draws.
struct MediaPane: View {
    @ObservedObject var model: ShellModel
    let sourcing: SourceDragFeed
    let put: (SourceDrag) -> Void
    /// Pressed.
    let cue: (AddSource) -> Void
    /// Files from the Finder let go over it.
    let bring: ([URL]) -> Void
    @StateObject private var filing = FileDragFeed()
    @State private var page = 0
    @AppStorage("operate.previewOn") private var previewOn = true
    @Environment(\.sayMissing) private var sayMissing

    var body: some View {
        let tiles = MediaLibrary.tiles(model.show, rate: boardRate)
        Group {
            if tiles.isEmpty {
                Text("Nothing here yet. Drop videos, pictures and charts here from the Finder.")
                    .font(.system(size: 13)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
            } else {
                GeometryReader { g in grid(tiles, g.size) }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).contentShape(Rectangle())
        .overlay { FilesOver(feed: filing) }
        .onDrop(of: FileDropping.types, delegate: FileDropping(
            feed: filing, may: { model.may(.rundownAdd(.scene(""), before: nil)) },
            target: { $0.cannot == nil ? .gap(0) : .nowhere }, drop: { _, files in Task { bring(await files()) } }))
    }

    private func grid(_ tiles: [MediaLibrary.Tile], _ size: CGSize) -> some View {
        let grid = MediaLibrary.grid(count: tiles.count, in: size)
        let p = ElementInspector.page(count: tiles.count, capacity: grid.holds, asked: page)
        let viewItem = model.monitors.view
        let previewItem = model.ahead.preview
        let here = Array(tiles[p.range])
        return VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(stride(from: 0, to: here.count, by: grid.columns)), id: \.self) { row in
                HStack(spacing: 0) {
                    ForEach(here[row..<min(row + grid.columns, here.count)]) { tile in
                        key(tile, MediaLibrary.role(tile, show: model.show, viewItem: viewItem, previewItem: previewOn ? previewItem : nil))
                            .frame(width: grid.tile.width, height: grid.tile.height)
                    }
                }
            }
            Spacer(minLength: 0)
            if p.of > 1 {
                HStack(spacing: 8) {
                    turn("chevron.left", "Those before", p.number > 0) { page = p.number - 1 }
                    Text("\(p.range.lowerBound + 1)–\(p.range.upperBound) of \(tiles.count)")
                        .font(.system(size: 11, weight: .semibold)).monospacedDigit().foregroundStyle(Color.faint)
                    turn("chevron.right", "More", p.number + 1 < p.of) { page = p.number + 1 }
                }
                .frame(height: MediaLibrary.turning)
            }
        }
    }

    private func key(_ tile: MediaLibrary.Tile, _ role: BoardRole) -> some View {
        let missing = MissingFiles.of(tile.id, model.show)
        let press = { if let missing { sayMissing(missing) } else if tile.isWell { cue(tile.source) } }
        return Button(action: press) {
            VStack(spacing: 0) {
                MediaPicture(tile: tile)
                HStack(spacing: 4) {
                    Text(tile.name).font(.system(size: 10.5, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 0)
                    if let note = tile.note {
                        Text(note).font(.system(size: 9, weight: .medium)).monospacedDigit().lineLimit(1).layoutPriority(1)
                            .foregroundStyle(tile.isWell ? AnyShapeStyle(.secondary) : AnyShapeStyle(Color.ink(.fault)))
                    }
                }
                .padding(.horizontal, 7).frame(height: MediaLibrary.foot - 2)
            }
            .padding(.bottom, 2).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: role, lit: role != .neutral, inset: 0))
        .disabled(!model.may(.rundownAdd(.scene(""), before: nil)) || !tile.isWell && missing == nil)
        .help(missing.map { MissingFiles.words($0) } ?? "\(previewOn ? "Put \(tile.name) in the Preview" : "Put \(tile.name) on the air"). Or carry it: onto a monitor, into a corner of one, or onto a scene")
        .contextMenu { SlotLines(kept: .media(tile.id)) }
        .modifier(Draggable(feed: sourcing, may: tile.isWell && missing == nil, held: { SourceDrag(source: tile.source, at: $0) }, click: press, drop: put))
        .modifier(Dots { SlotLines(kept: .media(tile.id)) })
    }

    private func turn(_ symbol: String, _ words: String, _ may: Bool, _ go: @escaping () -> Void) -> some View {
        Button(action: go) {
            Image(systemName: symbol).font(.system(size: 11, weight: .semibold)).frame(width: 14, height: 26).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).disabled(!may).help(words)
    }
}

/// A video's or a picture's own look, small and whole; its kind until that is
/// read, and of a chart, whose look is made where it is shown.
struct MediaPicture: View {
    let tile: MediaLibrary.Tile
    var inset = 5.0
    @State private var image: CGImage?

    var body: some View {
        ZStack {
            Color.black.opacity(0.45)
            if let image {
                Image(decorative: image, scale: 1).resizable().interpolation(.medium).aspectRatio(contentMode: .fit)
            } else {
                Image(systemName: tile.kind == .chart ? ChartLook.symbol : tile.isVideo ? "film.fill" : "photo.fill")
                    .font(.system(size: tile.kind == .chart ? 22 : 15)).foregroundStyle(Color.faint)
            }
            if !tile.isWell {
                Color.black.opacity(0.5)
                Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 13)).foregroundStyle(Color.core(.red))
            }
        }
        .overlay(alignment: .bottomTrailing) {
            if tile.isVideo, image != nil {
                Image(systemName: "play.fill").font(.system(size: 8)).foregroundStyle(.white).shadow(color: .black, radius: 2).padding(5)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous)).padding([.horizontal, .top], inset)
        .task(id: "\(tile.path ?? "")\(tile.state)") {
            guard let path = tile.path, tile.kind != .chart else { return }
            image = tile.isVideo ? await SmallPictures.of(video: path) : await SmallPictures.of(path)
        }
    }
}

/// Files from the Finder over it: they go into the show, at its end.
private struct FilesOver: View {
    @ObservedObject var feed: FileDragFeed

    var body: some View {
        if let drag = feed.drag {
            let lamp: Lamp = drag.cannot != nil ? .orange : .green
            Text(drag.cannot ?? "Let go: into the show, at its end").font(.system(size: 13, weight: .bold)).foregroundStyle(Color.core(lamp))
                .lineLimit(2).minimumScaleFactor(0.7).padding(.horizontal, 15).padding(.vertical, 12)
                .background(GlassTile(light: .within(lamp)))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background { LampFrame(lamp: lamp, width: 2) }
                .allowsHitTesting(false)
        }
    }
}
