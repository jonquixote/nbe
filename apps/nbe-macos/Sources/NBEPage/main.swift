import AppKit
import NBEPageKit

// nbe-page: the web page on air (SPEC v0.4.46 row 28). A child of the render
// node: orders come on standard input, pictures and news go out on standard
// output, and it ends when its parent closes the pipe. Run by hand, it opens
// the addresses typed to it: {"do":"open","url":"https://example.com"}.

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

signal(SIGPIPE, SIG_IGN)
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let rate = CommandLine.arguments.dropFirst().first.flatMap(Int.init).map { min(max($0, 1), 60) } ?? 30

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

/// The page, held for as long as the helper runs, and the orders read to it.
@available(macOS 14.4, *)
@MainActor func hold() {
    guard let host = PageHost(rate: rate, say: say) else {
        note("no shared surfaces on this Mac")
        exit(1)
    }
    app.mainMenu = menu(host)
    host.start()
    Thread.detachNewThread {
        while let line = readLine() {
            guard let order = PageOrder(line: line) else { continue }
            Task { @MainActor in host.order(order) }
        }
        exit(0)
    }
}

if #available(macOS 14.4, *) {
    MainActor.assumeIsolated { hold() }
} else {
    note("a web page on air needs macOS 14.4 or later")
    exit(1)
}
app.run()
