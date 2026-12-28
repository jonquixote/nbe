import AppKit
import NBEShell
import SwiftUI

// The look's material (the operator's picture and words of 2026-12-24): "dark
// glass, warm amber from within, gold active, green next, red only for
// danger". A panel is dark glass with a thin lit rim; a key is a paler piece
// with a bevel the light catches, brightest at the middle of its head and its
// foot; a pane that is on is full of light, its words dark on it. What is lit
// and why is NBEShell's (`Lamps.swift`); how light falls is here, once, for
// every piece on every window.
//
// The board shares its GPU with the engine that makes the show, so light is
// painted, never computed: gradients and strokes, no blur and no material
// that samples what is behind it. What moves (a meter) is drawn apart from
// the glass it lies on, so that a voice never repaints a pane.

extension Color {
    static func core(_ lamp: Lamp) -> Color { Color(lamp.core) }
    static func body(_ lamp: Lamp) -> Color { Color(lamp.body) }
    static func glow(_ lamp: Lamp) -> Color { Color(lamp.glow) }
    /// Words and marks on dark glass.
    static let etched = Color(BoardRGB(0xE2E1DE))
    /// Quieter words: names of things, units.
    static let faint = Color(BoardPalette.label)
}

// MARK: - A piece of glass

/// How a piece is cut. The cells of the board touch, so that no press falls
/// between two keys; the glass stands a little in from its cell's sides, and
/// the gap between two pieces is both their insets.
struct Cut: Equatable {
    var inset = 3.0
    var radius = 9.0
    /// The width of the lit bevel round a key's face; a panel has none.
    var bevel = 0.0
    /// Its meter: its middle over the glass's foot, how thick it is, and how
    /// far in from the glass's sides it runs.
    var rise = 6.0
    var thickness = 3.0
    var side = 10.0

    static let panel = Cut()
    /// One row of a list inside a panel.
    static let row = Cut(inset: 1.5, radius: 6, rise: 3.5, thickness: 1.5, side: 8)
    static let key = Cut(inset: 2, radius: 6, bevel: 2.5, rise: 5, thickness: 2, side: 8)
    /// A scene's tile.
    static let tile = Cut(inset: 3, radius: 8, bevel: 3, rise: 8, thickness: 3, side: 11)
    /// A key of the top bar.
    static let bar = Cut(inset: 4, radius: 8, bevel: 3, rise: 7, thickness: 2.5, side: 11)
    /// Round a monitor.
    static let monitor = Cut(inset: 0, radius: 8)
}

/// One piece of glass in its cell, the light in it, and its meter.
struct GlassTile: View {
    /// What it is lit with; nil for what its line says.
    var light: GlassLight?
    var line: LampLine = .dark
    var cut = Cut.panel
    var pressed = false
    var hovering = false
    /// What it would light if pressed: a hand over it brings a little of that up.
    var hint: Lamp?

    /// How far light gets out round a piece.
    private static let spill = 7.0

    var body: some View {
        let light = light ?? line.glass
        let out = light == .dark && !hovering ? 0 : Self.spill
        let bead: Lamp? = if case .bead(let lamp) = line { lamp } else { nil }
        Canvas { g, size in
            GlassPainter(g: g, cell: CGRect(origin: .zero, size: size).insetBy(dx: out, dy: out), light: light, cut: cut,
                         pressed: pressed, hovering: hovering, hint: hint, bead: bead).paint()
        }
        .padding(-out)
        .overlay(alignment: .bottom) {
            if line.meter != nil {
                LightLine(line: line, thickness: cut.thickness, ink: light.isFull ? Color(light.ink) : nil)
                    .frame(height: cut.thickness).padding(.horizontal, cut.inset + cut.side)
                    .padding(.bottom, cut.inset + cut.rise - cut.thickness / 2)
            }
        }
        .allowsHitTesting(false)
    }
}

