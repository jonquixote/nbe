import NBEProtocol
import NBEShell
import SwiftUI

/// The inspector (v0.4.46 row 23): the library panel's Scene side. A scene's
/// elements, top first; a press on the eye hides or shows one, a press on
/// its name opens it in place. Row 37: + puts something in, a drag puts a row
/// over or under another. `ElementInspector` and `SceneMaking` decide, this
/// draws.
struct ScenePane: View {
    @ObservedObject var model: ShellModel
    @ObservedObject var hands: ElementHands
    let inputs: [InputRow]
    /// Files for a scene.
    let join: ([URL], InspectedScene, Slideshow.Use) -> Void
    /// Where the rows are, in the board's own coordinates.
    @State private var frames: [String: CGRect] = [:]
    @AppStorage("operate.previewOn") private var previewOn = true
    @AppStorage(InputNames.storageKey) private var namesJSON = "{}"
    /// The element whose name is being typed.
    @State private var renaming: String?
    @State private var page = 0
    @State private var everyScene = false
    /// Where the list is.
    @State private var frame = CGRect.zero
    private struct ListPlace: Equatable { let frame: CGRect, scene: InspectedScene, locked: Bool }
    /// A press on what is locked lights the key that unlocks it for a moment.
    @State private var nudged = false

    private func nudge() {
        nudged = true
        Task {
            try? await Task.sleep(for: .seconds(0.7))
            nudged = false
        }
    }

