import Foundation

/// What the operator typed or pasted into an address field, as the address a
/// web page opens (SPEC v0.4.46 row 28).
///
/// - An http or https address is itself.
/// - `example.com/story` is `https://example.com/story`. A machine on this
///   network, named by its number or `localhost`, is `http://`: such machines
///   rarely have a certificate.
/// - Words are a web search, as in any browser's address field.
/// - Any other scheme (`file:`, `javascript:`, an app's own) is refused: a
///   page on air shows the web, never this Mac's files.
public enum WebAddress {
    /// The address of a window, an app or a screen of this Mac (v0.4.46 row
    /// 50). It is the same for all of them: which one, the operator says in
    /// macOS's own list. No typed address is this.
    public static let screen = "screen:"

    public static func resolve(_ typed: String) -> URL? {
        let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }
        let oneWord = !text.contains(where: \.isWhitespace)
        if oneWord, let url = web(text) { return url }
        if oneWord, let scheme = scheme(of: text), !looksLikeHostAndPort(text, scheme) { return nil }
        if oneWord, let secure = looksLikeHost(text), let url = web("\(secure ? "https" : "http")://\(text)") { return url }
        var search = URLComponents(string: "https://www.google.com/search")!
        search.queryItems = [URLQueryItem(name: "q", value: text)]
        return search.url
    }

    /// `text` as an http or https address with a host, or nil.
    public static func web(_ text: String) -> URL? {
        guard let url = URL(string: text), isWeb(url) else { return nil }
        return url
    }

    /// Whether an address is on the web: http or https, with a host.
    public static func isWeb(_ url: URL) -> Bool {
        guard let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" else { return false }
        return !(url.host ?? "").isEmpty
    }

    /// An address without what may be private in it (its user, path and
    /// query): what a log line or a small label says.
    public static func site(_ address: String) -> String {
        guard let host = URL(string: address)?.host, !host.isEmpty else { return "" }
        return host.hasPrefix("www.") ? String(host.dropFirst(4)) : host
    }

    private static func scheme(of text: String) -> String? {
        guard let colon = text.firstIndex(of: ":") else { return nil }
        let s = text[..<colon]
        guard let first = s.first, first.isLetter, first.isASCII,
              s.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || "+-.".contains($0)) }) else { return nil }
        return String(s)
    }

    /// `localhost:8080/x` and `example.com:443`: a host and its port, not a scheme.
    private static func looksLikeHostAndPort(_ text: String, _ scheme: String) -> Bool {
        let after = text.dropFirst(scheme.count + 1).prefix { $0 != "/" && $0 != "?" && $0 != "#" }
        return !after.isEmpty && after.allSatisfy(\.isNumber)
    }

    /// Whether `text` starts with a machine's name: true for a site's (its last
    /// label is letters), false for one on this network, nil for neither.
    private static func looksLikeHost(_ text: String) -> Bool? {
        let host = text.prefix { !"/?#:".contains($0) }
        if host.lowercased() == "localhost" { return false }
        let labels = host.split(separator: ".", omittingEmptySubsequences: false)
        guard labels.count >= 2, !labels.contains(where: \.isEmpty) else { return nil }
        if labels.count == 4, labels.allSatisfy({ UInt8($0) != nil }) { return false }
        let last = labels[labels.count - 1]
        return last.count >= 2 && last.allSatisfy(\.isLetter) ? true : nil
    }
}
