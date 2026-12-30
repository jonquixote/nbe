import CoreGraphics
import Foundation
import NBEProtocol

/// The lines the render node and its page helper say to each other: one JSON
/// object a line, the node's on the helper's standard input, the helper's on
/// its standard output (SPEC v0.4.46 row 28). `crates/nbe-engine/src/page.rs`
/// is the other end.
public enum PageOrder: Equatable, Sendable {
    /// Open an http or https address: with the page's background, or without.
    case open(URL, seeThrough: Bool = false)
    /// Show what the operator chooses of this Mac's windows and screens
    /// (v0.4.46 row 50).
    case screen
    /// macOS's list of them opens.
    case choose
    case back, forward, reload
    /// The page's biggest clip fills the frame, or goes back in its place.
    case fill(Bool)
    /// The page's background is taken away, or put back (v0.4.46 row 88).
    case seeThrough(Bool)
    /// The page is drawn larger or smaller.
    case bigger, smaller
    /// The window the operator drives the page from is on their screen, or not.
    case controls(Bool)
    /// Whether the page is on the View or in the Preview: when it is on
    /// neither, its pictures come slowly.
    case watched(Bool)
    /// Whether the show plays the page's sound.
    case air(Bool)
    /// Let the viewers hear the page: macOS asks the operator.
    case hear

    /// One line from the render node. A line that is not an order, or an
    /// address that is not on the web, is nil.
    public init?(line: String) {
        guard let data = line.data(using: .utf8),
              let o = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let what = o["do"] as? String else { return nil }
        let on = o["on"] as? Bool ?? true
        switch what {
        case "open":
            guard let text = o["url"] as? String else { return nil }
            if text == WebAddress.screen { self = .screen; return }
            guard let url = WebAddress.web(text) else { return nil }
            self = .open(url, seeThrough: o["seeThrough"] as? Bool ?? false)
        case "back": self = .back
        case "forward": self = .forward
        case "reload": self = .reload
        case "fill": self = .fill(on)
        case "seeThrough": self = .seeThrough(on)
        case "bigger": self = .bigger
        case "smaller": self = .smaller
        case "controls": self = .controls(on)
        case "watched": self = .watched(on)
        case "air": self = .air(on)
        case "hear": self = .hear
        case "choose": self = .choose
        default: return nil
        }
    }
}

/// What the helper says of its page.
public struct PageReport: Equatable, Sendable, Codable {
    public var url = ""
    public var title = ""
    public var loading = false
    public var back = false
    public var forward = false
    public var filled = false
    /// It is shown without its background.
    public var seeThrough = false
    public var controls = false
    /// Whether the viewers can hear the page: `heard`, `ask` (macOS has not
    /// been asked) or `refused`; nil where this Mac does not say.
    public var sound: String?
    /// It plays something now, heard or not.
    public var playing = false
    /// Why the last address did not open, in plain words.
    public var error: String?

    public init() {}
}

/// A line for the render node.
public enum PageSays: Equatable, Sendable {
    /// The shared surfaces the pictures are written to, by id, in slot order.
    case ready(width: Int, height: Int, surfaces: [UInt32])
    /// Picture `seq` is complete in `slot`.
    case frame(slot: Int, seq: UInt64)
    case page(PageReport)
    /// Some of what the page plays: left and right in turn.
    case sound(rate: Double, samples: [Float])
    /// The page's thread runs, whether or not the page has changed.
    case alive

    public var line: String {
        switch self {
        case let .ready(w, h, ids):
            return "{\"on\":\"ready\",\"width\":\(w),\"height\":\(h),\"surfaces\":[\(ids.map(String.init).joined(separator: ","))]}"
        case let .frame(slot, seq):
            return "{\"on\":\"frame\",\"slot\":\(slot),\"seq\":\(seq)}"
        case let .page(report):
            let e = JSONEncoder()
            e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
            let body = (try? e.encode(report)).flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
            return "{\"on\":\"page\",\"page\":\(body)}"
        case let .sound(rate, samples):
            let bytes = samples.withUnsafeBytes { Data($0) }
            return "{\"on\":\"sound\",\"rate\":\(rate),\"pcm\":\"\(bytes.base64EncodedString())\"}"
        case .alive:
            return "{\"on\":\"alive\"}"
        }
    }
}

