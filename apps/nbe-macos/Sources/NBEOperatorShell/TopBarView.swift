import NBEClient
import NBEProtocol
import NBEShell
import SwiftUI

/// The top bar, as the operator drew it (the picture of 2026-12-21, evening):
/// one slab of glass in twelve pieces: the name, ten marks each over its line
/// of light, and the globe. No words on it: a hand over a mark reads them in
/// the glass just below, at once. Every mark is a button (`TopBarCell`). What
/// ends a recording or a stream arms first, as the OUT column's do, and
/// shares their arming (principle 10).
struct TopBarView: View {
    @ObservedObject var model: ShellModel
    @Binding var previewOn: Bool
    let fallback: Bool
    @Binding var armed: ArmedStops
    /// Room on the left for the window's own buttons.
    var leading = 22.0
    @AppStorage(InputNames.storageKey) private var namesJSON = "{}"
    @AppStorage("operate.streamDelaySeconds") private var streamDelay = 0
    @AppStorage("operate.library") private var library = LibraryTab.sounds.rawValue
    @State private var hovered: String? = boardFixture ? UserDefaults.standard.string(forKey: "fixture.hand") : nil
    /// The piece whose words are held open by a press.
    @State private var held: String? = boardFixture ? UserDefaults.standard.string(forKey: "fixture.bar") : nil

    static let globeId = "link"

