import AppKit
import NBEProtocol
import WebKit

/// The window the page lives in, parked off every screen. The capture reads
/// it there; the operator sees and drives it through `ControlWindow`.
final class ParkedWindow: NSWindow {
    // A page behaves as the window in front does: its fields take text, its
    // clips play, its caret blinks. The operator's typing arrives through the
    // control window, which is the one that is really in front.
    override var canBecomeKey: Bool { true }
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect { frameRect }

    init(size: NSSize) {
        super.init(contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
        isReleasedWhenClosed = false
        hasShadow = false
        ignoresMouseEvents = true
        // On every Space, so a full-screen board does not put the page away.
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        park()
    }

    /// Past the left edge of the leftmost screen.
    func park() {
        let left = NSScreen.screens.map(\.frame.minX).min() ?? 0
        setFrameOrigin(NSPoint(x: left - frame.width - 200, y: 0))
    }
}

/// A picture two points square that never stops changing, too faint to see.
///
/// The capture delivers on the screen's own refresh, and macOS stops
/// refreshing a screen on which nothing visible changes: with a still window
/// over everything, a page's clip stopped arriving (measured 2026-12-21).
/// While this changes, the page's pictures keep coming.
final class Pulse {
    private let panel: NSPanel

    init() {
        panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 2, height: 2), styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.level = .screenSaver
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.ignoresMouseEvents = true
        panel.isReleasedWhenClosed = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        let v = NSView(frame: NSRect(x: 0, y: 0, width: 2, height: 2))
        v.wantsLayer = true
        panel.contentView = v
        let l = CALayer()
        l.frame = v.bounds
        l.backgroundColor = NSColor.gray.cgColor
        l.opacity = 0.02
        v.layer?.addSublayer(l)
        let a = CABasicAnimation(keyPath: "opacity")
        a.fromValue = 0.02
        a.toValue = 0.06
        a.duration = 1
        a.autoreverses = true
        a.repeatCount = .infinity
        l.add(a, forKey: "pulse")
    }

    func run(_ on: Bool) {
        if on {
            if let s = NSScreen.screens.first { panel.setFrameOrigin(s.frame.origin) }
            panel.orderFrontRegardless()
        } else {
            panel.orderOut(nil)
        }
    }
}

/// Reaches the settings WebKit keeps for browsers. Each is asked for by name
/// and left alone where this macOS does not have it.
enum BrowserSettings {
    static func set(_ web: WKWebView, _ name: String, _ value: Bool) {
        let sel = NSSelectorFromString(name)
        guard web.responds(to: sel) else { return }
        typealias F = @convention(c) (AnyObject, Selector, Bool) -> Void
        unsafeBitCast(web.method(for: sel), to: F.self)(web, sel, value)
    }

    static func set(_ web: WKWebView, _ name: String, _ value: Double) {
        let sel = NSSelectorFromString(name)
        guard web.responds(to: sel) else { return }
        typealias F = @convention(c) (AnyObject, Selector, CGFloat) -> Void
        unsafeBitCast(web.method(for: sel), to: F.self)(web, sel, CGFloat(value))
    }
}
