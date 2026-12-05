import Foundation
import NBEProtocol

// Board v2 (2026-12-04, the operator's design notes): one table of states,
// each with a colour (`BoardPalette`) and a second cue that is not colour,
// and the status banner's tiles built from it.

/// The cue that carries a state without colour: what the icon does, and the
/// word under it. Every role has one, so the board reads in greyscale.
public enum BoardCue: Equatable, Sendable {
    /// A solid tile and a ● dot: on air.
    case filled
    /// An outlined icon: ready, next.
    case outline
    /// A diagonal slash through the icon: muted.
    case slash
    /// A spinner (a static "…" under Reduce Motion): preparing.
    case spinner
    /// A slow pulse: armed, waiting for its second press.
    case pulse
    /// A ▲ beside the word: a warning.
    case triangle
    /// A ⛔ beside the word, the tile outlined rather than filled: a fault.
    case octagon
    /// The window's frame: the fallback.
    case frame
    /// A hollow icon: off, or nothing to say.
    case hollow
    /// Dimmed: over.
    case dimmed
}

/// The table: each role's cue and default word.
public enum BoardStateTable {
    public static func cue(_ role: BoardRole) -> BoardCue {
        switch role {
        case .onAir: .filled
        case .next, .ready: .outline
        case .muted: .slash
        case .preparing: .spinner
        case .armed: .pulse
        case .warning: .triangle
        case .fault: .octagon
        case .fallback: .frame
        case .neutral: .hollow
        case .done: .dimmed
        }
    }

    public static func word(_ role: BoardRole) -> String {
        switch role {
        case .onAir: "LIVE"
        case .next: "NEXT"
        case .ready: "READY"
        case .muted: "MUTED"
        case .preparing: "STARTING"
        case .armed: "CONFIRM"
        case .warning: "WARNING"
        case .fault: "FAILED"
        case .fallback: "FALLBACK"
        case .neutral: "OFF"
        case .done: "DONE"
        }
    }
}

/// The show's status at the left of the banner: its word, coloured.
public enum ShowStatus {
    public static func of(_ showState: String?) -> (role: BoardRole, word: String) {
        switch showState {
        case "RUNNING": (.onAir, "RUNNING")
        case "READY", "LOADED": (.ready, showState!)
        case "LOADING": (.preparing, "LOADING")
        case "ERROR": (.fault, "ERROR")
        case "STOPPED": (.neutral, "STOPPED")
        case nil: (.neutral, "—")
        case let s?: (.neutral, s)
        }
    }
}

/// The banner's tiles.
public enum BannerTileKind: String, CaseIterable, Sendable {
    case rec, stream, sfx, clip, hostMic, guests, cameras, disk, network
}

/// One tile: an SF Symbol, a short label, a value line, and its role.
public struct BannerTile: Equatable, Sendable, Identifiable {
    public let id: String
    public let kind: BannerTileKind
    public let symbol: String
    public let label: String
    public let value: String
    public let role: BoardRole
}

/// The banner's sets (the operator picks one in the Board menu; picking and
/// cloning tiles comes with saved layouts). Safety alerts are not tiles: they
/// are the bars, always on.
public enum BannerPreset: String, CaseIterable, Sendable {
    case rehearsal, show, minimal

    public var title: String {
        switch self {
        case .rehearsal: "Rehearsal (everything)"
        case .show: "Show"
        case .minimal: "Minimal"
        }
    }

    public var kinds: [BannerTileKind] {
        switch self {
        case .rehearsal: BannerTileKind.allCases
        case .show: [.rec, .stream, .hostMic, .guests, .cameras, .sfx, .clip, .disk]
        case .minimal: [.rec, .stream, .hostMic, .guests]
        }
    }
}

public enum BannerTiles {
    /// A live input is fresh when its newest picture is younger than this.
    public static let freshMs = 500.0
    /// A tile's width bounds: every tile shows; none grows past readable.
    public static let minWidth = 92.0
    public static let maxWidth = 150.0

