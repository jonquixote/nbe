import Foundation
import NBEProtocol

// The inspector (v0.4.46 row 23; sheet 1 A17: "inline, non-modal element
// editing; no Properties dialog ... inspector beside the stack, never over
// it"). It is the library panel's Scene side: a scene's elements, top first,
// each with its eye; the one picked opens in place, under its own row, with
// what can be changed about it. Every press lands at once, in that scene
// alone or in every scene.

/// Which scene the inspector holds.
public struct InspectedScene: Equatable, Sendable, Identifiable {
    /// Where it is asked for: the monitor it is on.
    public enum Place: String, Sendable, CaseIterable {
        case next, onAir
    }

    public let place: Place
    public let id: String
    /// The item that plays it there: its own graphics come with it.
    public let item: String
    public let name: String
    /// The scene is on the air, whichever monitor it was picked by: a change
    /// here is seen by the viewers at once.
    public let live: Bool

    /// The key's word, in the monitors' own words.
    public var word: String { live ? "ON AIR" : "NEXT" }
}

/// One element of the scene, as its row reads.
public struct ElementRow: Equatable, Sendable, Identifiable {
    public let id: String
    /// Where it comes from, by the operator's own name for it ("Camera 1",
    /// "Ana"); without a source, the element's plain name, or the operator's.
    public let name: String
    /// Whose name that is, among `InputNames`, and what it is called without
    /// one: of a camera, its input's (one thing has one name everywhere). Nil
    /// for a guest who brought their own.
    public internal(set) var naming: Naming? = nil
    public struct Naming: Equatable, Sendable {
        public let key: String
        public let plain: String
    }
    /// What it is; of a group, how much is in it.
    public internal(set) var detail: String
    public let symbol: String
    public let visible: Bool
    public let opacity: Double
    /// Where the viewers see it; of a group, round what is in it.
    public internal(set) var box: ShowStateView.Box
    /// The part of its picture that is shown, and what is taken out of the
    /// picture's background (rows 58 and 57).
    public internal(set) var crop = ShowStateView.Crop.all
    public internal(set) var wall: ShowStateView.Wall? = nil
    /// How high its whole picture is to how wide, both in parts of the frame:
    /// 1 has the frame's own shape.
    var shape = 1.0
    /// Its box can be moved.
    public let movable: Bool
    /// A picture with a background of its own that a colour can be taken out
    /// of: what is in a group or in another scene has its own row for that.
    public internal(set) var hasWall = true
    /// Its colours and its edges, those that are not as they came (row 66).
    public internal(set) var effects: [ShowStateView.Effect: Double] = [:]
    /// Those it can have: words have no picture, a slideshow and a chart show their own as
    /// they are, and a group is a picture as large as the frame, whose corners
    /// are not those of what is in it.
    public internal(set) var canHave: [ShowStateView.Effect] = []
    /// Its own sound (row 67): a video has one; nil for what has none.
    public internal(set) var sound: ShowStateView.Sound? = nil
    /// How it comes and goes (row 65); nil from a control plane that does not
    /// say. Words are not drawn again at every size: they do not grow.
    public internal(set) var entrance: ShowStateView.Entrance? = nil
    var grows: Bool { movable }
    /// What it does after its last picture, where it is a video that has one
    /// (row 84).
    public internal(set) var atEnd: ShowStateView.AtEnd? = nil
    /// It airs otherwise than the show's own plan for it in this scene.
    public let changed: Bool
    let declared: ShowStateView.SceneElement.Declared
    /// It can be in a frame, and the one it is in (v0.4.46 row 69); words
    /// alone are always in one.
    public internal(set) var canWear = false
    public internal(set) var wears: ShowStateView.Frame? = nil
    public internal(set) var isCard = false
    /// How it is shown, where it is a chart, and what there is to choose of it
    /// (v0.4.46 row 70); nil until its file is read.
    public internal(set) var chart: ShowStateView.Chart? = nil
    public internal(set) var facts: ShowStateView.ChartFacts? = nil
    /// Its place can have any shape: it fills it.
    public var fills: Bool { wears != nil || chart != nil }
    /// The file it shows, by the show's name for it.
    public internal(set) var asset: String? = nil
    /// Its pictures and how they go, where it is a slideshow (v0.4.46 row 62).
    public internal(set) var slides: ShowStateView.Slides? = nil
    /// Several things of the scene as one (v0.4.46 row 60). Its rows follow it.
    public internal(set) var isGroup = false
    /// The group it is in, and how many groups that is deep.
    public internal(set) var group: String? = nil
    public internal(set) var depth = 0
    /// Where its box is reckoned from: the whole frame, or its group's; and of
    /// a group, its own, with what is in it at `round` in the frame.
    var frame = Frame()
    struct Frame: Equatable, Sendable {
        var of = ShowStateView.Box.full
        var own = ShowStateView.Box.full
        var round = ShowStateView.Box.full
    }

