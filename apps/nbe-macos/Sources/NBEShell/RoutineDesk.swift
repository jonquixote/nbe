import Foundation
import NBEProtocol

// Routines on the board (v0.4.46 row 72; sheet 3 C1, C3, C4): one key that does
// several things. What a key says and does, a step in the operator's words, what
// can be added to one, and the row that is there whatever the library shows:
// what goes by itself, and the press that stops it. The views only draw it.

public enum RoutineDesk {
    public typealias Routine = ShowStateView.Routine
    public typealias Step = Routine.Step
    public typealias When = Routine.When

    // MARK: A key

    /// A press runs it; while it runs, a press stops it where it is.
    public static func press(_ r: Routine) -> ShellCommand { r.now == nil ? .routineRun(id: r.id) : .routineStop(id: r.id) }

    /// What the key says under its name.
    public static func line(_ r: Routine, show: ShowStateView?, inputs: [InputRow], now: Date = Date(), locale: Locale = .current) -> String {
        if let at = r.now {
            let left = at.untilMs.map { Int(($0 / 1000 - now.timeIntervalSince1970).rounded(.up)) } ?? 0
            return "\(at.step + 1) of \(r.steps.count)" + (left > 0 ? ", waits \(BoardTime.clock(left))" : "")
        }
        if let s = r.stopped { return "Stopped at step \(s.step + 1)" }
        if let w = r.when { return (w.off == true ? "Not now: " : "") + when(w, show: show, inputs: inputs, locale: locale) }
        return r.steps.isEmpty ? "Nothing in it yet" : "\(r.steps.count) step\(r.steps.count == 1 ? "" : "s")"
    }

    // MARK: Words

    /// When it begins by itself.
    public static func when(_ w: When, show: ShowStateView?, inputs: [InputRow], locale: Locale = .current) -> String {
        switch w.kind {
        case .clock: "At \(time(w.at ?? "", locale: locale))"
        case .started: "\(BoardTime.clock((w.afterMs ?? 0) / 1000)) after START"
        case .onAir: "With \(scene(w.itemRef, show))"
        case .ended: "After \(scene(w.itemRef, show))"
        case .guest: w.guestId.map { "When \(guest($0, inputs)) joins" } ?? "When a guest joins"
        }
    }

    /// "20:00" as this Mac writes a time of day.
    public static func time(_ at: String, locale: Locale = .current) -> String {
        let p = at.split(separator: ":").compactMap { Int($0) }
        guard p.count == 2, let day = Calendar.current.date(bySettingHour: p[0], minute: p[1], second: 0, of: Date()) else { return at }
        let f = DateFormatter()
        f.locale = locale
        f.setLocalizedDateFormatFromTemplate("jmm")
        return f.string(from: day)
    }

    /// A time of day as it is typed: 20:00, 8:30 pm, 8pm, 2030. Nil for none.
    public static func clock(_ typed: String) -> String? {
        var t = typed.lowercased().filter { !$0.isWhitespace && $0 != "." }
        let half = ["am", "pm"].first { t.hasSuffix($0) }
        if half != nil { t.removeLast(2) }
        var p = t.split(separator: ":", omittingEmptySubsequences: false).map(String.init)
        if p.count == 1, p[0].count > 2 { p = [String(p[0].dropLast(2)), String(p[0].suffix(2))] }
        // A bare hour is a time only with its half of the day.
        if p.count == 1, half != nil { p.append("00") }
        guard p.count == 2, p[1].count == 2, var h = Int(p[0]), let m = Int(p[1]), (0..<60).contains(m) else { return nil }
        if let half {
            guard (1...12).contains(h) else { return nil }
            h = h % 12 + (half == "pm" ? 12 : 0)
        }
        return (0..<24).contains(h) ? String(format: "%02d:%02d", h, m) : nil
    }

    /// So long after START SHOW, as it is typed: minutes, or 1:30. In ms.
    public static func after(_ typed: String) -> Int? {
        let p = typed.trimmingCharacters(in: .whitespaces).split(separator: ":", omittingEmptySubsequences: false).map { Int($0) }
        guard (1...3).contains(p.count), p.allSatisfy({ $0.map { $0 >= 0 } ?? false }) else { return nil }
        let s = p.count == 1 ? p[0]! * 60 : p.reduce(0) { $0 * 60 + $1! }
        return (1...86_400).contains(s) ? s * 1000 : nil
    }

