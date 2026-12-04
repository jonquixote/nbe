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
    public static func offText(port: UInt16?, status: PreviewThumbsClient.Status?) -> String {
        guard let port else {
            return "Preview picture: off (start the engine and the board with NBE_PREVIEW_THUMBS=<port>)"
        }
        switch status {
        case .waiting(let why): return "Preview picture: waiting — \(why)"
        case .connecting, nil: return "Preview picture: connecting to 127.0.0.1:\(port)…"
        case .receiving: return "Preview picture: receiving"
        }
    }
}
