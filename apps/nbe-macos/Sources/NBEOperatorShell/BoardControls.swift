import NBEShell
import SwiftUI

/// The board's button: a piece of glass with its role's lamp behind its foot
/// (`GlassKey`), lit while its state is on. Every window's buttons use it.
struct BoardButtonStyle: ButtonStyle {
    let role: BoardRole
    let lit: Bool
    /// The line at its foot, where that says more than lit or not (a scene's
    /// time, a sound's).
    var line: LampLine?
    var foot = Foot.key
    /// Clear glass at each side of what is on it.
    var inset = 6.0
    /// Room over what is on it, and under it down to its line: for a word or a
    /// mark that brings no size of its own.
    var room = 0.0
    /// Told as the key goes down and as it comes up, or the hand leaves it.
    var down: ((Bool) -> Void)?

    func makeBody(configuration: Configuration) -> some View {
        Key(role: role, lit: lit, line: line, foot: foot, inset: inset, room: room, configuration: configuration)
            .onChange(of: configuration.isPressed) { _, pressed in down?(pressed) }
    }

    private struct Key: View {
        let role: BoardRole
        let lit: Bool
        let line: LampLine?
        let foot: Foot
        let inset: Double
        let room: Double
        let configuration: Configuration
        @Environment(\.isEnabled) private var isEnabled
        @State private var hovering = false

        var body: some View {
            let lamp = Lamp.of(role)
            configuration.label
                .padding(.horizontal, inset).padding(.top, room).padding(.bottom, room == 0 ? 0 : room + foot.rise)
                .foregroundStyle(lit ? (lamp.map(Color.core) ?? .white) : hovering && isEnabled ? .white : Color.etched)
                .opacity(isEnabled ? 1 : 0.32)
                .background(GlassKey(lamp: lamp, lit: lit, pressed: configuration.isPressed && isEnabled, hovering: hovering && isEnabled, foot: foot, line: line))
                .onHover { hovering = $0 }
        }
    }
}

/// A key that stays down: its white lamp lit while latched.
struct LatchKeyStyle: ButtonStyle {
    let latched: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(latched ? Color.white : Color.etched)
            .background(GlassKey(lamp: .white, lit: latched, pressed: configuration.isPressed))
    }
}

/// A name cut small and wide, as on the front of an amplifier.
struct Plate: View {
    let text: String
    var size = 9.0

    init(_ text: String, size: Double = 9) {
        self.text = text
        self.size = size
    }

    var body: some View {
        Text(text).font(.system(size: size, weight: .semibold)).fontWidth(.expanded).tracking(size * 0.14)
            .foregroundStyle(Color.faint).lineLimit(1)
    }
}

extension TimelineSchedule where Self == PeriodicTimelineSchedule {
    /// Everything on the board that moves with time moves on one beat, so
    /// that what changes together is laid out and drawn together.
    static func beat(_ seconds: Double) -> PeriodicTimelineSchedule {
        .periodic(from: Date(timeIntervalSinceReferenceDate: 0), by: seconds)
    }
}