    /// How long a step waits after the one before it.
    public static func wait(_ ms: Int?) -> String {
        guard let ms, ms > 0 else { return "at once" }
        if ms >= 60_000 { return "after \(BoardTime.clock(ms / 1000))" }
        return "after " + (ms % 1000 == 0 ? "\(ms / 1000) s" : String(format: "%.1f s", Double(ms) / 1000))
    }

    /// The same, short enough for a step's own line; nil for none.
    public static func short(_ ms: Int?) -> String? {
        guard let ms, ms > 0 else { return nil }
        return String(wait(ms).dropFirst("after ".count))
    }

    /// The waits a step's key offers, in ms.
    public static let waits = [0, 500, 1000, 2000, 3000, 5000, 8000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000]

    private static func scene(_ item: String?, _ show: ShowStateView?) -> String {
        item.map { RunningOrder.name($0, show: show) ?? "a scene that is gone" } ?? "the Preview"
    }

    private static func guest(_ id: String, _ inputs: [InputRow]) -> String { inputs.first { $0.id == "guest:\(id)" }?.name ?? "Guest" }

    /// A step in the operator's words: what it does, and to what. `names` are
    /// the operator's own, kept by the show's `package`.
    public static func words(_ s: Step, show: ShowStateView?, inputs: [InputRow], names: [String: String] = [:], package: String? = nil) -> String {
        let p = s.payload
        let text = { (key: String) in p[key]?.string }
        let on = { (key: String) in p[key]?.bool }
        switch s.command {
        case "preview.set": return "Preview: \(scene(text("itemRef"), show))"
        case "preview.play": return on("playing") == false ? "The Preview\u{2019}s video waits" : "The Preview\u{2019}s video plays"
        case "view.cut": return "Cut to \(scene(text("itemRef"), show))"
        case "view.take":
            let way = text("transition").flatMap(ShellCommand.Transition.init(rawValue:)).map { TransitionChoice(kind: $0, durationFrames: p["durationFrames"]?.number.map { Int($0) }).label(rate: rate) }
            return "\(way ?? "The scene\u{2019}s own transition") to the View"
        case "view.ftb": return on("on") == false ? "Back from black" : "Fade to black"
        case "element.set", "element.toggle":
            let id = text("elementId") ?? "", name = names[InputNames.element(id, show: package)] ?? SoundName.of(id)
            let shown = p["patch"]?["visible"]?.bool ?? on("visible")
            return shown.map { "\($0 ? "Show" : "Hide") \(name)" } ?? "Change \(name)"
        case "slides.step":
            let by = p["by"]?.number ?? 1
            return "\(SoundName.of(text("elementId") ?? "")): " + (p["assetId"] != nil ? "a picture" : by < 0 ? "picture before" : "next picture")
        case "graphic.show", "graphic.update": return "Graphic: \(graphic(p, show) ?? "words")"
        case "graphic.hide": return "Graphic away" + (template(text("templateId"), show).map { ": \($0)" } ?? "")
        case "breaking.show": return "BREAKING: \(text("headline") ?? "")"
        case "breaking.hide": return "Breaking away"
        case "overlay.show": return "\(OverlayLabel.of(text("overlayId") ?? "")) on"
        case "overlay.hide": return "\(OverlayLabel.of(text("overlayId") ?? "")) off"
        case "ticker.setSource": return "Ticker: " + (["manual": "my lines", "rss": "the news", "mixed": "both"][text("source") ?? ""] ?? "its lines")
        case "ticker.override": return "Ticker: \(p["items"]?.array?.first?["text"]?.string ?? "no lines of mine")"
        case "ticker.clearOverride": return "Ticker: my lines off"
        case "ticker.set": return on("paused").map { $0 ? "Ticker stands" : "Ticker goes on" } ?? "Ticker: how it goes"
        case "captions.set":
            let at = text("at").map { $0 == "top" ? "at the top" : "at the foot" }
            let hear = on("hear").map { $0 ? "of what I say" : "without what I say" }
            return "Captions " + [on("on").map { $0 ? "on" : "off" }, at, hear].compactMap { $0 }.joined(separator: ", ")
        case "soundboard.play": return "Sound: \(SoundName.of(text("assetId") ?? ""))"
        case "soundboard.stop": return "Stop \(text("assetId").map(SoundName.of) ?? "a sound")"
        case "soundboard.stopAll": return "Every sound stops"
        case "audio.bus.set":
            let who = bus(p, inputs)
            if let muted = on("muted") { return "\(who) \(muted ? "muted" : "open")" }
            return p["gainDb"]?.number.map { "\(who) to \(Fader.readout($0))" } ?? who
        case "audio.sceneLevel.set": return "This scene\u{2019}s sounds" + (p["gainDb"]?.number.map { " to \(Fader.readout($0))" } ?? " as every scene\u{2019}s")
        case "audio.duck": return on("enabled") == false ? "Music back up" : "Music down"
        case "guest.mute": return "\(guest(text("guestId") ?? "", inputs)) \(on("muted") == false ? "open" : "muted")"
        case "guest.backstage": return on("backstage") == false ? "Let \(guest(text("guestId") ?? "", inputs)) in" : "\(guest(text("guestId") ?? "", inputs)) backstage"
        case "guest.message":
            let who = guest(text("guestId") ?? "", inputs), words = text("text") ?? ""
            return words.isEmpty ? "Nothing on \(who)\u{2019}s screen" : "To \(who): \(words)"
        case "marker.add": return "Mark this moment"
        case "record.start": return "Start recording"
        default: return s.command
        }
    }

