import AppKit
import NBEShell
import SwiftUI

// The look's material (the operator's words and picture of 2026-12-21,
// evening): the whole app is one sheet of glass, painted black behind it,
// marks etched into it, and light coming through a hole behind the bottom of
// each button so that it glows up through the glass. Nothing has an edge: the
// sheet is divided only by gaps, one or two pixels, that the light can spill
// into. "The glass serves the operating, never the other way around." What is
// lit and why is NBEShell's (`Lamps.swift`); how a light falls is here, once,
// for every piece on every window.
//
// The board shares its GPU with the engine that makes the program, so light
// is painted, never computed: gradients, no blur and no material that samples
// what is behind it.

extension Color {
    static func core(_ lamp: Lamp) -> Color { Color(lamp.core) }
    static func body(_ lamp: Lamp) -> Color { Color(lamp.body) }
    static func glow(_ lamp: Lamp) -> Color { Color(lamp.glow) }
    /// Words and marks etched in dark glass.
    static let etched = Color(BoardRGB(0xB4BABD))
    /// Quieter words: names of things, units.
    static let faint = Color(BoardPalette.label)
}

// MARK: - A piece of glass

/// Where a piece's line of light runs, and how thick it is.
struct Foot: Equatable {
    /// From each side.
    var inset = 5.0
    /// Its middle, from the bottom.
    var rise = 6.0
    var thickness = 2.0

    static let bar = Foot(inset: 6, rise: 8, thickness: 2.5)
    static let panel = Foot(inset: 7, rise: 7, thickness: 2)
    static let key = Foot(inset: 5, rise: 4.5, thickness: 1.5)
}

/// One piece of the sheet: the same glass as everything round it, cut free by
/// a gap one pixel wide on every side. Two pieces side by side leave two
/// pixels between them. Its light spills into its own side of the gap.
struct GlassTile: View {
    /// The line at its foot; nil for a blank piece with no hole behind it.
    var line: LampLine? = .dark
    var foot = Foot.panel
    var pressed = false
    var hovering = false
    /// What it would light if pressed: a hand over it brings a little of that up.
    var hint: Lamp?
    /// Light in the whole piece, past what its line gives: a notice is read
    /// from across the room.
    var flood = 0.0
    @Environment(\.displayScale) private var displayScale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var moves: Bool {
        if case .running = line { return !reduceMotion && !boardFixture }
        return false
    }

    var body: some View {
        // Only light that moves is redrawn, 12 times a second.
        if moves {
            TimelineView(.beat(1.0 / 12)) { c in
                canvas(phase: c.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 0.9) / 0.9)
            }
        } else {
            canvas(phase: 0.25)
        }
    }

    private func canvas(phase: Double) -> some View {
        Canvas(opaque: true) { g, size in
            GlassPainter(g: g, size: size, px: 1 / max(1, Double(displayScale)), line: line?.drawn, foot: foot, phase: phase,
                         pressed: pressed, hovering: hovering, hint: hint, flood: flood).paint()
        }
        .allowsHitTesting(false)
    }
}

/// A line of light on its own, inside a piece: a meter, with a mark where it
/// should reach.
struct LightLine: View {
    let line: LampLine
    var thickness = 3.0
    /// 0 to 1 along it.
    var mark: Double?
    @Environment(\.displayScale) private var displayScale

