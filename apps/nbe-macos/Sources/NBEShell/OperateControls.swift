import Foundation
import NBEProtocol

// The operate mode's pure parts (`--operate`, the operator's goal of
// 2026-12-18): what its controls send and say, tested without a window.

/// A guest's way in (SPEC §9.6.1): the media server's WHIP endpoint for the
/// guest's path, which `guest.connect` names so the engine pulls that path;
/// and the invite (v0.4.46 row 19), the guest portal's page with the link in
/// its fragment, which the guest opens in a web browser: one click, no
/// password to type.
public enum GuestJoin {
    /// The media server's WebRTC port (`scripts/nbe`: `NBE_WEBRTC_PORT`, 8889).
    public static func port(_ env: [String: String] = ProcessInfo.processInfo.environment) -> Int {
        env["NBE_WEBRTC_PORT"].flatMap(Int.init) ?? 8889
    }

    /// What `guest.connect` carries: the engine reads the guest's path from it.
    public static func whipURL(guestId: String, port: Int) -> String {
        "http://127.0.0.1:\(port)/\(guestId)/whip"
    }

    /// Where the guest portal is reached. A browser grants the camera only to
    /// a secure page, and plain http is secure only on this Mac, so the
    /// default is the portal's own listener on loopback (`scripts/nbe`:
    /// `NBE_GUEST_PORT`, 8464); `NBE_GUEST_ORIGIN` names the https address a
    /// tunnel gives it, for a guest anywhere.
    public static func origin(_ env: [String: String] = ProcessInfo.processInfo.environment) -> String {
        if let o = env["NBE_GUEST_ORIGIN"]?.trimmingCharacters(in: .whitespaces), !o.isEmpty {
            return o.hasSuffix("/") ? String(o.dropLast()) : o
        }
        return "http://127.0.0.1:\(env["NBE_GUEST_PORT"].flatMap(Int.init) ?? 8464)"
    }

    /// The invite: the portal's page, the guest and the link in the
    /// fragment (which no server sees, and the page strips once read).
    public static func inviteURL(guestId: String, token: String, origin: String) -> String {
        "\(origin)/guest#g=\(guestId)&t=\(token)"
    }
}

/// The invite line's words (principle 1): how many joins it has left in it,
/// and whether it keeps this Mac's address from the guest.
public enum GuestInvite {
    public static func words(_ link: GuestLinkInfo) -> String {
        let posture = link.posture == "direct" ? "trusted, direct" : "address hidden"
        return "Invite: \(link.maxUses) joins, \(posture)"
    }
}

/// `guest.link`'s answer (SPEC §16.9): the link is `token`, given once.
public struct GuestLinkInfo: Decodable, Equatable, Sendable {
    public let guestId: String
    public let jti: String
    public let token: String
    public let expiresAt: String
    public let maxUses: Int
    /// v0.4.46 row 19: `direct` or `relay`; absent from an older control plane.
    public let posture: String?
}

/// A graphic template's inputs and the command each button sends.
public enum GraphicControl {
    /// The template's fields as declared; when none are, the class's own
    /// (SPEC §6.5): a name and a role, a headline and a subhead, or a text.
    public static func fields(_ t: ShowStateView.Template) -> [ShowStateView.Template.Field] {
        if let f = t.fields, !f.isEmpty { return f }
        let names: [(String, String)] = switch t.kind {
        case "lowerThirdName": [("name", "Name"), ("role", "Role")]
        case "lowerThirdHeadline", "breakingBanner": [("headline", "Headline"), ("subhead", "Subhead")]
        default: [("text", "Text")]
        }
        return names.map { ShowStateView.Template.Field(name: $0.0, label: $0.1) }
    }

    /// The operator's word for a template's class.
    public static func title(_ t: ShowStateView.Template) -> String {
        switch t.kind {
        case "lowerThirdName": "NAME"
        case "lowerThirdHeadline": "HEADLINE"
        case "breakingBanner": "BREAKING"
        default: t.id.uppercased()
        }
    }

    /// SHOW: a breaking banner is `breaking.show` (§6.5 class 3, its own
    /// state); any other template is `graphic.show` with the fields typed.
    /// Nil until the first field has text: a graphic with no words is not sent.
    public static func show(_ t: ShowStateView.Template, values: [String: String]) -> ShellCommand? {
        let fields = fields(t)
        let typed = values.mapValues { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.value.isEmpty }
        guard let first = fields.first, typed[first.name] != nil else { return nil }
        if t.kind == "breakingBanner" {
            return .breakingShow(headline: typed["headline"] ?? typed[first.name]!, subhead: typed["subhead"])
        }
        return .graphicShow(templateId: t.id, fields: typed.filter { k, _ in fields.contains { $0.name == k } })
    }