    /// The box the show keeps for it, for it to be seen at `seen`.
    func kept(at seen: ShowStateView.Box) -> ShowStateView.Box {
        guard isGroup || group != nil else { return seen }
        guard isGroup else { return seen.asPart(of: frame.of) }
        // All of it goes the way what is seen of it goes.
        return frame.own.asPart(of: frame.round).part(of: seen).asPart(of: frame.of)
    }

    /// The same element with its picture at `box`, and this part of it shown:
    /// where the hand put it, until the control plane says so too.
    public func at(_ box: ShowStateView.Box, _ crop: ShowStateView.Crop) -> ElementRow {
        var row = self
        row.box = box
        row.crop = crop
        return row
    }
}

extension ShowStateView.Box {
    /// This part of `whole`, in what `whole` is a part of.
    func part(of whole: Self) -> Self {
        .init(x: whole.x + x * whole.w, y: whole.y + y * whole.h, w: w * whole.w, h: h * whole.h)
    }

    /// The way back: which part of `whole` it is, to a hundred-thousandth.
    func asPart(of whole: Self) -> Self {
        guard whole.w > 0, whole.h > 0 else { return self }
        let to = { (v: Double) in (v * 100_000).rounded() / 100_000 }
        return .init(x: to((x - whole.x) / whole.w), y: to((y - whole.y) / whole.h), w: to(w / whole.w), h: to(h / whole.h))
    }

    /// Round both.
    func with(_ b: Self) -> Self {
        let (x, y) = (Swift.min(self.x, b.x), Swift.min(self.y, b.y))
        return .init(x: x, y: y, w: Swift.max(self.x + w, b.x + b.w) - x, h: Swift.max(self.y + h, b.y + b.h) - y)
    }

    /// The same to a hair, as it is after it went to the show and back.
    public func isAbout(_ b: Self) -> Bool {
        zip([x, y, w, h], [b.x, b.y, b.w, b.h]).allSatisfy { abs($0 - $1) < 0.0005 }
    }
}

/// A place for a picture, one press each. Each keeps the frame's shape (its
/// width and height are the same part of the frame), and a picture of another
/// shape goes in the middle of it, so that none is ever stretched; the halves
/// sit high, clear of a lower third.
public enum BoxPreset: String, CaseIterable, Sendable, Identifiable {
    case full, left, right, topLeft, topRight, bottomLeft, bottomRight

    public var id: String { rawValue }

    public var box: ShowStateView.Box {
        switch self {
        case .full: .full
        case .left: .init(x: 0.03, y: 0.2, w: 0.46, h: 0.46)
        case .right: .init(x: 0.51, y: 0.2, w: 0.46, h: 0.46)
        case .topLeft: .init(x: 0.03, y: 0.04, w: 0.28, h: 0.28)
        case .topRight: .init(x: 0.69, y: 0.04, w: 0.28, h: 0.28)
        case .bottomLeft: .init(x: 0.03, y: 0.68, w: 0.28, h: 0.28)
        case .bottomRight: .init(x: 0.69, y: 0.68, w: 0.28, h: 0.28)
        }
    }

    public var words: String {
        switch self {
        case .full: "Full screen"
        case .left: "Left half"
        case .right: "Right half"
        case .topLeft: "Top left corner"
        case .topRight: "Top right corner"
        case .bottomLeft: "Bottom left corner"
        case .bottomRight: "Bottom right corner"
        }
    }

    /// Where it puts `row`: as large as the part of its picture that is shown
    /// goes into it.
    public func box(for row: ElementRow) -> ShowStateView.Box { row.wears == nil ? row.shaped(in: box) : framed }

    /// The preset a row's picture is on, to a hair; nil when it is on none.
    public static func of(_ row: ElementRow) -> BoxPreset? {
        let box = row.box
        // What is in a group can be as small as nothing.
        guard box.w > 0, box.h > 0 else { return nil }
        return allCases.first { p in
            let b = p.box(for: row)
            return abs(b.x - box.x) < 0.004 && abs(b.y - box.y) < 0.004 && abs(b.w - box.w) < 0.004 && abs(b.h - box.h) < 0.004
        }
    }
}