    var body: some View {
        // Twice a second for the live times; every tick and change besides.
        TimelineView(.beat(0.5)) { context in
            let rows = Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show, names: InputNames.decode(namesJSON))
            let cells = TopBar.cells(status: model.status, telemetry: model.telemetry, show: model.show, rows: rows,
                                     previewOn: previewOn, fallback: fallback, delaySeconds: streamDelay, frames: model.frames,
                                     rate: boardRate, chat: model.chatGlance, mutedTalk: model.mutedTalk.isOn, now: context.date)
            let link = TopBar.link(model.connection)
            GeometryReader { g in
                let h = g.size.height
                let plan = TopBar.plan(cells, width: g.size.width, nameLeast: leading + 76, globeLeast: link.loud ? 190 : 72)
                ZStack(alignment: .topLeading) {
                    HStack(spacing: 0) {
                        namePiece.frame(width: plan.name)
                        ForEach(Array(cells.enumerated()), id: \.element.id) { i, cell in
                            TopBarKey(cell: cell, scale: min(1.15, plan.scale), armedLeft: secondsLeft(cell, context.date), hovering: hovered == cell.id,
                                      held: held == cell.id, enabled: cell.press.allSatisfy { model.may($0) },
                                      down: MuteHold.holds(cell.press) ? { model.muteKey(cell.kind == .host ? MuteHold.mic : cell.id, cell.press, down: $0) } : nil) { press(cell) }
                                .frame(width: plan.widths[i])
                                .onHover { over(cell.id, $0) }
                        }
                        globe(link).frame(width: plan.globe).onHover { over(Self.globeId, $0) }
                    }
                    .frame(height: h)
                    words(cells, link, plan, now: context.date, below: h + 3, within: g.size.width)
                }
            }
        }
        .zIndex(2)
    }

    private func secondsLeft(_ cell: TopBarCell, _ now: Date) -> Int? {
        cell.press.first.flatMap { armed.secondsLeft($0.name, now: now) }
    }

    private func over(_ id: String, _ inside: Bool) {
        if inside { hovered = id } else if hovered == id { hovered = nil }
    }

    private func press(_ cell: TopBarCell) {
        if let here = cell.here {
            switch here {
            case .previewSwitch: previewOn.toggle()
            case .details: held = held == cell.id ? nil : cell.id
            case .chat: library = LibraryTab.chat.rawValue
            }
            return
        }
        guard let first = cell.press.first else { return }
        if ArmedStops.needsArming(first), !armed.press(first.name, now: Date()) { return }
        if cell.press.count == 1 { model.run(first) } else { Task { await model.runSequence(cell.press) } }
    }

    /// The words under the bar: the piece under the hand, else the one held open.
    @ViewBuilder private func words(_ cells: [TopBarCell], _ link: TopBar.Link, _ plan: TopBar.Plan, now: Date, below y: Double, within w: Double) -> some View {
        if let i = cells.firstIndex(where: { $0.id == hovered }) ?? cells.firstIndex(where: { $0.id == held }) {
            BarWords(cell: cells[i], armedLeft: secondsLeft(cells[i], now), may: cells[i].press.allSatisfy { model.may($0) }, held: held == cells[i].id)
                .fixedSize()
                .modifier(CentredAt(x: plan.x(i) + plan.widths[i] / 2, y: y, within: w))
        } else if hovered == Self.globeId {
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 7) {
                    if let alert = link.alert { StateMark(role: alert, size: 10) }
                    Text("This board").font(.system(size: 12, weight: .bold)).foregroundStyle(.white)
                    Text(link.words).font(.system(size: 12, weight: .medium)).foregroundStyle(Color.etched)
                        .lineLimit(3).frame(maxWidth: 380, alignment: .leading)
                }
                if link.loud { Text("Press to try again now").font(.system(size: 11, weight: .medium)).foregroundStyle(Color.faint) }
            }
            .modifier(WordsGlass(alert: link.alert))
            .fixedSize()
            .modifier(CentredAt(x: w - plan.globe / 2, y: y, within: w))
        }
    }

    private var namePiece: some View {
        GlassTile(line: nil)
            .overlay(alignment: .leading) {
                Text("NBE").font(.system(size: 25, weight: .heavy)).tracking(-0.4)
                    .foregroundStyle(Etch.metal(1, nil))
                    .overlay { Etch.grain.mask(Text("NBE").font(.system(size: 25, weight: .heavy)).tracking(-0.4)) }
                    .padding(.leading, leading)
            }
    }

    private func globe(_ link: TopBar.Link) -> some View {
        Button { model.retryNow() } label: { Color.clear.contentShape(Rectangle()) }
            .buttonStyle(.plain)
            .disabled(!link.loud || model.connection == .fixture)
            .background {
                GlassTile(line: link.lamp.map { .bead($0) }, foot: .bar, hovering: hovered == Self.globeId)
            }
            .overlay(alignment: .trailing) {
                HStack(spacing: 8) {
                    if let said = link.said {
                        Text(said).font(.system(size: 11, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.7)
                            .foregroundStyle(link.lamp.map(Color.body) ?? Color.faint)
                    }
                    if let alert = link.alert { StateMark(role: alert, size: 11) }
                    Mark("globe.americas.fill", size: 21, light: link.lamp, tinted: link.lamp != nil)
                }
                .padding(.trailing, 22).padding(.leading, 8)
                .allowsHitTesting(false)
            }
            .accessibilityLabel("This board: \(link.words)")
    }
}

/// Lays a label out centred on `x`, kept inside `within`.
private struct CentredAt: ViewModifier {
    let x: Double
    let y: Double
    let within: Double
    @State private var width = 0.0

    func body(content: Content) -> some View {
        content
            .background(GeometryReader { p in Color.clear.onAppear { width = p.size.width }.onChange(of: p.size.width) { _, w in width = w } })
            .offset(x: max(0, min(within - width, x - width / 2)), y: y)
            .opacity(width > 0 ? 1 : 0)
    }
}

