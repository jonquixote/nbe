import AppKit
import Combine
import NBEProtocol
import NBEShell
import SwiftUI
import UniformTypeIdentifiers

/// The prompter (v0.4.46 row 89; sheet 3 A9): a small window that hangs under
/// the camera, with what the presenter reads. It is apart from the show: what
/// is on the air does not know it is there. When a scene goes on air the text
/// is at that scene's words; it goes on while the presenter talks, and waits
/// while they do not, so the hands have nothing to do with it.
@MainActor
final class Prompter: ObservableObject {
    /// The one there is, open or not.
    private(set) static var one: Prompter?
    /// Whether it is there, for the key that opens it.
    static let shown = CurrentValueSubject<Bool, Never>(false)

    static func toggle(_ model: ShellModel) {
        let it = one ?? Prompter(model)
        one = it
        it.isOpen ? it.close() : it.open()
    }

    let model: ShellModel
    let text = PrompterText()
    @Published private(set) var isOpen = false { didSet { if turns { Self.shown.send(isOpen) } } }
    @Published private(set) var file: String?
    /// What went wrong with the file, or what became of it.
    @Published private(set) var said: String?
    @Published private(set) var isEdited = false
    /// The words are going by.
    @Published private(set) var isGoing = false
    @Published var isHeld = false
    @Published var look: PrompterLook {
        didSet {
            guard look != oldValue else { return }
            if look.letters != oldValue.letters { text.letters = look.letters }
            store.set(try? JSONEncoder().encode(look), forKey: Self.lookKey)
        }
    }

    static let lookKey = "prompter.look"
    static let filesKey = "prompter.files"
    static let frameKey = "Prompter"
    static let size = CGSize(width: 640, height: 236)
    static let least = CGSize(width: 540, height: 150)

    private let store: UserDefaults
    private let home: URL
    /// It is driven by the screen; a test does it by hand.
    private let turns: Bool
    private var script: ScriptFile?
    private var panel: PrompterPanel?
    private var link: CADisplayLink?
    private var talking = TalkingNow()
    private var last: Double?
    private var looked = 0.0
    private var writing: Task<Void, Never>?
    /// The show and the scene it is at.
    private var package: String??
    private var item: String?

    init(_ model: ShellModel, store: UserDefaults = .standard, home: URL? = nil, turns: Bool = true) {
        self.model = model
        self.turns = turns
        self.store = store
        self.home = home ?? Starting.home
        look = store.data(forKey: Self.lookKey).flatMap { try? JSONDecoder().decode(PrompterLook.self, from: $0) } ?? PrompterLook()
        text.letters = look.letters
        text.typed = { [weak self] in self?.wasTyped() }
        text.leaves = { [weak self] in self?.edit(false) }
        text.wants = { [weak self] in self?.edit(true) }
    }

    // MARK: The window

    func open() {
        guard !isOpen else { return }
        let panel = panel ?? make()
        self.panel = panel
        isOpen = true
        follow()
        let place = panel.frame
        if !turns || NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            panel.orderFrontRegardless()
        } else {
            // Down from the top, as from under the camera.
            panel.setFrameOrigin(NSPoint(x: place.minX, y: place.minY + 40))
            panel.alphaValue = 0
            panel.orderFrontRegardless()
            NSAnimationContext.runAnimationGroup {
                $0.duration = 0.18
                panel.animator().setFrame(place, display: true)
                panel.animator().alphaValue = 1
            }
        }
        guard turns else { return }
        let link = text.displayLink(target: self, selector: #selector(turn))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 24, maximum: 60, preferred: 30)
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    func close() {
        guard isOpen else { return }
        edit(false)
        link?.invalidate()
        (link, last, isOpen, isGoing) = (nil, nil, false, false)
        panel?.orderOut(nil)
    }

    private func make() -> PrompterPanel {
        let panel = PrompterPanel(contentRect: place(Self.size), styleMask: [.borderless, .nonactivatingPanel, .resizable], backing: .buffered, defer: false)
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.isMovableByWindowBackground = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.minSize = Self.least
        // The window is as large as the hand made it, however long the script.
        let view = NSHostingView(rootView: PrompterView(prompter: self))
        view.sizingOptions = []
        panel.contentView = view
        panel.leaves = { [weak self] in self?.edit(false) }
        // Where the hand left it, unless that screen is gone.
        if turns {
            panel.setFrameAutosaveName(Self.frameKey)
            if !NSScreen.screens.contains(where: { $0.frame.intersects(panel.frame.insetBy(dx: 60, dy: 40)) }) { panel.setFrame(place(Self.size), display: false) }
        }
        return panel
    }

    /// In the middle under the built-in camera; without one, of the screen
    /// with the board on it.
    private func place(_ size: CGSize) -> CGRect {
        // Far off every screen, as every window of a test is.
        guard turns else { return CGRect(origin: CGPoint(x: -30_000, y: -30_000), size: size) }
        let builtIn = NSScreen.screens.first {
            ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID).map { CGDisplayIsBuiltin($0) != 0 } ?? false
        }
        guard let screen = builtIn ?? NSScreen.main else { return CGRect(origin: .zero, size: size) }
        return CGRect(x: screen.frame.midX - size.width / 2, y: screen.visibleFrame.maxY - size.height, width: size.width, height: size.height)
    }

