import AppKit
import NBEPageKit

// nbe-page: the web page on air (SPEC v0.4.46 row 28), or a window or screen
// of this Mac (row 50). A child of the render node: orders come on standard
// input, news goes out on standard output, its pictures' surfaces go to the
// Mach service its second argument names, and it ends when its parent closes
// the pipe. Run by hand, it opens the addresses typed to it:
// {"do":"open","url":"https://example.com"}.

/// Lines out, one writer at a time. The parent gone is the end.
let outLock = NSLock()
@Sendable func say(_ s: PageSays) {
    let bytes = Array((s.line + "\n").utf8)
    outLock.lock()
    defer { outLock.unlock() }
    var sent = 0
    while sent < bytes.count {
        let n = bytes[sent...].withUnsafeBytes { write(STDOUT_FILENO, $0.baseAddress, $0.count) }
        if n <= 0 { if n < 0, errno == EINTR { continue }; exit(0) }
        sent += n
    }
}

/// macOS asks about a program in the name of the one that started it, and a
/// Terminal has no words for why a page should be heard. So the helper starts
/// over in its own place (the same process, the same pipes) as nobody's.
func standAlone() {
    let mark = "NBE_PAGE_ALONE"
    typealias Disclaim = @convention(c) (UnsafeMutablePointer<posix_spawnattr_t?>, Int32) -> Int32
    var attributes: posix_spawnattr_t?
    guard getenv(mark) == nil,
          let own = Bundle.main.executablePath,
          let f = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "responsibility_spawnattrs_setdisclaim"),
          posix_spawnattr_init(&attributes) == 0,
          posix_spawnattr_setflags(&attributes, Int16(POSIX_SPAWN_SETEXEC)) == 0,
          unsafeBitCast(f, to: Disclaim.self)(&attributes, 1) == 0 else { return }
    setenv(mark, "1", 1)
    // It comes back from this only when it did not work.
    let why = posix_spawn(nil, own, nil, &attributes, CommandLine.unsafeArgv, environ)
    note("the page's sound may not be allowed: \(String(cString: strerror(why)))")
}

standAlone()
signal(SIGPIPE, SIG_IGN)
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let rate = CommandLine.arguments.dropFirst().first.flatMap(Int.init).map { min(max($0, 1), 60) } ?? 30
/// Where the render node waits for the pictures, by its Mach service.
let place = CommandLine.arguments.dropFirst(2).first

@available(macOS 14.4, *)
@MainActor func menu(_ host: PageHost) -> NSMenu {
    // The keys a browser has. The control window is the only place they act.
    let bar = NSMenu()
    let page = NSMenu(title: "Page"), edit = NSMenu(title: "Edit")
    for (title, order, key) in [("Reload", PageOrder.reload, "r"), ("Back", .back, "["), ("Forward", .forward, "]"),
                                ("Bigger", .bigger, "+"), ("Smaller", .smaller, "-"), ("Put this window away", .controls(false), "w")] {
        let item = OrderItem(title: title, key: key) { host.order(order) }
        page.addItem(item)
    }
    page.addItem(OrderItem(title: "Type an address", key: "l") { host.editAddress() })
    for (title, action, key) in [("Cut", #selector(NSText.cut(_:)), "x"), ("Copy", #selector(NSText.copy(_:)), "c"),
                                 ("Paste", #selector(NSText.paste(_:)), "v"), ("Select All", #selector(NSResponder.selectAll(_:)), "a")] {
        edit.addItem(NSMenuItem(title: title, action: action, keyEquivalent: key))
    }
    for m in [page, edit] {
        let i = NSMenuItem()
        i.submenu = m
        bar.addItem(i)
    }
    return bar
}

final class OrderItem: NSMenuItem {
    private let run: @MainActor () -> Void
    init(title: String, key: String, run: @escaping @MainActor () -> Void) {
        self.run = run
        super.init(title: title, action: #selector(act), keyEquivalent: key)
        target = self
    }
    required init(coder: NSCoder) { fatalError("not from a nib") }
    @MainActor @objc private func act() { run() }
}

/// What the first address asks for, held for as long as the helper runs.
@MainActor var held: (any ShowsPictures)?

@available(macOS 14.4, *)
@MainActor func hold(_ make: (SharedFrames) -> any ShowsPictures) {
    guard let frames = SharedFrames.given(to: place) else {
        note("its pictures cannot be handed over")
        exit(1)
    }
    let host = make(frames)
    held = host
    host.start()
}

@available(macOS 14.4, *)
@MainActor func take(_ order: PageOrder) {
    switch (order, held) {
    case (.open, nil):
        hold { frames in
            let page = PageHost(rate: rate, frames: frames, say: say)
            app.mainMenu = menu(page)
            return page
        }
    case (.screen, nil): hold { ScreenHost(rate: rate, frames: $0, say: say) }
    // The other of the two is another helper's, which the render node starts
    // at once, with the address it wants.
    case (.open, is ScreenHost), (.screen, is PageHost): exit(0)
    default: break
    }
    held?.order(order)
}

if #available(macOS 14.4, *) {
    Thread.detachNewThread {
        while let line = readLine() {
            guard let order = PageOrder(line: line) else { continue }
            Task { @MainActor in take(order) }
        }
        exit(0)
    }
} else {
    note("a web page on air needs macOS 14.4 or later")
    exit(1)
}
app.run()
