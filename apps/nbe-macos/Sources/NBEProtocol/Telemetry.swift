import Foundation

/// One entry of the operator-signal lane (SPEC §10.1.2; `alerts.ts`).
public struct Alert: Codable, Equatable, Sendable, Identifiable {
    public let id: String
    public let severity: String
    public let reason: String
    /// Unix ms when this episode raised.
    public let since: Double
    public let auditEvent: String?
}

/// `audioDevice` (SPEC §10.1, v0.4.8 row 15).
public struct AudioDevice: Decodable, Equatable, Sendable {
    public let state: String
    public let name: String?
    public let rateHz: Double?
    public let reason: String?
}

/// One soundboard voice playing now (SPEC v0.4.23 row 1, GUI PR 4).
public struct SoundboardVoice: Decodable, Equatable, Sendable {
    public let playbackId: Int
    public let assetId: String
    public let elapsedMs: Int
    public let durationMs: Int
}

/// One live input (a camera, or a guest over WHIP), as the engine reports
/// it (`liveInputs`, PR C): how fresh its picture is and whether it has a mic.
public struct LiveInput: Decodable, Equatable, Sendable {
    public let source: String
    public let framesIn: Int?
    /// Sound of its own that has come.
    public let micFramesIn: Int?
    public let skips: Int?
    public let ageMs: Double?
    public let mic: Bool?
    public let micUnderrunFrames: Int?

    /// Its picture is coming. The age is -1 until the first frame: that is no
    /// new picture, it is none (v0.4.46 row 79).
    public var isFresh: Bool { ageMs.map { (0..<1000).contains($0) } ?? false }

    /// Neither a picture nor a sound has come: nobody has been here.
    public var isEmpty: Bool { framesIn == 0 && (micFramesIn ?? 0) == 0 }
}

/// An item of the running order whose camera or guest is all of its picture
/// and is not there (v0.4.46 row 73): on air it is the slate.
public struct NotThere: Decodable, Equatable, Sendable {
    public let itemId: String
    public let sources: [String]
    public init(itemId: String, sources: [String]) {
        self.itemId = itemId
        self.sources = sources
    }
}

/// macOS's word on whether a web page may be heard in the show: it is, macOS
/// has not asked the operator yet, or the operator has said no.
public enum PageSoundWord: String, Decodable, Sendable {
    case heard, ask, refused
}

/// One open web page (`browsers`, v0.4.46 row 28): where it is and what it is
/// doing, as the engine reports it.
public struct BrowserLine: Decodable, Equatable, Sendable {
    public let browserId: String
    /// "opening" until its helper first answers, "open", "restarting".
    public let state: String?
    public let url: String?
    public let title: String?
    public let loading: Bool?
    public let canGoBack: Bool?
    public let canGoForward: Bool?
    /// A clip in the page fills the whole picture.
    public let filled: Bool?
    /// It is shown without its background (v0.4.46 row 88).
    public let seeThrough: Bool?
    /// The operator's window onto the page is showing.
    public let controlsShown: Bool?
    /// Why it did not open, in plain words.
    public let error: String?
    /// Whether viewers hear what the page plays while it is on the View
    /// (v0.4.46 row 45); nil from a helper that cannot say.
    public let sound: PageSoundWord?
    /// The page plays something now, in the show or not.
    public let playing: Bool?
    public let restarts: Int?

    /// It is a window or a screen of this Mac, not a page (v0.4.46 row 50).
    public var isScreen: Bool { url == WebAddress.screen }
}

/// One place the running stream goes to (`streamPlaces`, v0.4.46 row 42), as
/// its own connection has it. `show` is the show's own address, on this Mac.
public struct StreamPlaceLine: Decodable, Equatable, Sendable {
    public let id: String
    /// "live", "reconnecting" or "closed".
    public let state: String
    /// While it does not take the stream: "unreachable", "refused" or "lost".
    public let trouble: String?
    /// The pictures it had no room for.
    public let dropped: Int?
    public init(id: String, state: String, trouble: String? = nil, dropped: Int? = 0) {
        self.id = id
        self.state = state
        self.trouble = trouble
        self.dropped = dropped
    }
}

