import Foundation
import NBEProtocol

/// How a MUTE key is pressed (v0.4.46 row 52; sheet 2 A5): with the hand of a
/// TALK key. A tap switches it and it stays; held, it is switched only while
/// the hand is on it. So an open microphone is held shut for a cough, and a
/// muted one is held open for a word. It switches as the key goes down, so
/// that neither the cough nor the word is lost.
///
/// Until the key comes up, what it opens is said to be held: the control plane
/// mutes it again if this board goes away with the hand on it. Nothing opens a
/// microphone but a hand.
public struct MuteHold: Equatable, Sendable {
    private var since: Date?
    private var pressed: [ShellCommand] = []

    public init() {}

    /// The key goes down: what to send. Nothing while it is down already.
    public mutating func down(_ commands: [ShellCommand], now: Date) -> [ShellCommand] {
        guard since == nil else { return [] }
        since = now
        pressed = commands
        return commands.map(Self.byHand)
    }

    /// It comes up: after a tap what was held open stays open, after a hold
    /// it is all put back.
    public mutating func up(now: Date) -> [ShellCommand] {
        guard let since else { return [] }
        self.since = nil
        let tapped = now.timeIntervalSince(since) < TalkKey.holdSeconds
        return pressed.compactMap { tapped ? (Self.byHand($0) == $0 ? nil : $0) : Self.undone($0) }
    }

    /// What opens, as a hand holds it open; anything else as it is.
    static func byHand(_ command: ShellCommand) -> ShellCommand {
        switch command {
        case .audioBusMute(let bus, false): .audioBusHoldOpen(bus: bus)
        case .guestMute(let id, false): .guestHoldOpen(guestId: id)
        default: command
        }
    }

    /// Whether it is sent again when it was not accepted: a mute, so that one
    /// lost answer leaves no microphone open; not to a guest who has left, nor
    /// past what this board may do.
    static func again(_ command: ShellCommand, refusal: String?) -> Bool {
        switch command {
        case .audioBusMute(_, true), .guestMute(_, true): !["E_NOT_FOUND", "E_AUTH"].contains(refusal)
        default: false
        }
    }

    /// A mute the other way round; nil for anything that is not one.
    public static func undone(_ command: ShellCommand) -> ShellCommand? {
        switch command {
        case .audioBusMute(let bus, let muted): .audioBusMute(bus: bus, muted: !muted)
        case .guestMute(let id, let muted): .guestMute(guestId: id, muted: !muted)
        default: nil
        }
    }

    /// Whether a key that sends these is held as well as tapped.
    public static func holds(_ commands: [ShellCommand]) -> Bool {
        !commands.isEmpty && commands.allSatisfy { undone($0) != nil }
    }

    /// Whose sound it is: a press and its release go out in their order.
    static func whose(_ command: ShellCommand) -> String {
        switch command {
        case .audioBusMute(let bus, _), .audioBusHoldOpen(let bus): "bus:\(bus)"
        case .guestMute(let id, _), .guestHoldOpen(let id): "guest:\(id)"
        default: command.name
        }
    }

    /// Of the microphone's key: the row's, the top bar's and **M**.
    public static let mic = "mic"

    public static func help(_ name: String, muted: Bool, key: String? = nil) -> String {
        let how = muted ? "\(name) is not heard. Tap to open it, or hold to open it for a word"
            : "Tap to mute \(name), or hold to mute it for a cough"
        return key.map { "\(how) (\($0))" } ?? how
    }
}
