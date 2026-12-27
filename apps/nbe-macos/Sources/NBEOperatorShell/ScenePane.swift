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
    let join: ([URL], InspectedScene) -> Void
    /// Where the rows are, in the board's own coordinates.
    @State private var frames: [String: CGRect] = [:]
    @AppStorage("operate.previewOn") private var previewOn = true
    @AppStorage(InputNames.storageKey) private var namesJSON = "{}"
    /// The element whose name is being typed.
    @State private var renaming: String?
    @State private var page = 0
    @State private var everyScene = false

    var body: some View {
        let viewItem = OperatorView.pick(telemetry: model.telemetry.viewItem, status: model.status.viewItem)
        let previewItem = OperatorView.pick(telemetry: model.telemetry.previewItem, status: model.status.previewItem)
        let scenes = ElementInspector.scenes(show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn)
        if let scene = ElementInspector.held(scenes, picked: hands.place) {
            let elements = ElementInspector.rows(show: model.show, scene: scene.id, inputs: inputs, names: InputNames.decode(namesJSON), package: model.status.package?.path)
            let rows = GraphicRow.of(item: scene.item, show: model.show).map(StackRow.graphic) + elements.map(StackRow.element)
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 0) {
                    ForEach(scenes) { key($0, held: $0.id == scene.id) }
                    AddToSceneKey(model: model, scene: scene, rows: elements) { join($0, scene) }.frame(width: 44)
                }
                .frame(height: 40)
                if rows.isEmpty {
                    Text("Nothing in this scene yet. Add a camera, a guest or a picture with +, or drop a file here.")
                        .font(.system(size: 13)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                } else {
                    GeometryReader { g in stack(rows, elements, scene: scene, height: g.size.height) }
                }
            }
            .frame(maxHeight: .infinity, alignment: .top).contentShape(Rectangle())
            .overlay { FileOverList(feed: hands.filing, scene: scene) }
            .onDrop(of: FileDropping.types, delegate: FileDropping(
                feed: hands.filing, may: { model.may(.sceneSet(sceneId: scene.id, elements: [])) },
                target: { $0.cannot == nil ? .gap(0) : .nowhere }, drop: { _, files in Task { join(await files(), scene) } }))
            .onChange(of: scene.id) { _, _ in page = 0; renaming = nil }
        } else {
            Text("No scene on a monitor. Press one below to set it up here.")
                .font(.system(size: 13)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
        }
    }

    /// Which monitor's scene is held: the key wears the monitor's colour, so
    /// a hand about to change what is on the air sees red.
    private func key(_ s: InspectedScene, held: Bool) -> some View {
        Button { hands.place = s.place } label: {
            VStack(alignment: .leading, spacing: 0) {
                Text(s.word).font(.system(size: 8, weight: .bold)).fontWidth(.expanded).tracking(0.5)
                Text(s.name).font(.system(size: 12, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.8)
            }
            .padding(.horizontal, 4).padding(.bottom, 6).frame(maxWidth: .infinity, minHeight: 40, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: s.live ? .onAir : .next, lit: held))
        .help(s.live ? "\(s.name) is on the air: what you change here is seen at once" : "\(s.name) is next: set it up before it goes on")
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

    /// An empty name is the plain one again.
    private func call(_ row: ElementRow, _ name: String) {
        guard let naming = row.naming else { return }
        namesJSON = InputNames.encode(InputNames.renamed(InputNames.decode(namesJSON), id: naming.key, to: name, defaultName: naming.plain))
    }

    private func stack(_ rows: [StackRow], _ elements: [ElementRow], scene: InspectedScene, height: Double) -> some View {
        let capacity = ElementInspector.capacity(height: height, count: rows.count)
        let p = ElementInspector.page(count: rows.count, capacity: capacity, asked: page)
        let open = hands.picked.flatMap { $0.scene == scene.id ? $0.element : nil }
        // The elements on this page, and the one it starts with.
        let here = rows[p.range].compactMap { if case .element(let e) = $0 { e } else { nil } }
        let first = here.first.flatMap { f in elements.firstIndex { $0.id == f.id } } ?? 0
        return VStack(alignment: .leading, spacing: ElementInspector.gap) {
            ForEach(rows[p.range]) { item in
                switch item {
                case .graphic(let row): GraphicRowView(model: model, row: row)
                case .element(let row):
                    ElementRowView(model: model, row: row, scene: scene, everyScene: $everyScene, isOpen: open == row.id,
                                   takeOut: Layers.takeOut(row.id, rows: elements, in: scene),
                                   renamed: renaming == row.id ? { name in
                                       if let name { call(row, name) }
                                       renaming = nil
                                   } : nil,
                                   lift: Draggable(feed: hands.lifting, held: { RowDrag(element: row.id, at: $0) }) { drag in
                                       let gap = first + Layers.gap(at: drag.at.y, rows: here.compactMap { frames[$0.id] })
                                       guard near(drag.at, here), let go = Layers.move(row.id, to: gap, rows: elements, in: scene), model.may(go) else { return }
                                       model.run(go)
                                   }) {
                        hands.picked = open == row.id ? nil : PickedElement(scene: scene.id, element: row.id)
                    }
                    .contextMenu {
                        if let naming = row.naming {
                            Button("Rename…") { renaming = row.id }
                            if naming.plain != row.name { Button("Call It \(naming.plain) Again") { call(row, "") } }
                            Divider()
                        }
                        ForEach(Layers.menu(row, rows: elements, in: scene)) { c in
                            Button(c.not.map { "\(c.title) (\($0))" } ?? c.title) { model.run(c.command) }.disabled(c.not != nil || !model.may(c.command))
                        }
                    }
                    .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(BoardSpace.name)) } action: { frames[row.id] = $0 }
                    .onHover { on in
                        let this = PickedElement(scene: scene.id, element: row.id)
                        if on { hands.pointed = this } else if hands.pointed == this { hands.pointed = nil }
                    }
                    .id("\(scene.id)/\(row.id)")
                }
            }
            if p.of > 1 {
                HStack(spacing: 8) {
                    turn("chevron.left", "The elements above", p.number > 0) { page = p.number - 1 }
                    Text("\(p.range.lowerBound + 1)–\(p.range.upperBound) of \(rows.count)")
                        .font(.system(size: 11, weight: .semibold)).monospacedDigit().foregroundStyle(Color.faint)
                    turn("chevron.right", "The elements below", p.number + 1 < p.of) { page = p.number + 1 }
                }
                .frame(height: ElementInspector.rowHeight)
            }
        }
        // Picked by its picture on a monitor: its page comes up.
        .onChange(of: open, initial: true) { _, id in
            if let i = rows.firstIndex(where: { $0.id == id }) { page = i / max(1, capacity) }
        }
        .onDisappear { hands.pointed = nil }
        .overlay(alignment: .topLeading) {
            RowDragView(feed: hands.lifting, rows: here, frames: frames) { drag in
                let gap = Layers.gap(at: drag.at.y, rows: here.compactMap { frames[$0.id] })
                return near(drag.at, here) && Layers.move(drag.element, to: first + gap, rows: elements, in: scene) != nil ? gap : nil
            }
        }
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
            Image(systemName: symbol).font(.system(size: 11, weight: .semibold)).padding(.bottom, 4).frame(width: 30, height: 26).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).disabled(!may).help(words)
    }
}

