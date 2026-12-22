import AppKit
import CoreMedia
import ScreenCaptureKit

/// The parked window's pictures. A process may capture its own windows
/// without the screen-recording permission (macOS 14.4 and later), so nothing
/// is asked of the operator.
@available(macOS 14.4, *)
final class PageCapture: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    private let width: Int
    private let height: Int
    private let queue = DispatchQueue(label: "nbe.page.capture", qos: .userInteractive)
    /// A complete picture, on the capture queue.
    var onPicture: ((CVPixelBuffer) -> Void)?
    /// The capture ended by itself, on the main queue.
    var onStop: ((String) -> Void)?
    private var stream: SCStream?

    init(width: Int, height: Int) {
        self.width = width
        self.height = height
    }

    private func configuration(fps: Int) -> SCStreamConfiguration {
        let c = SCStreamConfiguration()
        c.width = width
        c.height = height
        c.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(fps))
        c.pixelFormat = kCVPixelFormatType_32BGRA
        // The program is sRGB primaries; the default is the display's own.
        c.colorSpaceName = CGColorSpace.sRGB
        c.showsCursor = false
        c.queueDepth = 5
        c.ignoreShadowsSingleWindow = true
        return c
    }

    @MainActor
    func start(window: NSWindow, fps: Int) async throws {
        let id = CGWindowID(window.windowNumber)
        let content: SCShareableContent = try await withCheckedThrowingContinuation { k in
            SCShareableContent.getCurrentProcessShareableContent { c, e in
                if let c { k.resume(returning: c) } else { k.resume(throwing: e ?? CocoaError(.featureUnsupported)) }
            }
        }
        guard let mine = content.windows.first(where: { $0.windowID == id }) else {
            throw NSError(domain: "nbe.page", code: 1, userInfo: [NSLocalizedDescriptionKey: "the page's window was not found"])
        }
        let s = SCStream(filter: SCContentFilter(desktopIndependentWindow: mine), configuration: configuration(fps: fps), delegate: self)
        try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
        try await s.startCapture()
        stream = s
    }

    @MainActor
    func rate(_ fps: Int) async {
        try? await stream?.updateConfiguration(configuration(fps: fps))
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen,
              let about = (CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
              (about[.status] as? Int).flatMap(SCFrameStatus.init(rawValue:)) == .complete,
              let picture = sample.imageBuffer else { return }
        onPicture?(picture)
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        let why = error.localizedDescription
        DispatchQueue.main.async { [weak self] in
            self?.stream = nil
            self?.onStop?(why)
        }
    }
}