/// A row on a panel: glass of its own only while it is lit, its meter always.
struct RowGlass: View {
    let line: LampLine
    var light: GlassLight?
    var cut = Cut.row

    var body: some View {
        if (light ?? line.glass) != .dark {
            GlassTile(light: light, line: line, cut: cut)
        } else if line.meter != nil {
            VStack(spacing: 0) {
                Spacer(minLength: 0)
                LightLine(line: line, thickness: cut.thickness).frame(height: cut.thickness).padding(.horizontal, cut.inset + cut.side)
                    .padding(.bottom, cut.inset + cut.rise - cut.thickness / 2)
            }
        }
    }
}

/// A meter: segments, or for a sound small lamps in a row, lit as far as it
/// is loud; with a mark where it should reach.
struct LightLine: View {
    let line: LampLine
    var thickness = 3.0
    /// 0 to 1 along it.
    var mark: Double?
    /// On a pane full of light the meter is dark.
    var ink: Color?

    var body: some View {
        Live(line: line) { line in
            Canvas { g, size in
                paint(line, g, size)
                if let mark {
                    let x = Double(size.width) * max(0, min(1, mark)), tall = thickness + 6
                    g.fill(Path(roundedRect: CGRect(x: x - 1, y: (Double(size.height) - tall) / 2, width: 2, height: tall), cornerRadius: 1), with: .color(.white.opacity(0.9)))
                }
            }
        }
        .allowsHitTesting(false)
    }

    private func paint(_ line: LampLine, _ g: GraphicsContext, _ size: CGSize) {
        guard let all = line.meter else { return }
        let y = (size.height - thickness) / 2, whole = all.reduce(0) { $0 + $1.weight }
        guard whole > 0 else { return }
        if case .sound = line { return lamps(all, whole, g, size, y) }
        let notch = all.count > 1 ? 2.0 : 0
        let room = max(0, size.width - notch * Double(all.count - 1))
        var x = 0.0
        for s in all {
            let w = room * s.weight / whole
            g.fill(bar(x, y, w), with: .color(unlit))
            if s.isLit { g.fill(bar(x, y, max(thickness, w * s.fill)), with: .color((ink ?? .body(s.lamp!)).opacity(s.strength))) }
            x += w + notch
        }
    }

    private var unlit: Color { ink?.opacity(0.2) ?? .white.opacity(0.1) }

    private func bar(_ x: Double, _ y: Double, _ w: Double) -> Path {
        Path(roundedRect: CGRect(x: x, y: y, width: max(0, w), height: thickness), cornerRadius: thickness / 2)
    }

    /// A lamp every four points, each in the colour of its part of the scale.
    private func lamps(_ all: [LampLine.Segment], _ whole: Double, _ g: GraphicsContext, _ size: CGSize, _ y: Double) {
        let pitch = 4.0, count = Int((size.width + 1) / pitch)
        guard count > 0 else { return }
        var dark = Path(), from = 0.0
        for s in all {
            let to = from + s.weight / whole
            var on = Path(), off = Path()
            for i in Int((from * Double(count)).rounded(.up))..<max(Int((from * Double(count)).rounded(.up)), Int((to * Double(count)).rounded(.up))) where i < count {
                let r = CGRect(x: Double(i) * pitch, y: y, width: pitch - 1, height: thickness)
                if (Double(i) + 0.5) / Double(count) <= from + (to - from) * s.fill { on.addRect(r) } else { off.addRect(r) }
            }
            if let lamp = s.lamp { g.fill(on, with: .color(.body(lamp))) }
            dark.addPath(off)
            from = to
        }
        g.fill(dark, with: .color(unlit))
    }
}

extension EnvironmentValues {
    private struct LiveLevelsKey: EnvironmentKey { static let defaultValue: LiveLevels? = nil }
    /// The sound as it moves, on a board that hears it.
    var liveLevels: LiveLevels? {
        get { self[LiveLevelsKey.self] }
        set { self[LiveLevelsKey.self] = newValue }
    }
}