/// The Scene list's Add key (v0.4.46 row 37): something more in the scene.
private struct AddToSceneKey: View {
    @ObservedObject var model: ShellModel
    let scene: InspectedScene
    let rows: [ElementRow]
    let bring: ([URL]) -> Void

    var body: some View {
        Menu {
            AddSourceLines(model: model, add: { s in Task { await model.runSequence(AddMenu.adding(s, AddMenu.put(s, in: scene, rows: rows))) } },
                           file: { FileDropping.pick("to put in \(scene.name)", bring) })
        } label: {
            RowEndKey(symbol: "plus", word: "ADD")
        }
        .menuStyle(.button).menuIndicator(.hidden)
        .buttonStyle(BoardButtonStyle(role: scene.live ? .onAir : .neutral, lit: false, foot: .panel, inset: 0))
        .disabled(!model.may(.sceneSet(sceneId: scene.id, elements: [])))
        .help(scene.live ? "Put something more in \(scene.name): it is on the air, and seen at once" : "Put something more in \(scene.name)")
    }
}

/// A row in the hand, and the light where it would go.
private struct RowDragView: View {
    @ObservedObject var feed: RowDragFeed
    let rows: [ElementRow]
    let frames: [String: CGRect]
    /// The gap among `rows` it would go into; nil where nothing would change.
    let gap: (RowDrag) -> Int?