    var body: some View {
        let viewItem = model.monitors.view
        let previewItem = model.ahead.preview
        let scenes = ElementInspector.scenes(show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn)
        if let scene = ElementInspector.held(scenes, picked: hands.place) {
            let elements = ElementInspector.rows(show: model.show, scene: scene.id, inputs: inputs, names: InputNames.decode(namesJSON), package: model.status.package?.path)
            let rows = GraphicRow.of(item: scene.item, show: model.show).map(StackRow.graphic) + elements.map(StackRow.element)
            let seen = LiveLock.isSeen(scene.id, viewItem: viewItem, model.show)
            let locked = seen && hands.lock.isOn(viewItem: viewItem, previewOn: previewOn)
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 0) {
                    ForEach(scenes) { s in
                        key(s, held: s.id == scene.id, open: s.id == scene.id && seen && !locked && previewOn) { hands.lock.turn(viewItem: viewItem) }
                    }
                    if locked { UnlockKey(nudged: nudged) { hands.lock.turn(viewItem: viewItem) }.frame(width: 50) } else {
                        AddToSceneKey(model: model, scene: scene, rows: elements, frames: hands.frames) { join($0, scene, $1) }.frame(width: 50)
                    }
                }
                .frame(height: 40)
                if rows.isEmpty {
                    Text("Nothing in this scene yet. Add a camera, a guest or a picture with +, or drop a file here.")
                        .font(.system(size: 13)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                } else {
                    GeometryReader { g in stack(rows, elements, scene: scene, height: g.size.height) }
                        .allowsHitTesting(!locked).opacity(locked ? 0.55 : 1)
                        .background { if seen, !locked { AirEdge(cut: Cut(inset: 0, radius: 6)).padding(-5) } }
                        .background { if locked { Color.clear.contentShape(Rectangle()).onTapGesture(perform: nudge) } }
                }
            }
            .frame(maxHeight: .infinity, alignment: .top).contentShape(Rectangle())
            .overlay { FileOverList(feed: hands.filing, scene: scene) }
            .onDrop(of: FileDropping.types, delegate: FileDropping(
                feed: hands.filing, may: { !locked && model.may(.sceneSet(sceneId: scene.id, elements: [])) },
                target: { $0.cannot == nil ? .gap(0) : .nowhere }, drop: { _, files in Task { join(await files(), scene, .scene) } }))
            .onChange(of: scene.id) { _, _ in page = 0; renaming = nil }
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(BoardSpace.name)) } action: { frame = $0 }
            .onChange(of: ListPlace(frame: frame, scene: scene, locked: locked), initial: true) { _, now in hands.list = (now.frame, now.scene, now.locked) }
            // An open row has its faders under the hand: closed, it has none.
            .onChange(of: locked) { _, locked in if locked, hands.picked?.scene == scene.id { hands.picked = nil } }
            .onDisappear { hands.list = nil }
        } else {
            Text("No scene on a monitor. Press one below to set it up here.")
                .font(.system(size: 13)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
        }
    }

    /// What else can be done with an element: a right-click on its row, or its dots.
    @ViewBuilder private func menu(_ row: ElementRow, _ scene: InspectedScene, _ elements: [ElementRow]) -> some View {
        let open = hands.picked.flatMap { $0.scene == scene.id ? $0.element : nil }
        if let naming = row.naming {
            Button("Rename…") { renaming = row.id }
            if naming.plain != row.name { Button("Call It \(naming.plain) Again") { call(row, "") } }
            Divider()
        }
        if row.slides != nil {
            Button("Add Pictures…") { FileDropping.pictures("for \(row.name)") { join($0, scene, .into(row.id)) } }
            Divider()
        }
        if !row.canHave.isEmpty || row.wears != nil {
            Menu(row.sound == nil ? "Colors and Edges" : "Sound, Colors and Edges") {
                DialMenu(row: row, low: false, dial: Binding(get: { open == row.id ? ElementInspector.on(hands.dial, row, low: false) : nil }, set: { dial in
                    hands.picked = PickedElement(scene: scene.id, element: row.id)
                    hands.dial = dial
                }))
            }
            Divider()
        }
        if row.canWear || row.isCard {
            FrameMenu(model: model, row: row, scene: scene, everyScene: reach(row, scene).wrappedValue, frames: hands.frames)
            Divider()
        }
        let ways = ElementInspector.entrance(row, in: scene, everyScene: reach(row, scene).wrappedValue, rate: boardRate)
        if !ways.isEmpty {
            Menu("Comes and Goes") {
                ForEach(ways.indices, id: \.self) { i in
                    if i > 0 { Divider() }
                    ForEach(ways[i]) { c in
                        Toggle(c.title, isOn: Binding(get: { c.on }, set: { _ in model.run(c.command) })).disabled(!model.may(c.command))
                    }
                }
            }
            Divider()
        }
        let groups = Layers.groupMenu(row, rows: elements, in: scene)
        if !groups.with.isEmpty {
            Menu("Group With") {
                ForEach(Array(groups.with.enumerated()), id: \.offset) { _, c in choice(c) }
            }
        }
        ForEach(groups.others) { choice($0) }
        if !groups.with.isEmpty || !groups.others.isEmpty { Divider() }
        ForEach(Layers.menu(row, rows: elements, in: scene)) { choice($0) }
    }

    /// Which monitor's scene is held: the key is lit as the scene's own tile
    /// is, gold for what is on the air and green for what is next.
    /// `open`: it is on the air and unlocked; a press on it locks it again.
    private func key(_ s: InspectedScene, held: Bool, open: Bool, lock: @escaping () -> Void) -> some View {
        Button { if open { lock() } else { hands.place = s.place } } label: {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 4) {
                    Text(open ? "UNLOCKED" : s.word).font(.system(size: 9, weight: .semibold)).tracking(0.3)
                    if open { Image(systemName: "lock.open.fill").font(.system(size: 8, weight: .bold)) }
                }
                .foregroundStyle(open ? AnyShapeStyle(Color(BoardRGB(0x8E1B12))) : AnyShapeStyle(.secondary)).lineLimit(1)
                Text(s.name).font(.system(size: 12, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.8)
            }
            .padding(.horizontal, 2).frame(maxWidth: .infinity, minHeight: 40, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: s.live ? .onAir : .next, lit: held))
        .help(open ? "What you change here is seen at once. Press to lock it again; it locks itself when another scene comes on"
              : s.live ? "\(s.name) is on the air: what it is made of" : "\(s.name) is next: set it up before it goes on")
    }

    /// The graphics given to the scene, then its own elements.
    private enum StackRow: Identifiable {
        case graphic(GraphicRow), element(ElementRow)
        var id: String {
            switch self {
            case .graphic(let g): g.id
            case .element(let e): e.id
            }
        }
    }

    /// A change of `row` in every scene would be seen on the air, which is locked.
    private func everyLocked(_ row: ElementRow, _ scene: InspectedScene) -> Bool {
        let viewItem = model.monitors.view
        return hands.lock.isOn(viewItem: viewItem, previewOn: previewOn) && LiveLock.isSeen(element: row.id, viewItem: viewItem, model.show)
    }

    private func reach(_ row: ElementRow, _ scene: InspectedScene) -> Binding<Bool> {
        let not = everyLocked(row, scene)
        return Binding(get: { everyScene && !not }, set: { everyScene = $0 && !not })
    }

    /// An empty name is the plain one again.
    private func call(_ row: ElementRow, _ name: String) {
        guard let naming = row.naming else { return }
        namesJSON = InputNames.encode(InputNames.renamed(InputNames.decode(namesJSON), id: naming.key, to: name, defaultName: naming.plain))
    }

    private func stack(_ rows: [StackRow], _ elements: [ElementRow], scene: InspectedScene, height: Double) -> some View {
        let capacity = ElementInspector.capacity(height: height, count: rows.count)
        let p = ElementInspector.page(count: rows.count, capacity: capacity, asked: page)
        let open = hands.picked.flatMap { $0.scene == scene.id ? $0.element : nil }
        // An open one has all of its settings in sight: where that takes the
        // others' room, it has the list to itself.
        let alone = elements.first { $0.id == open }.map { ElementInspector.isAlone($0, height: height, count: rows.count) } ?? false
        let shown = alone ? rows.filter { $0.id == open } : Array(rows[p.range])
        // The elements in sight, and the one they start with.
        let here = shown.compactMap { if case .element(let e) = $0 { e } else { nil } }
        let first = here.first.flatMap { f in elements.firstIndex { $0.id == f.id } } ?? 0
        return VStack(alignment: .leading, spacing: ElementInspector.gap) {
            ForEach(shown) { item in
                switch item {
                case .graphic(let row): GraphicRowView(model: model, row: row)
                case .element(let row):
                    ElementRowView(model: model, row: row, scene: scene, everyScene: reach(row, scene), everyLocked: everyLocked(row, scene), dial: $hands.dial, isOpen: open == row.id,
                                   room: ElementInspector.room(row, height: height), others: alone ? rows.count - 1 : 0,
                                   rows: elements, frames: hands.frames, sliding: hands.sliding, join: { join($0, scene, .into(row.id)) },
                                   bringBehind: { join($0, scene, .behind(row.id)) },
                                   takeOut: Layers.takeOut(row.id, rows: elements, in: scene),
                                   renamed: renaming == row.id ? { name in
                                       if let name { call(row, name) }
                                       renaming = nil
                                   } : nil,
                                   lift: Draggable(feed: hands.lifting, held: { RowDrag(element: row.id, at: $0) }, click: {
                                       hands.picked = open == row.id ? nil : PickedElement(scene: scene.id, element: row.id)
                                   }) { drag in
                                       let gap = first + Layers.gap(at: drag.at.y, rows: here.compactMap { frames[$0.id] })
                                       guard near(drag.at, here), let go = Layers.move(row.id, to: gap, rows: elements, in: scene), model.may(go) else { return }
                                       model.run(go)
                                   }) {
                        hands.picked = open == row.id ? nil : PickedElement(scene: scene.id, element: row.id)
                    }
                    .contextMenu { menu(row, scene, elements) }
                    // Left of its own keys and of the arrow.
                    .modifier(Dots(room: EdgeInsets(top: 6, leading: 0, bottom: 0, trailing: row.sound == nil && row.slides == nil ? 28 : 64)) { menu(row, scene, elements) })
                    .padding(.leading, Double(row.depth) * Self.step)
                    .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(BoardSpace.name)) } action: { frames[row.id] = $0 }
                    .onHover { on in
                        let this = PickedElement(scene: scene.id, element: row.id)
                        if on { hands.pointed = this } else if hands.pointed == this { hands.pointed = nil }
                    }
                    .id("\(scene.id)/\(row.id)")
                }
            }
            if p.of > 1, !alone {
                HStack(spacing: 8) {
                    turn("chevron.left", "The elements above", p.number > 0) { page = p.number - 1 }
                    Text("\(p.range.lowerBound + 1)–\(p.range.upperBound) of \(rows.count)")
                        .font(.system(size: 11, weight: .semibold)).monospacedDigit().foregroundStyle(Color.faint)
                    turn("chevron.right", "The elements below", p.number + 1 < p.of) { page = p.number + 1 }
                }
                .frame(height: ElementInspector.rowHeight)
            }
        }
        // What was put over a shoulder opens, for its words to be typed.
        .onChange(of: elements.map(\.id)) { _, ids in
            guard let had = hands.frames.waits(for: scene.id), let new = ids.first(where: { !had.contains($0) }) else { return }
            hands.picked = PickedElement(scene: scene.id, element: new)
            hands.frames.typing = new
        }
        // Picked by its picture on a monitor: its page comes up.
        .onChange(of: open, initial: true) { _, id in
            if let i = rows.firstIndex(where: { $0.id == id }) { page = i / max(1, capacity) }
        }
        .onDisappear { hands.pointed = nil }
        .overlay(alignment: .topLeading) {
            RowDragView(feed: hands.lifting, rows: here, frames: frames) { drag in
                let gap = Layers.gap(at: drag.at.y, rows: here.compactMap { frames[$0.id] })
                guard near(drag.at, here), Layers.move(drag.element, to: first + gap, rows: elements, in: scene) != nil else { return nil }
                return (gap, Double(Layers.depth(at: first + gap, rows: elements)) * Self.step)
            }
        }
    }

    /// How far in what is in a group stands.
    private static let step = 16.0

    private func choice(_ c: SceneMenu.Choice) -> some View {
        Button(c.not.map { "\(c.title) (\($0))" } ?? c.title) { model.run(c.command) }.disabled(c.not != nil || !model.may(c.command))
    }

    /// A hand that strays a little off the rows still means the rows.
    private func near(_ at: CGPoint, _ rows: [ElementRow]) -> Bool {
        rows.compactMap { frames[$0.id] }.reduce(CGRect.null) { $0.union($1) }.insetBy(dx: -30, dy: -20).contains(at)
    }

    private func turn(_ symbol: String, _ words: String, _ may: Bool, _ go: @escaping () -> Void) -> some View {
        Button {
            hands.picked = nil
            go()
        } label: {
            Image(systemName: symbol).font(.system(size: 11, weight: .semibold)).frame(width: 14, height: 26).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).disabled(!may).help(words)
    }
}