/// `content`, its line as the sound has it now. Only what is inside is
/// redrawn as the sound moves, and a line that is no sound's follows nothing.
struct Live<Content: View>: View {
    let line: LampLine
    @ViewBuilder let content: (LampLine) -> Content
    @Environment(\.liveLevels) private var levels

    var body: some View {
        if line.isLive, let levels { Following(levels: levels, line: line, content: content) } else { content(line) }
    }

    private struct Following: View {
        @ObservedObject var levels: LiveLevels
        let line: LampLine
        let content: (LampLine) -> Content
        var body: some View { content(levels.now(line)) }
    }
}

extension GlassLight {
    var isFull: Bool { if case .full = self { true } else { false } }
}

extension BoardRGB {
    /// This colour, `by` of the way to `other`.
    func to(_ other: BoardRGB, _ by: Double) -> Color {
        func v(_ a: Int, _ b: Int) -> Double { (Double(a) + Double(b - a) * by) / 255 }
        return Color(.sRGB, red: v(r, other.r), green: v(g, other.g), blue: v(b, other.b), opacity: 1)
    }
}

/// Paints one piece.
struct GlassPainter {
    var g: GraphicsContext
    let cell: CGRect
    let light: GlassLight
    let cut: Cut
    let pressed: Bool
    let hovering: Bool
    let hint: Lamp?
    let bead: Lamp?

    private static let black = BoardRGB(0x000000), white = BoardRGB(0xFFFFFF)

    func paint() {
        let glass = cell.insetBy(dx: cut.inset, dy: cut.inset)
        guard glass.width > 4, glass.height > 4 else { return }
        escape(glass)
        if cut.bevel > 0 { key(glass) } else { pane(glass) }
        if let bead { dot(bead, CGPoint(x: glass.maxX - cut.bevel - 7, y: glass.minY + cut.bevel + 7)) }
    }

    private func outline(_ r: CGRect, _ less: Double = 0) -> Path {
        Path(roundedRect: r, cornerRadius: max(1, min(cut.radius - less, r.height / 2, r.width / 2)), style: .continuous)
    }

    private func down(_ r: CGRect, _ colors: [Color]) -> GraphicsContext.Shading {
        .linearGradient(Gradient(colors: colors), startPoint: CGPoint(x: 0, y: r.minY), endPoint: CGPoint(x: 0, y: r.maxY))
    }

    /// The light that gets out round it. Amber keys keep theirs: a wall of
    /// them must not glow.
    private func escape(_ glass: CGRect) {
        let (lamp, much): (Lamp?, Double) = switch light {
        case .full(let l): (l, 1)
        case .within(.gold) where cut.bevel > 0: (hovering ? .gold : nil, 0.35)
        case .within(let l): (l, 0.65)
        case .dark: (hovering ? hint : nil, 0.35)
        }
        guard let lamp, !pressed || light != .dark else { return }
        for (reach, alpha) in [(6.5, 0.05), (4.5, 0.08), (2.7, 0.14), (1.2, 0.22)] {
            g.stroke(outline(glass), with: .color(.glow(lamp).opacity(alpha * much)), lineWidth: 2 * reach)
        }
    }

    // MARK: A key

