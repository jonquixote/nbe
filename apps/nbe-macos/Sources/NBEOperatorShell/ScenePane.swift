import NBEProtocol
import NBEShell
import SwiftUI

/// The inspector (v0.4.46 row 23): the library panel's Scene side. A scene's
/// elements, top first; a press on the eye hides or shows one, a press on
/// its name opens it in place. `ElementInspector` decides, this draws.
struct ScenePane: View {
    @ObservedObject var model: ShellModel
    let inputs: [InputRow]
    @AppStorage("operate.previewOn") private var previewOn = true
    // A snapshot opens it as asked: `-fixture.place onAir -fixture.open cam`.
    @State private var place = boardFixture ? InspectedScene.Place(rawValue: UserDefaults.standard.string(forKey: "fixture.place") ?? "") ?? .next : .next
    @State private var open: String? = boardFixture ? UserDefaults.standard.string(forKey: "fixture.open") : nil
    @State private var page = 0
    @State private var everyScene = false

    var body: some View {
        let viewItem = OperatorView.pick(telemetry: model.telemetry.viewItem, status: model.status.viewItem)
        let previewItem = OperatorView.pick(telemetry: model.telemetry.previewItem, status: model.status.previewItem)
        let scenes = ElementInspector.scenes(show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn)
        if let scene = ElementInspector.held(scenes, picked: place) {
            let rows = ElementInspector.rows(show: model.show, scene: scene.id, inputs: inputs)
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) { ForEach(scenes) { key($0, held: $0.id == scene.id) } }
                if rows.isEmpty {
                    Text("Nothing in this scene").font(.system(size: 13)).foregroundStyle(Color(BoardPalette.label))
                } else {
                    GeometryReader { g in stack(rows, scene: scene, height: g.size.height) }
                }
            }
            .onChange(of: scene.id) { _, _ in
                open = nil
                page = 0
            }
        } else {
            Text("No scene on a monitor. Press one below to set it up here.")
                .font(.system(size: 13)).foregroundStyle(Color(BoardPalette.label)).fixedSize(horizontal: false, vertical: true)
        }
    }

    /// Which monitor's scene is held: the key wears the monitor's colour, so
    /// a hand about to change what is on the air sees red.
    private func key(_ s: InspectedScene, held: Bool) -> some View {
        Button { place = s.place } label: {
            VStack(alignment: .leading, spacing: 0) {
                Text(s.word).font(.system(size: 9, weight: .heavy)).tracking(0.8)
                Text(s.name).font(.system(size: 12, weight: .bold)).lineLimit(1).minimumScaleFactor(0.8)
            }
            .padding(.horizontal, 4).frame(maxWidth: .infinity, minHeight: 34, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: s.live ? .onAir : .next, lit: held))
        .help(s.live ? "\(s.name) is on the air: what you change here is seen at once" : "\(s.name) is next: set it up before it goes on")
    }

    private func stack(_ rows: [ElementRow], scene: InspectedScene, height: Double) -> some View {
        let p = ElementInspector.page(count: rows.count, capacity: ElementInspector.capacity(height: height, count: rows.count), asked: page)
        return VStack(alignment: .leading, spacing: ElementInspector.gap) {
            ForEach(rows[p.range]) { row in
                ElementRowView(model: model, row: row, scene: scene, everyScene: $everyScene, isOpen: open == row.id) {
                    open = open == row.id ? nil : row.id
                }
                .id("\(scene.id)/\(row.id)")
            }
            if p.of > 1 {
                HStack(spacing: 8) {
                    turn("chevron.left", "The elements above", p.number > 0) { page = p.number - 1 }
                    Text("\(p.range.lowerBound + 1)–\(p.range.upperBound) of \(rows.count)")
                        .font(.system(size: 11, weight: .semibold)).monospacedDigit().foregroundStyle(Color(BoardPalette.label))
                    turn("chevron.right", "The elements below", p.number + 1 < p.of) { page = p.number + 1 }
                }
                .frame(height: ElementInspector.rowHeight)
            }
        }
    }

    private func turn(_ symbol: String, _ words: String, _ may: Bool, _ go: @escaping () -> Void) -> some View {
        Button {
            open = nil
            go()
        } label: {
            Image(systemName: symbol).font(.system(size: 11, weight: .bold)).frame(width: 30, height: 22).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).disabled(!may).help(words)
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
        let may = !model.readOnly && model.may(eye)
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 7) {
                Button { model.setElement(eye) } label: {
                    Image(systemName: row.visible ? "eye.fill" : "eye.slash").font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(row.visible ? Color.white : Color(BoardPalette.label))
                        .frame(width: 30, height: ElementInspector.rowHeight).contentShape(Rectangle())
                }
                .buttonStyle(.plain).disabled(!may)
                .help(row.visible ? "Hide \(row.name)" : "Show \(row.name)")
                Button(action: toggle) {
                    HStack(spacing: 7) {
                        Image(systemName: row.symbol).font(.system(size: 12, weight: .semibold)).frame(width: 18)
                            .foregroundStyle(Color(BoardPalette.label))
                        Text(row.name).font(.system(size: 13, weight: .bold)).lineLimit(1)
                        Text(row.detail).font(.system(size: 11)).foregroundStyle(Color(BoardPalette.label)).lineLimit(1)
                        Spacer(minLength: 0)
                        if row.changed {
                            Text("changed").font(.system(size: 10, weight: .semibold)).foregroundStyle(Color.ink(.warning))
                        }
                        Image(systemName: isOpen ? "chevron.down" : "chevron.right").font(.system(size: 10, weight: .bold))
                            .foregroundStyle(Color(BoardPalette.label)).frame(width: 14)
                    }
                    .frame(height: ElementInspector.rowHeight).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(isOpen ? "Close \(row.name)" : "Change \(row.name)")
            }
            .opacity(row.visible ? 1 : 0.6)
            if isOpen { controls(may) }
        }
        .padding(.trailing, 6).padding(.bottom, isOpen ? 8 : 0)
        .background(Color.white.opacity(isOpen ? 0.07 : 0.03), in: .rect(cornerRadius: 6))
    }

    private func controls(_ may: Bool) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text("Solid").font(.system(size: 11)).foregroundStyle(Color(BoardPalette.label)).frame(width: 34, alignment: .leading)
                opacityFader(may)
            }
            if row.movable {
                HStack(spacing: 3) {
                    let on = BoxPreset.of(row.box)
                    ForEach(BoxPreset.allCases) { p in
                        Button { model.setElement(ElementInspector.place(p, row, in: scene, everyScene: everyScene)) } label: {
                            // All seven fit the narrowest column (250 pt):
                            // the picture of the place gives way, not a place.
                            BoxGlyph(box: p.box, lit: on == p).aspectRatio(16 / 9, contentMode: .fit)
                                .frame(maxWidth: 28).padding(.horizontal, 3)
                                .frame(maxWidth: .infinity, minHeight: 28, maxHeight: 28)
                                .background(Color.black.opacity(0.3), in: .rect(cornerRadius: 6))
                                .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.ink(.neutral).opacity(0.6), lineWidth: 1))
                                .opacity(may ? 1 : 0.35)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(!may)
                        .help(p.words)
                        .accessibilityLabel(p.words)
                    }
                }
            }
            HStack(spacing: 6) {
                Button { everyScene.toggle() } label: {
                    Text(everyScene ? "EVERY SCENE" : "THIS SCENE").font(.system(size: 10, weight: .heavy)).tracking(0.3)
                        .padding(.horizontal, 6).frame(minWidth: 96, minHeight: 22).contentShape(Rectangle())
                }
                .buttonStyle(LatchKeyStyle(latched: !everyScene))
                .help(everyScene ? "What you change here changes in every scene that has it. Press for this scene alone"
                      : "What you change here changes in this scene alone. Press for every scene that has it")
                Spacer(minLength: 0)
                let back = ElementInspector.asPlanned(row, in: scene)
                Button { if let back { model.setElement(back) } } label: {
                    Text("AS PLANNED").font(.system(size: 10, weight: .heavy)).tracking(0.3)
                        .padding(.horizontal, 6).frame(minHeight: 22).contentShape(Rectangle())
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
                    Capsule().fill(Color.white.opacity(0.1)).frame(height: 4)
                    Capsule().fill(Color.white.opacity(0.35)).frame(width: max(0, x), height: 4)
                    RoundedRectangle(cornerRadius: 2).fill(Color.white).frame(width: 8, height: 14).offset(x: x - 4)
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
                RoundedRectangle(cornerRadius: 2).stroke(Color.white.opacity(lit ? 0.9 : 0.35), lineWidth: 1)
                RoundedRectangle(cornerRadius: 1).fill(Color.white.opacity(lit ? 0.95 : 0.45))
                    .frame(width: g.size.width * box.w, height: g.size.height * box.h)
                    .offset(x: g.size.width * box.x, y: g.size.height * box.y)
            }
        }
    }
}
