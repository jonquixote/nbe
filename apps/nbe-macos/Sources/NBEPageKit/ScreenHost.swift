import AppKit
import NBEProtocol
import ScreenCaptureKit

/// What a helper holds for the show: a web page, or a window, an app or a
/// screen of this Mac.
@MainActor
public protocol ShowsPictures: AnyObject {
    func start()
    func order(_ order: PageOrder)
}

@available(macOS 14.4, *)
extension PageHost: ShowsPictures {}

/// A window, an app or a screen of this Mac (SPEC v0.4.46 row 50).
///
/// The operator chooses it in macOS's own list, and that choice is the leave
/// to show it: nothing else of this Mac can be captured, by this helper or by
/// a show, and nothing before a choice. A new helper has to ask again.
@available(macOS 14.4, *)
@MainActor
public final class ScreenHost: NSObject, ShowsPictures, SCContentSharingPickerObserver {
    private let frames: SharedFrames
    private let capture = PageCapture(width: PageHost.width, height: PageHost.height, of: .thisMac)
    private let pulse = Pulse()
    private let rate: Int
    private let say: @Sendable (PageSays) -> Void
    private(set) var report = PageReport()
    private var said: PageReport?
    private var watched = true
    private var alive: Timer?
    private var activity: NSObjectProtocol?
    /// The last choice being put on: the next one waits for it.
    private var changing: Task<Void, Never>?

    public init(rate: Int, frames: SharedFrames, say: @escaping @Sendable (PageSays) -> Void) {
        (self.frames, self.rate, self.say) = (frames, rate, say)
        super.init()
        report.url = WebAddress.screen
    }

    public func start() {
        let (say, frames, ear) = (say, frames, ChosenSound(send: say))
        capture.onPicture = { buffer, content in
            if let put = frames.put(buffer, content: content) { say(.frame(slot: put.slot, seq: put.seq)) }
        }
        capture.onSound = { ear.hears($0, rate: $1) }
        capture.onStop = { [weak self] why in self?.stopped(why) }
        capture.onAway = { [weak self] away in self?.away(away) }
        say(.ready(width: frames.width, height: frames.height, surfaces: frames.ids))
        tell()
        let alive = Timer(timeInterval: 0.5, repeats: true) { [weak self] _ in
            say(.alive)
            MainActor.assumeIsolated {
                self?.report.playing = ear.plays
                self?.tell()
            }
        }
        RunLoop.main.add(alive, forMode: .common)
        self.alive = alive
    }

    public func order(_ order: PageOrder) {
        switch order {
        case .choose: choose()
        case let .watched(on):
            guard on != watched else { return }
            watched = on
            let fps = fps
            Task { @MainActor in await capture.rate(fps) }
        // What a page alone has: its address, its clip, its window.
        default: break
        }
    }

    private var fps: Int { watched ? rate : PageHost.restingRate }

    // -- macOS's list ---------------------------------------------------------

    /// macOS's list opens on this Mac's screen, at what is shown now.
    private func choose() {
        let picker = SCContentSharingPicker.shared
        var c = SCContentSharingPickerConfiguration()
        c.allowedPickerModes = [.singleWindow, .singleApplication, .singleDisplay]
        picker.defaultConfiguration = c
        picker.maximumStreamCount = 1
        picker.remove(self)
        picker.add(self)
        picker.isActive = true
        if let stream = capture.stream { picker.present(for: stream) } else { picker.present() }
    }

    nonisolated public func contentSharingPicker(_ picker: SCContentSharingPicker, didUpdateWith filter: SCContentFilter, for stream: SCStream?) {
        let chosen = Chosen(filter: filter)
        Task { @MainActor in
            changing = Task { [before = changing] in
                await before?.value
                await show(chosen)
            }
        }
    }

    /// Nothing was chosen: what was shown before still is.
    nonisolated public func contentSharingPicker(_ picker: SCContentSharingPicker, didCancelFor stream: SCStream?) {}

    nonisolated public func contentSharingPickerStartDidFailWithError(_ error: Error) {
        let why = error.localizedDescription
        Task { @MainActor in
            note("macOS's list did not open: \(why)")
            report.error = "macOS did not open its list. Choose again."
            tell()
        }
    }

