import AppKit
import NBEProtocol
import WebKit

/// A line for the render node's log, on standard error. Never an address: one
/// may hold a private link.
public func note(_ text: String) { FileHandle.standardError.write(Data("nbe-page: \(text)\n".utf8)) }

/// One page: its window, its pictures, and the hand on it.
@available(macOS 14.4, *)
@MainActor
public final class PageHost: NSObject, PageDriver, WKNavigationDelegate, WKUIDelegate {
    static let width = SharedFrames.frame.width, height = SharedFrames.frame.height
    /// The house rate the pictures are captured at while the page is watched,
    /// and the rate that keeps the last picture fresh when it is not.
    private let watchedRate: Int
    static let restingRate = 2

    let parked: ParkedWindow
    let web: WKWebView
    private let pulse = Pulse()
    private let frames: SharedFrames
    private let capture = PageCapture(width: PageHost.width, height: PageHost.height)
    private(set) var controls: ControlWindow!
    private(set) var report = PageReport()
    private var said: PageReport?
    private var zoom = PageZoom.start
    private var watched = true
    private var world = WKContentWorld.world(name: "nbe")
    private var observers: [NSKeyValueObservation] = []
    private var activity: NSObjectProtocol?
    private let siteKey: PageKey
    private var alive: Timer?
    private let sound: PageSound
    /// The page can be seen: it can be shown. Its document is not in yet, for
    /// some seconds more on a news site (apnews.com: seen after 1.3 s, in
    /// after 6 to 15), and its advertisements may never be.
    private var here = false
    /// WebKit's word for a page's first layout with something in it
    /// (`_WKRenderingProgressEventFirstVisuallyNonEmptyLayout`).
    private static let seen: UInt = 1 << 1
    /// The address has changed and the page behind it has not come yet: the
    /// title is still the last page's.
    private var turning = false
    /// A page has been here: until then there is nothing at all.
    private var begun = false
    /// The page on its way is to be without its background (v0.4.46 row 88).
    private var clearNext = false
    private let say: @Sendable (PageSays) -> Void

    public convenience init(rate: Int, frames: SharedFrames, say: @escaping @Sendable (PageSays) -> Void) {
        self.init(rate: rate, frames: frames, siteKey: PageKey(file: PageKey.file), say: say)
    }

