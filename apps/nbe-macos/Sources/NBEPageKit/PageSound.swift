import CoreAudio
import Foundation
import os

/// macOS's word on whether this helper may hear what its own page plays (SPEC
/// v0.4.46 row 45). WebKit plays a page through a process of its own, and
/// macOS has the operator's leave asked for before one process hears another:
/// once, by the helper's name, "NBE Web Page".
enum PageEar: String {
    case heard, ask, refused

    private static let service = "kTCCServiceAudioCapture" as CFString
    private static let tcc = dlopen("/System/Library/PrivateFrameworks/TCC.framework/TCC", RTLD_NOW)

    /// The word as it stands, asking nobody; nil where it cannot be read.
    static var word: PageEar? {
        typealias Preflight = @convention(c) (CFString, CFDictionary?) -> Int
        guard let tcc, let f = dlsym(tcc, "TCCAccessPreflight") else { return nil }
        switch unsafeBitCast(f, to: Preflight.self)(service, nil) {
        case 0: return .heard
        case 1: return .refused
        default: return .ask
        }
    }

    /// macOS asks the operator, on this Mac's screen.
    static func request(_ answered: @escaping @Sendable () -> Void) {
        typealias Request = @convention(c) (CFString, CFDictionary?, @convention(block) (Bool) -> Void) -> Void
        guard let tcc, let f = dlsym(tcc, "TCCAccessRequest") else { return }
        unsafeBitCast(f, to: Request.self)(service, nil) { _ in answered() }
    }

    /// Where the operator changes their answer.
    static let settings = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture")!
}

/// What of a page's sound is sent: all of it while it plays, and nothing once
/// it has been silent for half a second.
struct SoundGate {
    private var silent = Int.max

    mutating func lets(_ samples: [Float], rate: Double) -> Bool {
        if samples.contains(where: { $0 != 0 }) {
            silent = 0
        } else if silent < Int.max {
            silent += samples.count / 2
        }
        return Double(silent) < rate / 2
    }
}

/// Hears what the page plays, and nothing else on this Mac: a tap on WebKit's
/// own processes for this page, read through a private device made of it.
@available(macOS 14.4, *)
final class PageSound: @unchecked Sendable {
    private let send: @Sendable (PageSays) -> Void
    /// Everything but the sound itself happens here.
    private let queue = DispatchQueue(label: "show.nbe.page.ear", qos: .userInitiated)
    private let sound = DispatchQueue(label: "show.nbe.page.sound", qos: .userInteractive)
    private var tapped: [AudioObjectID] = []
    private var about: CATapDescription?
    private var tap = AudioObjectID(kAudioObjectUnknown), box = AudioObjectID(kAudioObjectUnknown)
    private var reads: AudioDeviceIOProcID?
    private var rate = 0.0
    private var onAir = false
    /// Since when the page has played without a stop.
    private var playing: Double?
    /// When sound last came, in seconds since this Mac started.
    private let last = OSAllocatedUnfairLock(initialState: 0.0)
    private static var now: Double { ProcessInfo.processInfo.systemUptime }
    /// The page plays and nothing has come for this long: the device it plays
    /// through has gone, or is another.
    private static let lost = 2.0

    init(send: @escaping @Sendable (PageSays) -> Void) { self.send = send }

