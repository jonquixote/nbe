import Foundation
import NBEProtocol

/// The show's web pages on the board (v0.4.46 row 28): a news site, a
/// streamed clip, a page a guest asks to show. A page is an input like a
/// camera: opened and driven at the entrance (the IN column), put on air by
/// its scene.
public enum WebPages {
    static let prefix = "browser:"

    /// The page an IN row stands for.
    public static func id(of row: InputRow) -> String { String(row.id.dropFirst(prefix.count)) }

    public static func rows(status: StatusSnapshot, telemetry t: Telemetry, show: ShowStateView?, names: [String: String]) -> [InputRow] {
        let pages = show?.browsers ?? []
        return pages.enumerated().map { n, page in
            let source = prefix + page.browserId
            let (role, detail) = says(t.browsers?.first { $0.browserId == page.browserId }, source: source, status: status)
            let plain = pages.count == 1 ? "Web page" : "Web page \(n + 1)"
            return InputRow(id: source, kind: .page, name: names[source] ?? plain, detail: detail, role: role, level: nil,
                            muted: false, defaultName: plain)
        }
    }

    /// Where the page is (its colour, as any input's), and which page it is.
    /// What went wrong is said before anything else.
    private static func says(_ line: BrowserLine?, source: String, status: StatusSnapshot) -> (BoardRole, String) {
        guard let line else { return (.done, "nothing open") }
        let (role, place) = BoardSignals.sourceRole(source, fresh: true, muted: false, status: status)
        let live = role == .onAir
        if let error = line.error { return (live ? .onAir : .warning, error) }
        switch line.state {
        case "opening": return (live ? .onAir : .warning, "opening")
        case "restarting": return (live ? .onAir : .warning, live ? "on air, starting it again" : "starting it again")
        default: break
        }
        let called = [line.title, line.url.map(WebAddress.site)].compactMap { $0 }.first { !$0.isEmpty }
        let word = line.loading == true ? (live ? "on air, loading" : "loading") : role == .ready ? "ready" : place
        return (role, called.map { "\(word): \($0)" } ?? word)
    }

    // MARK: Its address

    /// What the address field reads: what the operator is typing, else where
    /// the page is, else where the show starts it.
    public static func address(typed: String?, line: BrowserLine?, start: String?) -> String {
        if let typed { return typed }
        if let url = line?.url, !url.isEmpty { return url }
        return start ?? ""
    }

    /// GO: the page opens what the field reads. Nil when that is no web
    /// address (`WebAddress`): empty, a file, an app's own.
    public static func go(_ browserId: String, _ text: String) -> ShellCommand? {
        guard let url = WebAddress.resolve(text) else { return nil }
        return .browserOpen(browserId: browserId, url: url.absoluteString)
    }

    // MARK: Its keys

    /// The page's own window, where it is scrolled, clicked and typed in.
    public static func window(_ line: BrowserLine) -> ShellCommand {
        .browserControl(browserId: line.browserId, action: line.controlsShown == true ? .hideControls : .showControls)
    }

    /// The page's clip over the whole picture, and back.
    public static func fill(_ line: BrowserLine) -> ShellCommand {
        .browserControl(browserId: line.browserId, action: line.filled == true ? .unfill : .fill)
    }
}