/// What the board takes out of a picture's background with one press: the
/// walls people stand before, and the black behind a logo.
public enum WallColor: String, CaseIterable, Sendable, Identifiable {
    case green, blue, black = "#000000"

    public var id: String { rawValue }

    public var word: String { self == .black ? "black" : rawValue }
    /// As much of it as goes until a hand says otherwise (SPEC §7.11).
    public static let usual = 0.3
}

/// What the fader of an open row is on (v0.4.46 row 66): how solid the picture
/// is, its colours, its edges; in a low window its line takes turns with
/// another, which is one of them then.
public enum RowDial: Hashable, Sendable {
    case solid, sound, effect(ShowStateView.Effect), frame(FramePart), background, slides, chart

    /// Not the fader's, but the line's below, whose turn it is.
    public var isBelow: Bool { self == .background || self == .slides || self == .chart }

    public var word: String {
        switch self {
        case .solid: "Solid"
        case .sound: "Sound"
        case .background: "Remove"
        case .slides: "Goes"
        case .chart: "Shown"
        case .effect(.brightness): "Light"
        case .effect(.contrast): "Contrast"
        case .effect(.saturation): "Color"
        case .effect(.warmth): "Warmth"
        case .effect(.sharpness): "Sharp"
        case .effect(.blur): "Blur"
        case .effect(.corners): "Corners"
        case .frame(let part): part.rawValue.capitalized
        }
    }

    /// As its menu has it.
    public var title: String {
        switch self {
        case .solid: "How Solid"
        case .sound: "How Loud"
        case .background: "Remove a Color"
        case .slides: "How It Goes"
        case .chart: "How It Is Shown"
        case .effect(.corners): "Round Corners"
        case .effect(.sharpness): "Sharpness"
        case .effect: word
        case .frame(.panel): "Panel Behind It"
        case .frame(.band): "Band Under the Headline"
        case .frame(.edge): "Edge"
        case .frame(.corners): "Round Corners"
        case .frame(.shadow): "Shadow"
        }
    }

    /// What it does to `name`, for the pointer.
    public func help(_ name: String) -> String {
        let back = "Drag to change it; double-click for as it came"
        return switch self {
        case .solid: "How solid \(name) is: at 0% it is not seen. Drag to change it; double-click for all the way"
        case .sound: "How loud the sound of \(name) is: at 100% as it came. Drag to change it; double-click for as it came"
        case .background: "What is taken out of the picture behind \(name)"
        case .slides: "How \(name) goes from one picture to the next"
        case .chart: "Whether each line of \(name) has a panel of its own"
        case .effect(.brightness): "How light \(name) is: a dark picture lighter, a bright one darker. \(back)"
        case .effect(.contrast): "How far the light and the dark of \(name) are apart. \(back)"
        case .effect(.saturation): "How full the colors of \(name) are: at -100% it is black and white. \(back)"
        case .effect(.warmth): "Warmer to the right, colder to the left: this is how two cameras are made to match. \(back)"
        case .effect(.sharpness): "How sharp the edges in \(name) are. \(back)"
        case .effect(.blur): "How blurred \(name) is: at 100% nobody can be told in it. \(back)"
        case .effect(.corners): "How round the corners of \(name) are: at 100% a square is a circle. \(back)"
        case .frame(.panel): "How much of the panel behind \(name) there is: at 0% what is under it is seen. Drag to change it; double-click for the usual"
        case .frame(.band): "The color that the headline of \(name) stands on"
        case .frame(.edge): "How wide the edge of \(name) is: at 0% there is none. Drag to change it; double-click for the usual"
        case .frame(.corners): "How round the corners of \(name) are. Drag to change it; double-click for the usual"
        case .frame(.shadow): "How deep the shadow of \(name) is. Drag to change it; double-click for the usual"
        }
    }
}

public enum ElementInspector {
    // MARK: Which scene

