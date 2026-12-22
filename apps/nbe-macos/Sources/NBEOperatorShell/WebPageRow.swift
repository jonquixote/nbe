import NBEProtocol
import NBEShell
import SwiftUI

/// A web page's keys, while one is open: its window, its clip over the whole
/// picture, and closing it.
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
            }
            RowButton(model: model, title: "Close the page", symbol: "xmark", command: .browserClose(browserId: line.browserId), role: .onAir,
                      tip: "Close the page; its scene is empty until another opens")
        }
        .fixedSize()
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
                // Under the page's own mark: what cannot be seen from here.
                Mark("speaker.slash", size: 11, strength: 0.6).frame(width: 20).padding(.trailing, 5)
                    .opacity(line == nil ? 0 : 1).help("Viewers see the page; they do not hear it yet")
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
                // Red when the viewers would see it change.
                .buttonStyle(BoardButtonStyle(role: row.role == .onAir ? .onAir : .next, lit: false))
                .disabled(text.isEmpty || !(command.map { model.may($0) } ?? true))
                .help(row.role == .onAir ? "Open this on the page that is on the air" : "Open this, off the air")
            }
            if refused {
                Text("That is not a web address").font(.system(size: 10, weight: .semibold)).foregroundStyle(Color.core(.amber)).lineLimit(1).padding(.leading, 29)
            }
        }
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
