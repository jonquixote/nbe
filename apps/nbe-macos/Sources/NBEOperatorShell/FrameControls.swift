import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

// A frame's own controls on its picture's row (v0.4.46 row 69): the key that
// puts it on, its words, its colours. `NBEShell/FrameLook.swift` decides,
// these draw.

/// What the Scene list remembers of frames between two presses.
@MainActor
final class FrameHands: ObservableObject {
    /// The element whose words are to be typed next.
    @Published var typing: String?
    /// The frames that were taken off, by their elements: the same key puts
    /// them back as they were, with their words.
    private var last: [String: ShowStateView.Frame] = [:]
    /// Something is on its way into this scene, which had these.
    private var waiting: (scene: String, had: Set<String>, since: Date)?

    func press(_ row: ElementRow, in scene: InspectedScene, everyScene: Bool, model: ShellModel) {
        let key = "\(scene.id)/\(row.id)"
        let command = ElementInspector.framed(row, last: last[key], show: model.show, in: scene, everyScene: everyScene)
        last[key] = row.wears
        model.setElement(command)
    }

    func wait(for rows: [ElementRow], in scene: String) { waiting = (scene, Set(rows.map(\.id)), Date()) }

    /// What `scene` had before what it waits for, once: a file may take a
    /// while to be fetched, but not a minute.
    func waits(for scene: String) -> Set<String>? {
        guard let w = waiting, w.scene == scene else { return nil }
        waiting = nil
        return Date().timeIntervalSince(w.since) < 60 ? w.had : nil
    }
}

/// The words of a frame. Return puts them in it. For what is next, so does
/// leaving the line; on the air only Return does, for a line half typed is
/// not to be read by the viewers: it waits, and says so. Escape takes back
/// what was typed.
struct FrameWords: View {
    let worn: ShowStateView.Frame
    let live: Bool
    let name: String
    /// They are to be typed now.
    let typing: Bool
    let typed: () -> Void
    let send: (_ heading: String, _ text: String) -> Void
    private enum Line: Hashable { case heading, text }
    @State private var heading = ""
    @State private var text = ""
    @FocusState private var line: Line?

    private var changed: Bool { heading != worn.heading || text != worn.text }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField("Headline", text: $heading)
                .glassField().font(.system(size: 12.5, weight: .semibold)).lineLimit(1).focused($line, equals: .heading)
                .frame(height: ElementInspector.headingHeight)
            TextField("Text", text: $text, axis: .vertical)
                .textFieldStyle(.plain).font(.system(size: 11.5)).lineLimit(2, reservesSpace: true).focused($line, equals: .text)
                .padding(.horizontal, 8).frame(height: ElementInspector.textHeight).background(Slot())
        }
        .overlay(alignment: .bottomTrailing) {
            if changed {
                Button(action: go) {
                    HStack(spacing: 3) {
                        Text(live ? "PUT ON AIR" : "PUT IN").font(.system(size: 9.5, weight: .bold)).tracking(0.2)
                        Image(systemName: "return").font(.system(size: 8, weight: .bold))
                    }
                    .fixedSize().frame(height: 17)
                }
                .buttonStyle(BoardButtonStyle(role: live ? .onAir : .next, lit: false, light: .within(live ? .gold : .green), cut: Cut(inset: 0, radius: 4), inset: 6)).padding(4)
                .help(live ? "Put these words on the air. Return" : "Put these words in. Return")
            }
        }
        .onSubmit(go)
        .onExitCommand { (heading, text, line) = (worn.heading, worn.text, nil) }
        .onAppear {
            (heading, text) = (worn.heading, worn.text)
            begin()
        }
        .onChange(of: typing) { _, _ in begin() }
        .onChange(of: worn) { was, now in
            // Changed elsewhere: a line that is being typed is let be.
            if line != .heading, heading == was.heading { heading = now.heading }
            if line != .text, text == was.text { text = now.text }
        }
        .onChange(of: line) { was, now in if was != nil, now == nil, !live, changed { go() } }
        .onChange(of: heading) { _, new in if new.count > ShowStateView.Frame.headingMost { heading = String(new.prefix(ShowStateView.Frame.headingMost)) } }
        .onChange(of: text) { _, new in if new.count > ShowStateView.Frame.textMost { text = String(new.prefix(ShowStateView.Frame.textMost)) } }
        .help("The words of \(name)")
    }

    private func go() { if changed { send(heading, text) } }

    private func begin() {
        guard typing else { return }
        line = .heading
        typed()
    }
}

/// A part's colour: what it is, and with a press what it could be.
struct FrameColorKey: View {
    let part: FramePart
    /// "#RRGGBB"; nil for a band that is not there.
    let color: String?
    let name: String
    /// Nil: no band.
    let pick: (String?) -> Void