    var body: some View {
        GeometryReader { g in
            let origin = g.frame(in: .named(BoardSpace.name)).origin
            if let drag = feed.drag, let row = rows.first(where: { $0.id == drag.element }), let from = frames[row.id] {
                Color.black.opacity(0.62).frame(width: from.width, height: from.height)
                    .offset(x: from.minX - origin.x, y: from.minY - origin.y)
                if let gap = gap(drag), let next = rows.indices.contains(gap) ? frames[rows[gap].id]?.minY : rows.last.flatMap({ frames[$0.id]?.maxY }) {
                    let half = ElementInspector.gap / 2
                    Rectangle().fill(.white).frame(width: g.size.width, height: 3).shadow(color: .white.opacity(0.9), radius: 5)
                        .offset(y: next - origin.y + (gap < rows.count ? -half : half) - 1.5)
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
            let lamp: Lamp = drag.cannot != nil ? .amber : scene.live ? .red : .green
            VStack {
                Spacer()
                Text(drag.cannot ?? "Let go: into \(scene.name)").font(.system(size: 13, weight: .bold)).foregroundStyle(Color.core(lamp))
                    .lineLimit(2).minimumScaleFactor(0.7).padding(.horizontal, 12).padding(.top, 8).padding(.bottom, 13)
                    .background(GlassTile(line: .on(lamp), foot: .panel, flood: 1)).padding(.bottom, 10)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background { LampFrame(lamp: lamp, width: 4, strength: 1) }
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
            Text(row.name).font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Color(BoardRGB(0xE4E8EA))).lineLimit(1)
            Text(row.detail).font(.system(size: 11)).foregroundStyle(Color.faint).lineLimit(1)
            Spacer(minLength: 0)
        }
        .frame(height: ElementInspector.rowHeight).padding(.trailing, 6)
        .background(GlassTile(line: nil, foot: Foot(inset: 4, rise: 2.5, thickness: 1.25)))
    }
}

struct ElementRowView: View {
    @ObservedObject var model: ShellModel
    let row: ElementRow
    let scene: InspectedScene
    @Binding var everyScene: Bool
    let isOpen: Bool
    let takeOut: ShellCommand
    /// Its name is being typed: this is told it, or nil to leave it.
    let renamed: ((String?) -> Void)?
    /// The row's name picked up: over or under another.
    let lift: Draggable<RowDrag>
    let toggle: () -> Void
    /// The opacity under the hand, until the control plane's state carries it back.
    @State private var held: Double?
    @State private var start: Double?

    var body: some View {
        let eye = ElementInspector.eye(row, in: scene, everyScene: everyScene)
        let may = model.may(eye)
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 7) {
                Button { model.setElement(eye) } label: {
                    Mark(row.visible ? "eye.fill" : "eye.slash", size: 12.5, strength: row.visible ? 1 : 0.6)
                        .frame(width: 30, height: ElementInspector.rowHeight).contentShape(Rectangle())
                }
                .buttonStyle(.plain).disabled(!may)
                .help(row.visible ? "Hide \(row.name)" : "Show \(row.name)")
                if let renamed {
                    Mark(row.symbol, size: 12, strength: 0.8).frame(width: 18)
                    NameField(name: row.name, size: 12.5, done: renamed).frame(height: ElementInspector.rowHeight)
                } else { Button(action: toggle) {
                    HStack(spacing: 7) {
                        Mark(row.symbol, size: 12, strength: 0.8).frame(width: 18)
                        Text(row.name).font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Color(BoardRGB(0xE4E8EA))).lineLimit(1)
                        Text(row.detail).font(.system(size: 11)).foregroundStyle(Color.faint).lineLimit(1)
                        Spacer(minLength: 0)
                        if row.changed {
                            Text("changed").font(.system(size: 10, weight: .semibold)).foregroundStyle(Color.ink(.warning))
                        }
                        Image(systemName: isOpen ? "chevron.down" : "chevron.right").font(.system(size: 10, weight: .bold))
                            .foregroundStyle(Color.faint).frame(width: 14)
                    }
                    .frame(height: ElementInspector.rowHeight).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .modifier(lift)
                .help(isOpen ? "Close \(row.name)" : "Change \(row.name). Drag it over or under another, or right-click for more")
                }
            }
            .opacity(row.visible ? 1 : 0.6)
            if isOpen { controls(may) }
        }
        .padding(.trailing, 6).padding(.bottom, isOpen ? 11 : 0)
        // One thin piece for each element; the open one is lit.
        .background(GlassTile(line: isOpen ? .on(scene.live ? .red : .green) : nil, foot: Foot(inset: 4, rise: 2.5, thickness: 1.25)))
    }