    init(rate: Int, frames: SharedFrames, siteKey: PageKey, say: @escaping @Sendable (PageSays) -> Void) {
        self.frames = frames
        self.say = say
        sound = PageSound(send: say)
        self.siteKey = siteKey
        watchedRate = rate
        let size = NSSize(width: PageHost.width, height: PageHost.height)
        parked = ParkedWindow(size: size)
        let c = WKWebViewConfiguration()
        c.mediaTypesRequiringUserActionForPlayback = []
        // A page may open another only when the operator clicks for it.
        c.preferences.javaScriptCanOpenWindowsAutomatically = false
        c.preferences.isElementFullscreenEnabled = false
        // Sites serve Safari's pages to a browser that says it is Safari.
        c.applicationNameForUserAgent = "Version/18.6 Safari/605.1.15"
        web = WKWebView(frame: NSRect(origin: .zero, size: size), configuration: c)
        super.init()
        // One page pixel is one picture pixel, whatever screen this Mac has.
        BrowserSettings.set(web, "_setOverrideDeviceScaleFactor:", 1.0)
        // The page runs as if it were in front, though no one can see its window.
        BrowserSettings.set(web, "_setWindowOcclusionDetectionEnabled:", false)
        web.pageZoom = zoom
        siteKey.serve(web)
        web.navigationDelegate = self
        web.uiDelegate = self
        parked.contentView = web
        dress()
        teach()
        controls = ControlWindow(driver: self)
        controls.onShown = { [weak self] on in
            self?.report.controls = on
            self?.tell()
        }
        if web.responds(to: NSSelectorFromString("_setObservedRenderingProgressEvents:")) {
            web.setValue(NSNumber(value: Self.seen), forKey: "observedRenderingProgressEvents")
        }
        observers = [
            web.observe(\.title) { [weak self] _, _ in Task { @MainActor in self?.read() } },
            web.observe(\.url) { [weak self] _, _ in Task { @MainActor in self?.read() } },
            web.observe(\.isLoading) { [weak self] _, _ in Task { @MainActor in self?.read() } },
            web.observe(\.canGoBack) { [weak self] _, _ in Task { @MainActor in self?.read() } },
            web.observe(\.canGoForward) { [weak self] _, _ in Task { @MainActor in self?.read() } },
        ]
        NotificationCenter.default.addObserver(self, selector: #selector(screensChanged), name: NSApplication.didChangeScreenParametersNotification, object: nil)
    }

    public func start() {
        let say = say
        parked.orderFrontRegardless()
        parked.makeFirstResponder(web)
        pulse.run(true)
        // The page keeps its speed in the background, and the screen the
        // capture rides on does not sleep while a page is held.
        activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .latencyCritical, .idleDisplaySleepDisabled], reason: "a web page is ready for the show")
        web.loadHTMLString("<html><body></body></html>", baseURL: nil)
        say(.ready(width: frames.width, height: frames.height, surfaces: frames.ids))
        tell()
        // Said from the page's own thread, a menu or a drag open or not: a
        // helper whose page has stopped must not say it runs.
        let alive = Timer(timeInterval: 0.5, repeats: true) { [weak self] _ in
            say(.alive)
            MainActor.assumeIsolated { self?.listen() }
        }
        RunLoop.main.add(alive, forMode: .common)
        self.alive = alive
        sound.onPlayers { [weak self] in Task { @MainActor in self?.listen() } }
        listen()
        let picture = controls.picture, frames = frames
        capture.onPicture = { [weak controls] buffer, _ in
            if let put = frames.put(buffer) { say(.frame(slot: put.slot, seq: put.seq)) }
            guard let surface = CVPixelBufferGetIOSurface(buffer)?.takeUnretainedValue() else { return }
            DispatchQueue.main.async { if controls?.window.isVisible == true { picture.show(surface) } }
        }
        capture.onStop = { [weak self] why in
            note("the capture ended: \(why.words); starting it again")
            self?.startCapture(after: 1)
        }
        startCapture(after: 0)
    }

    private func startCapture(after seconds: Double) {
        Task { @MainActor in
            if seconds > 0 { try? await Task.sleep(for: .seconds(seconds)) }
            do {
                try await capture.start(window: parked, fps: watched ? watchedRate : Self.restingRate)
                note("capturing the page")
            } catch {
                note("the capture did not start: \(error.localizedDescription)")
                startCapture(after: 2)
            }
        }
    }

    /// The page's sound, as it is now. WebKit plays it in a process it starts
    /// when a page first has something to play, and starts again if it ends.
    private func listen() {
        let pids = ["_gpuProcessIdentifier", "_webProcessIdentifier"].compactMap { name -> pid_t? in
            guard web.responds(to: NSSelectorFromString(name)) else { return nil }
            return (web.value(forKey: name) as? NSNumber)?.int32Value
        }.filter { $0 > 0 }
        // The answer once given holds for as long as the helper runs.
        if report.sound != PageEar.heard.rawValue { report.sound = PageEar.word?.rawValue }
        report.playing = PageSound.plays(pids)
        sound.hear(report.sound == PageEar.heard.rawValue ? pids : [])
        tell()
    }

    /// The operator lets the viewers hear the page. macOS asks once; told no,
    /// it does not ask again, and the place to change that opens instead.
    private func letHear() {
        switch PageEar.word {
        case .ask: PageEar.request { Task { @MainActor [weak self] in self?.listen() } }
        case .refused: NSWorkspace.shared.open(PageEar.settings)
        case .heard, nil: listen()
        }
    }

    @objc private func screensChanged() {
        parked.park()
        pulse.run(true)
    }

    // -- orders --------------------------------------------------------------

    public func order(_ order: PageOrder) {
        switch order {
        case let .open(url, seeThrough):
            guard WebAddress.isWeb(url) else { return }
            clearNext = seeThrough
            teach()
            report.error = nil
            report.filled = false
            (here, turning) = (false, true)
            web.load(URLRequest(url: url))
        case .back: web.goBack()
        case .forward: web.goForward()
        case .reload:
            report.error = nil
            web.reload()
        case let .fill(on): fill(on)
        case let .seeThrough(on):
            clearNext = on
            teach()
            web.evaluateJavaScript(SeeThrough.script(on), in: nil, in: world)
            turnClear()
        case .bigger: resize(PageZoom.bigger(than: zoom))
        case .smaller: resize(PageZoom.smaller(than: zoom))
        case let .controls(on): controls.show(on)
        case let .watched(on):
            guard on != watched else { return }
            watched = on
            Task { @MainActor in await capture.rate(on ? watchedRate : Self.restingRate) }
        case let .air(on): sound.air(on)
        case .hear: letHear()
        // A page has nothing to choose, and a screen is another helper's.
        case .choose, .screen: break
        }
        tell()
    }

    /// What every page is told before anything of it is there.
    private func teach() {
        let scripts = web.configuration.userContentController
        scripts.removeAllUserScripts()
        scripts.addUserScript(WKUserScript(source: Fill.script, injectionTime: .atDocumentStart, forMainFrameOnly: false, in: world))
        guard clearNext else { return }
        scripts.addUserScript(WKUserScript(source: SeeThrough.script(true), injectionTime: .atDocumentStart, forMainFrameOnly: true, in: world))
    }

    /// The page that is here is without its background, or has it. What is
    /// made to lie over a picture is made at the picture's own size.
    private func turnClear() {
        if report.seeThrough != clearNext {
            report.seeThrough = clearNext
            resize(clearNext ? PageZoom.over : PageZoom.start)
        }
        dress()
    }

    /// What is under the page: a sheet of white with the window's black round
    /// it, as a browser has, or nothing at all.
    private func dress() {
        let paper = begun && !report.seeThrough
        BrowserSettings.set(web, "_setDrawsBackground:", paper)
        web.underPageBackgroundColor = paper ? .black : .clear
        parked.isOpaque = paper
        parked.backgroundColor = paper ? .black : .clear
    }

    private func resize(_ z: Double) {
        zoom = z
        web.pageZoom = z
    }

    private func fill(_ on: Bool) {
        web.callAsyncJavaScript(on ? "return window.__nbe ? window.__nbe.fill() : false" : "if (window.__nbe) window.__nbe.clear(); return false", in: nil, in: world) { [weak self] r in
            guard let self else { return }
            let filled = (try? r.get()) as? Bool ?? false
            report.filled = filled
            report.error = on && !filled ? "There is no clip on this page to fill with." : nil
            tell()
        }
    }

    // -- the hand on the page ------------------------------------------------

    public func pointer(_ e: NSEvent, at p: CGPoint) {
        guard let there = NSEvent.mouseEvent(with: e.type, location: p, modifierFlags: e.modifierFlags, timestamp: e.timestamp,
                                             windowNumber: parked.windowNumber, context: nil, eventNumber: e.eventNumber,
                                             clickCount: e.type == .mouseMoved ? 0 : e.clickCount, pressure: e.type == .mouseMoved ? 0 : e.pressure) else { return }
        switch e.type {
        case .leftMouseDown: web.mouseDown(with: there)
        case .leftMouseUp: web.mouseUp(with: there)
        case .leftMouseDragged: web.mouseDragged(with: there)
        default: web.mouseMoved(with: there)
        }
    }

    public func wheel(_ e: NSEvent, at p: CGPoint) {
        // The wheel's own event (its phases, its momentum) moved to the same
        // place on the page. With no window, its place is a screen place,
        // counted from the top of the first screen, and the page reads it as
        // a place in its window.
        guard let cg = e.cgEvent?.copy() else { return }
        cg.location = CGPoint(x: p.x, y: (NSScreen.screens.first?.frame.height ?? 0) - p.y)
        guard let there = NSEvent(cgEvent: cg) else { return }
        web.scrollWheel(with: there)
    }

    public func key(_ e: NSEvent) {
        guard let there = e.type == .flagsChanged
            ? NSEvent.keyEvent(with: .flagsChanged, location: .zero, modifierFlags: e.modifierFlags, timestamp: e.timestamp, windowNumber: parked.windowNumber, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: e.keyCode)
            : NSEvent.keyEvent(with: e.type, location: .zero, modifierFlags: e.modifierFlags, timestamp: e.timestamp, windowNumber: parked.windowNumber, context: nil, characters: e.characters ?? "", charactersIgnoringModifiers: e.charactersIgnoringModifiers ?? "", isARepeat: e.isARepeat, keyCode: e.keyCode) else { return }
        parked.sendEvent(there)
    }

    public func edit(_ action: Selector) { NSApp.sendAction(action, to: web, from: nil) }

    public func editAddress() { controls.editAddress() }

    // -- what the page says --------------------------------------------------

    private func read() {
        let url = web.url?.absoluteString ?? ""
        report.url = url == "about:blank" ? "" : url
        report.title = report.url.isEmpty || turning ? "" : (web.title ?? "")
        report.loading = web.isLoading && !here && !report.url.isEmpty
        report.back = web.canGoBack
        report.forward = web.canGoForward
        tell()
    }

    private func tell() {
        guard report != said else { return }
        said = report
        controls.tell(report)
        say(.page(report))
    }

    public func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        report.error = nil
        (here, turning) = (false, true)
        read()
    }

    public func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        turning = false
        report.filled = false
        if web.url?.absoluteString != "about:blank" {
            begun = true
            turnClear()
        }
        read()
    }

    @objc(_webView:renderingProgressDidChange:) func webView(_ webView: WKWebView, renderingProgressDidChange events: UInt) {
        guard events & Self.seen != 0 else { return }
        here = true
        read()
    }

    /// WebKit's word that the document is in: a page of a few words has no
    /// layout it calls something.
    @objc(_webView:navigationDidFinishDocumentLoad:) func webView(_ webView: WKWebView, didFinishDocumentLoad navigation: WKNavigation?) {
        here = true
        read()
    }

    public func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { read() }

    public func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failed(error) }

    public func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { failed(error) }

    private func failed(_ error: Error) {
        // The page that was there still is, unless this load gave way to the
        // next one.
        if (error as NSError).code != NSURLErrorCancelled { turning = false }
        if let words = PageTrouble.words(error as NSError) { report.error = words }
        read()
    }

    public func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        note("the page stopped; loading it again")
        webView.reload()
    }

    /// Only the web: a link to a file on this Mac, to an app, or to a script
    /// is not followed.
    public func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        guard let url = action.request.url else { return .cancel }
        if action.shouldPerformDownload { return .cancel }
        if WebAddress.isWeb(url) { return .allow }
        let scheme = url.scheme?.lowercased() ?? ""
        return ["about", "blob", "data"].contains(scheme) && (action.targetFrame?.isMainFrame != true || scheme == "about") ? .allow : .cancel
    }

    public func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse) async -> WKNavigationResponsePolicy {
        if response.canShowMIMEType { return .allow }
        if response.isForMainFrame {
            report.error = "That link is a file to download, not a page."
            tell()
        }
        return .cancel
    }

    /// A link that asks for a new window opens here: there is one page. A
    /// window a script opens by itself does not open.
    public func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if action.navigationType == .linkActivated, let url = action.request.url, WebAddress.isWeb(url) { webView.load(action.request) }
        return nil
    }

    /// WebKit's question for a site's key before macOS 15 (`PageKey`).
    @objc(_webCryptoMasterKeyForWebView:) func webCryptoMasterKey(for webView: WKWebView) -> NSData { siteKey.key as NSData }

    // A page never stops the show with a question, and never gets this Mac's
    // camera, microphone or files.
    public func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo) async {}
    public func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo) async -> Bool { false }
    public func webView(_ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?, initiatedByFrame frame: WKFrameInfo) async -> String? { nil }
    public func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters, initiatedByFrame frame: WKFrameInfo) async -> [URL]? { nil }
    public func webView(_ webView: WKWebView, decideMediaCapturePermissionsFor origin: WKSecurityOrigin, initiatedBy frame: WKFrameInfo, type: WKMediaCaptureType) async -> WKPermissionDecision { .deny }
}