    var body: some View {
        Canvas { g, size in
            GlassPainter(g: g, size: size, px: 1 / max(1, Double(displayScale)), line: line.drawn, foot: Foot(inset: 0, rise: size.height / 2, thickness: thickness),
                         phase: 0, pressed: false, hovering: false, hint: nil).paintLine()
            if let mark {
                g.fill(Path(CGRect(x: size.width * max(0, min(1, mark)) - 0.75, y: size.height / 2 - thickness / 2 - 3, width: 1.5, height: thickness + 6)),
                       with: .color(.white.opacity(0.85)))
            }
        }
        .allowsHitTesting(false)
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

/// Paints one piece.
struct GlassPainter {
    var g: GraphicsContext
    let size: CGSize
    /// One pixel, in points.
    let px: Double
    let line: LampLine?
    let foot: Foot
    let phase: Double
    let pressed: Bool
    let hovering: Bool
    let hint: Lamp?
    var flood = 0.0

    func paint() {
        let whole = CGRect(origin: .zero, size: size)
        g.fill(Path(whole), with: .color(Color(BoardPalette.gap)))
        spill()
        // The glass: one flat tone, the sheet's own, so no piece stands out
        // of it. A hand over a piece lifts it; a press takes it down.
        let glass = Path(whole.insetBy(dx: px, dy: px))
        var inside = self
        inside.g.clip(to: glass)
        inside.g.fill(glass, with: .color(grey(BoardPalette.background, pressed ? 0.6 : hovering ? 1.75 : 1)))
        inside.lightIt()
        paintLine()
    }

    private func lightIt() {
        let whole = Path(CGRect(origin: .zero, size: size))
        if let light = line?.light { fill(light.lamp, light.strength * (pressed ? 1.5 : hovering ? 1.25 : 1)) }
        else if hovering, let hint { fill(hint, pressed ? 0.8 : 0.4) }
        if flood > 0, let light = line?.light {
            g.fill(whole, with: .linearGradient(
                Gradient(colors: [Color(light.lamp.glow).opacity(0.14 * flood), Color(light.lamp.glow).opacity(0.38 * flood)]),
                startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height)))
        }
        for s in spans { rise(s, pressed ? 1.35 : 1) }
    }

    /// The line alone.
    func paintLine() {
        if line != nil { groove() }
        for s in spans { lit(s) }
        if case .running(let lamp) = line { running(lamp) }
        if case .bead(let lamp) = line { bead(lamp) }
    }

    private func grey(_ c: BoardRGB, _ lift: Double) -> Color {
        func v(_ x: Int) -> Double { min(1, Double(x) * lift / 255) }
        return Color(red: v(c.r), green: v(c.g), blue: v(c.b))
    }

    // MARK: Where the light is

    struct Span {
        let x0: Double, x1: Double, lamp: Lamp, strength: Double
        /// How far in from its ends its light fades, where that is not short.
        var soft: Double?
    }

    private var x0: Double { foot.inset }
    private var x1: Double { size.width - foot.inset }
    private var y: Double { size.height - foot.rise }

    /// Each segment's groove, a notch between two.
    private var slots: [(x0: Double, x1: Double, segment: LampLine.Segment)] {
        let all: [LampLine.Segment]
        if case .segments(let s) = line { all = s } else { all = [.init(nil)] }
        let notch = max(1, foot.thickness * 0.5)
        let whole = all.reduce(0) { $0 + $1.weight }
        let room = max(0, x1 - x0 - notch * Double(all.count - 1))
        guard whole > 0 else { return [] }
        var x = x0
        return all.map { s in
            let from = x
            x += room * s.weight / whole + notch
            return (from, x - notch, s)
        }
    }

    private var spans: [Span] {
        switch line {
        case .segments:
            slots.filter(\.segment.isLit).map { s in
                Span(x0: s.x0, x1: s.x0 + max(foot.thickness, (s.x1 - s.x0) * s.segment.fill), lamp: s.segment.lamp!, strength: s.segment.strength)
            }
        // Brightest in the middle, gone at the ends, as its dashes are.
        case .running(let lamp): [Span(x0: x0, x1: x1, lamp: lamp, strength: 0.9, soft: (x1 - x0) * 0.25)]
        default: []
        }
    }

    // MARK: Light in the glass

    /// The whole piece takes a little of its light, more towards the foot.
    private func fill(_ lamp: Lamp, _ strength: Double) {
        let c = Color(lamp.glow)
        g.fill(Path(CGRect(origin: .zero, size: size)), with: .linearGradient(
            Gradient(stops: [.init(color: c.opacity(0.004 * strength), location: 0), .init(color: c.opacity(0.02 * strength), location: 0.5),
                             .init(color: c.opacity(0.05 * strength), location: 1)]),
            startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height)))
    }