    func show(_ chosen: Chosen) async {
        do {
            try await capture.start(filter: chosen.filter, fps: fps, sound: chosen.heard)
        } catch {
            note("what was chosen is not captured: \(error.localizedDescription)")
            return gone("macOS did not let it be shown. Choose again.", seen: false)
        }
        pulse.run(true)
        if activity == nil {
            activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .latencyCritical, .idleDisplaySleepDisabled], reason: "a window of this Mac is in the show")
        }
        (report.title, report.error) = (chosen.name, nil)
        report.sound = chosen.heard ? PageEar.heard.rawValue : nil
        note("showing \(chosen.heard ? "a window or an app" : "a screen")")
        tell()
    }

    /// Stopped by hand, viewers do not go on seeing it; gone by itself, its
    /// last picture stays until the operator has something else.
    private func stopped(_ why: PageCapture.Stopped) {
        switch why {
        case .byHand: gone("You stopped showing it. Choose again.", seen: false)
        case let .byItself(words):
            note("the capture ended: \(words)")
            gone("It has closed. Choose again.", seen: true)
        }
    }

    /// Nothing is captured any more; what was is `seen` for longer, or not.
    private func gone(_ error: String, seen: Bool) {
        pulse.run(false)
        if let activity { ProcessInfo.processInfo.endActivity(activity) }
        activity = nil
        SCContentSharingPicker.shared.isActive = false
        (report.title, report.sound, report.playing, report.error) = ("", nil, false, error)
        if !seen {
            let (frames, say) = (frames, say)
            capture.after { if let put = frames.clear() { say(.frame(slot: put.slot, seq: put.seq)) } }
        }
        tell()
    }

    /// Its window is closed or put away, or back.
    private func away(_ gone: Bool) {
        report.error = gone ? "Its window is closed or put away." : nil
        tell()
    }

    private func tell() {
        guard report != said else { return }
        said = report
        say(.page(report))
    }
}

/// What the operator chose in macOS's list.
@available(macOS 14.4, *)
struct Chosen: @unchecked Sendable {
    let filter: SCContentFilter
    /// What the board calls it.
    let name: String
    /// Whether viewers hear it. A whole screen is silent: its sound is all
    /// this Mac plays, the show's own with it, which would come round again.
    let heard: Bool

    init(filter: SCContentFilter) {
        self.filter = filter
        heard = filter.style != .display
        name = Self.name(filter)
    }

    private static func name(_ filter: SCContentFilter) -> String {
        if #available(macOS 15.2, *) {
            if filter.style == .window, let w = filter.includedWindows.first {
                return title(app: w.owningApplication?.applicationName, window: w.title)
            }
            if filter.style == .application, let a = filter.includedApplications.first { return title(app: a.applicationName, window: nil) }
        }
        return switch filter.style {
        case .display: "The whole screen"
        case .application: "An app"
        default: "A window"
        }
    }

    /// An app and its window, each said once.
    static func title(app: String?, window: String?) -> String {
        let (a, w) = (app ?? "", window ?? "")
        if a.isEmpty { return w.isEmpty ? "A window" : w }
        return w.isEmpty || w == a ? a : "\(a): \(w)"
    }
}

/// What an app plays while it is shown, as macOS hands it over with its
/// pictures. The app goes on playing on this Mac.
final class ChosenSound: @unchecked Sendable {
    private let send: @Sendable (PageSays) -> Void
    private let lock = NSLock()
    private var gate = SoundGate()
    /// When it last played something, in seconds since this Mac started.
    private var last = -Double.infinity
    private static var now: Double { ProcessInfo.processInfo.systemUptime }

    init(send: @escaping @Sendable (PageSays) -> Void) { self.send = send }

    var plays: Bool { lock.withLock { Self.now - last < 1 } }

    func hears(_ samples: [Float], rate: Double) {
        let sent = lock.withLock {
            if samples.contains(where: { $0 != 0 }) { last = Self.now }
            return gate.lets(samples, rate: rate)
        }
        if sent { send(.sound(rate: rate, samples: samples)) }
    }
}