    private func key(_ r: CGRect) {
        let bevel = min(cut.bevel, r.height * 0.1), face = r.insetBy(dx: bevel, dy: bevel)
        let whole = outline(r), inner = outline(face, bevel)
        let rim: [Color], side: [Color], catching: Color, floor: [Color], lip: Color
        switch light {
        case .dark:
            let lamp = hovering ? hint : nil
            rim = lamp.map { [.core($0), .body($0).opacity(0.5), .core($0).opacity(0.8)] } ?? [Color(BoardRGB(0x8A8A87)), Color(BoardRGB(0x4B4B49)), Color(BoardRGB(0x6C6C69))]
            side = [Color(BoardRGB(0x383837)), Color(BoardRGB(0x242423)), Color(BoardRGB(0x2F2F2E))]
            catching = Color(BoardRGB(0x9A9A97)).opacity(0.45)
            floor = [BoardPalette.key.to(Self.white, hovering ? 0.12 : 0.03), BoardPalette.key.to(Self.black, hovering ? 0.05 : 0.22)]
            lip = .white.opacity(0.09)
        case .within(let l):
            rim = [.core(l), l.body.to(Self.black, 0.35), .core(l).opacity(0.9)]
            side = [l.glass.to(l.glow, 0.5), l.glass.to(l.glow, 0.24), l.glass.to(l.glow, 0.42)]
            catching = .core(l).opacity(0.75)
            floor = [l.glass.to(l.glow, hovering ? 0.26 : 0.1), l.glass.to(Self.black, hovering ? 0 : 0.12)]
            lip = .core(l).opacity(0.28)
        case .full(let l):
            rim = [l.body.to(Self.white, 0.6), l.body.to(Self.white, 0.2), l.body.to(Self.white, 0.45)]
            side = [l.glow.to(l.body, 0.35), l.glow.to(Self.black, 0.12), l.glow.to(l.body, 0.2)]
            catching = l.body.to(Self.white, 0.75).opacity(0.85)
            floor = [l.body.to(Self.white, hovering ? 0.22 : 0.08), l.body.to(l.glow, 0.4)]
            lip = .white.opacity(0.28)
        }
        g.fill(whole, with: down(r, side))
        // The bevel catches the light at the middle of the head and the foot.
        var band = g
        band.clip(to: whole)
        for y in [r.minY, r.maxY - bevel] {
            band.fill(Path(CGRect(x: r.minX, y: y, width: r.width, height: bevel)), with: .linearGradient(
                Gradient(stops: [.init(color: catching.opacity(0), location: 0.08), .init(color: catching, location: 0.5), .init(color: catching.opacity(0), location: 0.92)]),
                startPoint: CGPoint(x: r.minX, y: 0), endPoint: CGPoint(x: r.maxX, y: 0)))
        }
        if case .full = light {
            g.fill(inner, with: .radialGradient(Gradient(colors: floor), center: CGPoint(x: face.midX, y: face.midY - face.height * 0.1), startRadius: 0, endRadius: max(face.width, face.height) * 0.62))
        } else {
            g.fill(inner, with: down(face, floor))
        }
        if case .within(let l) = light {
            // The lamp itself is under the foot.
            g.fill(inner, with: .radialGradient(Gradient(colors: [.glow(l).opacity(0.26), .glow(l).opacity(0)]),
                                                center: CGPoint(x: face.midX, y: face.maxY + face.height * 0.25), startRadius: 0, endRadius: max(face.height * 1.2, face.width * 0.5)))
        }
        if pressed { g.fill(inner, with: .color(.black.opacity(light.isFull ? 0.14 : 0.3))) }
        g.stroke(inner, with: .color(lip), lineWidth: 0.75)
        g.stroke(outline(r.insetBy(dx: 0.5, dy: 0.5), 0.5), with: down(r, rim), lineWidth: 1)
    }

    // MARK: A panel

    private func pane(_ r: CGRect) {
        let whole = outline(r), lamp = light.lamp ?? (hovering ? hint : nil)
        let base = BoardPalette.panel
        if let l = light.lamp {
            g.fill(whole, with: down(r, [base.to(l.glass, 0.95), base.to(l.glass, 0.6)]))
            var inside = g
            inside.clip(to: whole)
            for (w, alpha) in [(14.0, 0.05), (8.0, 0.08), (4.0, 0.12)] { inside.stroke(whole, with: .color(.glow(l).opacity(alpha)), lineWidth: w) }
        } else {
            g.fill(whole, with: down(r, [base.to(Self.white, hovering ? 0.07 : 0.035), base.to(Self.black, hovering ? 0 : 0.18)]))
        }
        if pressed { g.fill(whole, with: .color(.black.opacity(0.25))) }
        let rim: [Color] = lamp.map { [.core($0).opacity(0.95), .body($0).opacity(0.6)] } ?? [Color(BoardRGB(0x484846)), Color(BoardRGB(0x2A2A29))]
        g.stroke(outline(r.insetBy(dx: 0.5, dy: 0.5), 0.5), with: down(r, rim), lineWidth: 1)
    }

