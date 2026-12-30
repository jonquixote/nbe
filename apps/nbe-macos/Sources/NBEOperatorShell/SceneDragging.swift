import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

// A scene's tile in the hand (v0.4.46 row 30). Dragged along the row it
// changes the running order; dragged onto a monitor it goes there. What lights
// up says where it would land, and what a monitor would do with it, before the
// hand lets go; Escape puts it back. `NBEShell/RunningOrder.swift` decides.

/// Something a hand can carry over the board: a scene, a kept graphic.
protocol HeldInHand {
    var at: CGPoint { get set }
    /// Which one it is.
    var what: String { get }
}

extension SceneDrag: HeldInHand { var what: String { item } }
extension GraphicDrag: HeldInHand { var what: String { page.id } }
extension FileDrag: HeldInHand { var what: String { title } }
extension RowDrag: HeldInHand { var what: String { element } }
extension SourceDrag: HeldInHand { var what: String { source.id } }

/// The drag, apart from the board: only what draws it follows the pointer.
@MainActor
final class DragFeed<Held: HeldInHand>: ObservableObject {
    @Published private(set) var drag: Held?
    /// Escape was pressed: the rest of this drag means nothing.
    private var putBack = false

    func move(_ held: Held) {
        guard !putBack else { return }
        drag = held
    }

    /// The hand let go; nil when Escape had put it back.
    func letGo(at: CGPoint) -> Held? {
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

    /// Ended, or cut short (what was dragged went away).
    func over() {
        drag = nil
        putBack = false
    }
}

typealias SceneDragFeed = DragFeed<SceneDrag>
typealias GraphicDragFeed = DragFeed<GraphicDrag>
typealias FileDragFeed = DragFeed<FileDrag>
typealias RowDragFeed = DragFeed<RowDrag>
typealias SourceDragFeed = DragFeed<SourceDrag>

/// What can be picked up. A press that slides and stays on the thing is a
/// click still (`Slip`; v0.4.46 row 74): `click` does what one does.
struct Draggable<Held: HeldInHand>: ViewModifier {
    let feed: DragFeed<Held>
    /// Not while its name is being typed: a drag picks letters then.
    var may = true
    let held: (CGPoint) -> Held
    /// Nil where a click of it does nothing.
    var click: (() -> Void)?
    let drop: (Held) -> Void
    /// Falls back by itself when the drag ends, or is cut short.
    @GestureState private var inHand = false
    /// Its own place on the board.
    @State private var frame = CGRect.zero
    @State private var began: Date?
    @State private var carried = false

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(BoardSpace.name)) } action: { frame = $0 }
            .highPriorityGesture(DragGesture(minimumDistance: 7, coordinateSpace: .named(BoardSpace.name))
                .updating($inHand) { _, state, _ in state = true }
                .onChanged { move($0) }
                .onEnded { v in
                    move(v)
                    let was = carried
                    rest()
                    if !was { click?() } else if let end = feed.letGo(at: v.location) { drop(end) }
                }, including: may ? .all : .subviews)
            .onChange(of: inHand) { now in
                if !now {
                    rest()
                    feed.over()
                }
            }
            .onDisappear { if feed.drag?.what == held(.zero).what { feed.over() } }
    }

    private func move(_ v: DragGesture.Value) {
        let since = began ?? v.time
        began = since
        carried = Slip.carries(from: v.startLocation, to: v.location, frame: frame, seconds: v.time.timeIntervalSince(since), left: carried)
        if carried { feed.move(held(v.location)) }
    }

    private func rest() { (began, carried) = (nil, false) }
}

/// A click that comes from another window does what it is on (v0.4.46 row 74):
/// it is not spent on bringing this one forward.
struct FirstClick: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 15, *) { content.allowsWindowActivationEvents(true) } else { content }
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
                let name = SceneTile.of(item, show: show, viewItem: nil, previewItem: nil, fallback: false, rate: boardRate).name
                if layout.slots.slot(at: drag.at) == nil {
                    InHand(name: name, width: min(tile.width, 170), lamp: lamp(target, does), at: drag.at)
                } else {
                    SlotLight(name: name, at: drag.at, layout: layout)
                }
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
        case .gap, .missing, .corner, .tile, .list, .part, .nowhere: .white
        }
    }

    private func tileFrame(_ i: Int, count: Int) -> CGRect {
        SceneGrid.frame(i, count: count, in: layout.tilesFrame)
    }

    @ViewBuilder private func light(_ target: SceneDrag.Target, item: ShowStateView.Item, count: Int) -> some View {
        switch target {
        case .gap(let gap): GapLight(gap: gap, count: count, tiles: layout.tilesFrame)
        case .view, .preview:
            MonitorLight(frame: target == .view ? layout.viewFrame : layout.previewFrame, lamp: target == .view ? .red : .green,
                         words: SceneDrag.words(target, item: item, show: show, viewItem: viewItem, transition: transition, rate: boardRate) ?? "")
        case .missing, .corner, .tile, .list, .part, .nowhere: EmptyView()
        }
    }
}

