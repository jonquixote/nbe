import AppKit
import NBEProtocol
import WebKit

/// What the operator does in the control window.
@MainActor
public protocol PageDriver: AnyObject {
    func order(_ order: PageOrder)
    func pointer(_ event: NSEvent, at page: CGPoint)
    func wheel(_ event: NSEvent, at page: CGPoint)
    func key(_ event: NSEvent)
    func edit(_ action: Selector)
}

/// The page as the viewers see it, at any size, and the hand on it: a click,
/// a scroll or a key here happens on the page.
final class PagePicture: NSView {
    weak var driver: PageDriver?
    var pageSize = CGSize(width: 1920, height: 1080)
    private let picture = CALayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor
        picture.contentsGravity = .resize
        picture.minificationFilter = .trilinear
        layer?.addSublayer(picture)
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel("The web page, as the viewers see it")
    }

    required init?(coder: NSCoder) { nil }

    func show(_ surface: IOSurfaceRef) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        picture.contents = surface
        CATransaction.commit()
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        picture.frame = PagePoint.picture(in: bounds.size, page: pageSize) ?? bounds
        CATransaction.commit()
    }

    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    private func place(_ e: NSEvent) -> CGPoint? {
        PagePoint.onPage(convert(e.locationInWindow, from: nil), view: bounds.size, page: pageSize)
    }

    private func pointer(_ e: NSEvent) { if let p = place(e) { driver?.pointer(e, at: p) } }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        pointer(event)
    }
    override func mouseUp(with event: NSEvent) { pointer(event) }
    override func mouseDragged(with event: NSEvent) { pointer(event) }
    override func mouseMoved(with event: NSEvent) { pointer(event) }
    // A page's context menu would open where the page is parked, off the screen.
    override func rightMouseDown(with event: NSEvent) {}
    override func scrollWheel(with event: NSEvent) { if let p = place(event) { driver?.wheel(event, at: p) } }
    override func keyDown(with event: NSEvent) { driver?.key(event) }
    override func keyUp(with event: NSEvent) { driver?.key(event) }
    override func flagsChanged(with event: NSEvent) { driver?.key(event) }

    // The Edit menu's own actions, on the page.
    @objc func copy(_ sender: Any?) { driver?.edit(#selector(NSText.copy(_:))) }
    @objc func paste(_ sender: Any?) { driver?.edit(#selector(NSText.paste(_:))) }
    @objc func cut(_ sender: Any?) { driver?.edit(#selector(NSText.cut(_:))) }
    override func selectAll(_ sender: Any?) { driver?.edit(#selector(NSResponder.selectAll(_:))) }
}

/// The window the operator drives the page from: an address, the usual
/// browser keys, and the page itself. Closing it only puts it away; the page
/// stays as it is, on air or not.
@MainActor
final class ControlWindow: NSObject, NSWindowDelegate, NSTextFieldDelegate {
    let window: NSWindow
    let picture = PagePicture(frame: NSRect(x: 0, y: 0, width: 960, height: 540))
    private weak var driver: PageDriver?
    private let address = NSTextField()
    private let words = NSTextField(labelWithString: "")
    private var back: NSButton!
    private var forward: NSButton!
    private var reload: NSButton!
    private var fill: NSButton!
    private var filled = false
    /// The window went away or came back.
    var onShown: ((Bool) -> Void)?

    init(driver: PageDriver) {
        self.driver = driver
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 960, height: 604), styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        super.init()
        window.title = "Web page"
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .darkAqua)
        window.delegate = self
        window.collectionBehavior = [.fullScreenAuxiliary, .moveToActiveSpace]
        window.minSize = NSSize(width: 620, height: 380)
        window.setFrameAutosaveName("nbe.page.controls")
        picture.driver = driver
        back = key("chevron.left", "Back", #selector(goBack))
        forward = key("chevron.right", "Forward", #selector(goForward))
        reload = key("arrow.clockwise", "Reload", #selector(doReload))
        let smaller = key("textformat.size.smaller", "Smaller", #selector(goSmaller))
        let bigger = key("textformat.size.larger", "Bigger", #selector(goBigger))
        fill = NSButton(title: "Fill with the clip", target: self, action: #selector(doFill))
        fill.bezelStyle = .rounded
        fill.toolTip = "The page's biggest clip fills the whole picture"
        address.placeholderString = "An address, or words to search for"
        address.delegate = self
        address.target = self
        address.action = #selector(go)
        address.lineBreakMode = .byTruncatingTail
        address.cell?.isScrollable = true
        address.setAccessibilityLabel("Address")
        address.setContentHuggingPriority(.defaultLow, for: .horizontal)
        words.textColor = .systemOrange
        words.isHidden = true
        let bar = NSStackView(views: [back, forward, reload, address, smaller, bigger, fill])
        bar.orientation = .horizontal
        bar.spacing = 8
        bar.edgeInsets = NSEdgeInsets(top: 10, left: 12, bottom: 10, right: 12)
        let column = NSStackView(views: [bar, words, picture])
        column.orientation = .vertical
        column.spacing = 0
        column.setCustomSpacing(8, after: words)
        picture.translatesAutoresizingMaskIntoConstraints = false
        bar.translatesAutoresizingMaskIntoConstraints = false
        window.contentView = column
        NSLayoutConstraint.activate([
            bar.widthAnchor.constraint(equalTo: column.widthAnchor),
            picture.widthAnchor.constraint(equalTo: column.widthAnchor),
        ])
        picture.setContentHuggingPriority(.defaultLow, for: .vertical)
        picture.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
    }

    private func key(_ symbol: String, _ name: String, _ action: Selector) -> NSButton {
        let image = NSImage(systemSymbolName: symbol, accessibilityDescription: name) ?? NSImage()
        let b = NSButton(image: image, target: self, action: action)
        b.bezelStyle = .rounded
        b.toolTip = name
        b.setAccessibilityLabel(name)
        return b
    }

    func show(_ on: Bool) {
        if on {
            if !window.isVisible, window.frame.origin == .zero { window.center() }
            NSApp.activate(ignoringOtherApps: true)
            window.makeKeyAndOrderFront(nil)
            window.makeFirstResponder(picture)
        } else {
            window.orderOut(nil)
        }
        onShown?(on)
    }

    func tell(_ r: PageReport) {
        window.title = r.title.isEmpty ? "Web page" : r.title
        back.isEnabled = r.back
        forward.isEnabled = r.forward
        filled = r.filled
        fill.title = r.filled ? "Back to the page" : "Fill with the clip"
        reload.toolTip = r.loading ? "Loading; press to start again" : "Reload"
        words.stringValue = r.error ?? ""
        words.isHidden = r.error == nil
        // The address follows the page, never the operator's typing.
        if address.currentEditor() == nil { address.stringValue = r.url }
    }

    func editAddress() {
        window.makeFirstResponder(address)
        address.selectText(nil)
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        driver?.order(.controls(false))
        return false
    }

    @objc private func go() {
        guard let url = WebAddress.resolve(address.stringValue) else {
            words.stringValue = "That is not a web address."
            words.isHidden = false
            return
        }
        window.makeFirstResponder(picture)
        driver?.order(.open(url))
    }

    @objc private func goBack() { driver?.order(.back) }
    @objc private func goForward() { driver?.order(.forward) }
    @objc private func doReload() { driver?.order(.reload) }
    @objc private func doFill() { driver?.order(.fill(!filled)) }
    @objc private func goSmaller() { driver?.order(.smaller) }
    @objc private func goBigger() { driver?.order(.bigger) }
}