    private func dot(_ lamp: Lamp, _ c: CGPoint) {
        let r = 7.0
        g.fill(Path(ellipseIn: CGRect(x: c.x - r, y: c.y - r, width: 2 * r, height: 2 * r)),
               with: .radialGradient(Gradient(stops: Halo.stops(lamp, 0.55)), center: c, startRadius: 0, endRadius: r))
        g.fill(Path(ellipseIn: CGRect(x: c.x - 2.5, y: c.y - 2.5, width: 5, height: 5)), with: .color(.body(lamp)))
    }
}

// MARK: - Light outside a piece

/// A round spill of light: bright at the lamp, gone at the edge.
struct Halo: View {
    let lamp: Lamp
    var strength = 0.5

    var body: some View {
        GeometryReader { g in
            let r = max(g.size.width, g.size.height) / 2
            RadialGradient(stops: Self.stops(lamp, strength), center: .center, startRadius: 0, endRadius: r)
                .scaleEffect(x: g.size.width / (2 * r), y: g.size.height / (2 * r))
                .frame(width: 2 * r, height: 2 * r)
                .position(x: g.size.width / 2, y: g.size.height / 2)
        }
        .allowsHitTesting(false)
    }

    /// Clear glass: the light falls off fast, and leaves a faint tail.
    static func stops(_ lamp: Lamp, _ strength: Double) -> [Gradient.Stop] {
        let c = Color.glow(lamp)
        return [(0, 1), (0.14, 0.62), (0.3, 0.27), (0.5, 0.1), (0.75, 0.03), (1, 0)]
            .map { Gradient.Stop(color: c.opacity(strength * $0.1), location: $0.0) }
    }
}

/// A small round lamp.
struct LampDot: View {
    let dot: TopBarCell.Dot
    var size = 9.0

    var body: some View {
        switch dot {
        case .dark:
            Circle().fill(Color(BoardRGB(0x3A3A39)))
                .frame(width: size * 0.8, height: size * 0.8)
        case .dim(let lamp):
            Circle().fill(Color.body(lamp).opacity(0.4)).frame(width: size * 0.8, height: size * 0.8)
        case .lit(let lamp):
            Circle().fill(Color.body(lamp)).frame(width: size, height: size)
                .background { Halo(lamp: lamp, strength: 0.6).frame(width: size * 3.2, height: size * 3.2) }
        }
    }
}

/// The light of a state round a piece: one crisp lit rim, and its light
/// outside it.
struct LampFrame: View {
    let lamp: Lamp
    var width = 1.0
    var strength = 1.0
    var radius = 8.0

    var body: some View {
        ZStack {
            ForEach([(11.0, 0.04), (7.0, 0.07), (4.0, 0.13), (2.0, 0.2)], id: \.0) { reach, alpha in
                RoundedRectangle(cornerRadius: radius, style: .continuous).stroke(Color.glow(lamp).opacity(alpha * strength), lineWidth: reach + width)
            }
            RoundedRectangle(cornerRadius: radius, style: .continuous)
                .strokeBorder(LinearGradient(colors: [.core(lamp), .body(lamp), .core(lamp)], startPoint: .top, endPoint: .bottom), lineWidth: width)
                .opacity(strength)
        }
        .allowsHitTesting(false)
    }
}

// MARK: - The ground

/// What the glass stands on, where nothing is.
struct Ground: View {
    var body: some View { Color(BoardPalette.ground) }
}

