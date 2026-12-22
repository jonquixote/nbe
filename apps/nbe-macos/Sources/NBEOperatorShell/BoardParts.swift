import NBEClient
import NBEProtocol
import NBEShell
import SwiftUI
import WebKit

// The pieces the board is made of beside its glass (`Glass.swift`): the
// states' marks, the frame's rings, the curtain, and the feeds.

extension Color {
    init(_ c: BoardRGB) {
        self.init(.sRGB, red: Double(c.r) / 255, green: Double(c.g) / 255, blue: Double(c.b) / 255, opacity: 1)
    }

    static func fill(_ role: BoardRole) -> Color { Color(BoardPalette.fill(role)) }
    static func ink(_ role: BoardRole) -> Color { Color(BoardPalette.ink(role)) }
}

/// The house rate the board's clocks count in (the first show's).
let boardRate = 30

/// Fixture runs (`--fixture`, `--snapshot`) draw test cards in the panes.
var boardFixture = CommandLine.arguments.contains { ["--fixture", "--snapshot", "--snapshot-all"].contains($0) }

/// A state's mark without color alone: a filled dot (on air), a ring
/// (ready), a spinner (preparing), a slash (muted), ▲ (warning), ⛔ (fault).
struct StateMark: View {
    let role: BoardRole
    var size: Double = 12
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let ink = Color.ink(role)
        switch BoardStateTable.cue(role) {
        case .filled:
            if let lamp = Lamp.of(role) { LampDot(dot: .lit(lamp), size: size) } else { Circle().fill(ink).frame(width: size, height: size) }
        case .outline: Circle().stroke(ink, lineWidth: 2.5).frame(width: size, height: size)
        case .spinner:
            if reduceMotion { Text("…").font(.system(size: size * 1.2, weight: .heavy)).foregroundStyle(ink) }
            else { ProgressView().controlSize(.small).frame(width: size, height: size) }
        case .slash: Image(systemName: "slash.circle").font(.system(size: size, weight: .bold)).foregroundStyle(ink)
        case .triangle: Image(systemName: "exclamationmark.triangle.fill").font(.system(size: size, weight: .bold)).foregroundStyle(ink)
        case .octagon: Image(systemName: "exclamationmark.octagon.fill").font(.system(size: size, weight: .bold)).foregroundStyle(ink)
        case .pulse: Circle().fill(ink).frame(width: size, height: size).opacity(0.85)
        case .frame: Rectangle().stroke(ink, lineWidth: 2).frame(width: size, height: size)
        case .hollow, .dimmed: Circle().stroke(ink.opacity(0.5), lineWidth: 1.5).frame(width: size, height: size)
        }
    }
}

/// The window's two rings (`EdgeRings`). Each carries a second cue beside
/// its color: the fallback and on air are solid, a fault is long dashes, a
/// start in progress short dashes that march (still under Reduce Motion).
struct EdgeRingsView: View {
    let rings: EdgeRings
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var phase = 0.0

    /// A state is a hairline of light in the gap at the window's edge; a fault
    /// is wider, and broken.
    static let line = 1.0
    static let faultLine = 2.5
    static let innerInset = 5.0

    /// The state's light, leaking in from the window's edge.
    @ViewBuilder private func light(_ role: BoardRole, reach: Double) -> some View {
        if let lamp = Lamp.of(role) {
            let stops = [(0.0, 0.22), (0.15, 0.12), (0.4, 0.04), (1, 0)].map { Gradient.Stop(color: Color.glow(lamp).opacity($0.1), location: $0.0) }
            ZStack {
                LinearGradient(stops: stops, startPoint: .leading, endPoint: .trailing).frame(width: reach).frame(maxWidth: .infinity, alignment: .leading)
                LinearGradient(stops: stops, startPoint: .trailing, endPoint: .leading).frame(width: reach).frame(maxWidth: .infinity, alignment: .trailing)
                LinearGradient(stops: stops, startPoint: .bottom, endPoint: .top).frame(height: reach).frame(maxHeight: .infinity, alignment: .bottom)
            }
        }
    }

    var body: some View {
        ZStack {
            if let outer = rings.outer {
                light(outer, reach: 30)
                Rectangle().strokeBorder(Color.ink(outer), style: style(outer))
            }
            if let inner = rings.inner {
                light(inner, reach: 22).padding(rings.outer == nil ? 0 : Self.innerInset)
                Rectangle().strokeBorder(inner == .preparing ? Color.ink(.preparing).opacity(0.8) : Color.ink(inner), style: style(inner))
                    .padding(rings.outer == nil ? 0 : Self.innerInset)
            }
        }
        .onAppear {
            guard !reduceMotion, rings.inner == .preparing else { return }
            withAnimation(.linear(duration: 1).repeatForever(autoreverses: false)) { phase = -20 }
        }
    }