    /// Light standing in the glass over a lit part of the line, and under it.
    private func rise(_ s: Span, _ boost: Double) {
        let c = Color(s.lamp.glow), k = s.strength * boost
        let reach = min(34, max(10, size.height * 0.5))
        let soft = s.soft ?? min(8.0, (s.x1 - s.x0) / 2)
        let box = (s.x0 - (s.soft == nil ? soft : 0), s.x1 + (s.soft == nil ? soft : 0))
        // Whole pixels, none twice: the eye finds no steps or lines in it.
        let step = px * max(1, (1 / px).rounded(.down))
        var up = 0.0, top = ((y - foot.thickness / 2) / px).rounded() * px
        while up < reach {
            top -= step
            let alpha = 0.25 * pow(1 - up / reach, 2.6) * k
            g.fill(Path(CGRect(x: box.0, y: top, width: box.1 - box.0, height: step)), with: feathered(c.opacity(alpha), box, soft * 2))
            up += step
        }
        let under = ((y + foot.thickness / 2) / px).rounded() * px
        g.fill(Path(CGRect(x: box.0, y: under, width: box.1 - box.0, height: size.height - under)), with: feathered(c.opacity(0.16 * k), box, soft * 2))
    }

    private func feathered(_ c: Color, _ box: (Double, Double), _ soft: Double) -> GraphicsContext.Shading {
        let w = max(1, box.1 - box.0), s = min(0.5, soft / w)
        return .linearGradient(Gradient(stops: [.init(color: c.opacity(0), location: 0), .init(color: c, location: s),
                                                .init(color: c, location: 1 - s), .init(color: c.opacity(0), location: 1)]),
                               startPoint: CGPoint(x: box.0, y: 0), endPoint: CGPoint(x: box.1, y: 0))
    }

    // MARK: The gap

    /// The light that gets out: into the gap under the lit part of the line,
    /// and up the sides it reaches, gone before the top.
    private func spill() {
        let w = size.width, h = size.height, up = min(h * 0.6, 26)
        for s in spans {
            let soft = s.soft ?? min(16.0, (s.x1 - s.x0) / 2), c = Color(s.lamp.body)
            let box = (s.x0 - (s.soft == nil ? soft / 2 : 0), s.x1 + (s.soft == nil ? soft / 2 : 0))
            g.fill(Path(CGRect(x: box.0, y: h - px, width: box.1 - box.0, height: px)), with: feathered(c.opacity(0.6 * s.strength), box, soft * 2))
            guard s.soft == nil else { continue }
            for (x, away) in [(0.0, s.x0), (w - px, w - s.x1)] {
                let near = max(0, 1 - away / 18) * s.strength
                guard near > 0 else { continue }
                g.fill(Path(CGRect(x: x, y: h - up, width: px, height: up)), with: .linearGradient(
                    Gradient(stops: [.init(color: c.opacity(0), location: 0), .init(color: c.opacity(0.14 * near), location: 0.5), .init(color: c.opacity(0.55 * near), location: 1)]),
                    startPoint: CGPoint(x: 0, y: h - up), endPoint: CGPoint(x: 0, y: h)))
            }
        }
        if case .bead(let lamp) = line {
            let box = (Double(w) / 2 - 9, Double(w) / 2 + 9)
            g.fill(Path(CGRect(x: box.0, y: h - px, width: 18, height: px)), with: feathered(Color(lamp.body).opacity(0.8), box, 9))
        }
    }

    // MARK: The line

    /// The unlit groove: its upper lip catches light, its floor is dark.
    private func groove() {
        let t = foot.thickness
        for s in slots {
            let r = CGRect(x: s.x0, y: y - t / 2, width: max(0, s.x1 - s.x0), height: t)
            g.fill(Path(r), with: .linearGradient(Gradient(colors: [Color(BoardRGB(0x3E4447)), Color(BoardRGB(0x1D2123))]),
                                                  startPoint: CGPoint(x: 0, y: r.minY), endPoint: CGPoint(x: 0, y: r.maxY)))
        }
    }

    /// A lit run: the lamp's own colour, brightest at the hole behind it.
    private func lit(_ s: Span) {
        if case .running = line { return }
        let t = foot.thickness
        let r = CGRect(x: s.x0, y: y - t / 2, width: s.x1 - s.x0, height: t)
        // One hole lights the whole line, so its heart is the line's.
        let heart = x0 + (x1 - x0) * 0.42, spread = max(1, (x1 - x0) * 0.62)
        let body = Color(s.lamp.body), core = Color(s.lamp.core)
        g.fill(Path(r), with: .color(body.opacity(0.35 + 0.65 * s.strength)))
        g.fill(Path(r), with: .linearGradient(
            Gradient(stops: [.init(color: core.opacity(0), location: 0), .init(color: core.opacity(s.strength), location: 0.5), .init(color: core.opacity(0), location: 1)]),
            startPoint: CGPoint(x: heart - spread, y: 0), endPoint: CGPoint(x: heart + spread, y: 0)))
        g.fill(Path(CGRect(x: r.minX, y: r.maxY - px, width: r.width, height: px)), with: .color(Color(s.lamp.glow).opacity(0.5)))
    }