/// What a hand over a piece reads: its name, how it is, what it knows, and
/// what a press does.
struct BarWords: View {
    let cell: TopBarCell
    let armedLeft: Int?
    let may: Bool
    let held: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 7) {
                if let alert = cell.alert { StateMark(role: alert, size: 10) }
                Text(cell.name).font(.system(size: 12, weight: .bold)).foregroundStyle(.white)
                if cell.details.isEmpty { Text(cell.words).font(.system(size: 12, weight: .medium)).foregroundStyle(Color.etched) }
            }
            ForEach(cell.details) { d in
                HStack(spacing: 8) {
                    LampDot(dot: d.lamp.map { .lit($0) } ?? .dark, size: 6)
                    Text(d.name).foregroundStyle(Color.faint)
                    Spacer(minLength: 14)
                    Text(d.value).foregroundStyle(Color.etched).monospacedDigit()
                }
                .font(.system(size: 12, weight: .medium))
            }
            if let armedLeft {
                Text("Press again to confirm · \(armedLeft)").font(.system(size: 11, weight: .semibold)).foregroundStyle(Color.body(.amber))
            } else if let does = cell.pressWords, may {
                Text(does).font(.system(size: 11, weight: .medium)).foregroundStyle(Color.faint)
            } else if cell.here == .details, !cell.details.isEmpty {
                Text(held ? "Press to close" : "Press to keep this open").font(.system(size: 11, weight: .medium)).foregroundStyle(Color.faint)
            }
        }
        .lineLimit(1)
        .modifier(WordsGlass(alert: cell.alert))
    }
}

/// The piece of glass the words under the bar are on, over whatever is there.
private struct WordsGlass: ViewModifier {
    let alert: BoardRole?

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, 12).padding(.top, 9).padding(.bottom, 12)
            .background(GlassTile(line: alert == .fault ? .on(.red) : alert == .warning ? .on(.amber) : nil, foot: .key))
            .shadow(color: .black.opacity(0.8), radius: 12, y: 5)
            .allowsHitTesting(false)
    }
}

/// One mark of the bar on its piece of glass, over its line of light.
struct TopBarKey: View {
    let cell: TopBarCell
    let scale: Double
    let armedLeft: Int?
    let hovering: Bool
    let held: Bool
    let enabled: Bool
    /// A key that is held as well as tapped (`MuteHold`) is told of both ends
    /// of a press, and does nothing more at its release.
    let down: ((Bool) -> Void)?
    let press: () -> Void
    /// Who is told of the release: whoever was told of the press, whatever the
    /// key has become under the hand.
    @State private var hand: ((Bool) -> Void)?

    var body: some View {
        Button { if down == nil, hand == nil { press() } } label: { Color.clear.contentShape(Rectangle()) }
            .buttonStyle(FaceStyle(face: face, down: move))
            .onDisappear { move(false) }
            .onChange(of: enabled) { _, on in if !on { move(false) } }
            .accessibilityAction {
                guard let down else { return press() }
                down(true)
                down(false)
            }
            .disabled(!enabled)
            .accessibilityLabel("\(cell.name), \(cell.words)")
            .accessibilityHint(cell.pressWords ?? "")
    }

    private func move(_ pressed: Bool) {
        if pressed { hand = down }
        hand?(pressed)
        if !pressed { hand = nil }
    }

    private struct FaceStyle<Face: View>: ButtonStyle {
        let face: (Bool) -> Face
        let down: (Bool) -> Void
        func makeBody(configuration: Configuration) -> some View {
            configuration.label.overlay { face(configuration.isPressed) }
                .onChange(of: configuration.isPressed) { _, pressed in down(pressed) }
        }
    }