    /// The scenes the inspector offers: the Preview's (with the Preview on),
    /// then the View's; one of them when both play the same scene. A clip
    /// played by itself has no scene, and offers none.
    public static func scenes(show: ShowStateView?, viewItem: String?, previewItem: String?, previewOn: Bool) -> [InspectedScene] {
        let onAir = scene(of: viewItem, show)
        var out: [InspectedScene] = []
        if previewOn, let previewItem, let next = scene(of: previewItem, show), next.id != onAir?.id {
            out.append(InspectedScene(place: .next, id: next.id, item: previewItem, name: next.name ?? SoundName.of(next.id), live: false))
        }
        if let viewItem, let onAir {
            out.append(InspectedScene(place: .onAir, id: onAir.id, item: viewItem, name: onAir.name ?? SoundName.of(onAir.id), live: true))
        }
        return out
    }

    /// The one held: the place picked, else whichever there is.
    public static func held(_ scenes: [InspectedScene], picked: InspectedScene.Place) -> InspectedScene? {
        scenes.first { $0.place == picked } ?? scenes.first
    }

    private static func scene(of itemId: String?, _ show: ShowStateView?) -> ShowStateView.Scene? {
        guard let itemId, let ref = show?.rundown?.items.first(where: { $0.id == itemId })?.sceneRef else { return nil }
        return show?.scenes?.first { $0.id == ref }
    }

    // MARK: Its stack

    /// The scene's elements, top first, as the control plane sends them, and
    /// under each group what is in it.
    /// `inputs` are the IN column's rows: a camera and a guest are called
    /// here what they are called there (principle 10). `names` are the
    /// operator's (`InputNames`), and `package` is the show they are of.
    public static func rows(show: ShowStateView?, scene: String, inputs: [InputRow], names: [String: String] = [:], package: String? = nil) -> [ElementRow] {
        let all = show?.scenes?.first { $0.id == scene }?.elements ?? []
        let groups = Set(all.filter { $0.kind == "group" }.map(\.id))
        /// The rows in `group`, which is seen at `whole`.
        func rows(in group: String?, at whole: ShowStateView.Box, depth: Int) -> [ElementRow] {
            all.filter { ($0.group.flatMap { groups.contains($0) ? $0 : nil }) == group }.flatMap { e in
                var row = row(e, show: show, inputs: inputs, names: names, package: package)
                let own = group == nil ? e.box : e.box.part(of: whole)
                (row.group, row.depth, row.box, row.frame) = (group, depth, own, .init(of: whole, own: own, round: own))
                guard e.kind == "group" else { return [row] }
                let inside = rows(in: e.id, at: own, depth: depth + 1)
                // Round what is seen of it that has a place of its own; with
                // nothing such in it, its own.
                let pictures = inside.filter { $0.group == e.id && $0.movable }
                let round = (pictures.contains(where: \.visible) ? pictures.filter(\.visible) : pictures).map(\.box)
                (row.box, row.isGroup) = (round.dropFirst().reduce(round.first ?? own) { $0.with($1) }, true)
                let count = inside.filter { $0.group == e.id }.count
                row.detail = count == 1 ? "1 thing" : "\(count) things"
                (row.frame.round, row.shape) = (row.box, row.box.w > 0 ? row.box.h / row.box.w : 1)
                return [row] + inside
            }
        }
        return rows(in: nil, at: .full, depth: 0)
    }

