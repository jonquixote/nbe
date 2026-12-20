import CoreGraphics
import Foundation
import NBEClient

/// What a board bus's picture pane shows (GUI PRs 2 and 6): a web reader
/// page (the program over WHEP), an image (the Preview's thumbnail), or why
/// there is none.
public enum BusPicture {
    case web(URL)
    case image(CGImage)
    case off(String)

    public init(_ program: ProgramMonitor) {
        switch program {
        case .playing(let url): self = .web(url)
        case .off(let why): self = .off(why)
        }
    }
}

public enum PreviewPicture {
    /// The thumbnail as an image: RGBA8, opaque (the engine's Preview target
    /// is RGBA8Unorm; its alpha is not shown).
    public static func image(_ frame: ThumbFrame) -> CGImage? {
        let h = frame.header
        guard frame.rgba.count == h.pixelBytes, let provider = CGDataProvider(data: frame.rgba as CFData) else { return nil }
        return CGImage(
            width: h.width, height: h.height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: h.width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
            provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    /// The pane's words when there is no picture.
    public static func offText(port: UInt16?, status: PreviewThumbsClient.Status?, bus: ThumbBus = .preview) -> String {
        guard let port else {
            return "\(bus.title) picture: off (start the engine and the board with \(bus.environmentKey)=<port>)"
        }
        switch status {
        case .waiting(let why): return "\(bus.title) picture: waiting — \(why)"
        case .connecting, nil: return "\(bus.title) picture: connecting to 127.0.0.1:\(port)…"
        case .receiving: return "\(bus.title) picture: receiving"
        }
    }
}

/// Where the board's View picture comes from (2026-12-19, the operator's
/// principle 3: "nothing waits for START SHOW / START STREAM to be
/// visible"). The engine's own View, read back on loopback
/// (`NBE_VIEW_THUMBS`), whenever its frames arrive: no stream needed, and
/// the least delay. Without them, the stream played back while it is live,
/// as before. Otherwise the reason, in the operator's words: the View
/// feed's own when the board was given one, else the stream's.
public enum ViewSource: Equatable, Sendable {
    case thumbnails
    case stream(URL)
    case off(String)

    /// `thumbsOff`: the View feed's words while it has no frame; nil when the
    /// board was given no View feed.
    public static func pick(thumbsReceiving: Bool, thumbsOff: String?, program: ProgramMonitor) -> ViewSource {
        if thumbsReceiving { return .thumbnails }
        if case .playing(let url) = program { return .stream(url) }
        if let thumbsOff { return .off(thumbsOff) }
        if case .off(let why) = program { return .off(why) }
        return .off("no View picture")
    }
}
