import Foundation
import NBEProtocol

/// The sound as it moves, ten times a second (v0.4.46 row 26). It is kept
/// apart from `ShellModel` so that only the lines it lights are redrawn: the
/// rest of the board stays still while someone talks.
///
/// A level rises at once and falls at a steady rate, as a meter's does, so
/// the light follows a voice without flickering between its words.
@MainActor
public final class LiveLevels: ObservableObject {
    /// How fast the light falls, dB a second.
    public nonisolated static let fall = 26.0
    /// With nothing heard for this long the tick's own levels stand.
    public nonisolated static let stale: TimeInterval = 1.0

    /// What the lines show now, dBFS by bus; empty while nothing is heard.
    @Published public private(set) var peaks: [String: Double] = [:]
    /// The analyzer's bands, dB; nil while it is off.
    @Published public private(set) var bands: [Double]?
    private var heardAt: Date?

    public init() {}

    public func heard(_ frame: LevelsFrame, at: Date) {
        let fallen = Self.fall * max(0, heardAt.map { at.timeIntervalSince($0) } ?? 0)
        heardAt = at
        // The same light is not said again: silence redraws nothing.
        let next = Dictionary(uniqueKeysWithValues: frame.busPeakDbfs.map { bus, db in
            (bus, Self.settle(db, from: peaks[bus], fallen: fallen, floor: SoundScale.zones[0].from))
        })
        if next != peaks { peaks = next }
        let spread = frame.masterSpectrumDb.map { heard in
            heard.enumerated().map { i, db in
                Self.settle(db, from: bands.flatMap { i < $0.count ? $0[i] : nil }, fallen: fallen, floor: SoundSpectrum.floor)
            }
        }
        if spread != bands { bands = spread }
    }

    /// Nothing heard lately: the engine is quiet, gone, or from before these.
    public func expire(now: Date) {
        guard let last = heardAt, now.timeIntervalSince(last) > Self.stale else { return }
        heardAt = nil
        if !peaks.isEmpty { peaks = [:] }
        if bands != nil { bands = nil }
    }

    static func settle(_ db: Double, from shown: Double?, fallen: Double, floor: Double) -> Double {
        max(floor, db, (shown ?? floor) - fallen)
    }

    /// `line` as the sound has it now; as it was, for one that does not move.
    public func now(_ line: LampLine) -> LampLine {
        switch line {
        case .sound(let bus, let dbfs): .sound(bus: bus, dbfs: peaks[bus] ?? dbfs)
        case .unheard(let bus, let dbfs): .unheard(bus: bus, dbfs: peaks[bus] ?? dbfs)
        case .spectrum(let tick): .spectrum(bands ?? tick)
        default: line
        }
    }

    /// The sound cell's small meters, 0 to 1 by bus; `tick` where nothing
    /// faster is heard.
    public func bars(_ tick: [Double]) -> [Double] {
        peaks.isEmpty ? tick : TopBar.buses.map { MeterRole.fraction(peaks[$0]) }
    }
}