    private static func row(_ e: ShowStateView.SceneElement, show: ShowStateView?, inputs: [InputRow], names: [String: String], package: String?) -> ElementRow {
        // v0.4.46 row 36: a file put into the show goes by its own name.
        let file = show?.files?.first { e.source?.kind == "asset" && $0.id == e.source?.id }
        let (name, detail, symbol) = file.map { f in
            switch MediaFiles.kind(f.kind) {
            case .chart: (f.name, "chart", ChartLook.symbol)
            case .picture: (f.name, "picture", "photo.fill")
            case .video, .sound: (f.name, "video", "film.fill")
            }
        }
            ?? words(e, show: show, inputs: inputs)
        let input = e.source.flatMap { s in inputs.first { $0.id == "\(s.kind):\(s.id ?? "")" } }
        let key = InputNames.element(e.id, show: package)
        let (crop, planned, plan) = (e.crop ?? .all, e.declared.crop ?? .all, e.declared.box)
        // A camera, a guest and a page have the View's shape, and a chart that
        // of its place; a file has the one the show gave it, or its own where
        // that is a frame's.
        let shape: Double = if e.source?.kind != "asset" || e.kind == "chart" || plan.w <= 0 || plan.h <= 0 {
            1
        } else if e.declared.frame?.isThere == true {
            show?.media?.first { $0.id == e.source?.id }?.shape ?? 1
        } else {
            plan.h / planned.h / (plan.w / planned.w)
        }
        // Another scene goes by that scene's name, which is changed there.
        let naming = e.source?.kind == "scene" ? nil : input.map { i in i.defaultName.map { ElementRow.Naming(key: i.id, plain: $0) } } ?? ElementRow.Naming(key: key, plain: name)
        var row = ElementRow(
            id: e.id, name: input == nil && naming != nil ? names[key] ?? name : name, naming: naming, detail: detail, symbol: symbol, visible: e.visible, opacity: e.opacity, box: e.box,
            crop: crop, wall: e.wall, shape: shape,
            movable: !e.boxFixed,
            changed: e.visible != e.declared.visible || abs(e.opacity - e.declared.opacity) > 0.0005 || e.box != e.declared.box
                || crop != planned || e.wall != e.declared.wall || effects(e.effects) != effects(e.declared.effects) || e.sound != e.declared.sound || e.entrance != e.declared.entrance
                || (e.frame ?? .none) != (e.declared.frame ?? .none) || e.chart != e.declared.chart || e.atEnd != e.declared.atEnd,
            declared: e.declared)
        row.isCard = e.kind == "card"
        row.canWear = row.movable && e.kind != "group" && !row.isCard
        row.wears = row.isCard ? e.frame ?? .none : row.canWear && e.frame?.isThere == true ? e.frame : nil
        row.hasWall = row.canWear && e.kind != "sceneRef" && e.kind != "slideshow" && e.kind != "chart"
        row.chart = e.chart
        row.facts = e.chart == nil ? nil : show?.media?.first { $0.id == e.source?.id }?.chart
        row.asset = e.source?.kind == "asset" ? e.source?.id : nil
        row.slides = e.slides
        // In a frame it is the frame's corners that are round.
        row.canHave = !row.movable || row.isCard || e.kind == "slideshow" || e.kind == "chart" ? [] : ShowStateView.Effect.allCases.filter { $0 != .corners || (e.kind != "group" && row.wears == nil) }
        row.effects = effects(e.effects)
        row.sound = e.sound
        row.entrance = e.entrance
        row.atEnd = e.atEnd
        return row
    }

    /// Those that do anything, of the ones this board knows.
    private static func effects(_ told: [String: Double]?) -> [ShowStateView.Effect: Double] {
        Dictionary(uniqueKeysWithValues: ShowStateView.Effect.allCases.compactMap { e in told?[e.rawValue].map { (e, $0) } }).filter { $0.value != 0 }
    }

    private static func words(_ e: ShowStateView.SceneElement, show: ShowStateView?, inputs: [InputRow]) -> (String, String, String) {
        let own = SoundName.of(e.id)
        switch (e.source?.kind, e.source?.id) {
        case ("camera", let id?):
            return (inputs.first { $0.id == "camera:\(id)" }?.name ?? "Camera", "camera", "video.fill")
        case ("guest", let id?):
            return (inputs.first { $0.id == "guest:\(id)" }?.name ?? "Guest", "guest", "person.crop.circle.fill")
        case ("browser", let id?):
            let row = inputs.first { $0.id == "browser:\(id)" }
            if row?.kind == .screen { return (row?.name ?? WebPages.screenShare, "screen share", "macwindow") }
            return (row?.name ?? "Web page", "web page", "globe")
        case ("asset", let id?) where show?.media?.contains { $0.id == id && $0.kind == "image" } == true:
            return (SoundName.of(id), "picture", "photo.fill")
        case ("asset", let id?) where e.kind == "chart":
            return (SoundName.of(id), "chart", ChartLook.symbol)
        case ("asset", let id?):
            return (SoundName.of(id), e.kind == "videoLoop" ? "video, looping" : "clip", "film.fill")
        case ("scene", let id?):
            return (show?.scenes?.first { $0.id == id }?.name ?? SoundName.of(id), "scene", "rectangle.on.rectangle.fill")
        case (nil, _) where e.kind == "group":
            return (own, "group", "square.on.square.dashed")
        case (nil, _) where e.kind == "card":
            return ([e.frame?.heading, e.frame?.text].compactMap { $0 }.first { !$0.isEmpty } ?? own, "words", "text.rectangle")
        case (nil, _) where e.kind == "slideshow":
            return (own, "slideshow", "photo.stack.fill")
        case ("template", _):
            return (own, e.kind == "ticker" ? "ticker" : "graphic", e.kind == "ticker" ? "text.line.first.and.arrowtriangle.forward" : "textformat")
        default:
            return (own, e.kind == "clock" ? "clock" : e.kind, e.kind == "clock" ? "clock.fill" : "square.on.square")
        }
    }