    private func face(_ pressed: Bool) -> some View {
        ZStack {
            Live(line: armedLeft != nil ? .on(.amber) : cell.line) { line in
                GlassTile(line: line, foot: .bar, pressed: pressed, hovering: hovering || held, hint: cell.lamp ?? .white)
                marks(line.lamp).scaleEffect(scale).padding(.bottom, 8)
            }
            if let alert = cell.alert {
                StateMark(role: alert, size: 9).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing).padding(7)
            }
        }
        .contentShape(Rectangle())
    }

    @ViewBuilder private func marks(_ light: Lamp?) -> some View {
        let strength = cell.present ? 1.0 : 0.45
        HStack(spacing: 9) {
            switch cell.kind {
            case .host:
                Mark("person.fill", size: 23, strength: strength, light: light)
                Mark(cell.struck ? "mic.slash.fill" : "mic.fill", size: 21, strength: strength, light: light)
                dots
            case .guests:
                Mark("person.fill", size: 23, strength: strength, light: light)
                dots
            case .cameras: Mark("video.fill", size: 20, strength: strength, light: light)
            case .sound:
                Mark("speaker.wave.2.fill", size: 19, strength: strength, light: light)
                LiveBars(tick: cell.bars).frame(width: 36, height: 25)
            case .chat: Mark("text.bubble.fill", size: 20, strength: strength, light: light); dots
            case .record: RecordMark(lamp: armedLeft != nil ? .amber : cell.lamp, strength: strength)
            case .stream: WavesMark(lamp: armedLeft != nil ? .amber : cell.lamp, strength: strength)
            case .engine: EngineMark(gauge: cell.gauge, strength: strength)
            case .destination: ShareMark(strength: strength).frame(width: 23, height: 23)
            case .safety: SafetyMark(lamp: cell.lamp)
            }
        }
    }

    private var dots: some View {
        HStack(spacing: 7) {
            ForEach(Array(cell.dots.enumerated()), id: \.offset) { LampDot(dot: $0.element) }
            if cell.more > 0 {
                Text("+\(cell.more)").font(.system(size: 10, weight: .bold)).foregroundStyle(Color.faint)
            }
        }
    }
}

// MARK: - The marks

/// How a mark is etched: a fine ground grey, a little paler at its top,
/// catching the piece's own light at its foot.
enum Etch {
    static func metal(_ strength: Double, _ light: Lamp?) -> LinearGradient {
        LinearGradient(stops: [.init(color: Color(BoardRGB(0xB6BCBF)).opacity(strength), location: 0), .init(color: Color(BoardRGB(0x8F969A)).opacity(strength), location: 0.62),
                               .init(color: foot(light).opacity(strength), location: 1)], startPoint: .top, endPoint: .bottom)
    }

    private static func foot(_ light: Lamp?) -> Color {
        guard let c = light?.body else { return Color(BoardRGB(0x7E8589)) }
        let b = BoardRGB(0x8F969A)
        func v(_ x: Int, _ y: Int) -> Double { (Double(x) * 0.42 + Double(y) * 0.58) / 255 }
        return Color(red: v(c.r, b.r), green: v(c.g, b.g), blue: v(c.b, b.b))
    }

    /// The ground surface of an etched mark: one tile of fine grain.
    static let tile: Image = {
        let n = 96
        var bytes = [UInt8](repeating: 0, count: n * n * 4)
        // A small fixed generator: the same grain in every run and snapshot.
        var seed: UInt64 = 0x9E37_79B9_7F4A_7C15
        for i in 0..<(n * n) {
            seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17
            bytes[i * 4 + 3] = UInt8(truncatingIfNeeded: seed >> 24) / 5
        }
        let data = CFDataCreate(nil, bytes, bytes.count)!
        let image = CGImage(width: n, height: n, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: n * 4,
                            space: CGColorSpace(name: CGColorSpace.sRGB)!,
                            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                            provider: CGDataProvider(data: data)!, decode: nil, shouldInterpolate: false, intent: .defaultIntent)!
        return Image(decorative: image, scale: 2)
    }()

    static var grain: some View { tile.resizable(resizingMode: .tile).allowsHitTesting(false) }
}

/// A mark etched in the glass.
struct Mark: View {
    let symbol: String
    let size: Double
    let strength: Double
    let light: Lamp?
    /// The mark itself lit, not only catching the light.
    let tinted: Bool

    init(_ symbol: String, size: Double, strength: Double = 1, light: Lamp? = nil, tinted: Bool = false) {
        self.symbol = symbol
        self.size = size
        self.strength = strength
        self.light = light
        self.tinted = tinted
    }

    private var image: some View { Image(systemName: symbol).font(.system(size: size, weight: .regular)) }

    var body: some View {
        if tinted, let light {
            image.foregroundStyle(Color.body(light))
        } else {
            image.foregroundStyle(Etch.metal(strength, light))
                .overlay { if size >= 17 { Etch.grain.mask(image) } }
        }
    }
}