    // MARK: As the show goes

    @objc private func turn(_ link: CADisplayLink) { tick(link.timestamp) }

    /// `now` in seconds of a clock that only goes on.
    func tick(_ now: Double) {
        let dt = min(0.1, max(0, now - (last ?? now)))
        last = now
        follow()
        if now - looked >= 1 {
            looked = now
            if !isEdited, let news = script?.news() { text.show(news) }
        }
        let level = model.sound.peaks["mic"]
        let talks = level.map { talking.hears($0, now: now) }
        // Nothing is heard of the microphone at all: it goes at its pace
        // while the show runs, for a text that stands still helps nobody.
        let voice = talks ?? (OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState) == "RUNNING")
        let goes = !isHeld && !isEdited && !text.isInHand && (voice || !look.withVoice)
        text.step(dt, speed: goes ? look.speed(words: text.script.count, height: text.height) : 0)
        let going = goes && text.script.count > 0 && !text.isAtEnd
        if going != isGoing { isGoing = going }
    }

    /// Another show has another script; another scene is another place in it.
    private func follow() {
        let now = model.status.package?.path
        if package != .some(now) {
            package = .some(now)
            item = nil
            load()
        }
        guard let view = model.monitors.view, view != item else { return }
        item = view
        guard !isEdited, let name = RunningOrder.name(view, show: model.show), let part = text.script.part(of: name, reading: text.reading) else { return }
        text.go(to: part.words)
    }

    // MARK: Its file

    private var files: [String: String] {
        get { store.dictionary(forKey: Self.filesKey) as? [String: String] ?? [:] }
        set { store.set(newValue, forKey: Self.filesKey) }
    }
    private var show: String { (package ?? nil) ?? "" }

    private func load() {
        edit(false)
        let own = ScriptFile.own(home: home, package: package ?? nil)
        let url = files[show].map { URL(fileURLWithPath: $0) } ?? own
        guard FileManager.default.fileExists(atPath: url.path) else { return take(nil) }
        read(url)
    }

    /// The show's script from now on.
    func read(_ url: URL) {
        do {
            take(try ScriptFile(url))
            files[show] = url.path
        } catch { said = error.localizedDescription }
    }

    private func take(_ file: ScriptFile?) {
        (script, self.file, said) = (file, file?.url.lastPathComponent, nil)
        text.show(file?.text ?? "", anew: true)
        item = nil
    }

    func choose() {
        let open = NSOpenPanel()
        open.allowedContentTypes = [.text]
        open.message = "A text file. A line with # and a scene's name begins that scene's words."
        open.begin { [weak self] answer in
            guard answer == .OK, let url = open.url else { return }
            self?.read(url)
        }
    }

    /// A new one, with every scene's name in it, to be typed into.
    func begin() {
        do {
            let file = try ScriptFile.make(ScriptFile.own(home: home, package: package ?? nil), Script.empty(for: model.show))
            files[show] = file.url.path
            take(file)
            if let first = text.script.parts.first { text.go(to: first.words) }
            edit(true)
        } catch { said = error.localizedDescription }
    }

    // MARK: Typing in it

    func edit(_ on: Bool) {
        guard on != isEdited, !on || script != nil else { return }
        isEdited = on
        panel?.types = on
        text.edits(on)
        if on {
            panel?.makeKeyAndOrderFront(nil)
            panel?.makeFirstResponder(text.words)
        } else {
            write()
            panel?.makeFirstResponder(nil)
            // The keys are the board's again.
            if panel?.isKeyWindow == true { NSApp.mainWindow?.makeKey() }
        }
    }

    private func wasTyped() {
        writing?.cancel()
        writing = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(400))
            guard !Task.isCancelled else { return }
            self?.write()
        }
    }

    private func write() {
        writing?.cancel()
        writing = nil
        guard let script else { return }
        do {
            if let beside = try script.write(text.script.text) {
                (file, files[show]) = (beside, script.url.path)
                said = "The file was changed elsewhere. Yours goes on as \(beside)"
            }
        } catch { said = "It is not saved: \(error.localizedDescription)" }
    }
}