/// The §10.1 telemetry tick. Every field is optional: the shell shows what
/// arrives and says what did not, and a field added to the tick never breaks
/// it (unknown keys are ignored).
public struct Telemetry: Decodable, Equatable, Sendable {
    public var ts: Double?
    public var showState: String?
    public var masterClockFrame: Int?
    public var viewItem: String?
    public var previewItem: String?
    public var droppedFramesTotal: Int?
    public var renderGpuTimeMs: Double?
    public var decodeSessions: Int?
    public var streamState: String?
    public var streamBufferMs: Double?
    /// v0.4.46 row 15: a stopped delayed stream still sending its audience
    /// the end, ms until it closes; nil when none.
    public var streamDrainLeftMs: Double?
    public var streamTransportState: String?
    /// v0.4.46 row 42: empty for a stream on an address of its own, and with
    /// no stream.
    public var streamPlaces: [StreamPlaceLine]?
    /// The engine's take: `state` is "recording", "failed" (its record thread
    /// ended without a stop; `reason` says why) or "none".
    public var recordTake: RecordTake?
    public var recordState: String?
    /// FAILED's reason (2026-12-01), null otherwise; likewise `streamFailure`.
    public var recordFailure: String?
    public var streamFailure: String?
    public var engineRefusal: EngineRefusal?
    public var recordSpaceMib: Double?
    /// 2026-12-02: rough minutes of take left at the take's rate, before the
    /// engine's stop floor; nil with no fresh measurement or an older control plane.
    public var recordMinutesLeft: Int?
    public var masterClockDriftMs: Double?
    public var fallbackActive: Bool?
    /// v0.4.46 row 73: who holds the slate up: `held` (put up by hand, or for
    /// an item that cannot be shown), `late`, `draw`, `live:<source>`.
    public var fallbackBy: [String]?
    public var notThere: [NotThere]?
    public var qualityProfile: String?
    public var degradationRung: Int?
    public var watchdogTripsTotal: Int?
    public var watchdogClearsTotal: Int?
    public var readAheadMissesTotal: Int?
    /// SPEC §11.4, §10.1 (v0.4.15 row 1): the render node's own clock state,
    /// "RUNNING", "STOPPED" or "UNKNOWN" (no fresh engine report).
    public var masterClockState: String?
    /// SPEC §10.1 (v0.4.14 row 1): video assets that failed to decode at
    /// `show.load`, and the subset no rundown Item uses.
    public var decodeFailuresTotal: Int?
    public var unattributableDecodeFailuresTotal: Int?
    public var automationHold: Bool?
    public var audioUnderrunsTotal: Int?
    public var audioDriftMs: Double?
    /// Per-bus peak, dBFS; a bus with no signal may read null.
    public var busPeakDbfs: [String: Double?]?
    /// v0.4.46 row 38: true while the item on the View has the microphone off,
    /// as the show is written; nil otherwise.
    public var micClosed: Bool?
    public var audioDevice: AudioDevice?
    /// The soundboard voices playing now, oldest first (v0.4.23 row 1); nil
    /// from an older control plane.
    public var soundboardVoices: [SoundboardVoice]?
    /// The live inputs (cameras, guests), one line each.
    public var liveInputs: [LiveInput]?
    /// The open web pages, one line each (v0.4.46 row 28).
    public var browsers: [BrowserLine]?
    /// When REC and STREAM went live as the operator sees them, ms since the
    /// epoch; nil while not (SPEC v0.4.25 row 1).
    public var recordLiveSince: Double?
    public var streamLiveSince: Double?
    /// The engine's load (SPEC v0.4.26 row 1): CPU percent of one core over
    /// the tick window; each frame's work, slowest and mean, ms. -1 (or nil
    /// from an older control plane) is no measurement.
    public var engineCpuPercent: Double?
    /// The GPU the engine renders on (SPEC v0.4.27 row 1).
    public var gpu: GpuLine?
    public var frameWorkMsMax: Double?
    public var frameWorkMsMean: Double?
    /// Whether the control plane holds a fresh engine report.
    public var engineConnected: Bool?
    public var recordTapPath: String?
    public var alerts: [Alert]?
    /// What the engine itself has on air above the program (#102's
    /// `engineOverlayState`); nil with no fresh engine report.
    public var engineOverlayState: EngineOverlayState?
    /// The master compressor in force (v0.4.29; `bypassed`, v0.4.32) and its
    /// most gain reduction since the last tick, dB (-1: no fresh report).
    public var audioCompressor: CompressorLine?
    public var masterCompressorGrDb: Double?
    /// U7's program meter (v0.4.28), LUFS; -1 before a reading exists.
    public var programMomentaryLufs: Double?
    public var programShortTermLufs: Double?
    public var programIntegratedLufs: Double?
    /// The program's true peak since the last tick, dBTP.
    public var programTruePeakDbtp: Double?
    /// v0.4.35: the master spectrum, 30 third-octave bands (25 Hz–20 kHz), dB
    /// re a full-scale sine; nil while the analyzer is off (its default).
    public var masterSpectrumDb: [Double]?
    /// The master auto-level in force (v0.4.30; off by default, v0.4.31).
    public var audioAutoLevel: AutoLevelLine?
    /// Music under a voice (v0.4.46 row 55).
    public var audioUnderVoice: UnderVoiceLine?