/// The scene on the air is locked (row 78): what unlocks it, where the key is
/// that adds to a scene that is not.
private struct UnlockKey: View {
    let nudged: Bool
    let turn: () -> Void

    var body: some View {
        Button(action: turn) {
            VStack(spacing: 3) {
                Image(systemName: "lock.fill").font(.system(size: 12, weight: .semibold))
                Text("UNLOCK").font(.system(size: 9, weight: .semibold)).tracking(0.2).lineLimit(1).fixedSize()
            }
            .frame(maxWidth: .infinity, minHeight: 40).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .onAir, lit: nudged, acts: true, inset: 0))
        .help("The viewers see this scene: what it is made of cannot be changed by accident. Press to change it. It locks again when another scene comes on")
        .accessibilityLabel("Unlock the scene on the air")
    }
}

/// How far a change reaches: both answers in sight, one of them lit.
struct ReachSwitch: View {
    @Binding var every: Bool
    /// Why it cannot be every scene now.
    var not: String?
    let this: String
    let all: String
    /// In a narrow row, beside more keys.
    var short = false

    var body: some View {
        HStack(spacing: 0) {
            key(short ? "HERE" : "THIS SCENE", lit: !every, help: this) { every = false }
            key("EVERY SCENE", lit: every, help: not ?? all) { every = true }.disabled(not != nil)
        }
        .fixedSize()
    }

    private func key(_ word: String, lit: Bool, help: String, _ go: @escaping () -> Void) -> some View {
        Button(action: go) { KeyWord(word) }.buttonStyle(BoardButtonStyle(role: .neutral, lit: lit, inset: 5)).help(help)
            .accessibilityAddTraits(lit ? .isSelected : [])
    }
}

/// The Scene list's Add key (v0.4.46 row 37): something more in the scene.
private struct AddToSceneKey: View {
    @ObservedObject var model: ShellModel
    let scene: InspectedScene
    let rows: [ElementRow]
    let frames: FrameHands
    let bring: ([URL], Slideshow.Use) -> Void