    /// Dashes running out from the middle, brightest there: it is going out.
    private func running(_ lamp: Lamp) {
        let t = foot.thickness, width = x1 - x0, mid = (x0 + x1) / 2
        g.fill(Path(CGRect(x: x0, y: y - t / 2, width: width, height: t)), with: .linearGradient(
            Gradient(stops: [.init(color: Color(lamp.glow).opacity(0.1), location: 0), .init(color: Color(lamp.glow).opacity(0.65), location: 0.5),
                             .init(color: Color(lamp.glow).opacity(0.1), location: 1)]),
            startPoint: CGPoint(x: x0, y: 0), endPoint: CGPoint(x: x1, y: 0)))
        let step = foot.thickness * 2.9, dash = foot.thickness * 1.55
        var d = phase * step
        while d < width / 2 - dash / 2 {
            let near = 1 - d / (width / 2)
            let bright = 0.1 + 0.9 * near * near * (3 - 2 * near)
            for x in d < 0.01 ? [mid] : [mid - d, mid + d] {
                g.fill(Path(CGRect(x: x - dash / 2, y: y - t / 2 - 0.25, width: dash, height: t + 0.5)),
                       with: .color((near > 0.5 ? Color(lamp.core) : Color(lamp.body)).opacity(bright)))
            }
            d += step
        }
    }

    private func bead(_ lamp: Lamp) {
        let c = CGPoint(x: size.width / 2, y: y), r = 11.0
        g.fill(Path(ellipseIn: CGRect(x: c.x - r, y: c.y - r, width: 2 * r, height: 2 * r)),
               with: .radialGradient(Gradient(stops: Halo.stops(lamp, 0.5)), center: c, startRadius: 0, endRadius: r))
        g.fill(Path(ellipseIn: CGRect(x: c.x - 2, y: c.y - 2, width: 4, height: 4)), with: .color(Color(lamp.core)))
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

/// A small round lamp: a hole clean through the paint.
struct LampDot: View {
    let dot: TopBarCell.Dot
    var size = 9.0

    var body: some View {
        switch dot {
        case .dark:
            Circle().fill(Color(BoardRGB(0x262A2D)))
                .frame(width: size * 0.8, height: size * 0.8)
        case .dim(let lamp):
            Circle().fill(Color.body(lamp).opacity(0.46)).frame(width: size * 0.8, height: size * 0.8)
        case .lit(let lamp):
            Circle().fill(Color.body(lamp)).frame(width: size, height: size)
                .background { Halo(lamp: lamp, strength: 0.6).frame(width: size * 3.2, height: size * 3.2) }
        }
    }
}

/// The light of a state in the gap round a picture: one crisp lit line, a
/// little of its light in the glass outside it.
struct LampFrame: View {
    let lamp: Lamp
    var width = 1.0
    var strength = 1.0

    var body: some View {
        ZStack {
            ForEach([(11.0, 0.03), (7.0, 0.05), (4.0, 0.1), (2.0, 0.16)], id: \.0) { reach, alpha in
                Rectangle().stroke(Color.glow(lamp).opacity(alpha * strength), lineWidth: reach).padding(-reach / 2)
            }
            Rectangle()
                .stroke(LinearGradient(colors: [.core(lamp), .body(lamp), .body(lamp), .core(lamp)], startPoint: .topLeading, endPoint: .bottomTrailing),
                        lineWidth: width)
                .opacity(strength)
        }
        .allowsHitTesting(false)
    }
}

// MARK: - The sheet

/// The sheet itself, where nothing is cut out of it.
struct GlassBody: View {
    var body: some View { Color(BoardPalette.background) }
}

// MARK: - Keys

/// A key's glass: its lamp behind its foot, lit while its state is on.
/// Unlit it is dark; a hand over it brings a little of its colour up.
struct GlassKey: View {
    let lamp: Lamp?
    let lit: Bool
    var pressed = false
    var hovering = false
    var foot = Foot.key
    /// Its line, where that says more than lit or not (a scene's time).
    var line: LampLine?

    var body: some View {
        GlassTile(line: line ?? (lit ? .on(lamp ?? .white) : .dark), foot: foot, pressed: pressed, hovering: hovering, hint: lamp)
    }
}

/// A slot cut through the paint: a field to type in.
struct Slot: View {
    var body: some View { Color(BoardPalette.gap) }
}

extension View {
    /// A field to type in, cut into the glass.
    func glassField() -> some View {
        textFieldStyle(.plain).padding(.horizontal, 8).padding(.vertical, 5).background(Slot())
    }
}

/// The groove a fader runs in, lit as far as its knob.
struct FaderGroove: View {
    let to: Double

    var body: some View {
        ZStack(alignment: .leading) {
            Rectangle().fill(LinearGradient(colors: [Color(BoardRGB(0x1D2123)), Color(BoardRGB(0x3E4447))], startPoint: .top, endPoint: .bottom))
            Rectangle().fill(LinearGradient(colors: [.body(.white).opacity(0.2), .body(.white).opacity(0.75)], startPoint: .leading, endPoint: .trailing))
                .frame(width: max(0, to))
        }
        .frame(height: 2)
    }
}

/// What the hand holds on a fader and the T-bar: a small piece of paler glass
/// in its own gap, a line of light through its middle.
struct Knob: View {
    var lamp: Lamp?
    var horizontal = false

    var body: some View {
        Rectangle().fill(Color(BoardRGB(0x2C3134)))
            .overlay {
                Rectangle().fill(lamp.map(Color.core) ?? .white)
                    .frame(width: horizontal ? nil : 1.5, height: horizontal ? 1.5 : nil)
                    .padding(horizontal ? .horizontal : .vertical, 2.5)
            }
            .padding(1).background(Color(BoardPalette.gap))
            .background { Halo(lamp: lamp ?? .white, strength: lamp == nil ? 0.2 : 0.6).padding(-9) }
    }
}

// MARK: - Plain controls

/// A titled group: one blank piece, its name on it.
struct GlassGroup: GroupBoxStyle {
    func makeBody(configuration: Configuration) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            configuration.label.font(.system(size: 9.5, weight: .semibold)).fontWidth(.expanded).textCase(.uppercase).tracking(1.3)
                .foregroundStyle(Color.faint)
            configuration.content
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .background(GlassTile(line: nil))
    }
}

/// A button that is only a word or a mark: the board's key, sized to it.
struct GlassWordStyle: ButtonStyle {
    var role = BoardRole.neutral
    var lit = false