    /// The show's frames a second, as the board counts a transition's length.
    private static let rate = 30

    private static func graphic(_ p: [String: JSONValue], _ show: ShowStateView?) -> String? {
        guard let f = p["fields"]?.object else { return nil }
        let t = show?.templates?.first { $0.id == p["templateId"]?.string }
        let order = t.map { GraphicControl.fields($0).map(\.name) } ?? f.keys.sorted()
        return order.lazy.compactMap { f[$0]?.string }.first { !$0.isEmpty }
    }

    private static func template(_ id: String?, _ show: ShowStateView?) -> String? {
        show?.templates?.first { $0.id == id }.map { SoundName.of(GraphicControl.title($0).lowercased()) }
    }

    private static func bus(_ p: [String: JSONValue], _ inputs: [InputRow]) -> String {
        if let g = p["guestId"]?.string { return guest(g, inputs) }
        if let b = p["browserId"]?.string { return inputs.first { $0.id == "browser:\(b)" }?.name ?? "Web page" }
        return switch p["bus"]?.string {
        case "mic": inputs.first { $0.id == "mic" }?.name ?? "Microphone"
        case "guest": "Guests"
        case "guestReturn": "What guests hear"
        case "music": "Music"
        case "sfx": "All sounds"
        case "clip": "Videos"
        case "master": "The show\u{2019}s sound"
        case let b: SoundName.of(b ?? "sound")
        }
    }

    // MARK: What can be added

    public struct Choice: Equatable, Sendable, Identifiable {
        public let words: String
        public let step: Step
        public var id: String { words }
    }
    /// A heading of the ADD menu, and what is under it.
    public struct Group: Equatable, Sendable, Identifiable {
        public let title: String
        public let choices: [Choice]
        public var id: String { title }
    }