/// A camera, a guest, a page or a screen share in the hand (v0.4.46 row 64),
/// and the light where it would land.
struct SourceDragView: View {
    @ObservedObject var feed: SourceDragFeed
    let layout: OperateLayout
    let show: ShowStateView?
    let viewItem: String?
    let previewItem: String?
    let running: Bool
    let transition: TransitionChoice
    /// Where the Scene list is, while it is open.
    let list: () -> CGRect?
    /// The story being put together, while its desk is open.
    let story: Story?
    let target: (SourceDrag) -> SceneDrag.Target

    var body: some View {
        ZStack(alignment: .topLeading) {
            if let drag = feed.drag, layout.slots.slot(at: drag.at) != nil {
                SlotLight(name: drag.source.name, at: drag.at, layout: layout, cannot: drag.source.kind == .media ? nil : Kept.onlyScenes)
            } else if let drag = feed.drag {
                let target = target(drag)
                LooseLight(target: target, name: drag.source.name,
                           words: drag.words(target, show: show, viewItem: viewItem, previewItem: previewItem, transition: transition, rate: boardRate),
                           scene: Loose.scene(target, show: show, viewItem: viewItem, previewItem: previewItem),
                           layout: layout, count: show?.rundown?.items.count ?? 0, running: running, list: list(), story: story, at: drag.at)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .allowsHitTesting(false)
    }
}

/// Where something that is no scene yet would land: a file from the Mac, or
/// something of the show. The place itself is lit, as large as it will be, and
/// says what letting go does.
struct LooseLight: View {
    let target: SceneDrag.Target
    let name: String
    let words: String?
    /// The scene it would go into.
    let scene: InspectedScene?
    let layout: OperateLayout
    let count: Int
    let running: Bool
    var list: CGRect? = nil
    var story: Story? = nil
    let at: CGPoint
    var width = 190.0

    private var lamp: Lamp {
        switch target {
        case .view: running ? .red : .white
        case .preview, .missing, .part: .green
        case .corner, .tile, .list: scene?.live == true ? .red : .green
        case .gap, .nowhere: .white
        }
    }

    var body: some View {
        switch target {
        case .gap(let gap): GapLight(gap: gap, count: count, tiles: layout.tilesFrame)
        case .preview: MonitorLight(frame: layout.previewFrame, lamp: lamp, words: words ?? "")
        case .view where running: MonitorLight(frame: layout.viewFrame, lamp: lamp, words: words ?? "")
        case .corner(let place, let corner):
            MonitorLight(frame: place == .onAir ? layout.viewFrame : layout.previewFrame, lamp: lamp, words: words ?? "", box: corner.box, name: name)
        case .tile(let i), .missing(let i):
            let tile = SceneGrid.frame(i, count: count, in: layout.tilesFrame)
            LampFrame(lamp: lamp, width: 3).frame(width: tile.width, height: tile.height).offset(x: tile.minX, y: tile.minY)
            OverTile(name: name, words: words ?? "", lamp: lamp, tile: tile, row: layout.tilesFrame)
        case .list:
            if let list { LampFrame(lamp: lamp, width: 2, radius: 7).frame(width: list.width, height: list.height).offset(x: list.minX, y: list.minY) }
        case .part(let part):
            if let story { StoryPartLight(part: part, shape: story.shape, desk: layout.contentsFrame) }
        case .view, .nowhere: EmptyView()
        }
        switch target {
        // Its name is on the place itself: nothing covers what it says.
        case .tile, .missing, .corner: EmptyView()
        default: InHand(name: name, width: width, lamp: lamp, at: at)
        }
    }
}

/// The light between two tiles, where what is in the hand would go.
struct GapLight: View {
    let gap: Int
    let count: Int
    let tiles: CGRect

    var body: some View {
        // At the end of a row the light is at the end of its last tile.
        let before = gap < count
        let tile = count == 0 ? CGRect(x: tiles.minX + 2, y: tiles.minY, width: 0, height: tiles.height)
            : SceneGrid.frame(before ? gap : count - 1, count: count, in: tiles)
        Rectangle().fill(.white).frame(width: 3, height: tile.height)
            .shadow(color: .white.opacity(0.9), radius: 5)
            .offset(x: (before ? tile.minX : tile.maxX) - 1.5, y: tile.minY)
    }
}

/// What the hand carries, over the pointer.
struct InHand: View {
    let name: String
    let width: Double
    let lamp: Lamp
    let at: CGPoint

    var body: some View {
        Text(name).font(.system(size: 13, weight: .semibold)).foregroundStyle(.white).lineLimit(1)
            .padding(.horizontal, 13)
            .frame(width: width, height: 38, alignment: .leading)
            .background(GlassTile(light: .within(lamp), hovering: true))
            .offset(x: at.x - width / 2, y: at.y - 46)
    }
}

/// What is in the hand while it is over a scene's tile: it stands on the tile,
/// clear of the scene's name, and says what letting go does.
struct OverTile: View {
    static let width = 260.0
    let name: String
    let words: String
    let lamp: Lamp
    let tile: CGRect
    let row: CGRect

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(name).font(.system(size: 13, weight: .semibold)).foregroundStyle(.white)
            Text(words).font(.system(size: 12, weight: .semibold)).foregroundStyle(Color.core(lamp)).minimumScaleFactor(0.7)
        }
        .lineLimit(1)
        .padding(.horizontal, 15)
        .frame(width: Self.width, height: 56, alignment: .leading)
        .background(GlassTile(light: .within(lamp), hovering: true))
        .offset(x: min(max(tile.midX - Self.width / 2, row.minX), row.maxX - Self.width), y: tile.minY - 58)
    }
}