    /// Told when a process begins or ends playing on this Mac.
    func onPlayers(_ told: @escaping @Sendable () -> Void) {
        var at = Self.address(kAudioHardwarePropertyProcessObjectList)
        AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &at, queue) { _, _ in told() }
    }

    /// Whether any of these processes plays something now. This needs nobody's
    /// leave.
    static func plays(_ pids: [pid_t]) -> Bool {
        players(pids).contains { read($0, kAudioProcessPropertyIsRunningOutput, UInt32(0)) != 0 }
    }

    /// The page's processes, as they are now; none to stop hearing it.
    func hear(_ pids: [pid_t]) {
        queue.async { [self] in
            let players = Self.players(pids)
            let gone = players != tapped
            let other = tap != kAudioObjectUnknown && Self.read(tap, kAudioTapPropertyFormat, AudioStreamBasicDescription()).mSampleRate != rate
            playing = Self.plays(pids) ? playing ?? Self.now : nil
            let lost = playing.map { Self.now - max($0, last.withLock { $0 }) > Self.lost } ?? false
            guard gone || other || lost else { return }
            stop()
            if !players.isEmpty { start(players) }
        }
    }

    /// While the show plays the page, this Mac does not play it as well.
    func air(_ on: Bool) {
        queue.async { [self] in
            guard on != onAir else { return }
            onAir = on
            guard let about, tap != kAudioObjectUnknown else { return }
            about.muteBehavior = Self.manner(on)
            var at = Self.address(kAudioTapPropertyDescription)
            var d = about
            let set = withUnsafeMutablePointer(to: &d) {
                AudioObjectSetPropertyData(tap, &at, 0, nil, UInt32(MemoryLayout<CATapDescription>.size), $0)
            }
            if set != noErr { note("the page is still heard on this Mac beside the show (\(set))") }
        }
    }

    private static func manner(_ onAir: Bool) -> CATapMuteBehavior { onAir ? .mutedWhenTapped : .unmuted }

    private func start(_ players: [AudioObjectID]) {
        tapped = players
        last.withLock { $0 = Self.now }
        let d = CATapDescription(stereoMixdownOfProcesses: players)
        d.name = "NBE Web Page"
        d.isPrivate = true
        d.muteBehavior = Self.manner(onAir)
        about = d
        guard check(AudioHardwareCreateProcessTap(d, &tap), "a tap") else { return stop() }
        rate = Self.read(tap, kAudioTapPropertyFormat, AudioStreamBasicDescription()).mSampleRate
        let parts: [String: Any] = [
            kAudioAggregateDeviceNameKey: "NBE Web Page",
            kAudioAggregateDeviceUIDKey: UUID().uuidString,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceIsStackedKey: false,
            kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceTapListKey: [[kAudioSubTapUIDKey: d.uuid.uuidString, kAudioSubTapDriftCompensationKey: true]],
        ]
        guard check(AudioHardwareCreateAggregateDevice(parts as CFDictionary, &box), "a device") else { return stop() }
        var gate = SoundGate()
        let (send, last, rate) = (send, last, rate)
        let made = AudioDeviceCreateIOProcIDWithBlock(&reads, box, sound) { _, input, _, _, _ in
            last.withLock { $0 = Self.now }
            let samples = Self.both(input)
            if gate.lets(samples, rate: rate) { send(.sound(rate: rate, samples: samples)) }
        }
        guard check(made, "a reader"), check(AudioDeviceStart(box, reads), "a start") else { return stop() }
        note("hearing the page, at \(Int(rate)) Hz")
    }

    /// `tapped` stays: what did not work for these processes is tried again
    /// when they are others, or when `lost` says so.
    private func stop() {
        if let reads {
            AudioDeviceStop(box, reads)
            AudioDeviceDestroyIOProcID(box, reads)
        }
        if box != kAudioObjectUnknown { AudioHardwareDestroyAggregateDevice(box) }
        if tap != kAudioObjectUnknown { AudioHardwareDestroyProcessTap(tap) }
        (reads, about) = (nil, nil)
        (tap, box) = (AudioObjectID(kAudioObjectUnknown), AudioObjectID(kAudioObjectUnknown))
    }

    private func check(_ status: OSStatus, _ what: String) -> Bool {
        if status != noErr { note("the page is not heard: macOS did not give \(what) (\(status))") }
        return status == noErr
    }

    /// Left and right of what came, however the device lays them out.
    static func both(_ input: UnsafePointer<AudioBufferList>) -> [Float] {
        let sides = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: input)).compactMap { b -> (UnsafePointer<Float>, Int, Int)? in
            guard let p = b.mData, b.mNumberChannels > 0 else { return nil }
            let step = Int(b.mNumberChannels)
            return (UnsafePointer(p.assumingMemoryBound(to: Float.self)), step, Int(b.mDataByteSize) / 4 / step)
        }
        guard let left = sides.first else { return [] }
        let right = sides.count > 1 ? sides[1] : left
        let across = sides.count > 1 ? 0 : min(left.1 - 1, 1)
        return (0..<min(left.2, right.2)).flatMap { [left.0[$0 * left.1], right.0[$0 * right.1 + across]] }
    }

    // -- Core Audio's own words ----------------------------------------------

    private static func address(_ what: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress(mSelector: what, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
    }

    private static func read<T>(_ id: AudioObjectID, _ what: AudioObjectPropertySelector, _ none: T) -> T {
        var (at, value, size) = (address(what), none, UInt32(MemoryLayout<T>.size))
        let got = withUnsafeMutablePointer(to: &value) { AudioObjectGetPropertyData(id, &at, 0, nil, &size, $0) }
        return got == noErr ? value : none
    }

    /// The audio system's name for each process that has played something.
    private static func players(_ pids: [pid_t]) -> [AudioObjectID] {
        pids.compactMap { pid in
            var (at, pid, id) = (address(kAudioHardwarePropertyTranslatePIDToProcessObject), pid, AudioObjectID(kAudioObjectUnknown))
            var size = UInt32(MemoryLayout<AudioObjectID>.size)
            let got = AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &at, UInt32(MemoryLayout<pid_t>.size), &pid, &size, &id)
            return got == noErr && id != kAudioObjectUnknown ? id : nil
        }
    }
}
