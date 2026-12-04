import Foundation
import NBEProtocol

/// The board's tile tints. The deck's colours are reserved: amber is the
/// deck's CONFIRM and blue its fallback (the user's rulings of 2026-12-01
/// and 2026-12-02), so the board uses red, yellow and grey only.
public enum BoardTint: Equatable, Sendable {
    case red, yellow, gray
}

/// One status tile on the board: a short word in capitals, a line under it,
/// and its tint.
public struct BoardTile: Equatable, Sendable {
    public let word: String
    public let detail: String
    public let tint: BoardTint

    public init(word: String, detail: String, tint: BoardTint) {
        self.word = word
        self.detail = detail
        self.tint = tint
    }
}

public enum BoardIndication {
    /// The audio device tile, from the tick's `audioDevice` (SPEC §10.1,
    /// v0.4.8 row 15). "lost" is the 2026-12-04 case: the lid closed, the
    /// device stopped, and the engine went on silent. Since U5 it retries
    /// the device (250 ms doubling to 4 s); the tile reads "AUDIO" again when
    /// a tick says `open`.
    public static func audio(_ device: AudioDevice?) -> BoardTile {
        guard let device else {
            return BoardTile(word: "AUDIO —", detail: "no report from the engine", tint: .gray)
        }
        switch device.state {
        case "open":
            let rate = device.rateHz.map { String(format: " · %.0f kHz", $0 / 1000) } ?? ""
            return BoardTile(word: "AUDIO", detail: "\(device.name ?? "device")\(rate)", tint: .gray)
        case "lost":
            return BoardTile(
                word: "AUDIO LOST",
                detail: "speakers silent\(device.reason.map { ": \($0)" } ?? ""). Record and stream keep the mix. The engine retries the device every few seconds; if it does not come back, restart the engine.",
                tint: .red)
        case "absent":
            return BoardTile(
                word: "NO AUDIO DEVICE",
                detail: device.reason ?? "the engine wanted a device and has none",
                tint: .red)
        case "null":
            return BoardTile(word: "AUDIO OFF", detail: device.reason ?? "silent sink by configuration", tint: .yellow)
        case "none":
            return BoardTile(word: "AUDIO —", detail: "no audio driver has reported", tint: .gray)
        default:
            return BoardTile(word: "AUDIO \(device.state.uppercased())", detail: device.reason ?? "", tint: .yellow)
        }
    }

    /// The SOUNDS tile (GUI PR 4): what the soundboard is playing, oldest
    /// first, each as "asset 12 s / 60 s". Plain when silent; yellow while
    /// a sound plays (a cue the operator may want to stop), never red.
    public static func sounds(_ voices: [SoundboardVoice]?) -> BoardTile {
        guard let voices else {
            return BoardTile(word: "SOUNDS —", detail: "this control plane does not report sounds", tint: .gray)
        }
        if voices.isEmpty {
            return BoardTile(word: "SOUNDS", detail: "nothing playing", tint: .gray)
        }
        let lines = voices.map { "\($0.assetId) \($0.elapsedMs / 1000) s / \($0.durationMs / 1000) s" }
        return BoardTile(word: "PLAYING \(voices.count)", detail: lines.joined(separator: " · "), tint: .yellow)
    }

    /// A record or stream tile: the state word, and the failure reason or
    /// the space line under it. Tints follow `OutputTint`.
    public static func output(_ label: String, state: String?, failure: String?, extra: String = "") -> BoardTile {
        let tint: BoardTint = switch OutputTint.of(state) {
        case .red: .red
        case .yellow: .yellow
        case .gray: .gray
        }
        let word = "\(label) \(state?.uppercased() ?? "—")"
        let detail = (state == "failed" ? failure : nil) ?? extra
        return BoardTile(word: word, detail: detail, tint: tint)
    }
}
