import Foundation
import NBEProtocol

// A frame round a picture, and words in one (v0.4.46 row 69): the box over a
// shoulder, two people beside one another with their names, a full screen of
// words. It is put on with one key of the picture's own row, and all that can
// be changed of it is on that row too. A new one looks as the show's others do.

/// What the fader of a row in a frame can be on, beside how solid it is.
public enum FramePart: String, CaseIterable, Sendable {
    case panel, band, edge, corners, shadow

    /// How much of it there is; a band is there or is not.
    var much: WritableKeyPath<ShowStateView.Frame, Double>? {
        switch self {
        case .panel: \.opacity
        case .edge: \.width
        case .corners: \.corners
        case .shadow: \.shadow
        case .band: nil
        }
    }

    /// It has a colour of its own.
    public var hasColor: Bool { self == .panel || self == .band || self == .edge }
}

/// The colours a frame's parts are offered in: those of news desks, each dark
/// or light enough for words on it. Any other is a press further.
public enum FrameColor: String, CaseIterable, Sendable, Identifiable {
    case black = "#0b0e13", navy = "#0b1a2e", blue = "#1d4f91", teal = "#0f6b6b", green = "#1f7a4d"
    case red = "#c8102e", maroon = "#6e1423", gold = "#f2a900", grey = "#5b6470", white = "#ffffff"

    public var id: String { rawValue }

    public var word: String {
        switch self {
        case .black: "Black"
        case .navy: "Navy"
        case .blue: "Blue"
        case .teal: "Teal"
        case .green: "Green"
        case .red: "Red"
        case .maroon: "Maroon"
        case .gold: "Gold"
        case .grey: "Grey"
        case .white: "White"
        }
    }
}

public enum FrameLook {
    /// A show's first frame, until a hand says otherwise.
    public static let first = ShowStateView.Frame(color: FrameColor.white.rawValue, width: 0.12, corners: 0.06, panel: FrameColor.black.rawValue, opacity: 0.92,
                                                  accent: FrameColor.blue.rawValue, shadow: 0.4)

    /// How a new one looks: as those of `scene` do, else as the show's others.
    public static func new(in scene: String, show: ShowStateView?) -> FrameChange {
        let scenes = show?.scenes ?? []
        let inOrder = scenes.filter { $0.id == scene } + scenes.filter { $0.id != scene }
        // Words that were never dressed have no look to give.
        let worn = inOrder.lazy.flatMap { ($0.elements ?? []).reversed() }.compactMap(\.frame).first { $0.opacity > 0 || $0.width > 0 }
        return FrameChange(look: worn ?? first)
    }

    /// Where a box over a shoulder goes: beside the face, clear of a lower
    /// third; on the right, or on the left where something is there already.
    static func shoulder(in rows: [ElementRow]) -> ShowStateView.Box {
        let there = rows.filter { $0.movable && $0.visible && !$0.isGroup && !ElementGrip.isFull($0.box) }.map(\.box)
        let sides = [BoxPreset.topRight, .topLeft].map(\.framed)
        return sides.first { side in !there.contains { AddMenu.meets($0, side) } } ?? sides[0]
    }

    /// `source` over a shoulder in `scene`, or with none, words to be typed.
    public static func shoulder(_ source: AddSource?, in scene: InspectedScene, rows: [ElementRow], show: ShowStateView?) -> ShellCommand {
        let (look, box) = (new(in: scene.id, show: show), shoulder(in: rows))
        return AddMenu.put(source.map { .framed(.source($0.kind, $0.source, box: box), look) } ?? .card(look, box: box), in: scene, rows: rows)
    }

    public static func shoulder(file: String, name: String, in scene: InspectedScene, rows: [ElementRow], show: ShowStateView?) -> ShellCommand {
        AddMenu.put(.framed(.file(file, name: name, box: shoulder(in: rows)), new(in: scene.id, show: show)), in: scene, rows: rows)
    }

    /// What there is to put over a shoulder: the show's videos and pictures,
    /// its guests and pages. A camera is who the box is beside.
    public static func sources(show: ShowStateView?, inputs: [InputRow]) -> [[AddSource]] {
        AddMenu.sources(show: show, inputs: inputs).map { $0.filter { !$0.fresh && $0.kind != .camera } }.filter { !$0.isEmpty }
    }
}

extension BoxPreset {
    /// The same place for what is in a frame: its box has a shape of its own.
    /// The upper corners are over a shoulder, with room for words under the
    /// picture; the halves are two people beside one another.
    var framed: ShowStateView.Box {
        switch self {
        case .full: .full
        case .left: .init(x: 0.03, y: 0.12, w: 0.46, h: 0.62)
        case .right: .init(x: 0.51, y: 0.12, w: 0.46, h: 0.62)
        case .topLeft: .init(x: 0.04, y: 0.08, w: 0.3, h: 0.56)
        case .topRight: .init(x: 0.66, y: 0.08, w: 0.3, h: 0.56)
        case .bottomLeft: .init(x: 0.03, y: 0.52, w: 0.28, h: 0.44)
        case .bottomRight: .init(x: 0.69, y: 0.52, w: 0.28, h: 0.44)
        }
    }
}