    private func style(_ role: BoardRole) -> StrokeStyle {
        switch role {
        case .fault: StrokeStyle(lineWidth: Self.faultLine, dash: [28, 12])
        case .preparing: StrokeStyle(lineWidth: Self.line, dash: [12, 8], dashPhase: phase)
        default: StrokeStyle(lineWidth: Self.line)
        }
    }
}

/// Rule 1 and build step 2: nothing received for 2 s. Ranked above every
/// other curtain; the last values stay visible beneath it, greyed.
struct NoContactCurtain: View {
    let seconds: Int
    /// The next reconnect attempt, when the session is retrying (step 3).
    var retryAttempt: Int?

    var body: some View {
        GlassCurtain(
            lamp: .white, line: retryAttempt == nil ? .dark : .running(.white), title: "NO CONTACT, \(seconds) s",
            words: ["This screen is blind. The show may still be running.",
                    "Values beneath are from \(seconds) s ago. No command can be sent.",
                    retryAttempt.map { "Reconnecting by itself (attempt \($0)). R: try now." } ?? "R: reconnect now."],
            dark: 0.78)
    }
}

/// What the panes draw in a fixture run: a test card naming the item.
struct FixtureCard: View {
    let item: String?
    let role: BoardRole

    var body: some View {
        ZStack {
            LinearGradient(colors: [Color(BoardRGB(0x2B3A55)), Color(BoardRGB(0x101622))], startPoint: .topLeading, endPoint: .bottomTrailing)
            HStack(spacing: 0) {
                ForEach([0xC0C0C0, 0xC0C000, 0x00C0C0, 0x00C000, 0xC000C0, 0xC00000, 0x0000C0], id: \.self) {
                    Rectangle().fill(Color(BoardRGB($0))).opacity(0.22)
                }
            }
            Text(item.map { "\($0) · test card" } ?? "")
                .font(.system(size: 22, weight: .semibold)).foregroundStyle(.white.opacity(0.75))
        }
    }
}

/// A web view on one URL (the View's own page, over WHEP).
struct WebView: NSViewRepresentable {
    let url: URL

    func makeNSView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.mediaTypesRequiringUserActionForPlayback = []
        let view = WKWebView(frame: .zero, configuration: config)
        view.load(URLRequest(url: url))
        return view
    }

    func updateNSView(_ view: WKWebView, context: Context) {
        if view.url != url { view.load(URLRequest(url: url)) }
    }
}

/// The stops armed on the deck, polled from the bridge four times a second
/// (`NBE_BRIDGE_ARMED_URL`, default http://127.0.0.1:8470/armed). Empty while
/// no bridge answers. A fixture run shows `FixtureState.armed`'s.
@MainActor
final class ArmedFeed: ObservableObject {
    @Published var keys: [ArmedKey] = []
    private var poller: ArmedPoller?

    init() {
        guard !boardFixture else { return }
        poller = ArmedPoller(url: ProcessInfo.processInfo.environment["NBE_BRIDGE_ARMED_URL"]) { [weak self] answer in
            Task { @MainActor in self?.keys = answer ?? [] }
        }
        poller?.start()
    }

    deinit { poller?.stop() }
}

/// A bus's thumbnail feed for the board: the Preview's (GUI PR 6,
/// `NBE_PREVIEW_THUMBS`) or the View's (2026-12-19, `NBE_VIEW_THUMBS`); the
/// engine's loopback port, the newest frame as an image.
@MainActor
final class ThumbFeed: ObservableObject {
    @Published private(set) var picture: BusPicture
    /// A frame is arriving (the last word from the client was a frame).
    @Published private(set) var receiving = false
    private var client: PreviewThumbsClient?
    private let port: UInt16?
    private let bus: ThumbBus

    /// The feed's words while it has no frame; nil when the board was given
    /// no port for it.
    var offText: String? {
        guard port != nil, !receiving, case .off(let why) = picture else { return nil }
        return why
    }

    init(bus: ThumbBus) {
        self.bus = bus
        port = PreviewThumbsClient.port(fromEnvironment: ProcessInfo.processInfo.environment[bus.environmentKey])
        picture = .off(PreviewPicture.offText(port: port, status: nil, bus: bus))
        guard let port, !boardFixture else { return }
        client = PreviewThumbsClient(
            port: port, bus: bus,
            onFrame: { [weak self] frame in
                guard let image = PreviewPicture.image(frame) else { return }
                Task { @MainActor in
                    self?.picture = .image(image)
                    self?.receiving = true
                }
            },
            onStatus: { [weak self] status in
                guard status != .receiving else { return }
                Task { @MainActor in
                    self?.receiving = false
                    self?.picture = .off(PreviewPicture.offText(port: port, status: status, bus: bus))
                }
            })
        client?.start()
    }

    deinit { client?.stop() }
}