/// The program's six buses as columns of light.
/// The buses' bars as the sound has them now.
struct LiveBars: View {
    let tick: [Double]
    @Environment(\.liveLevels) private var levels

    var body: some View {
        if let levels { Following(levels: levels, tick: tick) } else { BusBars(bars: tick) }
    }

    private struct Following: View {
        @ObservedObject var levels: LiveLevels
        let tick: [Double]
        var body: some View { BusBars(bars: levels.bars(tick)) }
    }
}

struct BusBars: View {
    let bars: [Double]

    var body: some View {
        Canvas { g, size in
            let n = max(1, bars.count), w = 3.0
            let step = (size.width - w) / Double(max(1, n - 1))
            for (i, v) in bars.enumerated() {
                // Each a little taller than the last, as the picture has them.
                let h = (size.height * (0.5 + 0.5 * Double(i) / Double(max(1, n - 1)))).rounded()
                let x = Double(i) * step
                g.fill(Path(CGRect(x: x, y: size.height - h, width: w, height: h)), with: .color(Color(BoardRGB(0x23282A))))
                guard v > 0.01 else { continue }
                let lit = max(2, h * v)
                let box = CGRect(x: x - 3.5, y: size.height - lit - 3, width: w + 7, height: lit + 6)
                g.fill(Path(box), with: .radialGradient(Gradient(colors: [.glow(.green).opacity(0.34), .glow(.green).opacity(0)]),
                                                        center: CGPoint(x: box.midX, y: size.height - 3), startRadius: 0, endRadius: max(7, lit)))
                g.fill(Path(CGRect(x: x, y: size.height - lit, width: w, height: lit)),
                       with: .linearGradient(Gradient(colors: [.body(.green).opacity(0.7), .core(.green)]),
                                             startPoint: CGPoint(x: 0, y: size.height - lit), endPoint: CGPoint(x: 0, y: size.height)))
            }
        }
    }
}

struct RecordMark: View {
    let lamp: Lamp?
    let strength: Double

    var body: some View {
        ZStack {
            if let lamp { Halo(lamp: lamp, strength: 0.6).frame(width: 70, height: 56) }
            Circle().stroke(lamp.map { Color.body($0).opacity(0.72) } ?? Color(BoardRGB(0x858C90)).opacity(strength), lineWidth: 1.8).frame(width: 27, height: 27)
            Circle().fill(lamp.map { AnyShapeStyle(LinearGradient(colors: [.body($0), .core($0)], startPoint: .top, endPoint: .bottom)) } ?? AnyShapeStyle(Etch.metal(0.95 * strength, nil)))
                .frame(width: 14, height: 14)
        }
        .frame(width: 30, height: 30)
    }
}

struct WavesMark: View {
    let lamp: Lamp?
    let strength: Double

    var body: some View {
        ZStack {
            if let lamp { Halo(lamp: lamp, strength: 0.35).frame(width: 80, height: 54) }
            Image(systemName: "dot.radiowaves.left.and.right").font(.system(size: 24, weight: .medium))
                .foregroundStyle(lamp.map { AnyShapeStyle(Color.body($0)) } ?? AnyShapeStyle(Etch.metal(strength, nil)))
        }
        .frame(width: 34, height: 28)
    }
}

/// The engine: a gear whose teeth light, clockwise from the top, with how
/// much of each frame's time it is using.
struct EngineMark: View {
    let gauge: Double?
    let strength: Double

    private static let teeth = 10

    var body: some View {
        Canvas { g, size in paint(g, size) }.frame(width: 32, height: 32)
    }