    public init() {}
}

/// The master compressor's line (SPEC v0.4.29 row 1; v0.4.32's bypass).
public struct CompressorLine: Decodable, Equatable, Sendable {
    public var preset: String
    public var source: String
    /// The operator's one-click bypass; nil from an older engine (not bypassed).
    public var bypassed: Bool?
    /// The parameters as applied.
    public var thresholdDbfs: Double?
    public var ratio: Double?
    public var kneeDb: Double?
    public var attackMs: Double?
    public var releaseMs: Double?

    public init(preset: String, source: String, bypassed: Bool? = nil, thresholdDbfs: Double? = nil, ratio: Double? = nil,
                kneeDb: Double? = nil, attackMs: Double? = nil, releaseMs: Double? = nil) {
        self.preset = preset
        self.source = source
        self.bypassed = bypassed
        self.thresholdDbfs = thresholdDbfs
        self.ratio = ratio
        self.kneeDb = kneeDb
        self.attackMs = attackMs
        self.releaseMs = releaseMs
    }
}

/// The analyzer's bands (the engine's `analyzer::BAND_CENTRES_HZ`): ISO 266
/// third-octave centres, Hz.
public enum SpectrumBands {
    public static let centresHz: [Double] = [
        25, 31.5, 40, 50, 63, 80, 100, 125, 160, 200, 250, 315, 400, 500, 630, 800, 1000, 1250, 1600, 2000,
        2500, 3150, 4000, 5000, 6300, 8000, 10000, 12500, 16000, 20000,
    ]
    public static let floorDb = -120.0
}

/// How far down music goes while somebody speaks, 0 for never, and how far
/// down it is now, in dB (v0.4.46 row 55).
public struct UnderVoiceLine: Decodable, Equatable, Sendable {
    public let depthDb: Double
    public let nowDb: Double

    public init(depthDb: Double, nowDb: Double) {
        self.depthDb = depthDb
        self.nowDb = nowDb
    }
}

/// The master auto-level's line (SPEC v0.4.30 row 1).
public struct AutoLevelLine: Decodable, Equatable, Sendable {
    public var enabled: Bool
    public var source: String
    public var targetLufs: Double
    public var gainDb: Double
    /// v0.4.39: the target's destination profile (`streaming-14`,
    /// `streaming-16`, `broadcast-23`); nil for an override alone, before any
    /// show, or from an older engine.
    public var profile: String?
    /// v0.4.39: where the target came from: `override`, `profile`, `default`
    /// (chosen, not measured) or `none`; nil from an older engine.
    public var targetSource: String?

    public init(enabled: Bool, source: String, targetLufs: Double, gainDb: Double,
                profile: String? = nil, targetSource: String? = nil) {
        self.enabled = enabled
        self.source = source
        self.targetLufs = targetLufs
        self.gainDb = gainDb
        self.profile = profile
        self.targetSource = targetSource
    }
}

/// The engine's on-air line (#102): overlays, runtime graphics, the banner,
/// the ticker override, configured clocks, the Preview item.
public struct EngineOverlayState: Decodable, Equatable, Sendable {
    public var overlays: [String]?
    public var graphics: [String]?
    public var breaking: Bool?
    public var tickerOverrideItems: Int?
    public var previewItem: String?
}

