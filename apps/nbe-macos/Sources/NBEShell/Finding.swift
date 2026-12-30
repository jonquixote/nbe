import Foundation
import NBEProtocol

// Something of the show by a few letters of its name (v0.4.46 row 82; sheet 3
// B9). It is for getting ready, and for a quiet moment: words, spelling and
// eyes at once are too much beside talking. So it fills the eight keys and the
// Preview, and nothing it finds can go on the air from it.

/// What is being looked for.
public struct Search: Equatable, Sendable {
    public var typed: String
    /// The key it is for, where it was opened from that key.
    public var slot: Int?
    /// The one that Return takes, counted from the nearest.
    public var chosen = 0
    /// What the last one did, while the next is typed.
    public var told: String?
    /// Counted up when it is asked for again: its field has the keyboard back.
    public var asked = 0

    public init(typed: String = "", slot: Int? = nil) { (self.typed, self.slot) = (typed, slot) }

    /// The next one, after one went on a key.
    public func after(_ told: String) -> Search {
        var next = self
        (next.typed, next.chosen, next.told) = ("", 0, told)
        return next
    }

    /// Down the list and round again.
    public mutating func step(_ by: Int, of count: Int) {
        if count > 0 { chosen = (min(chosen, count - 1) + by + count) % count }
    }
}

/// One of the show's things, as it is found.
public struct Found: Equatable, Identifiable, Sendable {
    /// Where Return, or a click, puts it.
    public enum To: Equatable, Sendable {
        case preview
        case slot(Int)
        /// And why.
        case nowhere(String)
    }

    public let holds: Kept
    public let name: String
    /// "Scene 3", "Video, 0:12": what tells two of one name apart.
    public let what: String
    /// The number on it: a scene's tile's, a routine's.
    public let number: Int?
    public let to: To

    public var id: String { "\(holds)" }

    public static let full = "Every key is taken: carry it onto the one to change"
    public static let previewOff = "The Preview is off"

    /// Everything that can go on a key, the scenes that come next first.
    /// `slots` is what the keys have now; `slot` the one it is looked for.
    public static func all(show: ShowStateView?, pages: [GraphicPage], slots: [Kept?], slot: Int?, viewItem: String?, previewItem: String?,
                           previewOn: Bool, rate: Int) -> [Found] {
        guard let show else { return [] }
        let empty = slots.firstIndex { $0 == nil }
        /// On the key it is for; else on the first that is empty.
        func key(_ kept: Kept) -> To {
            if let slot { return .slot(slot) }
            if let at = slots.firstIndex(of: kept) { return .nowhere("It is on the \(RecallSlot.keys[at]) key") }
            return empty.map(To.slot) ?? .nowhere(full)
        }
        /// What covers the whole picture waits in the Preview.
        func whole(_ kept: Kept, _ not: String?) -> To {
            slot != nil || !previewOn ? key(kept) : not.map(To.nowhere) ?? .preview
        }
        let items = show.rundown?.items ?? [], after = (items.firstIndex { $0.id == viewItem } ?? -1) + 1
        let scenes = (Array(items.enumerated().dropFirst(after)) + items.enumerated().prefix(after)).map { i, item in
            let not = item.id == viewItem ? "It is on the air" : item.id == previewItem ? "It is in the Preview" : RunningOrder.cannot(item).map(why)
            return Found(holds: .scene(item.id), name: RunningOrder.name(item.id, show: show) ?? item.id, what: "Scene \(i + 1)", number: i + 1, to: whole(.scene(item.id), not))
        }
        let media = MediaLibrary.tiles(show, rate: rate).map { t in
            let kind = switch t.kind { case .video: "Video"; case .chart: "Chart"; default: "Picture" }
            let not = t.isWell ? nil : why(t.state == "missing" ? "missing" : t.state == "loading" ? "getting ready" : "cannot be shown")
            return Found(holds: .media(t.id), name: t.name, what: t.length.map { "\(kind), \($0)" } ?? kind, number: nil, to: whole(.media(t.id), not))
        }
        let graphics = pages.compactMap { p in
            show.templates?.first { $0.id == p.templateId }.map { t in
                Found(holds: .graphic(p), name: p.title(t), what: "Graphic, \(GraphicControl.title(t).lowercased())", number: nil, to: key(.graphic(p)))
            }
        }
        let sounds = (show.sounds ?? []).map { Found(holds: .sound($0), name: SoundName.of($0), what: "Sound", number: nil, to: key(.sound($0))) }
        let routines = (show.routines?.list ?? []).map { Found(holds: .routine($0.id), name: $0.name, what: "Routine \($0.id)", number: Int($0.id), to: key(.routine($0.id))) }
        let overlays = (show.overlays ?? []).map { Found(holds: .overlay($0), name: OverlayLabel.of($0), what: "Overlay", number: nil, to: key(.overlay($0))) }
        return scenes + media + graphics + sounds + routines + overlays
    }

    /// `RunningOrder.cannot`'s word, said of one thing.
    private static func why(_ word: String) -> String {
        switch word {
        case "missing": "Its file is missing"
        case "cannot be shown": "It cannot be shown"
        case "getting ready": "It is still getting ready"
        default: "It is \(word)"
        }
    }

    // MARK: What is meant

    /// Those that are meant by `typed`, the nearest first; what can go nowhere
    /// comes last. Nothing typed is nothing meant.
    public static func find(_ typed: String, in all: [Found]) -> [Found] {
        let said = words(typed)
        guard !said.isEmpty else { return [] }
        let near = all.enumerated().compactMap { i, f in
            distance(said, f).map { d -> (Int, Int, Int, Found) in
                if case .nowhere = f.to { (1, d, i, f) } else { (0, d, i, f) }
            }
        }
        return near.sorted { ($0.0, $0.1, $0.2) < ($1.0, $1.1, $1.2) }.map(\.3)
    }

    /// In small letters without their marks, a word at a time.
    static func words(_ s: String) -> [String] {
        s.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil).lowercased()
            .split { !$0.isLetter && !$0.isNumber }.map(String.init)
    }

    /// How far one is from what was typed: 0 for the very one; nil for one
    /// that is not meant.
    static func distance(_ typed: [String], _ f: Found) -> Int? {
        let name = words(f.name), said = typed.joined()
        if let n = Int(said), let number = f.number {
            if n == number { return 0 }
            if String(number).hasPrefix(said) { return 2 }
        }
        if name == typed { return 0 }
        if name.joined().hasPrefix(said) { return 1 }
        // Each word typed begins one of its words, in their order.
        var rest = name[...]
        let begins = typed.allSatisfy { t in
            guard let i = rest.firstIndex(where: { $0.hasPrefix(t) }) else { return false }
            rest = rest[(i + 1)...]
            return true
        }
        if begins { return 2 }
        guard said.count > 1 else { return nil }
        if typed.count == 1, name.compactMap(\.first).map(String.init).joined().hasPrefix(said) { return 3 }
        if name.joined(separator: " ").contains(typed.joined(separator: " ")) { return 4 }
        // "sound", "video": all there are of a kind.
        return typed.count == 1 && words(f.what).first?.hasPrefix(said) == true ? 5 : nil
    }
}