extension ElementInspector {
    /// How long a box takes from over a shoulder to the full screen: longer
    /// than a picture, for its words go with it. In frames: 0.5 s.
    static let boxGlide = 15

    public static func frame(_ change: FrameChange, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scope(scene, everyScene), frame: change)
    }

    /// The frame key of a row: it goes on as it was when it came off (`last`),
    /// else as the show's others look; and comes off with its words. A picture
    /// without one is drawn to its box, so it has its own shape again.
    public static func framed(_ row: ElementRow, last: ShowStateView.Frame? = nil, show: ShowStateView?, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        guard row.wears != nil else {
            return frame(last.map { FrameChange($0) } ?? FrameLook.new(in: scene.id, show: show), row, in: scene, everyScene: everyScene)
        }
        let own = row.slides == nil && row.chart == nil ? row.shaped(in: row.box) : row.box
        return .elementSet(elementId: row.id, scope: scope(scene, everyScene), box: own.isAbout(row.box) ? nil : row.kept(at: own), frame: .init(.none), over: glide)
    }

    /// The fader of one of its parts.
    public static func frame(_ part: FramePart, _ value: Double, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand? {
        guard part.much != nil else { return nil }
        let v = (min(1, max(0, value)) * 100).rounded() / 100
        let change: FrameChange = switch part {
        case .panel: .init(opacity: v)
        case .edge: .init(width: v)
        case .corners: .init(corners: v)
        case .shadow: .init(shadow: v)
        case .band: .init()
        }
        return frame(change, row, in: scene, everyScene: everyScene)
    }

    /// How much of a part there is; nil for what is there or is not.
    public static func much(_ part: FramePart, _ row: ElementRow) -> Double? {
        part.much.flatMap { row.wears?[keyPath: $0] }
    }

    /// Where a double click on a part's fader puts it.
    public static func usual(_ part: FramePart) -> Double { part.much.map { FrameLook.first[keyPath: $0] } ?? 0 }

    /// A part's colour as it is; nil for a band that is not there.
    public static func color(_ part: FramePart, _ row: ElementRow) -> String? {
        switch part {
        case .panel: row.wears?.panel
        case .edge: row.wears?.color
        case .band: row.wears?.accent
        case .corners, .shadow: nil
        }
    }

    /// A part in this colour. One there is nothing of comes with it: a colour
    /// that is pressed is seen. Nil takes a band away.
    public static func color(_ part: FramePart, _ hex: String?, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand? {
        guard let worn = row.wears else { return nil }
        let change: FrameChange? = switch part {
        case .panel: hex.map { .init(panel: $0, opacity: worn.opacity > 0 ? nil : FrameLook.first.opacity) }
        case .edge: hex.map { .init(color: $0, width: worn.width > 0 ? nil : FrameLook.first.width) }
        case .band: .init(band: .init(hex))
        case .corners, .shadow: nil
        }
        return change.map { frame($0, row, in: scene, everyScene: everyScene) }
    }

    /// Its words as they are typed; nil where they are what they were.
    public static func words(heading: String, text: String, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand? {
        guard let worn = row.wears else { return nil }
        let clean = { (s: String, most: Int) in String(s.trimmingCharacters(in: .whitespacesAndNewlines).prefix(most)) }
        let (h, t) = (clean(heading, ShowStateView.Frame.headingMost), clean(text, ShowStateView.Frame.textMost))
        guard h != worn.heading || t != worn.text else { return nil }
        return frame(.init(heading: h == worn.heading ? nil : h, text: t == worn.text ? nil : t), row, in: scene, everyScene: everyScene)
    }

    /// Every other frame of the show as `row`'s looks, each in its own scene:
    /// where they are and what they say stays.
    public static func alike(_ row: ElementRow, in scene: InspectedScene, show: ShowStateView?) -> [ShellCommand] {
        guard let worn = row.wears else { return [] }
        let look = FrameChange(look: worn)
        return (show?.scenes ?? []).flatMap { s in
            (s.elements ?? []).filter { e in
                guard let f = e.frame, f.isThere, s.id != scene.id || e.id != row.id else { return false }
                return FrameChange(look: f) != look
            }.map { .elementSet(elementId: $0.id, scope: s.id, frame: look) }
        }
    }
}

extension ElementRow {
    /// As large as the part of its picture that is shown goes into `place`,
    /// in the middle of it.
    func shaped(in place: ShowStateView.Box) -> ShowStateView.Box {
        let (w, h) = (crop.w, crop.h * shape)
        let size = min(place.w / w, place.h / h)
        let to = { (v: Double) in (v * 10_000).rounded() / 10_000 }
        return .init(x: to(place.x + (place.w - w * size) / 2), y: to(place.y + (place.h - h * size) / 2), w: to(w * size), h: to(h * size))
    }
}