// MARK: - Fields, faders

/// A slot cut into the glass: a field to type in.
struct Slot: View {
    var body: some View {
        RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Color(BoardRGB(0x0A0A0A)))
            .overlay { RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(Color(BoardRGB(0x3C3C3A)), lineWidth: 1) }
    }
}

extension View {
    /// A field to type in, cut into the glass.
    func glassField() -> some View {
        textFieldStyle(.plain).padding(.horizontal, 8).padding(.vertical, 5).background(Slot())
    }
}

/// The groove a fader runs in, lit as far as its knob.
struct FaderGroove: View {
    /// Where the light starts: at the end, or in the middle of one that goes
    /// both ways.
    var from = 0.0
    let to: Double

    var body: some View {
        ZStack(alignment: .leading) {
            Capsule().fill(Color(BoardRGB(0x050505))).overlay { Capsule().strokeBorder(Color(BoardRGB(0x3C3C3A)), lineWidth: 0.75) }
            Capsule().fill(LinearGradient(colors: [.glow(.gold).opacity(0.35), .body(.gold).opacity(0.9)], startPoint: .leading, endPoint: .trailing))
                .scaleEffect(x: to < from ? -1 : 1).frame(width: abs(to - from)).padding(.vertical, 1).offset(x: min(from, to))
        }
        .frame(height: 4)
    }
}

/// What the hand holds on a fader and the T-bar: turned metal, a line across
/// its middle where it stands.
struct Knob: View {
    var lamp: Lamp?
    var horizontal = false

    var body: some View {
        let metal = Gradient(stops: [.init(color: Color(BoardRGB(0x6F6F6D)), location: 0), .init(color: Color(BoardRGB(0xE9E8E4)), location: 0.42),
                                     .init(color: Color(BoardRGB(0xB9B8B4)), location: 0.6), .init(color: Color(BoardRGB(0x5C5C5A)), location: 1)])
        RoundedRectangle(cornerRadius: 2.5, style: .continuous)
            .fill(LinearGradient(gradient: metal, startPoint: horizontal ? .top : .leading, endPoint: horizontal ? .bottom : .trailing))
            .overlay {
                Rectangle().fill(lamp.map(Color.body) ?? Color(BoardRGB(0x1A1A1A)))
                    .frame(width: horizontal ? nil : 1.5, height: horizontal ? 1.5 : nil)
                    .padding(horizontal ? .horizontal : .vertical, 1.5)
            }
            .overlay { RoundedRectangle(cornerRadius: 2.5, style: .continuous).strokeBorder(.black.opacity(0.55), lineWidth: 0.75) }
            .background { if let lamp { Halo(lamp: lamp, strength: 0.6).padding(-9) } }
    }
}

// MARK: - A state of the whole window

/// The room goes dark, and one piece of glass says why. What was there stays
/// visible, dim, behind it.
struct GlassCurtain: View {
    let lamp: Lamp
    let title: String
    var words: [String] = []
    /// How dark the room goes.
    var dark = 0.72

    var body: some View {
        ZStack {
            Color.black.opacity(dark)
            VStack(spacing: 12) {
                Text(title).font(.system(size: 61.5, weight: .heavy)).monospacedDigit()
                    .foregroundStyle(Color.core(lamp)).lineLimit(1).minimumScaleFactor(0.5)
                ForEach(Array(words.enumerated()), id: \.offset) { i, w in
                    Text(w).font(.system(size: 17, weight: i == 0 ? .semibold : .regular))
                        .foregroundStyle(i == 0 ? Color.white : Color(BoardRGB(0xC9C9C6)))
                }
            }
            .multilineTextAlignment(.center)
            .padding(.horizontal, 44).padding(.vertical, 39)
            .frame(maxWidth: 820)
            .background(GlassTile(light: .within(lamp), cut: Cut(inset: 0, radius: 16)))
            .padding(24)
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }
}