    var body: some View {
        Menu {
            AddSourceLines(model: model, scenes: AddMenu.scenes(for: scene.id, show: model.show), add: { s in Task { await model.runSequence(AddMenu.adding(s, AddMenu.put(s, in: scene, rows: rows))) } },
                           file: { FileDropping.pick("to put in \(scene.name)") { bring($0, .scene) } },
                           slideshow: { FileDropping.pictures("for a slideshow in \(scene.name)") { bring($0, .slideshow) } })
            Divider()
            Menu {
                Button { shoulder(nil) } label: { Label("Words", systemImage: "text.rectangle") }
                Button { FileDropping.pick("to put over a shoulder in \(scene.name)") { frames.wait(for: rows, in: scene.id); bring($0, .shoulder) } } label: {
                    Label("Video or Picture…", systemImage: "photo.on.rectangle")
                }
                ForEach(FrameLook.sources(show: model.show, inputs: model.namedInputs), id: \.first!.id) { kind in
                    Section { ForEach(kind) { s in Button { shoulder(s) } label: { Label(s.title, systemImage: s.symbol) } } }
                }
            } label: { Label("Over the Shoulder", systemImage: "person.crop.rectangle") }
        } label: {
            RowEndKey(symbol: "plus", word: "ADD")
        }
        .menuStyle(.button).menuIndicator(.hidden)
        .buttonStyle(BoardButtonStyle(role: scene.live ? .onAir : .neutral, lit: false, inset: 0))
        .disabled(!model.may(.sceneSet(sceneId: scene.id, elements: [])))
        .help(scene.live ? "Put something more in \(scene.name): it is on the air, and seen at once" : "Put something more in \(scene.name)")
    }

    private func shoulder(_ source: AddSource?) {
        frames.wait(for: rows, in: scene.id)
        Task { await model.runSequence([FrameLook.shoulder(source, in: scene, rows: rows, show: model.show)]) }
    }
}

/// A row in the hand, and the light where it would go.
private struct RowDragView: View {
    @ObservedObject var feed: RowDragFeed
    let rows: [ElementRow]
    let frames: [String: CGRect]
    /// The gap among `rows` it would go into, and how far in that is; nil
    /// where nothing would change.
    let gap: (RowDrag) -> (at: Int, inset: Double)?

    var body: some View {
        GeometryReader { g in
            let origin = g.frame(in: .named(BoardSpace.name)).origin
            if let drag = feed.drag, let row = rows.first(where: { $0.id == drag.element }), let from = frames[row.id] {
                Color.black.opacity(0.62).frame(width: from.width, height: from.height)
                    .offset(x: from.minX - origin.x, y: from.minY - origin.y)
                if let (gap, inset) = gap(drag), let next = rows.indices.contains(gap) ? frames[rows[gap].id]?.minY : rows.last.flatMap({ frames[$0.id]?.maxY }) {
                    let half = ElementInspector.gap / 2
                    Rectangle().fill(.white).frame(width: g.size.width - inset, height: 3).shadow(color: .white.opacity(0.9), radius: 5)
                        .offset(x: inset, y: next - origin.y + (gap < rows.count ? -half : half) - 1.5)
                }
                InHand(name: row.name, width: min(from.width, 190), lamp: .white, at: CGPoint(x: drag.at.x - origin.x, y: drag.at.y - origin.y + 27))
            }
        }
        .allowsHitTesting(false)
    }
}

/// Files over the list: they go into its scene.
private struct FileOverList: View {
    @ObservedObject var feed: FileDragFeed
    let scene: InspectedScene

    var body: some View {
        if let drag = feed.drag {
            let lamp: Lamp = drag.cannot != nil ? .orange : scene.live ? .red : .green
            VStack {
                Spacer()
                Text(drag.cannot ?? (drag.pictures > 1 ? "Let go: a slideshow in \(scene.name)" : "Let go: into \(scene.name)")).font(.system(size: 13, weight: .bold)).foregroundStyle(Color.core(lamp))
                    .lineLimit(2).minimumScaleFactor(0.7).padding(.horizontal, 15).padding(.vertical, 12)
                    .background(GlassTile(light: .within(lamp))).padding(.bottom, 10)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background { LampFrame(lamp: lamp, width: 2) }
            .allowsHitTesting(false)
        }
    }
}

/// A graphic given to the scene (v0.4.46 row 34): its words, and the key that
/// takes it off.
private struct GraphicRowView: View {
    @ObservedObject var model: ShellModel
    let row: GraphicRow

    var body: some View {
        HStack(spacing: 7) {
            Button { model.run(row.takeOff) } label: {
                Mark("xmark", size: 11, strength: 0.8).frame(width: 30, height: ElementInspector.rowHeight).contentShape(Rectangle())
            }
            .buttonStyle(.plain).disabled(!model.may(row.takeOff))
            .help("Take \(row.name) off this scene")
            Mark("textformat", size: 12, strength: 0.8).frame(width: 18)
            Text(row.name).font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Color.etched).lineLimit(1)
            Text(row.detail).font(.system(size: 11)).foregroundStyle(Color.faint).lineLimit(1)
            Spacer(minLength: 0)
        }
        .frame(height: ElementInspector.rowHeight).padding(.trailing, 6)
        .background(GlassTile(cut: .row))
    }
}