    // MARK: What a press sends

    /// `everyScene`: every scene's element with the id; else the scene's own
    /// (row 22). The value is always the one the hand asked for, never "the
    /// other one", so a press that arrives twice does the same thing.
    static func scope(_ scene: InspectedScene, _ everyScene: Bool) -> String? { everyScene ? nil : scene.id }

    public static func eye(_ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scope(scene, everyScene), visible: !row.visible)
    }

    public static func opacity(_ value: Double, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scope(scene, everyScene), opacity: (min(1, max(0, value)) * 100).rounded() / 100)
    }

    /// How long a picture takes to where one press sends it (v0.4.46 row 65),
    /// in frames of the house's 30: 0.3 s.
    static let glide = 9

    /// `shown`: it is seen from now on, where it was hidden: it comes there.
    public static func place(_ preset: BoxPreset, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool, shown: Bool = false) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scope(scene, everyScene), visible: shown && !row.visible ? true : nil, box: row.kept(at: preset.box(for: row)), over: row.fills ? boxGlide : glide)
    }

    /// Where the hand has it, at once: it is the hand that moves it. `crop`:
    /// this part of its picture from now on, where a hand on its edge changed
    /// it.
    public static func put(_ box: ShowStateView.Box, crop: ShowStateView.Crop? = nil, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scope(scene, everyScene), box: row.kept(at: box), crop: crop)
    }

    /// A press on a colour: it is taken out of the picture's background, or,
    /// where it is, no more.
    public static func wall(_ color: WallColor, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        let on = row.wall?.color.lowercased() == color.rawValue
        return .elementSet(elementId: row.id, scope: scope(scene, everyScene), wall: on ? .init(enabled: false) : .init(enabled: true, color: color.rawValue))
    }

    /// One of its colours or edges (v0.4.46 row 66); the others stay.
    public static func effect(_ effect: ShowStateView.Effect, _ value: Double, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scope(scene, everyScene), effects: [effect: (min(1, max(effect.bothWays ? -1 : 0, value)) * 100).rounded() / 100])
    }

    /// How loud a row's sound is, from none to as it came, or more where the
    /// show has it so; none where it is off.
    public static func loudness(_ row: ElementRow) -> Double {
        guard let sound = row.sound, !sound.muted else { return 0 }
        return sound.gainDb <= quietest ? 0 : pow(10, sound.gainDb / 20)
    }

    /// The least there is: the render node plays nothing at it.
    private static let quietest = -60.0

    /// The fader of a row's sound: at nothing it is off, and off it comes on
    /// as soon as it is moved up.
    public static func sound(_ value: Double, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        let v = min(1, max(0, value))
        let change = v < 0.005 ? SoundChange(muted: true)
            : SoundChange(gainDb: (200 * log10(v)).rounded() / 10, muted: row.sound?.muted == true ? false : nil)
        return .elementSet(elementId: row.id, scope: scope(scene, everyScene), sound: change)
    }

    /// The speaker of a row: its sound off, or on again as loud as it was;
    /// where that is next to nothing, as it came.
    public static func speaker(_ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand? {
        guard let sound = row.sound else { return nil }
        let heard = loudness(row) > 0
        let change = heard ? SoundChange(muted: true) : SoundChange(gainDb: sound.gainDb < -40 ? 0 : nil, muted: false)
        return .elementSet(elementId: row.id, scope: scope(scene, everyScene), sound: change)
    }

    /// What the fader of a row can be on, as the menu of its word has it.
    /// `low`: the line below has no room of its own.
    public static func dials(_ row: ElementRow, low: Bool) -> [[RowDial]] {
        let effects = [row.canHave.filter(\.bothWays), row.canHave.filter { !$0.bothWays }].map { $0.map(RowDial.effect) }
        let below: [RowDial] = !low ? [] : row.slides != nil ? [.slides] : row.chart != nil ? [.chart] : row.hasWall ? [.background] : []
        let frame = row.wears == nil ? [] : FramePart.allCases.map(RowDial.frame)
        return ([row.sound == nil ? [.solid] : [.solid, .sound]] + [frame] + effects + [below]).filter { !$0.isEmpty }
    }

    /// What the fader's line is on: what was chosen, never something the row has
    /// none of. Until something is chosen it is how solid the element is; where
    /// how a chart is shown takes turns with that, it goes first, as what a hand
    /// comes to a chart for.
    public static func on(_ chosen: RowDial?, _ row: ElementRow, low: Bool) -> RowDial {
        let has = dials(row, low: low).joined()
        if let chosen, has.contains(chosen) { return chosen }
        return has.contains(.chart) ? .chart : .solid
    }

    /// What it says on its key: how much, where that is not as it came.
    public static func value(_ dial: RowDial, _ row: ElementRow) -> String? {
        switch dial {
        case .solid: row.opacity == 1 ? nil : percent(row.opacity, bothWays: false)
        case .sound: loudness(row) == 1 ? nil : percent(loudness(row), bothWays: false)
        case .effect(let e): row.effects[e].flatMap { $0 == 0 ? nil : percent($0, bothWays: e.bothWays) }
        case .frame(let part): much(part, row).flatMap { $0 == usual(part) ? nil : percent($0, bothWays: false) }
        case .background, .slides, .chart: nil
        }
    }

    /// The words of one in that menu: one that does something says how much.
    public static func title(_ dial: RowDial, _ row: ElementRow) -> String {
        if dial == .sound, loudness(row) != 1 { return "\(dial.title)  \(percent(loudness(row), bothWays: false))" }
        if case .frame(let part) = dial, let much = much(part, row) { return "\(dial.title)  \(percent(much, bothWays: false))" }
        guard case .effect(let e) = dial, let much = row.effects[e] else { return dial.title }
        return "\(dial.title)  \(percent(much, bothWays: e.bothWays))"
    }

    /// "+20%", "-20%", and "20%" of what has no less than nothing.
    public static func percent(_ value: Double, bothWays: Bool) -> String {
        let n = Int((value * 100).rounded())
        return bothWays && n > 0 ? "+\(n)%" : "\(n)%"
    }

    /// How it comes and goes (v0.4.46 row 65), as a right-click on its row
    /// offers it: the ways, then how long. A cut takes no time.
    public static func entrance(_ row: ElementRow, in scene: InspectedScene, everyScene: Bool, rate: Int) -> [[TransitionMenu.Choice]] {
        guard let now = row.entrance else { return [] }
        let set = { (change: EntranceChange) in ShellCommand.elementSet(elementId: row.id, scope: scope(scene, everyScene), entrance: change) }
        let ways = ShowStateView.Entrance.Kind.allCases.filter { $0 != .grow || row.grows }.map { kind in
            TransitionMenu.Choice(title: words(kind), command: set(.init(kind: kind)), on: kind == now.kind)
        }
        guard now.kind != .cut else { return [ways] }
        return [ways, TransitionMenu.lengths(now.durationFrames, of: [0.2, 0.3, 0.5, 1, 2], rate: rate).map { frames, title in
            TransitionMenu.Choice(title: title, command: set(.init(durationFrames: frames)), on: frames == now.durationFrames)
        }]
    }

    private static func words(_ kind: ShowStateView.Entrance.Kind) -> String {
        switch kind {
        case .cut: "Cut"
        case .fade: "Fade"
        case .slide: "Slide"
        case .grow: "Grow"
        }
    }

    /// How much of it goes.
    public static func wall(much: Double, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scope(scene, everyScene), wall: .init(enabled: true, tolerance: (min(1, max(0, much)) * 100).rounded() / 100))
    }

    /// The scene a hand on a monitor's own picture changes (v0.4.46 row 33;
    /// principle 4, the monitors set the safety level): the Preview's while
    /// it is on, and the View's only with the Preview off, when every click
    /// goes to air. A scene on both monitors is on the air: not to be had by
    /// its picture in the Preview.
    public static func underHand(_ place: InspectedScene.Place, show: ShowStateView?, viewItem: String?, previewItem: String?, previewOn: Bool) -> InspectedScene? {
        guard previewOn == (place == .next) else { return nil }
        return scenes(show: show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn).first { $0.place == place }
    }

    /// Back to the show's own plan for it, in this scene; nil when it is on
    /// it. Always this scene alone: another scene plans it otherwise.
    public static func asPlanned(_ row: ElementRow, in scene: InspectedScene) -> ShellCommand? {
        guard row.changed else { return nil }
        let crop = row.declared.crop ?? .all
        let planned = effects(row.declared.effects)
        let others = Dictionary(uniqueKeysWithValues: ShowStateView.Effect.allCases.filter { planned[$0] != row.effects[$0] }.map { ($0, planned[$0] ?? 0) })
        return .elementSet(elementId: row.id, scope: scene.id, visible: row.declared.visible, opacity: row.declared.opacity,
                           box: row.movable ? row.declared.box : nil, crop: crop == row.crop ? nil : crop,
                           wall: row.declared.wall == row.wall ? nil : .init(row.declared.wall), effects: others.isEmpty ? nil : others,
                           sound: row.declared.sound == row.sound ? nil : row.declared.sound.map { .init(gainDb: $0.gainDb, muted: $0.muted) },
                           entrance: row.declared.entrance == row.entrance ? nil : row.declared.entrance.map { .init(kind: $0.kind, durationFrames: $0.durationFrames) },
                           frame: (row.declared.frame ?? .none) == (row.wears ?? .none) ? nil : .init(row.declared.frame ?? .none),
                           chart: row.declared.chart == row.chart ? nil : row.declared.chart.map { .init($0) },
                           atEnd: row.declared.atEnd == row.atEnd ? nil : row.declared.atEnd, over: glide)
    }

    // MARK: The room it has

    /// A page of the stack (principle 6: nothing in a main window scrolls).
    /// `capacity` rows fit; the picked row's page shows first.
    public struct Page: Equatable, Sendable {
        public let range: Range<Int>
        public let number: Int
        public let of: Int
    }

    public static func page(count: Int, capacity: Int, asked: Int) -> Page {
        let size = max(1, capacity)
        let pages = max(1, (count + size - 1) / size)
        let n = min(max(0, asked), pages - 1)
        return Page(range: min(count, n * size)..<min(count, (n + 1) * size), number: n, of: pages)
    }

    public static let rowHeight = 30.0
    public static let gap = 4.0
    static let slidesHeight = Slideshow.pictureHeight + 8
    /// What is in a frame has two lines for its words.
    public static let headingHeight = 26.0, textHeight = 38.0
    static let wordsHeight = headingHeight + 8 + textHeight + 8

    private static func fit(_ height: Double) -> Int { Int((height + gap) / (rowHeight + gap)) }

    /// How many closed rows fit in `height`. The page's own keys take a row
    /// when there is more than a page.
    public static func capacity(height: Double, count: Int) -> Int {
        let all = fit(height)
        return max(1, count <= all ? all : fit(height - rowHeight - gap))
    }

    // MARK: The open one (v0.4.46 row 79)

    /// How an open element's settings are laid out: every one a key with its
    /// name, and what goes of the picture on a line of its own; that line among
    /// the keys, where there is no room for it; or, for one with much of its own
    /// in a low window, one word that has a menu.
    public enum Room: Equatable, Sendable { case whole, turns, menu }

    /// The keys that name the settings: how many to a line, and how high.
    public static func settingsAcross(_ room: Room) -> Int { room == .whole ? 4 : 5 }
    public static let settingHeight = 22.0, settingGap = 2.0

    public static func settings(_ row: ElementRow, _ room: Room) -> [RowDial] {
        room == .menu ? [] : dials(row, low: room == .turns).flatMap { $0 }
    }

    /// How high its row is open, its name's line with it.
    static func height(_ row: ElementRow, _ room: Room) -> Double {
        let own = (row.slides == nil ? 0 : slidesHeight) + (row.wears == nil ? 0 : wordsHeight) + ChartLook.height(row)
        let keys = settings(row, room).count, across = settingsAcross(room), lines = Double((keys + across - 1) / across)
        let named = keys < 2 ? 0 : lines * (settingHeight + settingGap) - settingGap + 8
        let below = room == .whole && !dials(row, low: true).joined().allSatisfy { !$0.isBelow } ? 26.0 + 8 : 0
        let places = row.movable ? 32.0 + 8 : 0
        // A fader's line, or the one that takes turns with it; the plan's keys.
        return rowHeight + 8 + own + named + 18 + 8 + below + places + 26 + 11
    }

    public static func room(_ row: ElementRow, height: Double) -> Room {
        [Room.whole, .turns].first { self.height(row, $0) <= height } ?? .menu
    }

    /// Whether the open one has the list's place to itself: with the others it
    /// would not fit. It is closed by the same press that opened it, and
    /// another is opened by its picture on the monitor.
    public static func isAlone(_ row: ElementRow, height: Double, count: Int) -> Bool {
        self.height(row, room(row, height: height)) + Double(count - 1) * (rowHeight + gap) > height
    }
}