    private func paint(_ g: GraphicsContext, _ size: CGSize) {
        let share = gauge ?? 0
        let lamp: Lamp = share >= 1 ? .red : share > 0.8 ? .amber : .green
        let lit = gauge == nil ? 0 : max(1, Int((share * Double(Self.teeth)).rounded(.up)))
        let c = CGPoint(x: size.width / 2, y: size.height / 2)
        let r: Double = size.width / 2 - 4
        let metal = Gradient(colors: [Color(BoardRGB(0xB0B7BA)).opacity(strength), Color(BoardRGB(0x7E8589)).opacity(strength)])
        let ink = GraphicsContext.Shading.linearGradient(metal, startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height))
        if lit > 0 {
            let halo = CGRect(origin: .zero, size: size).insetBy(dx: -3, dy: -3)
            let light = Gradient(colors: [.glow(lamp).opacity(0.3), .glow(lamp).opacity(0)])
            g.fill(Path(ellipseIn: halo), with: .radialGradient(light, center: CGPoint(x: c.x + 5, y: c.y - 7), startRadius: 1, endRadius: size.width * 0.5))
        }
        let hub: Double = r - 2.4
        g.stroke(Path(ellipseIn: CGRect(x: c.x - hub, y: c.y - hub, width: 2 * hub, height: 2 * hub)), with: ink, lineWidth: 4.8)
        for i in 0..<Self.teeth {
            // A tooth: a wedge narrowing outwards, its middle at the hour.
            let mid: Double = (Double(i) + 0.5) / Double(Self.teeth) * 2 * .pi - .pi / 2
            func at(_ radius: Double, _ angle: Double) -> CGPoint { CGPoint(x: c.x + radius * cos(angle), y: c.y + radius * sin(angle)) }
            var tooth = Path()
            tooth.move(to: at(r - 0.6, mid - 0.21))
            tooth.addLine(to: at(r + 3.4, mid - 0.13))
            tooth.addLine(to: at(r + 3.4, mid + 0.13))
            tooth.addLine(to: at(r - 0.6, mid + 0.21))
            tooth.closeSubpath()
            guard i < lit else {
                g.fill(tooth, with: ink)
                continue
            }
            var arc = Path()
            arc.addArc(center: c, radius: hub, startAngle: .radians(mid - 0.29), endAngle: .radians(mid + 0.29), clockwise: false)
            g.stroke(arc, with: .color(.body(lamp)), lineWidth: 4.8)
            g.fill(tooth, with: .color(.core(lamp)))
        }
    }
}

/// Where the stream goes: one point joined to two.
struct ShareMark: View {
    let strength: Double

    var body: some View {
        Canvas { g, size in
            let r: CGFloat = size.width * 0.15
            let right: CGFloat = size.width - r - 1.5
            let a = CGPoint(x: r + 1, y: size.height * 0.5)
            let b = CGPoint(x: right, y: r + 1)
            let c = CGPoint(x: right, y: size.height - r - 1)
            let metal = Gradient(colors: [Color(BoardRGB(0xB6BCBF)).opacity(strength), Color(BoardRGB(0x858C90)).opacity(strength)])
            let ink = GraphicsContext.Shading.linearGradient(metal, startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height))
            for p in [b, c] {
                let arm = Path { $0.move(to: a); $0.addLine(to: p) }
                g.stroke(arm, with: ink, lineWidth: 1.6)
            }
            for p in [a, b, c] { g.fill(Path(ellipseIn: CGRect(x: p.x - r, y: p.y - r, width: 2 * r, height: 2 * r)), with: ink) }
        }
    }
}

struct SafetyMark: View {
    let lamp: Lamp?

    var body: some View {
        ZStack {
            Mark("shield.lefthalf.filled", size: 23, light: lamp, tinted: lamp != nil).offset(x: -5)
            // The latch: what the Preview holds back until it is pressed.
            Path { p in
                p.move(to: CGPoint(x: 23.5, y: 17.5)); p.addLine(to: CGPoint(x: 30, y: 19.5))
                p.addEllipse(in: CGRect(x: 30, y: 17.2, width: 5.4, height: 5.4))
            }
            .stroke(Color(BoardRGB(0x8F969A)), lineWidth: 1.3)
        }
        .frame(width: 38, height: 28)
    }
}
