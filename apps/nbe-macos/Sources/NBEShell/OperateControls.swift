import Foundation
import NBEProtocol

// The operate mode's pure parts (`--operate`, the operator's goal of
// 2026-12-18): what its controls send and say, tested without a window.

/// A guest's way in (SPEC §9.6.1): the media server's WHIP endpoint for the
/// guest's path, which `guest.connect` names so the engine pulls that path;
/// and the media server's own publish page, which a guest opens in a web
/// browser and signs in to with the guest link as the password.
public enum GuestJoin {
    /// The media server's WebRTC port (`scripts/nbe`: `NBE_WEBRTC_PORT`, 8889).
    public static func port(_ env: [String: String] = ProcessInfo.processInfo.environment) -> Int {
        env["NBE_WEBRTC_PORT"].flatMap(Int.init) ?? 8889
    }

    /// What `guest.connect` carries: the engine reads the guest's path from it.
    public static func whipURL(guestId: String, port: Int) -> String {
        "http://127.0.0.1:\(port)/\(guestId)/whip"
    }

    /// The page the guest opens. A browser grants the camera only to a secure
    /// page, and plain http is secure only on this Mac (`127.0.0.1`), so the
    /// default is a guest on this machine; `NBE_GUEST_HOST` names another.
    public static func pageURL(guestId: String, port: Int, host: String? = nil) -> String {
        "http://\(host ?? "127.0.0.1"):\(port)/\(guestId)/publish"
    }
}

/// `guest.link`'s answer (SPEC §16.9): the link is `token`, given once.
public struct GuestLinkInfo: Decodable, Equatable, Sendable {
    public let guestId: String
    public let jti: String
    public let token: String
    public let expiresAt: String
    public let maxUses: Int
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