struct ElementRowView: View {
    @ObservedObject var model: ShellModel
    let row: ElementRow
    let scene: InspectedScene
    @Binding var everyScene: Bool
    /// It is on the air too, and that scene is locked: this scene alone.
    let everyLocked: Bool
    @Binding var dial: RowDial?
    let isOpen: Bool
    /// How its settings are laid out while it is open.
    let room: ElementInspector.Room
    /// How many are out of sight while it is open.
    let others: Int
    /// For a slideshow: the scene's rows, its picture in the hand, and files for it.
    let rows: [ElementRow]
    @ObservedObject var frames: FrameHands
    let sliding: SlideDragFeed
    let join: ([URL]) -> Void
    /// Files for what is behind it.
    let bringBehind: ([URL]) -> Void
    let takeOut: ShellCommand
    /// Its name is being typed: this is told it, or nil to leave it.
    let renamed: ((String?) -> Void)?
    /// The row's name picked up: over or under another.
    let lift: Draggable<RowDrag>
    let toggle: () -> Void
    /// Files over a slideshow's row.
    @StateObject private var filing = FileDragFeed()

    var body: some View {
        if row.slides == nil { row(steps: nil) } else {
            row(steps: Slideshow.now(row, in: scene, show: model.show))
                .overlay { FileOverSlides(feed: filing, live: scene.live) }
                .onDrop(of: FileDropping.types, delegate: FileDropping(
                    feed: filing, may: { model.may(.sceneSet(sceneId: scene.id, elements: [])) },
                    target: { $0.hasPictures ? .gap(0) : .nowhere }, drop: { _, files in Task { join(await files()) } }))
        }
    }