    /// The width each of `count` tiles gets in `available` points, so the
    /// whole row shows at once (an at-a-glance banner never scrolls).
    public static func tileWidth(available: Double, count: Int, gap: Double = 8) -> Double {
        guard count > 0 else { return maxWidth }
        let w = (available - gap * Double(count - 1)) / Double(count)
        return max(minWidth, min(maxWidth, w.rounded(.down)))
    }

    public static func compute(_ kinds: [BannerTileKind], status: StatusSnapshot, telemetry t: Telemetry) -> [BannerTile] {
        kinds.flatMap { tiles($0, status, t) }
    }

    /// An output (REC or STREAM): on air while on, preparing while starting,
    /// a fault when failed, ready when it could start (a show loaded and the
    /// engine reporting), off otherwise.
    public static func output(_ state: String?, showState: String?, engineConnected: Bool?) -> (BoardRole, String) {
        switch state {
        case "recording": return (.onAir, "RECORDING")
        case "live": return (.onAir, "LIVE")
        case "starting": return (.preparing, "STARTING")
        case "stopping": return (.preparing, "STOPPING")
        case "reconnecting", "held": return (.warning, state!.uppercased())
        case "failed", "error": return (.fault, "FAILED")
        default:
            let loaded = ["READY", "LOADED", "RUNNING"].contains(showState ?? "")
            return loaded && engineConnected != false ? (.ready, "READY") : (.neutral, "OFF")
        }
    }

    private static func tiles(_ kind: BannerTileKind, _ s: StatusSnapshot, _ t: Telemetry) -> [BannerTile] {
        let show = OperatorView.pick(telemetry: t.showState, status: s.showState)
        let peaks = t.busPeakDbfs ?? [:]
        func peak(_ bus: String) -> Double? { peaks[bus].flatMap { $0 } }
        func level(_ db: Double?) -> String { db.map { $0 > -60 ? String(format: "%.0f dB", $0) : "quiet" } ?? "—" }
        switch kind {
        case .rec:
            let (role, word) = output(OperatorView.pick(telemetry: t.recordState, status: s.recordState), showState: show, engineConnected: t.engineConnected)
            return [BannerTile(id: "rec", kind: kind, symbol: "record.circle", label: "REC", value: word, role: role)]
        case .stream:
            let (role, word) = output(OperatorView.pick(telemetry: t.streamState, status: s.streamState), showState: show, engineConnected: t.engineConnected)
            return [BannerTile(id: "stream", kind: kind, symbol: "dot.radiowaves.left.and.right", label: "STREAM", value: word, role: role)]
        case .sfx:
            let playing = t.soundboardVoices ?? []
            return [BannerTile(
                id: "sfx", kind: kind, symbol: "speaker.wave.2", label: "SFX",
                value: playing.isEmpty ? "quiet" : playing.map(\.assetId).joined(separator: ", "),
                role: playing.isEmpty ? .neutral : .onAir)]
        case .clip:
            let db = peak("clip")
            return [BannerTile(id: "clip", kind: kind, symbol: "film", label: "CLIP AUDIO", value: level(db), role: (db ?? -120) > -60 ? .onAir : .neutral)]
        case .hostMic:
            // Mute and "in the scene" come with the control plane's fields
            // (board v2 PR 2); until then, audible on the program is on air.
            let db = peak("mic")
            return [BannerTile(id: "hostMic", kind: kind, symbol: "mic", label: "HOST MIC", value: level(db), role: (db ?? -120) > -60 ? .onAir : .neutral)]
        case .guests:
            let guests = (t.liveInputs ?? []).filter { $0.source.hasPrefix("guest:") }
            if guests.isEmpty {
                return [BannerTile(id: "guests", kind: kind, symbol: "person.wave.2", label: "GUESTS", value: "none", role: .neutral)]
            }
            return guests.map { g in
                let id = String(g.source.dropFirst("guest:".count))
                let fresh = (g.ageMs ?? .infinity) < freshMs
                return BannerTile(
                    id: "guest.\(id)", kind: kind, symbol: g.mic == true ? "mic.circle" : "person.wave.2",
                    label: "GUEST \(id.uppercased())", value: fresh ? "connected" : "stale \(Int((g.ageMs ?? 0) / 1000)) s",
                    role: fresh ? .ready : .warning)
            }
        case .cameras:
            let cams = (t.liveInputs ?? []).filter { !$0.source.hasPrefix("guest:") }
            if cams.isEmpty {
                return [BannerTile(id: "cameras", kind: kind, symbol: "video", label: "CAMERAS", value: "none", role: .neutral)]
            }
            return cams.map { c in
                let name = c.source.split(separator: ":").last.map(String.init) ?? c.source
                let fresh = (c.ageMs ?? .infinity) < freshMs
                return BannerTile(
                    id: "cam.\(c.source)", kind: kind, symbol: "video", label: name.uppercased(),
                    value: fresh ? "connected" : "stale \(Int((c.ageMs ?? 0) / 1000)) s", role: fresh ? .ready : .warning)
            }
        case .disk:
            let mib = t.recordSpaceMib ?? 0
            let role: BoardRole = mib <= 0 ? .neutral : mib < 256 ? .fault : mib < 1024 ? .warning : .neutral
            return [BannerTile(
                id: "disk", kind: kind, symbol: "internaldrive", label: "DISK",
                value: mib <= 0 ? "—" : RecordSpaceText.line(freeMib: mib, minutesLeft: t.recordMinutesLeft), role: role)]
        case .network:
            let transport = t.streamTransportState ?? "none"
            let (role, value): (BoardRole, String) = switch transport {
            case "live": (.neutral, t.streamBufferMs.flatMap { $0 >= 0 ? "buffer \(Int($0)) ms" : nil } ?? "live")
            case "reconnecting": (.warning, "reconnecting")
            case "closed": (.neutral, "closed")
            default: (.neutral, "—")
            }
            return [BannerTile(id: "network", kind: kind, symbol: "network", label: "NETWORK", value: value, role: role)]
        }
    }
}