/// The control plane's status snapshot (`system.status`'s `data`, and the
/// keys a `stateChange` carries; `state.ts`'s `statusSnapshot`).
public struct StatusSnapshot: Decodable, Equatable, Sendable {
    public struct Package: Decodable, Equatable, Sendable { public let path: String }
    /// A bus's mute and gain (SPEC v0.4.25 row 1).
    public struct Bus: Codable, Equatable, Sendable {
        public let muted: Bool
        public let gainDb: Double?
    }
    /// v0.4.46 row 9: the take the operator's hand holds on the T-bar: the
    /// item it brings in, and how far, 0 to 1.
    public struct HandTake: Codable, Equatable, Sendable {
        public let item: String
        public let position: Double
        public init(item: String, position: Double) {
            self.item = item
            self.position = position
        }
    }
    /// v0.4.46 row 11: who the mic is talking to, off the air: a guest, or
    /// every guest when `guestId` is nil.
    public struct Talkback: Codable, Equatable, Sendable {
        public let guestId: String?
        public init(guestId: String?) { self.guestId = guestId }
    }
    /// A guest's mute, and whether they are in the show: heard by the viewers
    /// and the other guests, or backstage (v0.4.46 row 92; nil from a control
    /// plane that does not say).
    public struct Guest: Codable, Equatable, Sendable {
        public let guestId: String
        public let displayName: String?
        public let muted: Bool
        public let letIn: Bool?
        /// v0.4.46 row 93: what stands on their page from the operator.
        public let message: String?
    }

    public var showState: String?
    public var package: Package?
    public var preflightPassed: Bool?
    public var masterClockState: String?
    public var stateVersion: Int?
    public var viewItem: String?
    /// SPEC §5.9.4: the master frame the View's item went on air at (the
    /// board's on-air clock).
    public var viewItemStartFrame: Int?
    public var previewItem: String?
    /// v0.4.46 row 9: the take in the hand on the T-bar; nil when none.
    public var tbar: HandTake?
    /// v0.4.46 row 11: the talk in progress; nil when no one is talking.
    public var talkback: Talkback?
    /// v0.4.46 row 14: how far behind the audience is, seconds (0: live, or
    /// no stream).
    public var streamDelaySeconds: Int?
    /// v0.4.46 row 83: whether the captions go out in the stream, and where
    /// they stand in it ("foot", "top").
    public struct Captions: Codable, Equatable, Sendable {
        public var on: Bool
        public var at: String
        /// v0.4.46 row 85: whether what the operator says is written down for
        /// them, and how it is with what writes it: "off", "missing" (it is
        /// not on this Mac), "starting", "on" or "stopped".
        public var hear: Bool?
        public var hears: String?
        public init(on: Bool, at: String, hear: Bool? = nil, hears: String? = nil) { (self.on, self.at, self.hear, self.hears) = (on, at, hear, hears) }
    }
    public var captions: Captions?
    /// The live sources each bus's item puts on air (`camera:<id>`, `guest:<id>`).
    public var viewSources: [String]?
    public var previewSources: [String]?
    public var audioBuses: [String: Bus]?
    /// v0.4.46 row 17: the library's own level in each item that sets one, dB.
    public var libraryLevels: [String: Double]?
    public var guests: [Guest]?
    public var visibleOverlays: [String]?
    public var fallbackActive: Bool?
    public var recordState: String?
    public var streamState: String?
    /// FAILED's reason (2026-12-01), null otherwise.
    public var recordFailure: String?
    public var streamFailure: String?
    public var engineRefusal: EngineRefusal?
    public var automationHold: Bool?
    public var qualityProfile: String?
    public var lastError: String?
    public var alerts: [Alert]?

    public init() {}

    /// Fold a `stateChange` into this snapshot: each changed key's value
    /// replaces the one held (keys this type does not read are ignored).
    public mutating func apply(_ change: StateChange) {
        guard let merged = try? JSONValue.object(currentObject().merging(change.state) { _, new in new })
            .decode(StatusSnapshot.self)
        else { return }
        self = merged
        self.stateVersion = change.stateVersion
    }

    private func currentObject() -> [String: JSONValue] {
        guard let data = try? JSONEncoder().encode(EncodableSnapshot(self)),
              let obj = try? JSONDecoder().decode([String: JSONValue].self, from: data)
        else { return [:] }
        return obj
    }
}