    /// `steps`: where a slideshow is.
    private func row(steps: Slideshow.Now?) -> some View {
        let plays = ClipPlay.now(row, in: scene, show: model.show, masterFrame: model.telemetry.masterClockFrame, rate: boardRate)
        // One that is over and gone is on for the show: the hand sees nothing
        // of it, and wants it back.
        let seen = row.visible && !ClipPlay.gone(row, plays)
        let eye = seen || !row.visible ? ElementInspector.eye(row, in: scene, everyScene: everyScene) : ClipPlay.again(row, in: scene)
        let may = model.may(eye)
        let detail = row.slides.map { Slideshow.words(steps ?? .away, $0) } ?? plays.map(ClipPlay.words) ?? row.detail
        // One that is on a monitor says where it is between its keys.
        let stepped = steps.map { $0 != .away } ?? false
        let speaker = ElementInspector.speaker(row, in: scene, everyScene: everyScene)
        // Its own keys stand between its name and the arrow.
        let apart = stepped || speaker != nil || plays == .over
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 7) {
                Button { model.setElement(eye) } label: {
                    Mark(seen ? "eye.fill" : "eye.slash", size: 12.5, strength: seen ? 1 : 0.6)
                        .frame(width: 30, height: ElementInspector.rowHeight).contentShape(Rectangle())
                }
                .buttonStyle(.plain).disabled(!may)
                .help(seen ? "Hide \(row.name)" : "Show \(row.name)")
                if let renamed {
                    Mark(row.symbol, size: 12, strength: 0.8).frame(width: 18)
                    NameField(name: row.name, size: 12.5, done: renamed).frame(height: ElementInspector.rowHeight)
                } else { Button(action: toggle) {
                    HStack(spacing: 7) {
                        Mark(row.symbol, size: 12, strength: 0.8).frame(width: 18)
                        Text(row.name).font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Color.etched).lineLimit(1)
                        if !stepped { Text(detail).font(.system(size: 11)).monospacedDigit().foregroundStyle(Color.faint).lineLimit(1) }
                        Spacer(minLength: 0)
                        if !stepped {
                            if row.changed {
                                Text("changed").font(.system(size: 10, weight: .semibold)).foregroundStyle(Color.ink(.warning))
                            }
                            if !apart { arrow }
                        }
                    }
                    .frame(height: ElementInspector.rowHeight).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .modifier(lift)
                .help(isOpen ? "Close \(row.name)" : "Change \(row.name). Drag it over or under another, or right-click for more")
                if stepped { SlideStepper(model: model, row: row, words: detail, scene: scene) }
                if plays == .over {
                    let again = ClipPlay.again(row, in: scene)
                    Button { model.run(again) } label: {
                        Image(systemName: "play.fill").font(.system(size: 10.5, weight: .bold)).frame(width: 26, height: 24).contentShape(Rectangle())
                    }
                    .buttonStyle(BoardButtonStyle(role: .onAir, lit: false, acts: true, inset: 0))
                    .disabled(!model.may(again)).help("Play \(row.name) again from the start").accessibilityLabel("Play \(row.name) again")
                }
                if let speaker {
                    let heard = ElementInspector.loudness(row) > 0
                    Button { model.setElement(speaker) } label: {
                        Mark(heard ? "speaker.wave.2.fill" : "speaker.slash.fill", size: 11.5, strength: heard ? 0.9 : 0.6)
                            .frame(width: 26, height: ElementInspector.rowHeight).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain).disabled(!may)
                    .help("Turn the sound of \(row.name) \(heard ? "off" : "on") \(everyScene ? "in every scene" : "in this scene")")
                    .accessibilityLabel("Sound of \(row.name) \(heard ? "off" : "on")")
                }
                if apart {
                    Button(action: toggle) { arrow.frame(height: ElementInspector.rowHeight).contentShape(Rectangle()) }.buttonStyle(.plain)
                        .accessibilityLabel(isOpen ? "Close \(row.name)" : "Open \(row.name)")
                }
                }
            }
            .opacity(seen ? 1 : 0.6)
            if isOpen { controls(may, steps) }
        }
        .padding(.trailing, 6).padding(.bottom, isOpen ? 11 : 0)
        // One thin piece for each element; the open one is lit.
        .background(GlassTile(light: isOpen ? .within(scene.live ? .gold : .green) : .dark, cut: .row))
    }

    private var arrow: some View {
        HStack(spacing: 4) {
            if isOpen, others > 0 { KeyNote("\(others) more").fixedSize() }
            Image(systemName: isOpen ? "chevron.down" : "chevron.right").font(.system(size: 10, weight: .bold))
                .foregroundStyle(Color.faint).frame(width: 14)
        }
    }

    /// What the line below is among what the fader can be on.
    private var low: Bool { room != .whole }

    /// Every setting by its name, all at once (v0.4.46 row 79), each with how
    /// much of it there is; the lit one is what the fader is on.
    @ViewBuilder private func settings(_ may: Bool) -> some View {
        let all = ElementInspector.settings(row, room), on = word
        if all.count > 1 {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 0), count: ElementInspector.settingsAcross(room)), spacing: ElementInspector.settingGap) {
                ForEach(all, id: \.self) { d in
                    let value = ElementInspector.value(d, row)
                    Button { dial = d } label: {
                        HStack(spacing: 3) {
                            Text(d.word).font(.system(size: 10.5, weight: .semibold))
                            if let value { Text(value.replacingOccurrences(of: "%", with: "")).font(.system(size: 9.5, weight: .medium)).monospacedDigit().opacity(0.8) }
                        }
                        .lineLimit(1).minimumScaleFactor(0.75).padding(.horizontal, 1)
                        .frame(maxWidth: .infinity, minHeight: ElementInspector.settingHeight, maxHeight: ElementInspector.settingHeight).contentShape(Rectangle())
                    }
                    .buttonStyle(BoardButtonStyle(role: .neutral, lit: on == d, inset: 2))
                    .help(d.help(row.name)).accessibilityLabel(value.map { "\(d.title) \($0)" } ?? d.title)
                    .accessibilityAddTraits(on == d ? .isSelected : [])
                }
            }
            .disabled(!may).opacity(may ? 1 : 0.5)
        }
    }

    /// Two lines that take turns in a low window: the other one is up.
    private var turned: Bool { ElementInspector.on(dial, row, low: low).isBelow }

    private func controls(_ may: Bool, _ steps: Slideshow.Now?) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            if let slides = row.slides {
                SlideStrip(model: model, feed: sliding, row: row, slides: slides, now: steps ?? .away, scene: scene, rows: rows,
                           add: { FileDropping.pictures("for \(row.name)", join) })
            }
            if row.chart != nil, ChartLook.lines(row).count > 1 {
                ChartLines(model: model, row: row, scene: scene, everyScene: everyScene).disabled(!may).opacity(may ? 1 : 0.5)
            }
            if let worn = row.wears {
                FrameWords(worn: worn, live: scene.live, name: row.name, typing: frames.typing == row.id, typed: { frames.typing = nil }) { heading, text in
                    if let c = ElementInspector.words(heading: heading, text: text, row, in: scene, everyScene: everyScene) { model.setElement(c) }
                }
                .disabled(!may).opacity(may ? 1 : 0.5)
            }
            settings(may)
            if !turned {
                HStack(spacing: 8) {
                    if room == .menu || ElementInspector.settings(row, room).count < 2 { label(word) }
                    if case .frame(let part) = word, part.hasColor {
                        FrameColorKey(part: part, color: ElementInspector.color(part, row), name: row.name) { hex in
                            if let c = ElementInspector.color(part, hex, row, in: scene, everyScene: everyScene) { model.setElement(c) }
                        }
                        .disabled(!may).opacity(may ? 1 : 0.5)
                    }
                    fader.help(word.help(row.name)).disabled(!may).opacity(may ? 1 : 0.5).id(word)
                }
                .frame(height: 16)
            }
            if row.slides != nil, !low || turned {
                HStack(spacing: 8) {
                    if room == .menu { label(.slides) }
                    SlideSettings(model: model, settings: Slideshow.settings(row, rows: rows, in: scene), height: low ? 18 : 26)
                }
            }
            if row.chart != nil, !low || turned {
                HStack(spacing: 8) {
                    if room == .menu { label(.chart) } else if !low {
                        Text(RowDial.chart.word).font(.system(size: 11)).foregroundStyle(Color.faint).frame(width: Self.words, alignment: .leading)
                    }
                    ChartLooks(model: model, row: row, scene: scene, everyScene: everyScene, height: low ? 18 : 26)
                }
            }
            if row.movable {
                if row.hasWall, !low || turned { wall(may) }
                HStack(spacing: 0) {
                    let on = BoxPreset.of(row)
                    if row.canWear {
                        // First, for what it changes all the places are for.
                        Button { frames.press(row, in: scene, everyScene: everyScene, model: model) } label: {
                            FrameGlyph(lit: row.wears != nil).aspectRatio(16 / 9, contentMode: .fit)
                                .frame(maxWidth: 24)
                                .frame(maxWidth: .infinity, minHeight: 32, maxHeight: 32)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(BoardButtonStyle(role: .neutral, lit: row.wears != nil, inset: 3))
                        .disabled(!may)
                        .help(row.wears == nil ? "Put \(row.name) in a frame: an edge, a panel, and words of its own" : "Take \(row.name) out of its frame. Press again for the same one")
                        .accessibilityLabel(row.wears == nil ? "Put in a frame" : "Take out of the frame")
                    }
                    ForEach(BoxPreset.allCases) { p in
                        Button { model.setElement(ElementInspector.place(p, row, in: scene, everyScene: everyScene)) } label: {
                            // All of them fit the narrowest column (250 pt):
                            // the picture of the place gives way, not a place.
                            BoxGlyph(box: p.box, lit: on == p).aspectRatio(16 / 9, contentMode: .fit)
                                .frame(maxWidth: 24)
                                .frame(maxWidth: .infinity, minHeight: 32, maxHeight: 32)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(BoardButtonStyle(role: .neutral, lit: on == p, inset: 3))
                        .disabled(!may)
                        .help(p.words)
                        .accessibilityLabel(p.words)
                    }
                }
            }
            ViewThatFits(in: .horizontal) {
                foot()
                foot(marks: true)
                foot(marks: true, short: true)
            }
        }
        .padding(.leading, 8)
    }

    /// What concerns all of it: how far a change reaches, what a video does at
    /// its end, and the two that undo.
    private func foot(marks: Bool = false, short: Bool = false) -> some View {
        HStack(spacing: short ? 5 : 6) {
            ReachSwitch(every: $everyScene, not: everyLocked ? LiveLock.elsewhere : nil,
                        this: "What you change here changes in this scene alone", all: "What you change here changes in every scene that has it", short: short)
            if let ends = ClipPlay.setting(row, in: scene, everyScene: everyScene) {
                SlideSettings(model: model, settings: [ends], height: 26).frame(width: short ? 58 : 86)
            }
            Spacer(minLength: 0)
            let back = ElementInspector.asPlanned(row, in: scene)
            Button { if let back { model.setElement(back) } } label: {
                if marks { mark("arrow.uturn.backward") } else { KeyWord("RESET") }
            }
            .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
            .disabled(!(back.map(model.may) ?? false))
            .help("Put \(row.name) back the way the show has it, in this scene").accessibilityLabel("Reset \(row.name)")
            Button { model.run(takeOut) } label: { mark("xmark") }
                .buttonStyle(BoardButtonStyle(role: scene.live ? .live : .neutral, lit: false))
                .disabled(!model.may(takeOut))
                .help("Take \(row.name) out of \(scene.name)")
                .accessibilityLabel("Take \(row.name) out")
        }
    }

    private func mark(_ symbol: String) -> some View {
        Image(systemName: symbol).font(.system(size: 11)).frame(width: 14, height: 26).contentShape(Rectangle())
    }

    /// What the fader is on.
    private var word: RowDial { ElementInspector.on(dial, row, low: low) }

    @ViewBuilder private var fader: some View {
        if case .effect(let e) = word {
            RowFader(value: row.effects[e] ?? 0, usual: 0, bothWays: e.bothWays,
                     send: { model.setElement(ElementInspector.effect(e, $0, row, in: scene, everyScene: everyScene)) })
        } else if case .frame(let part) = word {
            if let much = ElementInspector.much(part, row) {
                RowFader(value: much, usual: ElementInspector.usual(part), send: { v in
                    if let c = ElementInspector.frame(part, v, row, in: scene, everyScene: everyScene) { model.setElement(c) }
                })
            } else {
                Spacer(minLength: 0)
            }
        } else if word == .sound {
            RowFader(value: ElementInspector.loudness(row), usual: 1, send: { model.setElement(ElementInspector.sound($0, row, in: scene, everyScene: everyScene)) })
        } else {
            RowFader(value: row.opacity, usual: 1, send: { model.setElement(ElementInspector.opacity($0, row, in: scene, everyScene: everyScene)) })
        }
    }

    /// What the line is for, and the key to what else it can be for.
    @ViewBuilder private func label(_ on: RowDial) -> some View {
        let word = Text(on.word).font(.system(size: 11)).foregroundStyle(Color.faint).lineLimit(1).fixedSize()
        if ElementInspector.dials(row, low: low).joined().contains(where: { $0 != on }) {
            Menu {
                DialMenu(row: row, low: low, dial: Binding(get: { on }, set: { dial = $0 }))
            } label: {
                HStack(spacing: 2) {
                    word
                    Mark("chevron.up.chevron.down", size: 7, strength: row.effects.isEmpty ? 0.6 : 1)
                }
                .frame(width: Self.words, alignment: .leading).contentShape(Rectangle())
            }
            .menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain)
            .help(row.canHave.isEmpty ? "Press for what else" : "\(row.sound == nil ? "Its" : "Its sound, its") light, its colors, its edges: press for what the fader is on")
        } else {
            word.frame(width: Self.words, alignment: .leading)
        }
    }

    /// As wide as the longest of those words with its mark.
    private static let words = 58.0

    /// What is taken out of the picture's background (row 57): a colour, and
    /// while one is, how much of it.
    private func wall(_ may: Bool) -> some View {
        let on = row.wall.map { w in WallColor.allCases.first { $0.rawValue == w.color.lowercased() } }
        let height: CGFloat = low ? 18 : 26
        return HStack(spacing: 8) {
            if room == .menu { label(.background) } else if !low {
                Text(RowDial.background.word).font(.system(size: 11)).foregroundStyle(Color.faint).frame(width: Self.words, alignment: .leading)
            }
            HStack(spacing: 0) {
                ForEach(WallColor.allCases) { c in
                    Button { model.setElement(ElementInspector.wall(c, row, in: scene, everyScene: everyScene)) } label: {
                        Circle().fill(Self.paint(c)).overlay(Circle().strokeBorder(.white.opacity(on == c ? 0.9 : 0.35), lineWidth: 1))
                            .frame(width: low ? 8 : 11, height: low ? 8 : 11).frame(width: 26, height: height).contentShape(Rectangle())
                    }
                    .buttonStyle(BoardButtonStyle(role: .neutral, lit: on == c, inset: 3))
                    .help(on == c ? "Leave the \(c.word) in" : "Take the \(c.word) behind \(row.name) out: what is under it shows")
                    .accessibilityLabel("Remove \(c.word)")
                }
            }
            .disabled(!may).opacity(may ? 1 : 0.5)
            if let wall = row.wall {
                RowFader(value: wall.tolerance, usual: WallColor.usual, send: { model.setElement(ElementInspector.wall(much: $0, row, in: scene, everyScene: everyScene)) })
                    .help("How much of it goes: more, when some of it is still seen; less, when \(row.name) goes with it")
                    .disabled(!may).opacity(may ? 1 : 0.5)
                BehindKey(model: model, row: row, rows: rows, scene: scene, height: height, bring: bringBehind)
            } else {
                Spacer(minLength: 0)
            }
        }
        .frame(height: height)
    }

    private static func paint(_ c: WallColor) -> Color {
        switch c {
        case .green: Color(BoardRGB(0x1AA633))
        case .blue: Color(BoardRGB(0x1A40BF))
        case .black: .black
        }
    }
}