extension BoardTime {
    /// The show clock between ticks: the last tick's frame advanced by the
    /// wall time since it arrived, at the house rate, while the clock runs;
    /// held at most 2 s past the tick (a lost engine does not run on).
    public static func liveFrame(frame: Int?, receivedAt: Date?, now: Date, rate: Int, running: Bool) -> Int? {
        guard let frame else { return nil }
        guard running, let receivedAt, rate > 0 else { return frame }
        let elapsed = min(2.0, max(0, now.timeIntervalSince(receivedAt)))
        return frame + Int(elapsed * Double(rate))
    }
}

/// Colour vision (the colour-blind check): sRGB to linear, relative
/// luminance, and Machado 2009's simulation matrices at full severity.
public enum BoardVision {
    public enum Deficiency: CaseIterable, Sendable { case protanopia, deuteranopia, tritanopia }

    static func linear(_ c: Int) -> Double {
        let v = Double(c) / 255
        return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4)
    }

    public static func luminance(_ c: BoardRGB) -> Double {
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    /// WCAG contrast ratio of two colours.
    public static func contrast(_ a: BoardRGB, _ b: BoardRGB) -> Double {
        let (la, lb) = (luminance(a), luminance(b))
        return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)
    }

    /// The luminance a viewer with `d` sees (Machado, Oliveira and Fernandes
    /// 2009, severity 1.0, applied in linear RGB).
    public static func simulatedLuminance(_ c: BoardRGB, _ d: Deficiency) -> Double {
        let m: [[Double]] = switch d {
        case .protanopia: [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]]
        case .deuteranopia: [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]]
        case .tritanopia: [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]]
        }
        let v = [linear(c.r), linear(c.g), linear(c.b)]
        let s = m.map { row in max(0, min(1, row[0] * v[0] + row[1] * v[1] + row[2] * v[2])) }
        return 0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2]
    }
}