    private func controls(_ may: Bool) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text("Solid").font(.system(size: 11)).foregroundStyle(Color.faint).frame(width: 34, alignment: .leading)
                opacityFader(may)
            }
            if row.movable {
                HStack(spacing: 0) {
                    let on = BoxPreset.of(row.box)
                    ForEach(BoxPreset.allCases) { p in
                        Button { model.setElement(ElementInspector.place(p, row, in: scene, everyScene: everyScene)) } label: {
                            // All seven fit the narrowest column (250 pt):
                            // the picture of the place gives way, not a place.
                            BoxGlyph(box: p.box, lit: on == p).aspectRatio(16 / 9, contentMode: .fit)
                                .frame(maxWidth: 24).padding(.bottom, 6)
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
            HStack(spacing: 6) {
                Button { everyScene.toggle() } label: {
                    KeyWord(everyScene ? "EVERY SCENE" : "THIS SCENE").padding(.horizontal, 4).frame(minWidth: 98)
                }
                .buttonStyle(LatchKeyStyle(latched: !everyScene))
                .help(everyScene ? "What you change here changes in every scene that has it. Press for this scene alone"
                      : "What you change here changes in this scene alone. Press for every scene that has it")
                Spacer(minLength: 0)
                let back = ElementInspector.asPlanned(row, in: scene)
                Button { if let back { model.setElement(back) } } label: {
                    KeyWord("AS PLANNED")
                }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
                .disabled(back == nil || !may)
                .help("Put \(row.name) back the way the show has it, in this scene")
                Button { model.run(takeOut) } label: {
                    Mark("xmark", size: 11).padding(.bottom, 4).frame(width: 26, height: 26).contentShape(Rectangle())
                }
                .buttonStyle(BoardButtonStyle(role: scene.live ? .onAir : .neutral, lit: false))
                .disabled(!model.may(takeOut))
                .help("Take \(row.name) out of \(scene.name)")
                .accessibilityLabel("Take \(row.name) out")
            }
        }
        .padding(.leading, 8)
    }

    /// The board's fader, for how solid the element is: a drag moves the
    /// knob from where it is, a double click makes it solid.
    private func opacityFader(_ may: Bool) -> some View {
        let value = held ?? row.opacity
        return HStack(spacing: 8) {
            GeometryReader { g in
                let w = g.size.width, x = w * value
                ZStack(alignment: .leading) {
                    FaderGroove(to: x)
                    Knob().frame(width: 9, height: 15).offset(x: x - 4.5)
                }
                .frame(width: w, height: g.size.height).contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 1)
                        .onChanged { v in
                            let from = start ?? value
                            start = from
                            set(min(1, max(0, from + v.translation.width / max(1, w))))
                        }
                        .onEnded { _ in
                            start = nil
                            letGo()
                        }
                )
                .simultaneousGesture(TapGesture(count: 2).onEnded {
                    set(1)
                    letGo()
                })
            }
            .frame(height: 16)
            Text("\(Int((value * 100).rounded()))%").font(.system(size: 11, weight: .semibold, design: .monospaced)).frame(width: 40, alignment: .trailing)
        }
        .disabled(!may).opacity(may ? 1 : 0.5)
        .help("How solid \(row.name) is: at 0% it is not seen. Drag to change it; double-click for all the way")
    }

    private func set(_ value: Double) {
        guard value != held else { return }
        held = value
        model.setElement(ElementInspector.opacity(value, row, in: scene, everyScene: everyScene))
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
                Rectangle().stroke(Color.white.opacity(lit ? 0.9 : 0.4), lineWidth: 1)
                Rectangle().fill(Color.white.opacity(lit ? 0.95 : 0.5))
                    .frame(width: g.size.width * box.w, height: g.size.height * box.h)
                    .offset(x: g.size.width * box.x, y: g.size.height * box.y)
            }
        }
    }
}
