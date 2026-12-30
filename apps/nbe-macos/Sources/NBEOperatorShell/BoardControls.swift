import NBEShell
import SwiftUI

/// The board's button: a key of glass, lit as its role and state say
/// (`GlassLight.key`). Every window's buttons use it.
struct BoardButtonStyle: ButtonStyle {
    let role: BoardRole
    let lit: Bool
    /// One the show is run with: amber, or red where it ends something.
    var acts = false
    /// What it is lit with, where its role does not say (a platform's colour).
    var light: GlassLight?
    /// What it measures (a scene's time, a sound's), or a dot in its corner.
    var line: LampLine = .dark
    var cut = Cut.key
    /// Clear glass at each side of what is on it.
    var inset = 8.0
    /// Room over and under what is on it: for a word or a mark that brings no
    /// size of its own.
    var room = 0.0
    /// A press puts a picture on the air at once: the red edge says so,
    /// wherever the key is (row 78). The switches beside the Preview do
    /// nothing else, and wear none.
    var airs = false
    /// Told as the key goes down and as it comes up, or the hand leaves it.
    var down: ((Bool) -> Void)?

    func makeBody(configuration: Configuration) -> some View {
        Key(style: self, configuration: configuration)
            .onChange(of: configuration.isPressed) { _, pressed in down?(pressed) }
    }

    private struct Key: View {
        let style: BoardButtonStyle
        let configuration: Configuration
        @Environment(\.isEnabled) private var isEnabled
        @State private var hovering = false

        var body: some View {
            let own = style.light ?? .key(style.role, lit: style.lit, acts: style.acts)
            // A key that cannot be pressed is dark glass, but what is on stays lit.
            let light = isEnabled || own.isFull || style.lit ? own : .dark
            let ink = Color(light.ink)
            configuration.label
                .padding(.horizontal, style.inset).padding(.vertical, style.room)
                .foregroundStyle(ink, ink.opacity(0.62))
                .opacity(isEnabled ? 1 : 0.36)
                .background(GlassTile(light: light, line: style.line, cut: style.cut, pressed: configuration.isPressed && isEnabled,
                                      hovering: hovering && isEnabled, hint: Lamp.of(style.role)))
                .overlay { if style.airs, isEnabled { AirEdge(cut: style.cut) } }
                .contentShape(Rectangle())
                .onHover { hovering = $0 }
        }
    }
}

/// The edge of what is seen by the viewers the moment it is pressed.
struct AirEdge: View {
    var cut = Cut.key

    var body: some View {
        RoundedRectangle(cornerRadius: cut.radius, style: .continuous).strokeBorder(Color.core(.red).opacity(0.85), lineWidth: 1.5)
            .padding(cut.inset).allowsHitTesting(false)
    }
}

/// A name cut small and wide, as on the front of an amplifier.
struct Plate: View {
    let text: String
    var size = 9.0
    var lamp: Lamp?

    init(_ text: String, size: Double = 9, lamp: Lamp? = nil) {
        self.text = text
        self.size = size
        self.lamp = lamp
    }

    var body: some View {
        Text(text).font(.system(size: size * 1.14, weight: .semibold)).tracking(size * 0.08)
            .foregroundStyle(lamp.map(Color.core) ?? Color.faint).lineLimit(1)
    }
}

/// The quieter words on a key, in its own ink: a name beside a name.
struct KeyNote: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(.system(size: 9, weight: .semibold)).tracking(0.6).foregroundStyle(.secondary).lineLimit(1)
    }
}

/// The menu of the thing under the hand, in sight (v0.4.46 row 79): three dots
/// in its corner that open what a right-click on it does. Outside whatever is
/// dragged, so that a press on them is never the thing's own.
struct Dots<Items: View>: ViewModifier {
    var corner: Alignment = .topTrailing
    var room = EdgeInsets(top: 5, leading: 5, bottom: 5, trailing: 5)
    @ViewBuilder let items: () -> Items
    @State private var over = false

    func body(content: Content) -> some View {
        content
            .overlay(alignment: corner) {
                if over {
                    Menu(content: items) {
                        Image(systemName: "ellipsis").font(.system(size: 11, weight: .bold)).foregroundStyle(.white)
                            .frame(width: 24, height: 17).background(Capsule().fill(.black.opacity(0.78))).contentShape(Rectangle())
                    }
                    .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
                    .padding(room)
                    .help("What else can be done with it").accessibilityLabel("More")
                }
            }
            .onHover { over = $0 }
    }
}

extension TimelineSchedule where Self == PeriodicTimelineSchedule {
    /// Everything on the board that moves with time moves on one beat, so
    /// that what changes together is laid out and drawn together.
    static func beat(_ seconds: Double) -> PeriodicTimelineSchedule {
        .periodic(from: Date(timeIntervalSinceReferenceDate: 0), by: seconds)
    }
}
