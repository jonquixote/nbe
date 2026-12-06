import Foundation
import NBEProtocol

/// Board v2 PR 5: each component's small, medium and large looks (the
/// operator's "like a CSS framework"). One scale for the type, and what each
/// size shows: small drops the explanations and trims to what matters now,
/// medium is the board as designed, large is the same at reading distance.
public enum BoardSize: String, CaseIterable, Codable, Sendable, Identifiable {
    case small, medium, large

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .small: "Small"
        case .medium: "Medium"
        case .large: "Large"
        }
    }

    /// The type scale: every point size in a component is multiplied by it.
    public var scale: Double {
        switch self {
        case .small: 0.85
        case .medium: 1.0
        case .large: 1.3
        }
    }

    /// A point size at this scale, rounded to a half point.
    public func pt(_ base: Double) -> Double { (base * scale * 2).rounded() / 2 }

    /// The status banner's height at this size.
    public var bannerHeight: Double {
        switch self {
        case .small: 84
        case .medium: BoardLayout.header
        case .large: 132
        }
    }

    /// Small leaves out what explains rather than tells: the load rows'
    /// "what it measures" lines, the source list and the meters.
    public var showsDetail: Bool { self != .small }

    /// The rundown rows a size shows: small, the rows around now (the one
    /// before the View's, the View's, the Preview's and the one after);
    /// medium and large, every row.
    public func rundown(_ items: [ShowStateView.Item], viewItem: String?, previewItem: String?) -> [ShowStateView.Item] {
        guard self == .small, !items.isEmpty else { return items }
        let anchors = [viewItem, previewItem].compactMap { id in items.firstIndex { $0.id == id } }
        guard let lo = anchors.min(), let hi = anchors.max() else { return Array(items.prefix(4)) }
        let from = max(0, lo - 1)
        let to = min(items.count - 1, max(hi + 1, from + 3))
        return Array(items[from...to])
    }
}