    func makeBody(configuration: Configuration) -> some View {
        BoardButtonStyle(role: role, lit: lit, inset: 11, room: 5).makeBody(configuration: configuration)
            .font(.system(size: 11.5, weight: .semibold))
            .fixedSize()
    }
}

/// On or off: a small piece whose lamp is lit while it is on.
struct GlassSwitchStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            Rectangle().fill(.clear).frame(width: 14, height: 20)
        }
        .buttonStyle(BoardButtonStyle(role: .ready, lit: configuration.isOn))
        .accessibilityValue(configuration.isOn ? "on" : "off")
    }
}

/// A state the whole window is in: the room goes dark, and one piece of glass
/// says it. What was there stays visible, dim, behind it.
struct GlassCurtain: View {
    let lamp: Lamp
    let line: LampLine
    let title: String
    var words: [String] = []
    /// How dark the room goes.
    var dark = 0.72

    var body: some View {
        ZStack {
            Color.black.opacity(dark)
            VStack(spacing: 12) {
                Text(title).font(.system(size: 54, weight: .heavy)).fontWidth(.expanded).monospacedDigit()
                    .foregroundStyle(Color.core(lamp)).lineLimit(1).minimumScaleFactor(0.5)
                ForEach(Array(words.enumerated()), id: \.offset) { i, w in
                    Text(w).font(.system(size: 17, weight: i == 0 ? .semibold : .regular))
                        .foregroundStyle(i == 0 ? Color.white : Color(BoardRGB(0xC9CED1)))
                }
            }
            .multilineTextAlignment(.center)
            .padding(.horizontal, 44).padding(.top, 34).padding(.bottom, 44)
            .frame(maxWidth: 820)
            .background(GlassTile(line: line, foot: Foot(inset: 14, rise: 14, thickness: 3), flood: lamp == .white ? 0.25 : 0.8))
            .padding(24)
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }
}