    public static func hide(_ t: ShowStateView.Template) -> ShellCommand {
        t.kind == "breakingBanner" ? .breakingHide : .graphicHide(templateId: t.id)
    }

    /// Whether the template is on air now.
    public static func onAir(_ t: ShowStateView.Template, show: ShowStateView?) -> Bool {
        if t.kind == "breakingBanner" { return show?.breakingVisible == true }
        return (show?.graphics ?? []).contains { $0.templateId == t.id }
    }
}

// MARK: - Quick recall: graphic pages

/// A graphic page: a template with its words filled in, kept to put up again
/// with one press (v0.4.46 row 13; sheet 3 B9: "quick recall: fast is what
/// we want, method unknown; coder to propose against the interaction
/// budget", AC-16 step 6, a lower third). The board's proposal is a plain
/// list, not numbered pages to remember: each page shows the words it puts
/// up. One press shows it; a press on the page on air takes it down.
public struct GraphicPage: Codable, Equatable, Sendable, Identifiable {
    public let templateId: String
    /// The typed fields, trimmed, empty ones dropped.
    public let values: [String: String]

    public init(templateId: String, values: [String: String]) {
        self.templateId = templateId
        self.values = values.mapValues { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.value.isEmpty }
    }

    public var id: String {
        templateId + "|" + values.keys.sorted().map { "\($0)=\(values[$0]!)" }.joined(separator: "|")
    }

    /// Its words in the template's field order: "Ana Ruiz — Reporter".
    public func title(_ t: ShowStateView.Template) -> String {
        GraphicControl.fields(t).compactMap { values[$0.name] }.joined(separator: " — ")
    }

    /// The page to keep from what is typed; nil when SHOW would send nothing.
    public static func keep(_ t: ShowStateView.Template, values: [String: String]) -> GraphicPage? {
        guard GraphicControl.show(t, values: values) != nil else { return nil }
        let names = Set(GraphicControl.fields(t).map(\.name))
        return GraphicPage(templateId: t.id, values: values.filter { names.contains($0.key) })
    }

    /// A press: the page down if it is the one on air, else the page up
    /// (over whatever the template had up). Nil when its template has left
    /// the show.
    public func press(show: ShowStateView?, shown: [String: String]) -> ShellCommand? {
        guard let t = show?.templates?.first(where: { $0.id == templateId }) else { return nil }
        if isOnAir(show: show, shown: shown) { return GraphicControl.hide(t) }
        return GraphicControl.show(t, values: values)
    }

    /// On air: its template is up and the last page this board put up on
    /// it is this one (the control plane reports the template, not the
    /// words, so a page put up from elsewhere is not claimed).
    public func isOnAir(show: ShowStateView?, shown: [String: String]) -> Bool {
        guard let t = show?.templates?.first(where: { $0.id == templateId }) else { return false }
        return GraphicControl.onAir(t, show: show) && shown[templateId] == id
    }
}

/// The pages kept for one show, in the order kept: a page kept again moves
/// nowhere and is not doubled.
public enum GraphicPages {
    public static func adding(_ page: GraphicPage, to pages: [GraphicPage]) -> [GraphicPage] {
        pages.contains { $0.id == page.id } ? pages : pages + [page]
    }

    public static func removing(_ id: String, from pages: [GraphicPage]) -> [GraphicPage] {
        pages.filter { $0.id != id }
    }

    /// Where a show's pages are kept: per show package, on this Mac.
    public static func key(packagePath: String?) -> String? {
        packagePath.map { "nbe.graphicPages." + $0 }
    }

    public static func load(packagePath: String?, from defaults: UserDefaults = .standard) -> [GraphicPage] {
        guard let key = key(packagePath: packagePath), let data = defaults.data(forKey: key) else { return [] }
        return (try? JSONDecoder().decode([GraphicPage].self, from: data)) ?? []
    }

    public static func save(_ pages: [GraphicPage], packagePath: String?, to defaults: UserDefaults = .standard) {
        guard let key = key(packagePath: packagePath), let data = try? JSONEncoder().encode(pages) else { return }
        defaults.set(data, forKey: key)
    }
}

/// The ticker's text box: one item per line, blank lines dropped.
public enum TickerItems {
    public static func of(_ text: String) -> [String] {
        text.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
    }
}

/// An overlay's name on its button: the id without its `ol_` prefix.
public enum OverlayLabel {
    public static func of(_ id: String) -> String {
        (id.hasPrefix("ol_") ? String(id.dropFirst(3)) : id).replacingOccurrences(of: "_", with: " ").uppercased()
    }
}