/// It takes the keyboard only while something is typed in it: the board's
/// keys are the board's while the presenter reads.
final class PrompterPanel: NSPanel {
    var types = false
    var leaves: (() -> Void)?
    override var canBecomeKey: Bool { types }
    override var canBecomeMain: Bool { false }
    override func resignKey() {
        super.resignKey()
        if types { leaves?() }
    }
}

/// The words, and where they are.
final class PrompterText: NSScrollView, NSTextViewDelegate {
    final class Words: NSTextView {
        var leaves: (() -> Void)?
        var wants: (() -> Void)?
        override func cancelOperation(_ sender: Any?) { leaves?() }
        override func mouseDown(with event: NSEvent) {
            if !isEditable, event.clickCount == 2 { wants?() } else { super.mouseDown(with: event) }
        }
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    }

    let words = Words(usingTextLayoutManager: false)
    private(set) var script = Script("")
    private(set) var rolling = Rolling()
    /// The hand is moving the text.
    private(set) var isInHand = false
    var letters = 34 { didSet { if letters != oldValue { keepingPlace { style() } } } }
    var typed: (() -> Void)?
    var leaves: (() -> Void)? { didSet { words.leaves = leaves } }
    var wants: (() -> Void)? { didSet { words.wants = wants } }

    /// The line that is read is this far down: high, for the camera is above.
    static let reads = 0.24
    var line: Double { (frame.height * Self.reads).rounded() }