/// A monitor lit, and what letting go over it does. The words are at its foot:
/// the picture stays in sight, and what is in the hand is over them only when
/// the hand is.
struct MonitorLight: View {
    let frame: CGRect
    let lamp: Lamp
    let words: String
    /// The part of the picture it is about, where it is not all of it: that is
    /// lit, and the words stand clear of it in the middle.
    var box: ShowStateView.Box? = nil
    /// What would be there, written on that part.
    var name = ""

    var body: some View {
        VStack {
            Spacer()
            Text(words).font(.system(size: 19.5, weight: .semibold)).foregroundStyle(Color.core(lamp))
                .lineLimit(1).minimumScaleFactor(0.6)
                .padding(.horizontal, 20).padding(.vertical, 15)
                .background(GlassTile(light: .within(lamp), cut: Cut(inset: 0, radius: 11)))
                .padding(.horizontal, 8).padding(.bottom, 16)
            if box != nil { Spacer() }
        }
        .frame(width: frame.width, height: frame.height - OperateLayout.label)
        .background(alignment: .topLeading) {
            let part = box ?? .full
            let (w, h) = (frame.width, frame.height - OperateLayout.label)
            LampFrame(lamp: lamp, width: 4, radius: 3)
                .background {
                    if box != nil {
                        Color.black.opacity(0.55)
                        Text(name).font(.system(size: 13, weight: .semibold)).foregroundStyle(Color.etched).lineLimit(1).minimumScaleFactor(0.6).padding(.horizontal, 8)
                    }
                }
                .frame(width: w * part.w, height: h * part.h).offset(x: w * part.x, y: h * part.y)
        }
        .offset(x: frame.minX, y: frame.minY + OperateLayout.label)
    }
}

/// A kept graphic in the hand (v0.4.46 row 34), and the light where it would
/// land: on the View it goes on the air, on the Preview or a scene's tile it
/// is given to that scene.
struct GraphicDragView: View {
    @ObservedObject var feed: GraphicDragFeed
    let layout: OperateLayout
    let show: ShowStateView?
    let viewItem: String?
    let previewItem: String?
    let previewOn: Bool