/// What is seen where the wall was (v0.4.46 row 86).
private struct BehindKey: View {
    @ObservedObject var model: ShellModel
    let row: ElementRow
    let rows: [ElementRow]
    let scene: InspectedScene
    let height: CGFloat
    let bring: ([URL]) -> Void

    var body: some View {
        let choices = Behind.choices(row, rows: rows, in: scene, show: model.show)
        let now = Behind.now(row, rows: rows)
        Menu {
            Section("Behind \(row.name)") {
                ForEach(choices) { c in
                    Toggle(isOn: Binding(get: { c.on }, set: { _ in if !c.on { model.run(c.command) } })) { Label(c.title, systemImage: c.symbol) }
                }
            }
            Divider()
            Button { FileDropping.behind(row.name, bring) } label: { Label("Picture or Video…", systemImage: "photo.badge.plus") }
        } label: {
            Text("BEHIND").font(.system(size: 10.5, weight: .semibold)).lineLimit(1).fixedSize()
                .padding(.horizontal, 7).frame(height: height).contentShape(Rectangle())
        }
        .menuStyle(.button).menuIndicator(.hidden)
        .buttonStyle(BoardButtonStyle(role: scene.live || now != nil ? .onAir : .neutral, lit: now != nil, inset: 0))
        .fixedSize()
        .disabled(!model.may(.sceneSet(sceneId: scene.id, elements: [])))
        .help(now.map { "\($0.name) is behind \(row.name). Press for another, or for nothing" } ?? "Put a picture or a video behind \(row.name), where the wall was")
        .accessibilityLabel("Behind \(row.name): \(now?.name ?? "nothing")")
    }
}

