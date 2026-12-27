import AppKit
import CoreMedia
import os
import ScreenCaptureKit

/// The pictures of a window. A process may capture its own windows without the
/// screen-recording permission (macOS 14.4 and later), and what the operator
/// chose in macOS's own list (v0.4.46 row 50): nothing else is asked of them.
@available(macOS 14.4, *)
final class PageCapture: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    /// What it is a capture of: the page's parked window, or something of this
    /// Mac's, with its pointer in it and whatever size it is.
    enum Subject { case page, thisMac }
    enum Stopped { case byHand, byItself(String) }

    private let width: Int
    private let height: Int
    private let of: Subject
    private let queue = DispatchQueue(label: "nbe.page.capture", qos: .userInteractive)
    private let ear = DispatchQueue(label: "nbe.page.capture.sound", qos: .userInteractive)
    /// A complete picture, and where in it what is captured is, on the capture
    /// queue.
    var onPicture: ((CVPixelBuffer, CGRect) -> Void)?
    /// Left and right in turn, and how many of each a second.
    var onSound: (([Float], Double) -> Void)?
    /// The capture ended by itself, on the main queue.
    var onStop: ((Stopped) -> Void)?
    /// What is captured is not on any screen, or is again; on the main queue.
    var onAway: ((Bool) -> Void)?
    private(set) var stream: SCStream?
    private var sound = false
    /// Whose pictures are passed on, and whether its sounds are. What a stream
    /// that has been let go still hands over goes nowhere.
    private struct Heeded {
        var stream: ObjectIdentifier?
        var sound = false
    }
    private let heeded = OSAllocatedUnfairLock(initialState: Heeded())

    init(width: Int, height: Int, of: Subject = .page) {
        self.width = width
        self.height = height
        self.of = of
    }

    private func configuration(fps: Int) -> SCStreamConfiguration {
        let c = SCStreamConfiguration()
        c.width = width
        c.height = height
        c.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(fps))
        c.pixelFormat = kCVPixelFormatType_32BGRA
        // The program is sRGB primaries; the default is the display's own.
        c.colorSpaceName = CGColorSpace.sRGB
        c.showsCursor = of == .thisMac
        c.queueDepth = 5
        c.ignoreShadowsSingleWindow = true
        if of == .thisMac {
            // A small window fills the picture too, as sharp as it is drawn.
            c.scalesToFit = true
            c.captureResolution = .best
            c.capturesAudio = sound
            c.excludesCurrentProcessAudio = true
        }
        return c
    }

    @MainActor
    func start(window: NSWindow, fps: Int) async throws {
        try await start(filter: Self.own(window), fps: fps, sound: false)
    }

    /// One of this process's own windows.
    @MainActor
    static func own(_ window: NSWindow) async throws -> SCContentFilter {
        let id = CGWindowID(window.windowNumber)
        let content: SCShareableContent = try await withCheckedThrowingContinuation { k in
            SCShareableContent.getCurrentProcessShareableContent { c, e in
                if let c { k.resume(returning: c) } else { k.resume(throwing: e ?? CocoaError(.featureUnsupported)) }
            }
        }
        guard let mine = content.windows.first(where: { $0.windowID == id }) else {
            throw NSError(domain: "nbe.page", code: 1, userInfo: [NSLocalizedDescriptionKey: "the page's window was not found"])
        }
        return SCContentFilter(desktopIndependentWindow: mine)
    }

    /// Captures `filter`, in place of what was captured; one call at a time.
    /// When that fails nothing is captured any more: what is half changed may
    /// be neither what the operator had nor what they chose.
    @MainActor
    func start(filter: SCContentFilter, fps: Int, sound: Bool) async throws {
        // While one thing gives way to another, a sound may be of either, and
        // of a whole screen it is everything this Mac plays.
        heeded.withLock { $0.sound = false }
        self.sound = sound
        if let stream {
            do {
                try await stream.updateContentFilter(filter)
                try await stream.updateConfiguration(configuration(fps: fps))
            } catch {
                await end()
                throw error
            }
        } else {
            let s = SCStream(filter: filter, configuration: configuration(fps: fps), delegate: self)
            try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
            if of == .thisMac { try s.addStreamOutput(self, type: .audio, sampleHandlerQueue: ear) }
            heeded.withLock { $0.stream = ObjectIdentifier(s) }
            do { try await s.startCapture() } catch {
                heeded.withLock { $0 = Heeded() }
                throw error
            }
            // It may have ended in the same moment.
            guard heeded.withLock({ $0.stream == ObjectIdentifier(s) }) else { throw CancellationError() }
            stream = s
        }
        heeded.withLock { $0.sound = sound }
    }

    /// Captures nothing any more.
    @MainActor
    func end() async {
        heeded.withLock { $0 = Heeded() }
        let s = stream
        stream = nil
        do { try await s?.stopCapture() } catch {
            // Ended already, or macOS does not stop it: without its outputs
            // and without anybody holding it, it is over.
            try? s?.removeStreamOutput(self, type: .screen)
            if of == .thisMac { try? s?.removeStreamOutput(self, type: .audio) }
        }
    }

    @MainActor
    func rate(_ fps: Int) async {
        try? await stream?.updateConfiguration(configuration(fps: fps))
    }

    /// Runs `work` once every picture that has come is dealt with.
    func after(_ work: @escaping @Sendable () -> Void) { queue.async(execute: work) }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        let from = heeded.withLock { $0.stream == ObjectIdentifier(stream) ? $0 : nil }
        switch type {
        case .screen where from != nil: picture(sample)
        case .audio where from?.sound == true: play(sample)
        default: break
        }
    }

    private func picture(_ sample: CMSampleBuffer) {
        guard let about = (CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
              (about[.status] as? Int).flatMap(SCFrameStatus.init(rawValue:)) == .complete,
              let picture = sample.imageBuffer else { return }
        let all = CGRect(x: 0, y: 0, width: CVPixelBufferGetWidth(picture), height: CVPixelBufferGetHeight(picture))
        onPicture?(picture, Self.place(about, in: all))
    }

    /// Where in the picture what is captured is, in its pixels: macOS says it
    /// in points of the screen it is on.
    static func place(_ about: [SCStreamFrameInfo: Any], in all: CGRect) -> CGRect {
        guard let r = about[.contentRect].flatMap({ CGRect(dictionaryRepresentation: $0 as! CFDictionary) }) else { return all }
        let k = about[.scaleFactor] as? CGFloat ?? 1
        let there = CGRect(x: r.minX * k, y: r.minY * k, width: r.width * k, height: r.height * k).integral.intersection(all)
        return there.isEmpty ? all : there
    }

    private func play(_ sample: CMSampleBuffer) {
        guard let rate = sample.formatDescription?.audioStreamBasicDescription?.mSampleRate else { return }
        try? sample.withAudioBufferList { list, _ in onSound?(PageSound.both(list.unsafePointer), rate) }
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        // One that was let go has nothing to say about the one there is.
        let ours = heeded.withLock {
            guard $0.stream == ObjectIdentifier(stream) else { return false }
            $0 = Heeded()
            return true
        }
        guard ours else { return }
        let e = error as NSError
        let hand = e.domain == SCStreamErrorDomain && e.code == SCStreamError.Code.userStopped.rawValue
        let why = Stopped.of(hand, error.localizedDescription)
        DispatchQueue.main.async { [weak self] in
            self?.stream = nil
            self?.onStop?(why)
        }
    }

    func streamDidBecomeActive(_ stream: SCStream) { DispatchQueue.main.async { [weak self] in self?.onAway?(false) } }
    func streamDidBecomeInactive(_ stream: SCStream) { DispatchQueue.main.async { [weak self] in self?.onAway?(true) } }
}

@available(macOS 14.4, *)
extension PageCapture.Stopped {
    static func of(_ hand: Bool, _ why: String) -> Self { hand ? .byHand : .byItself(why) }
    var words: String { if case let .byItself(why) = self { why } else { "stopped by hand" } }
}
