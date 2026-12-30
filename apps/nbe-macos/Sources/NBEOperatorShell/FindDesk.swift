import NBEProtocol
import NBEShell
import SwiftUI

/// Something of the show by its name (v0.4.46 row 82), in the library's own
/// place: the key /, a few letters, Return. Each line says where it goes, the
/// Preview or a key, and that is what Return and a click do. It can be carried
/// too, as from the library. `NBEShell/Finding.swift` decides.
struct FindDesk: View {
    @ObservedObject var model: ShellModel
    @Binding var search: Search
    let all: [Found]
    /// The scenes as they were last seen, by their items.
    let shots: [String: CGImage]
    let sourcing: SourceDragFeed
    let put: (SourceDrag) -> Void
    let take: (Found) -> Void
    let close: () -> Void
    @FocusState private var typing: Bool

    private static let line = 40.0
    private static let picture = 28.0

    var body: some View {
        let found = Found.find(search.typed, in: all)
        let at = found.isEmpty ? 0 : min(search.chosen, found.count - 1)
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Plate(search.slot.map { "FIND SOMETHING FOR THE \(RecallSlot.keys[$0]) KEY" } ?? "FIND", size: 9.5, lamp: .gold)
                Spacer()
                Button(action: close) { Image(systemName: "xmark").font(.system(size: 11, weight: .bold)).foregroundStyle(Color.faint).frame(width: 26, height: 22).contentShape(Rectangle()) }
                    .buttonStyle(.plain).help("Back to the library. Escape").accessibilityLabel("Close the search")
            }
            TextField("A few letters of its name, or its number", text: $search.typed)
                .glassField().font(.system(size: 15, weight: .semibold)).focused($typing)
                .onSubmit { if found.indices.contains(at) { take(found[at]) } }
                .onKeyPress(.tab) { step(1, found.count) }
                .onKeyPress(.downArrow) { step(1, found.count) }
                .onKeyPress(.upArrow) { step(-1, found.count) }
            GeometryReader { g in
                let fits = max(1, Int((g.size.height - 16) / Self.line)), first = max(0, at - fits + 1)
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(found.enumerated()).dropFirst(first).prefix(fits), id: \.element.id) { i, f in
                        line(f, i == at).frame(height: Self.line)
                    }
                    Text(words(found.count, fits)).font(.system(size: 11, weight: .medium)).foregroundStyle(Color.faint)
                        .fixedSize(horizontal: false, vertical: true).padding(.top, found.isEmpty ? 2 : 4).padding(.leading, 2)
                }
            }
        }
        .padding(.horizontal, 13).padding(.top, 8).padding(.bottom, 6)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .onChange(of: search.typed) { _, now in if !now.isEmpty { (search.chosen, search.told) = (0, nil) } }
        .onChange(of: search.asked) { typing = true }
        .onExitCommand(perform: close)
        .onAppear { typing = true }
    }

    private func words(_ count: Int, _ fits: Int) -> String {
        if search.typed.isEmpty {
            return search.told ?? (search.slot == nil ? "Scenes, videos and pictures go to the Preview. The rest goes on a key. Nothing goes on the air from here." : "It goes on the key, and nothing on the air.")
        }
        if count == 0 { return "Nothing in this show has that name." }
        return count > fits ? "\(count - fits) more: type another letter" : ""
    }

    @ViewBuilder private func line(_ f: Found, _ on: Bool) -> some View {
        let lamp: BoardRole = f.to == .preview ? .next : .neutral
        let not: String? = if case .nowhere(let why) = f.to { why } else { nil }
        let key = Button { take(f) } label: {
            HStack(spacing: 9) {
                look(f).frame(width: Self.picture * 16 / 9, height: Self.picture)
                VStack(alignment: .leading, spacing: 1) {
                    Text(f.name).font(.system(size: 12.5, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                    Text(not ?? f.what).font(.system(size: 10, weight: .medium)).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.8)
                }
                Spacer(minLength: 0)
                goes(f.to)
            }
            .opacity(not == nil ? 1 : 0.55)
            .frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: lamp, lit: on))
        .help(help(f))
        .contextMenu { SlotLines(kept: f.holds) }
        if case .media(let id) = f.holds, let source = MediaLibrary.tiles(model.show, rate: boardRate).first(where: { $0.id == id && $0.isWell })?.source {
            key.modifier(Draggable(feed: sourcing, held: { SourceDrag(source: source, at: $0) }, click: { take(f) }, drop: put))
        } else {
            key.modifier(SlotCarried(kept: f.holds, name: f.name) { take(f) })
        }
    }

    /// Seen, not only named: two things can have one name.
    @ViewBuilder private func look(_ f: Found) -> some View {
        switch f.holds {
        case .media(let id):
            if let tile = MediaLibrary.tiles(model.show, rate: boardRate).first(where: { $0.id == id }) { MediaPicture(tile: tile, inset: 0) }
        case .scene(let id):
            let ref = model.show?.rundown?.items.first { $0.id == id }?.sceneRef
            ScenePicture(scene: model.show?.scenes?.first { $0.id == ref }, show: model.show, shot: shots[id], height: Self.picture).equatable()
                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
        case .graphic: glyph("textformat")
        case .sound: glyph("speaker.wave.2.fill")
        case .routine: glyph("list.number")
        case .overlay: glyph("square.stack.3d.up.fill")
        }
    }

    private func glyph(_ name: String) -> some View {
        Image(systemName: name).font(.system(size: 13)).foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(RoundedRectangle(cornerRadius: 4, style: .continuous).fill(.black.opacity(0.35)))
    }

    @ViewBuilder private func goes(_ to: Found.To) -> some View {
        switch to {
        case .preview: KeyWord("PREVIEW")
        case .slot(let i): Text(RecallSlot.keys[i]).font(.system(size: 14, weight: .bold, design: .rounded)).foregroundStyle(.secondary)
        case .nowhere: Image(systemName: "minus").font(.system(size: 10, weight: .bold)).foregroundStyle(Color.faint)
        }
    }

    private func help(_ f: Found) -> String {
        switch f.to {
        case .preview: "\(f.name) to the Preview. Return. Or carry it onto a key"
        case .slot(let i): "\(f.name) on the \(RecallSlot.keys[i]) key. Return. Or carry it onto another"
        case .nowhere(let why): why
        }
    }

    private func step(_ by: Int, _ count: Int) -> KeyPress.Result {
        search.step(by, of: count)
        return .handled
    }
}