    var body: some View {
        Menu {
            if part == .band {
                Toggle("None", isOn: Binding(get: { color == nil }, set: { _ in pick(nil) }))
                Divider()
            }
            ForEach(FrameColor.allCases) { c in
                Toggle(isOn: Binding(get: { color?.lowercased() == c.rawValue }, set: { _ in pick(c.rawValue) })) {
                    Label { Text(c.word) } icon: { Image(nsImage: Self.dot(c.rawValue)) }
                }
            }
            Divider()
            Button("Another Color…") { ColorPanel.shared.open(color ?? FrameColor.white.rawValue) { pick($0) } }
        } label: {
            RoundedRectangle(cornerRadius: 3, style: .continuous).fill(color.map(Self.paint) ?? .clear)
                .overlay { RoundedRectangle(cornerRadius: 3, style: .continuous).strokeBorder(.white.opacity(0.5), lineWidth: 1) }
                .overlay { if color == nil { Rectangle().fill(.white.opacity(0.5)).frame(width: 20, height: 1).rotationEffect(.degrees(-32)) } }
                .frame(width: 22, height: 14).contentShape(Rectangle())
        }
        .menuStyle(.button).menuIndicator(.hidden).buttonStyle(.plain)
        .help("The color of the \(part.rawValue) of \(name)")
        .accessibilityLabel("Color of the \(part.rawValue)")
    }

    private static func parts(_ hex: String) -> (Double, Double, Double) {
        let n = Int(hex.dropFirst(), radix: 16) ?? 0
        return (Double((n >> 16) & 0xff) / 255, Double((n >> 8) & 0xff) / 255, Double(n & 0xff) / 255)
    }

    static func paint(_ hex: String) -> Color {
        let (r, g, b) = parts(hex)
        return Color(.sRGB, red: r, green: g, blue: b, opacity: 1)
    }

    fileprivate static func color(_ hex: String) -> NSColor {
        let (r, g, b) = parts(hex)
        return NSColor(srgbRed: r, green: g, blue: b, alpha: 1)
    }

    private static func dot(_ hex: String) -> NSImage {
        NSImage(size: NSSize(width: 13, height: 13), flipped: false) { rect in
            let dot = NSBezierPath(ovalIn: rect.insetBy(dx: 1, dy: 1))
            color(hex).setFill()
            dot.fill()
            NSColor(white: 0.55, alpha: 1).setStroke()
            dot.stroke()
            return true
        }
    }
}

/// The Mac's own colour window, for a colour the board does not offer: it
/// stands beside the board, and what it is on is seen at once.
@MainActor
private final class ColorPanel: NSObject {
    static let shared = ColorPanel()
    private var pick: ((String) -> Void)?

    func open(_ hex: String, _ pick: @escaping (String) -> Void) {
        let panel = NSColorPanel.shared
        // Its first colour is no choice of the hand's.
        self.pick = nil
        panel.showsAlpha = false
        panel.isContinuous = true
        panel.setTarget(self)
        panel.setAction(#selector(changed(_:)))
        panel.color = FrameColorKey.color(hex)
        self.pick = pick
        panel.orderFront(nil)
    }

    @objc private func changed(_ panel: NSColorPanel) {
        guard let c = panel.color.usingColorSpace(.sRGB) else { return }
        let part = { (v: CGFloat) in Int((min(1, max(0, v)) * 255).rounded()) }
        pick?(String(format: "#%02x%02x%02x", part(c.redComponent), part(c.greenComponent), part(c.blueComponent)))
    }
}

/// What a right-click on a row offers of its frame.
struct FrameMenu: View {
    @ObservedObject var model: ShellModel
    let row: ElementRow
    let scene: InspectedScene
    let everyScene: Bool
    let frames: FrameHands

    var body: some View {
        if let worn = row.wears {
            Menu("Frame") {
                if !row.isCard {
                    Toggle("All of the Picture", isOn: said(worn.whole) { .init(whole: $0) })
                }
                Toggle("The Show's Own Letters", isOn: said(worn.font == .show) { .init(font: $0 ? .show : .house) })
                Divider()
                let others = ElementInspector.alike(row, in: scene, show: model.show)
                Button("Make Every Frame Look Like This") { others.forEach(model.setElement) }.disabled(others.isEmpty || !others.allSatisfy(model.may))
                if !row.isCard { Button("Take Out of the Frame", action: press) }
            }
        } else {
            Button("Put in a Frame", action: press)
        }
    }

    private func press() { frames.press(row, in: scene, everyScene: everyScene, model: model) }

    private func said(_ on: Bool, _ change: @escaping (Bool) -> FrameChange) -> Binding<Bool> {
        Binding(get: { on }, set: { model.setElement(ElementInspector.frame(change($0), row, in: scene, everyScene: everyScene)) })
    }
}

/// A frame, drawn: a picture with an edge, and a band at its foot.
struct FrameGlyph: View {
    let lit: Bool

    var body: some View {
        GeometryReader { g in
            let (w, h) = (g.size.width * 0.62, g.size.height)
            ZStack(alignment: .bottom) {
                RoundedRectangle(cornerRadius: 2).strokeBorder(.foreground.opacity(lit ? 0.95 : 0.6), lineWidth: 1.25)
                RoundedRectangle(cornerRadius: 1).fill(.foreground.opacity(lit ? 0.95 : 0.55)).frame(height: h * 0.26).padding(2.5)
            }
            .frame(width: w, height: h).frame(maxWidth: .infinity)
        }
    }
}
