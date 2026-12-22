import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

// A scene's tile in the hand (v0.4.46 row 30). Dragged along the row it
// changes the running order; dragged onto a monitor it goes there. What lights
// up says where it would land, and what a monitor would do with it, before the
// hand lets go; Escape puts it back. `NBEShell/RunningOrder.swift` decides.

/// The drag, apart from the board: only what draws it follows the pointer.
@MainActor
final class SceneDragFeed: ObservableObject {
    @Published private(set) var drag: SceneDrag?
    /// Escape was pressed: the rest of this drag means nothing.
    private var putBack = false

    func move(_ item: String, to at: CGPoint) {
        guard !putBack else { return }
        drag = SceneDrag(item: item, at: at)
    }

    /// The hand let go; nil when Escape had put it back.
    func letGo(at: CGPoint) -> SceneDrag? {
        var end = drag
        end?.at = at
        over()
        return end
    }

    /// True when there was a drag to cancel.
    func cancel() -> Bool {
        guard drag != nil else { return false }
        drag = nil
        putBack = true
        return true
    }

    /// Ended, or cut short (its tile went away).
    func over() {
        drag = nil
        putBack = false
    }
}

/// The board's own coordinates, which `OperateLayout`'s frames are in.
enum BoardSpace { static let name = "board" }

/// The drag over the board: the tile under the pointer, the place it came
/// from, and the light where it would land.
struct SceneDragView: View {
    @ObservedObject var feed: SceneDragFeed
    let layout: OperateLayout
    let show: ShowStateView?
    let viewItem: String?
    let previewItem: String?
    let previewOn: Bool
    let running: Bool
    let transition: TransitionChoice

    var body: some View {
        ZStack(alignment: .topLeading) {
            if let drag = feed.drag, let items = show?.rundown?.items, let at = items.firstIndex(where: { $0.id == drag.item }) {
                let item = items[at]
                let target = drag.target(in: layout, count: items.count, previewOn: previewOn)
                let does = SceneDrag.drop(item, on: target, show: show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn,
                                          running: running, transition: transition)
                let tile = tileFrame(at, count: items.count)
                // Where it came from.
                Color.black.opacity(0.62).frame(width: tile.width, height: tile.height).offset(x: tile.minX, y: tile.minY)
                if case .send = does { light(target, item: item, count: items.count) }
                Text(SceneTile.of(item, show: show, viewItem: nil, previewItem: nil, fallback: false, rate: boardRate).name)
                    .font(.system(size: 13, weight: .semibold)).foregroundStyle(.white).lineLimit(1)
                    .padding(.horizontal, 12).padding(.bottom, 6)
                    .frame(width: min(tile.width, 170), height: 38, alignment: .leading)
                    .background(GlassTile(line: .on(lamp(target, does)), hovering: true))
                    .offset(x: drag.at.x - min(tile.width, 170) / 2, y: drag.at.y - 46)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .allowsHitTesting(false)
    }

    private func lamp(_ target: SceneDrag.Target, _ does: SceneClick?) -> Lamp {
        guard case .send = does else { return .white }
        return switch target {
        case .view: .red
        case .preview: .green
        case .gap, .nowhere: .white
        }
    }

    private func tileFrame(_ i: Int, count: Int) -> CGRect {
        SceneGrid.frame(i, count: count, in: layout.tilesFrame)
    }

    @ViewBuilder private func light(_ target: SceneDrag.Target, item: ShowStateView.Item, count: Int) -> some View {
        switch target {
        case .gap(let gap):
            // At the end of a row the light is at the end of its last tile.
            let before = gap < count
            let tile = tileFrame(before ? gap : count - 1, count: count)
            Rectangle().fill(.white).frame(width: 3, height: tile.height)
                .shadow(color: .white.opacity(0.9), radius: 5)
                .offset(x: (before ? tile.minX : tile.maxX) - 1.5, y: tile.minY)
        case .view, .preview:
            let frame = target == .view ? layout.viewFrame : layout.previewFrame
            let lamp: Lamp = target == .view ? .red : .green
            let words = SceneDrag.words(target, item: item, show: show, viewItem: viewItem, transition: transition, rate: boardRate)
            // The words at its foot: the picture stays in sight, and the tile in
            // the hand is over them only when the hand is.
            VStack {
                Spacer()
                Text(words ?? "").font(.system(size: 17, weight: .bold)).fontWidth(.expanded).foregroundStyle(Color.core(lamp))
                    .padding(.horizontal, 20).padding(.top, 12).padding(.bottom, 18)
                    .background(GlassTile(line: .on(lamp), foot: .bar, flood: 1))
                    .padding(.bottom, 16)
            }
            .frame(width: frame.width, height: frame.height - OperateLayout.label)
            .background { LampFrame(lamp: lamp, width: 5, strength: 1) }
            .offset(x: frame.minX, y: frame.minY + OperateLayout.label)
        case .nowhere: EmptyView()
        }
    }
}

/// The key at the end of the scenes' row: another airing of any of the show's
/// scenes, at the end, and the show back as it was written.
struct AddSceneKey: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let scenes = model.show?.scenes ?? []
        Menu {
            Section("Add to the end of the show") {
                ForEach(scenes) { scene in
                    Button(scene.name ?? SoundName.of(scene.id)) { model.run(.rundownAdd(.scene(scene.id), before: nil)) }
                }
            }
            Divider()
            Button("Put the Show Back as Written") { model.run(.rundownRestore) }
                .disabled(model.show?.rundown?.changed != true || !model.may(.rundownRestore))
        } label: {
            Image(systemName: "plus").font(.system(size: 13, weight: .semibold))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(Rectangle())
        }
        .menuStyle(.button)
        .menuIndicator(.hidden)
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false, foot: .panel, inset: 0))
        .disabled(scenes.isEmpty || !model.may(.rundownAdd(.scene(""), before: nil)))
        .help("Add a scene to the show")
    }
}

/// ⌘Z and ⇧⌘Z (v0.4.46 row 30): what they take back is named in the menu. A
/// name or a line being typed takes them first, as anywhere on a Mac.
struct EditCommands: Commands {
    @ObservedObject var model: ShellModel

    var body: some Commands {
        CommandGroup(replacing: .undoRedo) {
            let rundown = model.show?.rundown
            // An element goes by the name it has on the board.
            let names = InputNames.decode(UserDefaults.standard.string(forKey: InputNames.storageKey) ?? "{}")
            let inputs = Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show, names: names)
            Button(RunningOrder.title("Undo", rundown?.undo, show: model.show, inputs: inputs)) { step("undo:", .editUndo, rundown?.undo != nil) }
                .keyboardShortcut("z")
            Button(RunningOrder.title("Redo", rundown?.redo, show: model.show, inputs: inputs)) { step("redo:", .editRedo, rundown?.redo != nil) }
                .keyboardShortcut("z", modifiers: [.command, .shift])
        }
    }

    private func step(_ typing: String, _ command: ShellCommand, _ any: Bool) {
        if NSApp.keyWindow?.firstResponder is NSText {
            NSApp.sendAction(Selector((typing)), to: nil, from: nil)
        } else if any, model.may(command) {
            model.run(command)
        }
    }
}