    var body: some View {
        ZStack(alignment: .topLeading) {
            if let drag = feed.drag, let t = show?.templates?.first(where: { $0.id == drag.page.templateId }) {
                let target = drag.target(in: layout, show: show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn)
                let lamp: Lamp = switch target {
                case .onAir: .red
                case .with(let home, _): home.live ? .red : .green
                case nil: .white
                }
                if case .with(_, let i?) = target {
                    let tile = SceneGrid.frame(i, count: show?.rundown?.items.count ?? 0, in: layout.tilesFrame)
                    LampFrame(lamp: lamp, width: 3).frame(width: tile.width, height: tile.height).offset(x: tile.minX, y: tile.minY)
                    OverTile(name: drag.page.title(t), words: GraphicDrag.words(target!), lamp: lamp, tile: tile, row: layout.tilesFrame)
                } else {
                    if let target {
                        MonitorLight(frame: target == .onAir ? layout.viewFrame : layout.previewFrame, lamp: lamp, words: GraphicDrag.words(target))
                    }
                    if layout.slots.slot(at: drag.at) == nil {
                        InHand(name: drag.page.title(t), width: 170, lamp: lamp, at: drag.at)
                    } else {
                        SlotLight(name: drag.page.title(t), at: drag.at, layout: layout)
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .allowsHitTesting(false)
    }
}

/// The Add menu's lines (v0.4.46 row 37): what there is to show, by its name.
/// The same by the scenes' row and in the Scene list.
struct AddSourceLines: View {
    @ObservedObject var model: ShellModel
    /// The scenes that can be put where this adds.
    var scenes: [AddSource] = []
    let add: (AddSource) -> Void
    let file: () -> Void
    let slideshow: () -> Void

    var body: some View {
        ForEach(AddMenu.sources(show: model.show, inputs: model.namedInputs), id: \.first!.id) { kind in
            Section {
                ForEach(kind) { s in
                    Button { add(s) } label: { Label(s.title, systemImage: s.symbol) }
                }
            }
        }
        Section {
            Button(action: file) { Label("Video or Picture…", systemImage: "photo.on.rectangle") }
            Button(action: slideshow) { Label("Slideshow…", systemImage: "photo.stack") }
            if !scenes.isEmpty {
                Menu {
                    ForEach(scenes) { s in Button(s.title) { add(s) } }
                } label: { Label("Another Scene", systemImage: scenes[0].symbol) }
            }
        }
    }
}

/// The key by the scenes' row: a new scene at the end of the show, or one it
/// has once more, and the show back as it was written.
struct AddSceneKey: View {
    @ObservedObject var model: ShellModel
    /// Files picked in the Mac's own window, for the end of the show: each a
    /// scene, or all of them one slideshow.
    let bring: ([URL], _ slideshow: Bool) -> Void
    /// A whole story, put together in the place of the scene in hand.
    let tell: (Story.Kind) -> Void

    var body: some View {
        let scenes = model.show?.scenes ?? []
        Menu {
            AddSourceLines(model: model, add: { s in Task { await model.runSequence(AddMenu.adding(s, AddMenu.scene(of: s))) } }, file: { FileDropping.pick("to add to the end of the show") { bring($0, false) } },
                           slideshow: { FileDropping.pictures("for a slideshow at the end of the show") { bring($0, true) } })
            Button { model.run(AddMenu.scene(of: nil)) } label: { Label("Empty Scene", systemImage: "rectangle.dashed") }
            Divider()
            Menu("A Whole Story") {
                ForEach(Story.Kind.allCases) { kind in
                    Button { tell(kind) } label: { Label(kind.title, systemImage: kind.symbol) }.help(kind.words)
                }
            }
            Menu("Show a Scene Again") {
                ForEach(scenes) { scene in
                    Button(scene.name ?? SoundName.of(scene.id)) { model.run(.rundownAdd(.scene(scene.id), before: nil)) }
                }
            }
            .disabled(scenes.isEmpty)
            Button("Put the Show Back as Written") { model.run(.rundownRestore) }
                .disabled(model.show?.rundown?.changed != true || !model.may(.rundownRestore))
        } label: {
            RowEndKey(symbol: "plus", word: "SCENE")
        }
        .menuStyle(.button)
        .menuIndicator(.hidden)
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false, cut: .tile, inset: 0))
        .disabled(model.show?.rundown == nil || !model.may(.rundownAdd(.scene(""), before: nil)))
        .help("Add a scene: a camera, a guest, a web page, your screen, a video, a picture or a slideshow, or a whole story (key T). Files can be dropped on the board too")
    }
}

/// A key at the end of the scenes' row: its mark over its word.
struct RowEndKey: View {
    let symbol: String
    let word: String

    var body: some View {
        VStack(spacing: 2) {
            Image(systemName: symbol).font(.system(size: 11))
            Text(word).font(.system(size: 8.5, weight: .semibold)).tracking(0.18).lineLimit(1).fixedSize()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle())
    }
}

/// Breaking news (v0.4.46 row 35): the key under it, and B on the keyboard.
struct BreakingKey: View {
    let not: String?
    @Binding var open: Bool

    var body: some View {
        Button { open.toggle() } label: { RowEndKey(symbol: "bolt.fill", word: "BREAKING") }
            .buttonStyle(BoardButtonStyle(role: .live, lit: open, acts: true, light: open ? .full(.red) : nil, cut: .tile, inset: 0))
            .disabled(not != nil)
            .help(not ?? "Breaking news: type a headline, and a scene with its banner up is next. Key B")
    }
}

/// Where breaking news is typed: in the library's place beside its key, so the
/// scenes stay in sight and nothing on the air or next is covered. Return sends
/// it, Escape puts the library back.
struct BreakingDesk: View {
    @ObservedObject var model: ShellModel
    @Binding var breaking: Breaking
    let viewItem: String?
    let previewOn: Bool
    let go: () -> Void
    let close: () -> Void
    private enum Line { case headline, subhead }
    @FocusState private var typing: Line?

    var body: some View {
        let home = breaking.home(show: model.show, last: model.breakingScene, viewItem: viewItem)
        let ready = breaking.add(show: model.show, last: model.breakingScene, viewItem: viewItem)
        VStack(spacing: 8) {
            HStack {
                Plate("BREAKING NEWS", size: 9.5, lamp: .red)
                Spacer()
                Button(action: close) { Image(systemName: "xmark").font(.system(size: 11, weight: .bold)).foregroundStyle(Color.faint).frame(width: 26, height: 22).contentShape(Rectangle()) }
                    .buttonStyle(.plain).help("Back to the library; what is typed here stays. Escape").accessibilityLabel("Close breaking news")
            }
            TextField("Headline", text: $breaking.headline)
                .glassField().font(.system(size: 16, weight: .semibold)).focused($typing, equals: .headline)
            TextField("Second line", text: $breaking.subhead)
                .glassField().font(.system(size: 12.5)).focused($typing, equals: .subhead)
            Menu {
                ForEach(model.show?.scenes ?? []) { s in
                    Button(s.name ?? SoundName.of(s.id)) { breaking.scene = s.id }
                }
            } label: {
                HStack(spacing: 6) {
                    Text("Over \(home?.name ?? home.map { SoundName.of($0.id) } ?? "no scene")").font(.system(size: 11.5, weight: .semibold)).lineLimit(1)
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.up.chevron.down").font(.system(size: 8, weight: .bold)).foregroundStyle(Color.faint)
                }
                .frame(maxWidth: .infinity, minHeight: 26).contentShape(Rectangle())
            }
            .menuStyle(.button).menuIndicator(.hidden)
            .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
            .help("The scene that carries the banner")
            Spacer(minLength: 0)
            Button(action: go) {
                HStack(spacing: 8) {
                    Image(systemName: "bolt.fill").font(.system(size: 14))
                    KeyWord(previewOn ? "INTO THE PREVIEW" : "ON AIR")
                }
                .frame(maxWidth: .infinity, minHeight: 34, maxHeight: 56).contentShape(Rectangle())
            }
            .buttonStyle(BoardButtonStyle(role: previewOn ? .next : .live, lit: ready != nil, light: ready != nil && !previewOn ? .full(.red) : nil, cut: .tile))
            .disabled(ready.map { !model.may($0) } ?? true)
            .help(previewOn ? "Put it in the Preview, next to go. Return" : "Put it on the air now. Return")
        }
        .padding(.horizontal, 13).padding(.top, 8).padding(.bottom, 6)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onSubmit { if ready != nil { go() } }
        .onExitCommand(perform: close)
        .onAppear { typing = .headline }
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
            Button(RunningOrder.title("Undo", rundown?.undo, show: model.show, inputs: inputs, names: names, package: model.status.package?.path)) { step("undo:", .editUndo, rundown?.undo != nil) }
                .keyboardShortcut("z")
            Button(RunningOrder.title("Redo", rundown?.redo, show: model.show, inputs: inputs, names: names, package: model.status.package?.path)) { step("redo:", .editRedo, rundown?.redo != nil) }
                .keyboardShortcut("z", modifiers: [.command, .shift])
        }
        CommandGroup(after: .pasteboard) {
            Button("Find in the Show") { model.findInShow() }.keyboardShortcut("f").disabled(model.show == nil)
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