/// What a row's fader can be on, the one it is on ticked (v0.4.46 row 66).
private struct DialMenu: View {
    let row: ElementRow
    let low: Bool
    @Binding var dial: RowDial?

    var body: some View {
        let dials = ElementInspector.dials(row, low: low)
        ForEach(dials.indices, id: \.self) { i in
            if i > 0 { Divider() }
            ForEach(dials[i], id: \.self) { d in
                Toggle(ElementInspector.title(d, row), isOn: Binding(get: { dial == d }, set: { _ in dial = d }))
            }
        }
    }
}

/// The board's fader in an element's row, from none to all, or as far the one
/// way as the other: a drag moves the knob from where it is, a double click
/// puts it where it usually is.
private struct RowFader: View {
    let value: Double
    let usual: Double
    var bothWays = false
    let send: (Double) -> Void
    /// The value under the hand, until the control plane's state carries it back.
    @State private var held: Double?
    @State private var start: Double?

    var body: some View {
        let value = held ?? value
        HStack(spacing: 8) {
            GeometryReader { g in
                let w = g.size.width, least = bothWays ? -1.0 : 0, all = 1 - least, x = w * (min(1, value) - least) / all
                ZStack(alignment: .leading) {
                    FaderGroove(from: bothWays ? w / 2 : 0, to: x)
                    Knob().frame(width: 9, height: 15).offset(x: x - 4.5)
                }
                .frame(width: w, height: g.size.height).contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 1)
                        .onChanged { v in
                            let from = start ?? value
                            start = from
                            set(min(1, max(least, from + v.translation.width / max(1, w) * all)))
                        }
                        .onEnded { _ in
                            start = nil
                            letGo()
                        }
                )
                .simultaneousGesture(TapGesture(count: 2).onEnded {
                    set(usual)
                    letGo()
                })
            }
            .frame(height: 16)
            FaderReadout(text: ElementInspector.percent(value, bothWays: bothWays), away: abs(value - usual) > 0.004, width: 54,
                         help: "Back to \(ElementInspector.percent(usual, bothWays: bothWays))") {
                set(usual)
                letGo()
            }
        }
    }

    private func set(_ value: Double) {
        guard value != held else { return }
        held = value
        send(value)
    }

    /// Show the value let go of for a moment, then the control plane's.
    private func letGo() {
        let value = held
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            if held == value { held = nil }
        }
    }
}

/// A place, drawn: the frame, and the part of it the picture takes.
struct BoxGlyph: View {
    let box: ShowStateView.Box
    let lit: Bool

    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .topLeading) {
                Rectangle().stroke(.foreground.opacity(lit ? 0.9 : 0.45), lineWidth: 1)
                Rectangle().fill(.foreground.opacity(lit ? 0.95 : 0.55))
                    .frame(width: g.size.width * box.w, height: g.size.height * box.h)
                    .offset(x: g.size.width * box.x, y: g.size.height * box.y)
            }
        }
    }
}
