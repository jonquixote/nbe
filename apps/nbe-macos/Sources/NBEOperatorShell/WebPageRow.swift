import NBEProtocol
import NBEShell
import SwiftUI

/// A web page's keys, while one is open: its window, its clip over the whole
/// picture, its background, and closing it.
struct WebPageKeys: View {
    @ObservedObject var model: ShellModel
    let line: BrowserLine

    var body: some View {
        // As a browser's window has them. What closes it stands apart
        // (principle 10).
        HStack(spacing: 6) {
            HStack(spacing: 0) {
                RowButton(model: model, title: "Its window", symbol: "macwindow", command: WebPages.window(line), lit: line.controlsShown == true,
                          tip: "Scroll, click and type in the page, in its own window")
                RowButton(model: model, title: "Fill the picture", symbol: "arrow.up.left.and.arrow.down.right", command: WebPages.fill(line), lit: line.filled == true,
                          tip: line.filled == true ? "Back to the whole page" : "The page's clip fills the picture")
                // An alert box, what a DJ plays, a chat: pages made to lie over the picture.
                RowButton(model: model, title: "See through it", symbol: "square.dashed", command: WebPages.seeThrough(line), lit: line.seeThrough == true,
                          tip: line.seeThrough == true ? "Give the page its background back" : "Take the page's background away: what is behind it in the scene shows. NBE keeps that for this address")
            }
            RowButton(model: model, title: "Close the page", symbol: "xmark", command: .browserClose(browserId: line.browserId), role: .live,
                      tip: "Close the page; its scene is empty until another opens")
        }
        .fixedSize()
    }
}

/// What a screen share shows (v0.4.46 row 50): macOS's own list of windows,
/// apps and screens, lit until something of it is chosen, and closing it.
struct ScreenShareKeys: View {
    @ObservedObject var model: ShellModel
    let row: InputRow
    let line: BrowserLine?

    var body: some View {
        let press = WebPages.choose(WebPages.id(of: row), open: line != nil)
        let empty = WebPages.empty(line)
        HStack(spacing: 6) {
            Button { Task { await model.runSequence(press) } } label: { KeyWord(empty ? "CHOOSE" : "CHANGE") }
                .buttonStyle(BoardButtonStyle(role: row.role == .onAir ? .onAir : .next, lit: empty && line != nil))
                .disabled(!press.allSatisfy { model.may($0) })
                .help("Choose a window, an app or the whole screen of this Mac, in macOS's own list")
            if let line {
                RowButton(model: model, title: "Stop sharing", symbol: "xmark", command: .browserClose(browserId: line.browserId), role: .live,
                          tip: "Stop showing it; its scene is empty until you choose again")
            }
        }
        .fixedSize()
    }
}

/// A web page's sound: its key, as a browser's own tab has one, and its
/// fader (v0.4.46 row 45). The key is lit while the page plays: green when
/// viewers can hear it, orange when they cannot.
struct WebPageSound: View {
    @ObservedObject var model: ShellModel
    let row: InputRow
    let line: BrowserLine

    var body: some View {
        let s = WebPages.sound(line, status: model.status)
        HStack(spacing: 9) {
            WebPageSoundKey(model: model, line: line)
            FaderView(model: model, bus: row.id, title: row.name).disabled(!s.open).opacity(s.open ? 1 : 0.4)
        }
    }
}

struct WebPageSoundKey: View {
    @ObservedObject var model: ShellModel
    let line: BrowserLine

    var body: some View {
        let s = WebPages.sound(line, status: model.status)
        if let press = s.press {
            RowButton(model: model, title: !s.open ? "Let viewers hear it" : s.heard ? "Mute the page" : "Unmute the page",
                      symbol: s.heard ? "speaker.wave.2" : "speaker.slash", command: press, role: s.heard ? .ready : .warning,
                      lit: s.playing || (s.open && !s.heard), tip: s.says)
        } else {
            Mark("speaker.slash", size: 11, strength: 0.6).frame(width: 20).help(s.says).accessibilityLabel(s.says)
        }
    }
}

/// A web page's address, as in any browser: type or paste an address, or
/// words to search for, and press Return or GO. A link dropped on it opens.
struct WebAddressLine: View {
    @ObservedObject var model: ShellModel
    let row: InputRow
    /// What the operator has typed and not opened; nil while the field
    /// follows the page.
    @State private var typed: String?
    @State private var refused = false
    @FocusState private var focused: Bool

    private var id: String { WebPages.id(of: row) }
    private var line: BrowserLine? { model.telemetry.browsers?.first { $0.browserId == id } }
    private var start: String? { model.show?.browsers?.first { $0.browserId == id }?.url }
    private var text: String { WebPages.address(typed: typed, line: line, start: start) }

    var body: some View {
        let command = WebPages.go(id, text)
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 4) {
                TextField("An address, or words to search for", text: Binding(get: { text }, set: { new in
                    guard new != text else { return }
                    typed = new
                    refused = false
                }))
                .font(.system(size: 12)).lineLimit(1).glassField()
                .focused($focused)
                .onSubmit { open(text) }
                .onExitCommand { typed = nil; refused = false; focused = false }
                Button { open(text) } label: {
                    KeyWord("GO")
                }
                // Gold under the hand when the viewers would see it change.
                .buttonStyle(BoardButtonStyle(role: row.role == .onAir ? .onAir : .next, lit: false))
                .disabled(text.isEmpty || !(command.map { model.may($0) } ?? true))
                .help(row.role == .onAir ? "Open this on the page that is on the air" : "Open this, off the air")
            }
            if refused {
                Text("That is not a web address").font(.system(size: 10, weight: .semibold)).foregroundStyle(Color.core(.orange)).lineLimit(1)
            }
        }
        .padding(.leading, 29)
        .dropDestination(for: URL.self) { urls, _ in
            guard let url = urls.first(where: WebAddress.isWeb) else { return false }
            open(url.absoluteString)
            return true
        }
    }

    private func open(_ text: String) {
        guard let command = WebPages.go(id, text) else {
            refused = true
            return
        }
        guard model.may(command) else { return }
        model.run(command)
        typed = nil
        refused = false
        focused = false
    }
}
