import NBEProtocol
import NBEShell
import SwiftUI

/// The inspector (v0.4.46 row 23): the library panel's Scene side. A scene's
/// elements, top first; a press on the eye hides or shows one, a press on
/// its name opens it in place. `ElementInspector` decides, this draws.
struct ScenePane: View {
    @ObservedObject var model: ShellModel
    @ObservedObject var hands: ElementHands
    let inputs: [InputRow]
    @AppStorage("operate.previewOn") private var previewOn = true
    @State private var page = 0
    @State private var everyScene = false

    var body: some View {
        let viewItem = OperatorView.pick(telemetry: model.telemetry.viewItem, status: model.status.viewItem)
        let previewItem = OperatorView.pick(telemetry: model.telemetry.previewItem, status: model.status.previewItem)
        let scenes = ElementInspector.scenes(show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn)
        if let scene = ElementInspector.held(scenes, picked: hands.place) {
            let rows = GraphicRow.of(item: scene.item, show: model.show).map(StackRow.graphic)
                + ElementInspector.rows(show: model.show, scene: scene.id, inputs: inputs).map(StackRow.element)
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 0) { ForEach(scenes) { key($0, held: $0.id == scene.id) } }
                if rows.isEmpty {
                    Text("Nothing in this scene").font(.system(size: 13)).foregroundStyle(Color.faint)
                } else {
                    GeometryReader { g in stack(rows, scene: scene, height: g.size.height) }
                }
            }
            .onChange(of: scene.id) { _, _ in page = 0 }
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

    private func stack(_ rows: [StackRow], scene: InspectedScene, height: Double) -> some View {
        let capacity = ElementInspector.capacity(height: height, count: rows.count)
        let p = ElementInspector.page(count: rows.count, capacity: capacity, asked: page)
        let open = hands.picked.flatMap { $0.scene == scene.id ? $0.element : nil }
        return VStack(alignment: .leading, spacing: ElementInspector.gap) {
            ForEach(rows[p.range]) { item in
                switch item {
                case .graphic(let row): GraphicRowView(model: model, row: row)
                case .element(let row):
                    ElementRowView(model: model, row: row, scene: scene, everyScene: $everyScene, isOpen: open == row.id) {
                        hands.picked = open == row.id ? nil : PickedElement(scene: scene.id, element: row.id)
                    }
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
                Button(action: toggle) {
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
                .help(isOpen ? "Close \(row.name)" : "Change \(row.name)")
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