/// How large the page is drawn. A page laid out for a desk reads small on a
/// viewer's phone: it starts at one and a half times its size, which gives it
/// a 1280 by 720 window in a 1920 by 1080 picture.
public enum PageZoom {
    public static let steps: [Double] = [0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3]
    public static let start = 1.5
    /// One that is laid over the picture is made to the picture's own size.
    public static let over = 1.0

    public static func bigger(than z: Double) -> Double { steps.first { $0 > z + 0.001 } ?? steps[steps.count - 1] }
    public static func smaller(than z: Double) -> Double { steps.last { $0 < z - 0.001 } ?? steps[0] }
}

/// Which shared surface the next picture goes in: the one after the last,
/// skipping any a reader still holds.
public struct SurfaceTurn: Sendable {
    public let count: Int
    public private(set) var last: Int

    public init(count: Int) {
        self.count = count
        last = count - 1
    }

    /// The next free slot, or nil when every other slot is held: that picture
    /// is not handed over, and the next one is.
    public mutating func next(inUse: (Int) -> Bool) -> Int? {
        for step in 1..<max(count, 2) {
            let slot = (last + step) % count
            if !inUse(slot) {
                last = slot
                return slot
            }
        }
        return nil
    }
}

/// Where a point in the control window's picture is on the page.
public enum PagePoint {
    /// `p` in a view `view` points large (origin bottom left) that shows the
    /// whole page, fitted and centred; nil outside the picture.
    public static func onPage(_ p: CGPoint, view: CGSize, page: CGSize) -> CGPoint? {
        guard let r = picture(in: view, page: page), r.contains(p) else { return nil }
        return CGPoint(x: (p.x - r.minX) / r.width * page.width, y: (p.y - r.minY) / r.height * page.height)
    }

    /// The fitted picture's place in the view.
    public static func picture(in view: CGSize, page: CGSize) -> CGRect? {
        guard view.width > 0, view.height > 0, page.width > 0, page.height > 0 else { return nil }
        let k = min(view.width / page.width, view.height / page.height)
        let w = page.width * k, h = page.height * k
        return CGRect(x: (view.width - w) / 2, y: (view.height - h) / 2, width: w, height: h)
    }
}

/// Why an address did not open, in plain words.
public enum PageTrouble {
    public static func words(_ error: NSError) -> String? {
        // A load the operator replaced with another is not a failure.
        if error.domain == NSURLErrorDomain, error.code == NSURLErrorCancelled { return nil }
        if error.domain == "WebKitErrorDomain", error.code == 102 { return nil }
        guard error.domain == NSURLErrorDomain else { return "That page did not open." }
        switch error.code {
        case NSURLErrorNotConnectedToInternet: return "This Mac is not on the internet."
        case NSURLErrorCannotFindHost, NSURLErrorDNSLookupFailed: return "No site has that address."
        case NSURLErrorTimedOut: return "The site did not answer in time."
        case NSURLErrorCannotConnectToHost, NSURLErrorNetworkConnectionLost: return "The site did not answer."
        case NSURLErrorServerCertificateUntrusted, NSURLErrorServerCertificateHasBadDate,
             NSURLErrorServerCertificateHasUnknownRoot, NSURLErrorServerCertificateNotYetValid,
             NSURLErrorSecureConnectionFailed:
            return "The site's security certificate is not trusted, so it was not opened."
        case NSURLErrorAppTransportSecurityRequiresSecureConnection:
            return "That site is not secure (http), so it was not opened."
        default: return "That page did not open."
        }
    }
}