    /// Everything that can be a step without a word typed, by what it is done
    /// to. What needs words is done once under WATCH ME. `bySelf`: one that
    /// begins by itself, which lets no guest in (v0.4.46 row 92).
    public static func choices(show: ShowStateView?, pages: [GraphicPage], inputs: [InputRow], bySelf: Bool = false) -> [Group] {
        let items = show?.rundown?.items ?? [], templates = (show?.templates ?? []).filter { $0.kind != "ticker" }
        let guests = (show?.guestIds ?? []).map { ($0, guest($0, inputs)) }
        func group(_ title: String, _ commands: [ShellCommand?], words: ((ShellCommand) -> String)? = nil) -> Group {
            var seen = Set<String>()
            return Group(title: title, choices: commands.compactMap { $0 }.compactMap { c in
                let step = Step(c), said = words?(c) ?? self.words(step, show: show, inputs: inputs)
                // Two scenes of one name are one line each: the first is meant.
                return seen.insert(said).inserted ? Choice(words: said, step: step) : nil
            })
        }
        return [
            group("Scene to the Preview", items.map { .previewSet(itemRef: $0.id) }) { c in if case .previewSet(let id) = c { scene(id, show) } else { "" } },
            group("Preview to the View", TransitionSwitches.of(show).map(\.take)) { c in
                if case .take(let kind, let frames, _) = c { TransitionChoice(kind: kind, durationFrames: frames).label(rate: rate) } else { "" }
            },
            group("Cut to a Scene", items.map { .cut(itemRef: $0.id) }) { c in if case .cut(let id, _) = c { scene(id, show) } else { "" } },
            group("Graphic", pages.map { page in templates.first { $0.id == page.templateId }.flatMap { GraphicControl.show($0, values: page.values) } } + templates.map(GraphicControl.hide)),
            group("Overlay", (show?.overlays ?? []).flatMap { [.overlayShow(overlayId: $0), .overlayHide(overlayId: $0)] }),
            group("Sound", (show?.sounds ?? []).map { .soundboardPlay(assetId: $0) } + [.soundboardStopAll]),
            group("Mute and Open", [.audioBusMute(bus: "mic", muted: true), .audioBusMute(bus: "mic", muted: false)]
                + guests.flatMap { [.guestMute(guestId: $0.0, muted: true), .guestMute(guestId: $0.0, muted: false)] }
                + guests.flatMap { [bySelf ? nil : .guestBackstage(guestId: $0.0, backstage: false), .guestBackstage(guestId: $0.0, backstage: true)] }
                + [.audioBusMute(bus: "music", muted: true), .audioBusMute(bus: "music", muted: false)]),
            group("Ticker", show?.ticker == nil ? [] : [.tickerSource(.manual), .tickerSource(.rss), .tickerSource(.mixed), .tickerSet(.paused(true)), .tickerSet(.paused(false))]),
            group("Captions", [.captionsSet(on: true), .captionsSet(on: false), .captionsSet(at: "top"), .captionsSet(at: "foot")]),
            group("The Show", [.viewFtb(on: true), .viewFtb(on: false), .recordStart(outputId: nil)]),
        ].filter { !$0.choices.isEmpty }
    }

    // MARK: Changes

    public static func add(_ step: Step, to r: Routine) -> ShellCommand? { r.steps.count < most ? .routineSet(id: r.id, steps: r.steps + [step]) : nil }

    /// The most steps of one, and the most of them in a show (§16.10a).
    public static let most = 30, routines = 40

    public static func out(_ i: Int, of r: Routine) -> ShellCommand {
        .routineSet(id: r.id, steps: r.steps.enumerated().filter { $0.offset != i }.map(\.element))
    }

    public static func wait(_ ms: Int, _ i: Int, of r: Routine) -> ShellCommand {
        var steps = r.steps
        steps[i].afterMs = ms > 0 ? ms : nil
        return .routineSet(id: r.id, steps: steps)
    }

    /// The step one place earlier or later; nil at the end there is.
    public static func move(_ i: Int, by: Int, of r: Routine) -> ShellCommand? {
        var steps = r.steps
        guard steps.indices.contains(i), steps.indices.contains(i + by) else { return nil }
        steps.swapAt(i, i + by)
        return .routineSet(id: r.id, steps: steps)
    }

    /// The same, not beginning it for now; or beginning it again.
    public static func notNow(_ w: When) -> When {
        var w = w
        w.off = w.off == true ? nil : true
        return w
    }

    // MARK: The row that is always there

    /// What the foot of the library says while something could go, or goes, by
    /// itself, runs, or is watched; nil for nothing to say.
    public struct Foot: Equatable, Sendable {
        /// Whether what goes by itself may; nil where nothing would.
        public let itself: Bool?
        public let words: String
        /// The press that ends what goes on now.
        public let end: End?
        public enum End: Equatable, Sendable {
            case stop(ShellCommand)
            /// That was it: what was seen is kept.
            case done
        }
    }

    public static func foot(_ r: ShowStateView.Routines?, show: ShowStateView?, inputs: [InputRow]) -> Foot? {
        guard let r else { return nil }
        let own = r.list.filter { $0.when != nil && $0.when?.off != true }, running = r.list.filter { $0.now != nil }
        let itself: Bool? = r.held ? false : own.isEmpty ? nil : true
        if let w = r.watching {
            return Foot(itself: itself, words: w.steps.last.map { "Step \(w.steps.count). \(words($0, show: show, inputs: inputs))" } ?? "Watching: do it once", end: .done)
        }
        if let one = running.first {
            return Foot(itself: itself, words: running.count > 1 ? "\(running.count) routines run" : "\(one.name), \(one.now!.step + 1) of \(one.steps.count)",
                        end: .stop(.routineStop(id: running.count > 1 ? nil : one.id)))
        }
        guard let itself else { return nil }
        return Foot(itself: itself, words: itself ? own.count == 1 ? own[0].name : "\(own.count) routines" : "Nothing begins by itself", end: nil)
    }
}
