import Foundation
import NBEProtocol

/// How a transition key goes (v0.4.46 row 61): what a right-click on it
/// offers, and what it says it does. A click on the key puts the Preview on
/// air; nothing here touches the air.
public enum TransitionMenu {
    public struct Choice: Equatable, Sendable, Identifiable {
        public let title: String
        public let command: ShellCommand
        /// It goes this way now.
        public let on: Bool
        public var id: String { title }
    }

    /// Choices that belong together: under one title, or in the menu itself.
    public struct Part: Equatable, Sendable, Identifiable {
        public let id: String
        public let title: String?
        public let choices: [Choice]
        /// A picture of this Mac can be chosen too.
        public var picture = false
    }

    public typealias Setting = ShellCommand.TransitionSetting

    /// `pictures`: the show's, for a wipe to go by.
    public static func of(_ key: TransitionChoice, pictures: [ShowStateView.Picture], rate: Int) -> [Part] {
        guard let way = key.way, key.kind != .sting, key.kind != .cut else { return [] }
        let set = { (settings: [Setting]) in ShellCommand.transitionSet(kind: key.kind, settings) }
        var out: [Part] = []
        if key.kind == .wipe {
            let now = shape(way)
            out.append(Part(id: "shape", title: nil, choices: Setting.Shape.allCases.map { s in
                Choice(title: name(s), command: set(sameWay(now, s) ? [.shape(s)] : [.shape(s), .direction(.right)]), on: s == now)
            }))
            out.append(Part(id: "picture", title: "A Picture", choices: pictures.map { p in
                Choice(title: p.name, command: set(now == nil ? [.picture(p.id)] : [.picture(p.id), .direction(.right)]), on: p.id == way.matteAssetId)
            }, picture: true))
        }
        if [.wipe, .slide, .swipe].contains(key.kind) {
            let of = key.kind == .wipe ? shape(way) : .edge
            let sides = Setting.Side.allCases.map { side in
                Choice(title: words(side, of: of), command: set([.direction(side)]), on: words(side, of: of) == words(self.side(way), of: of))
            }
            // The four sides of a line; of what has two ways, the two.
            let two = [nil, .circle, .clock].contains(of)
            out.append(Part(id: "side", title: key.kind == .wipe ? "Which Way" : nil, choices: two ? Array(sides.prefix(2)) : sides))
        }
        if key.kind == .wipe {
            out.append(Part(id: "edge", title: "Its Edge", choices: [("Hard", 0), ("Soft", soft), ("Very Soft", verySoft)].map { title, part in
                Choice(title: title, command: set([.softness(part)]), on: abs((way.softness ?? 0) - part) < 0.001)
            }))
        }
        if key.kind == .dip {
            out.append(Part(id: "color", title: nil, choices: colors.map { name, hex in
                Choice(title: "To \(name)", command: set([.color(hex)]), on: (way.color ?? "#000000").lowercased() == hex)
            }))
        }
        out.append(Part(id: "length", title: "How Long", choices: lengths(key.durationFrames, rate: rate).map { frames, title in
            Choice(title: title, command: set([.durationFrames(frames)]), on: frames == key.durationFrames)
        }))
        if way.changed == true { out.append(Part(id: "written", title: nil, choices: [Choice(title: "As the Show Was Written", command: set([]), on: false)])) }
        return out
    }

    /// What the key does, in words, e.g. "a wipe: a circle that opens, its edge soft, 0.7 s".
    public static func words(_ key: TransitionChoice, pictures: [ShowStateView.Picture], rate: Int) -> String {
        var out = "a \(key.kind.rawValue)"
        guard let way = key.way else { return out }
        var parts: [String] = []
        switch key.kind {
        case .wipe:
            if let id = way.matteAssetId { parts.append("by the picture \(pictures.first { $0.id == id }?.name ?? id)") }
            else if let shape = shape(way) {
                let plain = shape == .edge ? "" : "\(name(shape).lowercased()), "
                parts.append(plain + words(side(way), of: shape).lowercased())
            }
            if let part = way.softness, part > 0 { parts.append("its edge soft") }
        case .slide, .swipe: parts.append(words(side(way), of: .edge).lowercased())
        case .dip: parts.append("to \(colors.first { $0.1 == way.color?.lowercased() }?.0.lowercased() ?? way.color ?? "black")")
        default: break
        }
        if let length = key.length(rate: rate) { parts.append(length) }
        if !parts.isEmpty { out += ": " + parts.joined(separator: ", ") }
        return out
    }

    /// The shape it goes by; nil when it goes by a picture.
    public static func shape(_ way: ShowStateView.TransitionKey) -> Setting.Shape? {
        way.matteAssetId == nil ? way.shape.flatMap(Setting.Shape.init(rawValue:)) ?? .edge : nil
    }

    public static func side(_ way: ShowStateView.TransitionKey) -> Setting.Side { way.direction.flatMap(Setting.Side.init(rawValue:)) ?? .right }

    static let soft = 0.1, verySoft = 0.4
    static let colors = [("Black", "#000000"), ("White", "#ffffff"), ("Red", "#c8102e"), ("Blue", "#0b2a6f")]

    static func name(_ shape: Setting.Shape) -> String {
        switch shape {
        case .edge: "Straight Edge"
        case .diagonal: "Corner to Corner"
        case .circle: "Circle"
        case .clock: "Clock"
        case .doors: "Doors"
        case .blinds: "Blinds"
        }
    }

    /// Whether the way one shape runs says the same of the other.
    private static func sameWay(_ a: Setting.Shape?, _ b: Setting.Shape) -> Bool {
        a == b || ([.edge, .blinds].contains(a) && [.edge, .blinds].contains(b))
    }

    static func words(_ side: Setting.Side, of shape: Setting.Shape?) -> String {
        let four = switch shape {
        case .edge, .blinds: ["From the Left", "From the Right", "From the Top", "From the Bottom"]
        case .diagonal: ["From the Top Left", "From the Bottom Right", "From the Top Right", "From the Bottom Left"]
        case .doors: ["Open to the Sides", "Close from the Sides", "Open Up and Down", "Close from Top and Bottom"]
        case .circle: ["Opens", "Closes", "Opens", "Closes"]
        case .clock: ["Clockwise", "The Other Way Round", "Clockwise", "The Other Way Round"]
        case nil: ["Its Dark Parts First", "Its Light Parts First", "Its Dark Parts First", "Its Light Parts First"]
        }
        return four[Setting.Side.allCases.firstIndex(of: side)!]
    }

    /// The lengths offered, and the one it has when that is none of them; each once by its words.
    static func lengths(_ now: Int?, of seconds: [Double] = [0.3, 0.5, 0.7, 1, 1.5, 2, 3], rate: Int) -> [(Int, String)] {
        let offered = seconds.map { max(1, Int(($0 * Double(rate)).rounded())) }
        let words = { (frames: Int) in TransitionChoice(kind: .mix, durationFrames: frames).length(rate: rate) ?? "" }
        let own = now.map { n in offered.filter { $0 != n && words($0) != words(n) } + [n] } ?? offered
        return own.filter { $0 <= 600 }.sorted().map { ($0, words($0)) }
    }
}

extension MediaDesk {
    /// A picture of this Mac for a wipe to go by; why it is not, if it is not.
    public func wipe(by picture: URL, model: ShellModel) async -> String? {
        let (there, why) = await fetch(picture, model: model)
        guard let there else { return why }
        await model.runSequence([.transitionSet(kind: .wipe, [.file(there, name: MediaFiles.name(picture)), .direction(.right)])])
        return nil
    }
}
