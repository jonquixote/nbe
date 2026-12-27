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
                .contentShape(Rectangle())
                .onHover { hovering = $0 }
        }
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

extension TimelineSchedule where Self == PeriodicTimelineSchedule {
    /// Everything on the board that moves with time moves on one beat, so
    /// that what changes together is laid out and drawn together.
    static func beat(_ seconds: Double) -> PeriodicTimelineSchedule {
        .periodic(from: Date(timeIntervalSinceReferenceDate: 0), by: seconds)
    }
}
