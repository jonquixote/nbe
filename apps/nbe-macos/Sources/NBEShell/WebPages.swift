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
            let line = t.browsers?.first { $0.browserId == page.browserId }
            let (role, detail) = says(line, source: source, status: status)
            let plain = pages.count == 1 ? "Web page" : "Web page \(n + 1)"
            return InputRow(id: source, kind: .page, name: names[source] ?? plain, detail: detail, role: role,
                            level: line == nil ? nil : t.busPeakDbfs?[source] ?? nil, muted: false, defaultName: plain)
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
        // A clip no viewer hears is known only here: in the room it plays.
        let silent = !live || line.playing != true ? nil : line.sound != .heard ? "on air, no sound" : muted(line, status) ? "on air, muted" : nil
        let word = line.loading == true ? (live ? "on air, loading" : "loading") : silent ?? (role == .ready ? "ready" : place)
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

    // MARK: Its sound

    /// Whether viewers hear the page, for the key beside its fader.
    public struct Sound: Equatable, Sendable {
        /// Its sound can be heard, and its level set.
        public let open: Bool
        /// Viewers hear it, whenever it plays on the View.
        public let heard: Bool
        public let playing: Bool
        public let says: String
        /// Its mute, as a browser's own tab has one; before macOS lets it be
        /// heard, macOS's question, or the place its answer is changed.
        public let press: ShellCommand?
    }

    public static func sound(_ line: BrowserLine, status: StatusSnapshot) -> Sound {
        let hear = ShellCommand.browserControl(browserId: line.browserId, action: .hear)
        let (open, off) = (line.sound == .heard, muted(line, status))
        let mute = ShellCommand.audioPageMute(browserId: line.browserId, muted: !off)
        let (says, press): (String, ShellCommand?) = switch line.sound {
        case .heard: (off ? "Muted: viewers do not hear this page. Press to let them" : "Viewers hear this page while it is on the View. Press to mute it", mute)
        case .ask: ("Viewers do not hear this page yet. Press to let them: macOS asks you once", hear)
        case .refused: ("macOS was told not to let viewers hear web pages. Press to change that in System Settings", hear)
        case nil: ("Viewers see the page; they do not hear it", nil)
        }
        return Sound(open: open, heard: open && !off, playing: line.playing == true, says: says, press: press)
    }

    private static func muted(_ line: BrowserLine, _ status: StatusSnapshot) -> Bool {
        status.audioBuses?[prefix + line.browserId]?.muted == true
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