    init() {
        super.init(frame: CGRect(origin: .zero, size: Prompter.size))
        drawsBackground = false
        borderType = .noBorder
        hasVerticalScroller = false
        verticalScrollElasticity = .none
        automaticallyAdjustsContentInsets = false
        words.frame = CGRect(origin: .zero, size: frame.size)
        words.drawsBackground = false
        words.isRichText = false
        words.isEditable = false
        words.isSelectable = false
        words.allowsUndo = true
        words.isAutomaticQuoteSubstitutionEnabled = false
        words.isAutomaticDashSubstitutionEnabled = false
        words.insertionPointColor = .white
        words.textContainerInset = NSSize(width: 26, height: 0)
        words.isVerticallyResizable = true
        words.isHorizontallyResizable = false
        words.autoresizingMask = [.width]
        words.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude)
        words.textContainer?.widthTracksTextView = true
        words.delegate = self
        documentView = words
        for (name, hand) in [(NSScrollView.willStartLiveScrollNotification, true), (NSScrollView.didEndLiveScrollNotification, false)] {
            NotificationCenter.default.addObserver(forName: name, object: self, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.hand(hand) }
            }
        }
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    // MARK: What it says

    /// Another text. The same line stays under the eyes: what came or went
    /// above it moves it along.
    func show(_ text: String, anew: Bool = false) {
        let (was, at) = (script.text as NSString, reading)
        script = Script(text)
        words.string = text
        style()
        guard !anew else { return put(0) }
        let now = text as NSString
        let same = was.commonPrefix(with: text, options: .literal).utf16.count
        put(y(of: at <= same ? at : max(same, min(now.length, at + now.length - was.length))))
    }

    func edits(_ on: Bool) {
        (words.isEditable, words.isSelectable) = (on, on)
        if on { words.setSelectedRange(NSRange(location: min(reading, script.text.utf16.count), length: 0)) }
        put(Double(contentView.bounds.minY) + line)
    }

    func textDidChange(_ notification: Notification) {
        script = Script(words.string)
        style()
        typed?()
    }

    private func style() {
        guard let store = words.textStorage else { return }
        let lines = NSMutableParagraphStyle()
        lines.lineHeightMultiple = 1.08
        lines.paragraphSpacing = Double(letters) * 0.35
        let say: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: Double(letters), weight: .semibold), .foregroundColor: NSColor(white: 0.97, alpha: 1), .paragraphStyle: lines]
        store.beginEditing()
        store.setAttributes(say, range: NSRange(location: 0, length: store.length))
        for part in script.parts {
            store.addAttributes([.font: NSFont.systemFont(ofSize: max(13, Double(letters) * 0.42), weight: .semibold), .foregroundColor: NSColor(Color.ink(.onAir))],
                                range: NSRange(location: part.heading, length: min(part.words, store.length) - part.heading))
        }
        store.endEditing()
        words.typingAttributes = say
        if let box = words.textContainer { words.layoutManager?.ensureLayout(for: box) }
    }

    // MARK: Where it is

    /// Of all the words.
    var height: Double {
        guard let box = words.textContainer, let layout = words.layoutManager else { return 0 }
        return layout.usedRect(for: box).height
    }

    /// The top of the line a character is in.
    func y(of character: Int) -> Double {
        guard let layout = words.layoutManager, layout.numberOfGlyphs > 0 else { return 0 }
        if character >= script.text.utf16.count, layout.extraLineFragmentRect.height > 0 { return layout.extraLineFragmentRect.minY }
        let glyph = min(layout.glyphIndexForCharacter(at: min(character, script.text.utf16.count - 1)), layout.numberOfGlyphs - 1)
        return layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).minY
    }

    /// The first character of the line that is read.
    var reading: Int {
        guard let layout = words.layoutManager, let box = words.textContainer, layout.numberOfGlyphs > 0 else { return 0 }
        let glyph = layout.glyphIndex(for: CGPoint(x: 0, y: rolling.at + Double(letters) * 0.5), in: box)
        return layout.characterIndexForGlyph(at: glyph)
    }

    private var end: Double { y(of: script.text.utf16.count) }
    var isAtEnd: Bool { rolling.at >= end }

    func go(to character: Int) { rolling.go(to: y(of: character)) }

    func step(_ dt: Double, speed: Double) {
        guard !isInHand, !words.isEditable else { return }
        let was = rolling.at
        rolling.step(dt, speed: speed, end: end)
        if rolling.at != was { scroll() }
    }

    private func put(_ y: Double) {
        rolling.put(y)
        scroll()
    }

    private func scroll() {
        contentView.scroll(to: CGPoint(x: 0, y: rolling.at - line))
        reflectScrolledClipView(contentView)
    }

    private func hand(_ on: Bool) {
        isInHand = on
        if !on { rolling.put(Double(contentView.bounds.minY) + line) }
    }

    private func keepingPlace(_ change: () -> Void) {
        let at = reading
        change()
        put(y(of: at))
    }

    /// A window made wider breaks its lines elsewhere.
    override func setFrameSize(_ size: NSSize) {
        let at = reading
        super.setFrameSize(size)
        let lines = Double(letters) * 1.3
        contentInsets = NSEdgeInsets(top: line, left: 0, bottom: max(0, size.height - line - lines), right: 0)
        put(y(of: at))
    }
}

private struct PrompterWords: NSViewRepresentable {
    let text: PrompterText
    func makeNSView(context: Context) -> PrompterText { text }
    func updateNSView(_ v: PrompterText, context: Context) {}
}

struct PrompterView: View {
    @ObservedObject var prompter: Prompter