/// The snapshot written back out, for `apply`'s merge.
private struct EncodableSnapshot: Encodable {
    let s: StatusSnapshot
    init(_ s: StatusSnapshot) { self.s = s }
    enum K: String, CodingKey {
        case showState, package, preflightPassed, masterClockState, stateVersion, viewItem, viewItemStartFrame, previewItem, tbar, talkback,
             streamDelaySeconds, captions, viewSources, previewSources, audioBuses, libraryLevels, guests,
             visibleOverlays, fallbackActive, recordState, streamState, recordFailure, streamFailure, engineRefusal, automationHold, qualityProfile, lastError, alerts
    }
    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: K.self)
        try c.encodeIfPresent(s.showState, forKey: .showState)
        if let p = s.package { try c.encode(["path": p.path], forKey: .package) }
        try c.encodeIfPresent(s.preflightPassed, forKey: .preflightPassed)
        try c.encodeIfPresent(s.masterClockState, forKey: .masterClockState)
        try c.encodeIfPresent(s.stateVersion, forKey: .stateVersion)
        try c.encodeIfPresent(s.viewItem, forKey: .viewItem)
        try c.encodeIfPresent(s.viewItemStartFrame, forKey: .viewItemStartFrame)
        try c.encodeIfPresent(s.previewItem, forKey: .previewItem)
        try c.encodeIfPresent(s.tbar, forKey: .tbar)
        try c.encodeIfPresent(s.talkback, forKey: .talkback)
        try c.encodeIfPresent(s.streamDelaySeconds, forKey: .streamDelaySeconds)
        try c.encodeIfPresent(s.captions, forKey: .captions)
        try c.encodeIfPresent(s.viewSources, forKey: .viewSources)
        try c.encodeIfPresent(s.previewSources, forKey: .previewSources)
        try c.encodeIfPresent(s.audioBuses, forKey: .audioBuses)
        try c.encodeIfPresent(s.libraryLevels, forKey: .libraryLevels)
        try c.encodeIfPresent(s.guests, forKey: .guests)
        try c.encodeIfPresent(s.visibleOverlays, forKey: .visibleOverlays)
        try c.encodeIfPresent(s.fallbackActive, forKey: .fallbackActive)
        try c.encodeIfPresent(s.recordState, forKey: .recordState)
        try c.encodeIfPresent(s.streamState, forKey: .streamState)
        try c.encodeIfPresent(s.recordFailure, forKey: .recordFailure)
        try c.encodeIfPresent(s.streamFailure, forKey: .streamFailure)
        try c.encodeIfPresent(s.engineRefusal, forKey: .engineRefusal)
        try c.encodeIfPresent(s.automationHold, forKey: .automationHold)
        try c.encodeIfPresent(s.qualityProfile, forKey: .qualityProfile)
        try c.encodeIfPresent(s.lastError, forKey: .lastError)
        try c.encodeIfPresent(s.alerts, forKey: .alerts)
    }
}

/// Which alert list the shell shows (operator failure design, build step 4,
/// row A3): the tick's, which the control plane sends fresh on every tick.
/// The snapshot's list is refreshed only by a `stateChange`, so an alert
/// raised between commands reached the banner only with the next accepted
/// command. The snapshot's list is used only before the first tick.
public enum AlertFeed {
    public static func current(status: StatusSnapshot, telemetry: Telemetry) -> [Alert] {
        telemetry.alerts ?? status.alerts ?? []
    }
}

/// The engine's take, as the control plane forwards it.
/// The engine's last refused directive (2026-12-02): which, at which
/// stateVersion, its token and words, and when (ms). Absent from a control
/// plane that predates it; decoding leaves it nil.
public struct EngineRefusal: Codable, Equatable, Sendable {
    public var command: String
    public var stateVersion: Int
    public var code: String
    public var reason: String
    public var at: Double?
}

public struct RecordTake: Codable, Equatable, Sendable {
    /// A guest's own file beside the take (SPEC v0.4.46 row 94).
    public struct Guest: Codable, Equatable, Sendable {
        public var guestId: String
        /// Why it ended before the take; none while it is being written.
        public var ended: String?
    }

    public var state: String
    public var reason: String?
    public var guests: [Guest]?
}

/// The engine's GPU line (SPEC v0.4.27 row 1): the setting and what it got.
public struct GpuLine: Codable, Equatable, Sendable {
    public let setting: String
    public let source: String
    public let adapter: String
    /// discrete, integrated, virtual, cpu, other; none before the GPU is up.
    public let kind: String
}