    var body: some View {
        VStack(spacing: 0) {
            if prompter.file == nil {
                VStack(spacing: 12) {
                    Text("One text file is the script. A line with # and a scene's name begins that scene's words, and the text is there when the scene goes on air.")
                        .font(.system(size: 13)).foregroundStyle(Color.faint).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: 0) {
                        key("NEW SCRIPT", "A new one, with the name of every scene of the show in it", acts: true) { prompter.begin() }
                        key("OPEN\u{2026}", "Take a text file from this Mac") { prompter.choose() }
                    }
                }
                .padding(.horizontal, 40).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                PrompterWords(text: prompter.text)
                    // It comes from under the camera and fades out at the foot.
                    .mask(LinearGradient(stops: [.init(color: .black.opacity(0.35), location: 0), .init(color: .black, location: PrompterText.reads * 0.9),
                                                 .init(color: .black, location: 0.8), .init(color: .black.opacity(0.15), location: 1)], startPoint: .top, endPoint: .bottom))
                    .overlay(alignment: .topLeading) {
                        GeometryReader { g in
                            Image(systemName: "arrowtriangle.right.fill").font(.system(size: 11))
                                .foregroundStyle(prompter.isGoing ? Color.ink(.onAir) : Color.faint)
                                .position(x: 14, y: g.size.height * PrompterText.reads + Double(prompter.look.letters) * 0.62)
                        }
                        .allowsHitTesting(false)
                    }
            }
            if let said = prompter.said {
                Text(said).font(.system(size: 12, weight: .medium)).foregroundStyle(Color.ink(.warning)).lineLimit(2).padding(.horizontal, 14).padding(.vertical, 4)
            }
            foot
        }
        .background(Color(white: 0.02).opacity(0.94), in: RoundedRectangle(cornerRadius: 14))
        .background(GlassTile(light: .dark))
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .modifier(FirstClick())
        .environment(\.colorScheme, .dark)
    }

    private var foot: some View {
        HStack(spacing: 0) {
            if prompter.file != nil {
                key("HOLD", prompter.isHeld ? "The text goes on" : "The text waits until this is pressed again", role: .armed, lit: prompter.isHeld) { prompter.isHeld.toggle() }
                key("WITH MY VOICE", prompter.look.withVoice ? "It goes on while you talk and waits while you do not. Press to have it go on by itself" : "Have it go on while you talk, and wait while you do not",
                    lit: prompter.look.withVoice) { prompter.look.withVoice.toggle() }
                pair("minus", "plus", "Slower", "Faster", { prompter.look = prompter.look.paced(-10) }, { prompter.look = prompter.look.paced(10) }) {
                    Text("\(prompter.look.pace)").font(.system(size: 12, weight: .semibold)).monospacedDigit().frame(width: 28)
                }
                .help("Words a minute")
                pair("textformat.size.smaller", "textformat.size.larger", "Smaller letters", "Larger letters",
                     { prompter.look = prompter.look.sized(-4) }, { prompter.look = prompter.look.sized(4) }) { EmptyView() }
            }
            Spacer(minLength: 8)
            if let file = prompter.file {
                Text(file).font(.system(size: 11)).foregroundStyle(Color.faint).lineLimit(1).truncationMode(.middle)
                key(prompter.isEdited ? "DONE" : "EDIT", prompter.isEdited ? "Back to reading. What you typed is saved already" : "Type in it. It is saved as you type", lit: prompter.isEdited) { prompter.edit(!prompter.isEdited) }
                key("OPEN\u{2026}", "Take another text file") { prompter.choose() }
            }
            Button { prompter.close() } label: { Image(systemName: "xmark").font(.system(size: 11, weight: .bold)).frame(width: 14, height: 24).contentShape(Rectangle()) }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).help("Close the prompter (⇧⌘P)")
        }
        .padding(.horizontal, 8).padding(.bottom, 6).frame(height: 40)
    }

    private func key(_ word: String, _ help: String, role: BoardRole = .onAir, lit: Bool = false, acts: Bool = false, _ go: @escaping () -> Void) -> some View {
        Button(action: go) { KeyWord(word) }.buttonStyle(BoardButtonStyle(role: lit ? role : .neutral, lit: lit, acts: acts)).help(help)
    }

    private func pair<Between: View>(_ less: String, _ more: String, _ lessHelp: String, _ moreHelp: String, _ down: @escaping () -> Void, _ up: @escaping () -> Void,
                                     @ViewBuilder between: () -> Between) -> some View {
        HStack(spacing: 0) {
            Button(action: down) { Image(systemName: less).font(.system(size: 11, weight: .semibold)).frame(width: 14, height: 24).contentShape(Rectangle()) }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).help(lessHelp).buttonRepeatBehavior(.enabled)
            between()
            Button(action: up) { Image(systemName: more).font(.system(size: 11, weight: .semibold)).frame(width: 14, height: 24).contentShape(Rectangle()) }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).help(moreHelp).buttonRepeatBehavior(.enabled)
        }
    }
}

/// Opens it and closes it: over the microphone, whatever else is open.
struct PrompterKey: View {
    let model: ShellModel
    @State private var isOpen = false

    var body: some View {
        Button { Prompter.toggle(model) } label: { Text("PROMPTER").font(.system(size: 9.5, weight: .semibold)).tracking(0.2).fixedSize() }
            .buttonStyle(BoardButtonStyle(role: isOpen ? .onAir : .neutral, lit: isOpen, room: 5))
            .onReceive(Prompter.shown) { isOpen = $0 }
            .help("What you read, in a small window under the camera (⇧⌘P)")
    }
}
