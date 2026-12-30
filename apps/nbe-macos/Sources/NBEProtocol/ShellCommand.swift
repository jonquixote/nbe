import Foundation

/// Every command the shell can send: its whole binding to §16. The parity
/// tests run each case against the exported catalog, so a §16 change that
/// breaks a binding fails at test time, never at showtime (Prompt 13 step 3).
public enum ShellCommand: Equatable, Sendable {
    // 16.1 show
    /// `reload`: in place of the show already loaded, which the control plane
    /// otherwise refuses to replace.
    case showLoad(packagePath: String, reload: Bool = false)
    case showPreflight
    case showStart
    /// v0.4.46 row 44: START for a show that has warnings, all the same.
    case showStartAnyway
    case showStop(force: Bool)
    /// v0.4.46 row 21: the show's planned length in house frames, which the
    /// timing lane counts back to; nil returns to the manifest's.
    case showLength(frames: Int?)
    /// PROPOSAL (finding 1): not in SPEC v0.4 §16; the draft's control plane has it.
    case getState
    // 16.2 view/preview
    case previewSet(itemRef: String)
    /// v0.4.46 row 4: run the Preview's clip from its cue, or pause it.
    case previewPlay(playing: Bool)
    /// v0.4.46 row 9: the T-bar at `position`, 0 (top) to 1 (bottom). The
    /// first move off the top brings the Preview in as a take the hand
    /// holds, by the switch in force (`transition`, `durationFrames`); the
    /// control plane reads those only then.
    /// `letGo` (v0.4.46 row 80): the hand has left the bar there: before half
    /// the picture goes back by itself, from half on it is finished.
    case viewTbar(position: Double, transition: Transition?, durationFrames: Int?, letGo: Bool = false)
    /// `anyway` (v0.4.46 row 73): though the camera or the guest that is all
    /// of its picture is not there, which puts the slate up.
    case take(transition: Transition, durationFrames: Int?, anyway: Bool = false)
    /// v0.4.46 row 10: the Preview on air by a transition preset of the
    /// package (a scene's own, or a pair's): the control plane resolves its
    /// kind, length, wipe edge or sting clip.
    case takePreset(preset: String, anyway: Bool = false)
    case cut(itemRef: String, anyway: Bool = false)
    // 16.4: an item that played (DONE, MISSING, ERROR) back to READY, so a
    // scene that aired can be picked again (board v3, 2026-12-19).
    case itemReset(itemId: String)
    // 16.5 element/graphic
    /// v0.4.46 row 22: `scope` a scene, for that scene's own change.
    case elementToggle(elementId: String, scope: String? = nil, visible: Bool?)
    /// v0.4.46 row 22-23: an element's visibility, opacity or box, in one
    /// scene (`scope`) or in every scene. It gets there `over` so many frames
    /// (row 65), or at once.
    case elementSet(elementId: String, scope: String?, visible: Bool? = nil, opacity: Double? = nil, box: ShowStateView.Box? = nil,
                    crop: ShowStateView.Crop? = nil, wall: WallChange? = nil, effects: [ShowStateView.Effect: Double]? = nil,
                    sound: SoundChange? = nil, entrance: EntranceChange? = nil, frame: FrameChange? = nil, chart: ChartChange? = nil,
                    atEnd: ShowStateView.AtEnd? = nil, over: Int? = nil)
    /// v0.4.46 row 62: a slideshow one picture on or back, or to one of them,
    /// in the scene `scope` where that is on a monitor.
    case slidesStep(elementId: String, scope: String? = nil, SlidesStep)
    /// A template's graphic on air (a lower third), its fields as text.
    /// `seconds`: it goes by itself after them (v0.4.46 row 34).
    case graphicShow(templateId: String, fields: [String: String], seconds: Double? = nil)
    /// Every graphic of a template off air.
    case graphicHide(templateId: String)
    case breakingShow(headline: String, subhead: String?, seconds: Double? = nil)
    case breakingHide
    // 16.6 overlay: a package's overlay (the logo, the ticker, the clock) on
    // or off the View.
    case overlayShow(overlayId: String)
    case overlayHide(overlayId: String)
    // 16.7 ticker: the operator's own lines, in place of those there are or
    // beside them; whose lines go (v0.4.46 row 71); a headline left out or put
    // back; how it goes; the feeds.
    case tickerOverride(items: [TickerLine], mode: TickerMode = .replace)
    case tickerSource(ShowStateView.Ticker.Source)
    case tickerSkip(id: String, skipped: Bool)
    case tickerSet(TickerChange)
    /// Whether the captions go out in the stream, and at its top or its foot
    /// (v0.4.46 row 83), and whether what the operator says is written down
    /// for them (row 85); what is nil stays as it is.
    case captionsSet(on: Bool? = nil, at: String? = nil, hear: Bool? = nil)
    /// A feed that is new is followed with `on` nil.
    case tickerFeedSet(url: String, on: Bool? = nil)
    case tickerFeedRemove(url: String)
    case tickerRefresh
    // 16.10a routines (v0.4.46 row 72): one that is new without an `id`; what
    // is nil stays as it is.
    case routineSet(id: String? = nil, name: String? = nil, steps: [ShowStateView.Routine.Step]? = nil, when: RoutineWhen? = nil)
    case routineRemove(id: String)
    case routineRun(id: String)
    /// Every one that runs, without an `id`.
    case routineStop(id: String? = nil)
    /// What the operator does from now is a routine's: a new one, or `id`'s.
    case routineWatch(on: Bool, id: String? = nil)
    /// 16.10: nothing begins by itself while it is held.
    case automationHold(Bool)
    // 16.9 guest: a guest's media in (`guest.connect`, from the media
    // server's path in `whipUrl`), out, muted; and a link that admits the
    // guest's WHIP publish (§9.6.1).
    case guestConnect(guestId: String, whipUrl: String, name: String? = nil)
    /// What the viewers read of a guest who sends no picture; "" is nothing.
    case guestName(guestId: String, name: String)
    case guestDisconnect(guestId: String)
    case guestMute(guestId: String, muted: Bool)
    /// v0.4.46 row 92: heard by nobody but whoever talks to them, or in the show.
    case guestBackstage(guestId: String, backstage: Bool)
    /// v0.4.46 row 93: words on the guest's own page; "" takes them away.
    case guestMessage(guestId: String, text: String)
    /// Opened for as long as a hand is on the key (v0.4.46 row 52): the
    /// control plane mutes them again if this board goes away.
    case guestHoldOpen(guestId: String)
    /// v0.4.46 row 19: `trusted` mints a `direct` link (the guest may learn
    /// this Mac's address); otherwise `relay`, the address hidden.
    case guestLink(guestId: String, trusted: Bool = false)
    /// v0.4.46 row 11: the mic talks to `guestId`, or to every guest when
    /// nil, off the air; `on: false` ends the talk.
    case audioTalkback(on: Bool, guestId: String?)
    // 16.9a (v0.4.46 row 28): a web page of the show opened at an address,
    // steered, and closed.
    case browserOpen(browserId: String, url: String)
    case browserControl(browserId: String, action: PageAction)
    case browserClose(browserId: String)
    /// 16.9b (v0.4.46 row 39): the camera or the microphone an input has
    /// (a device's id, `auto`, `none`), or whether its picture is mirrored.
    case inputSet(input: String, device: String? = nil, mirror: Bool? = nil)
    /// v0.4.46 row 56: one thing about how the microphone sounds.
    case micSound(MicSound)
    /// 16.9c (v0.4.46 row 51): whether the show is a camera in other programs.
    case webcamSet(on: Bool)
    /// 16.14 (v0.4.46 row 42): a place the stream goes to (`youtube`,
    /// `twitch`, `custom`), switched on or off, or given its stream key and
    /// (custom) its server's address. An empty one takes it away.
    case streamPlaceSet(place: String, on: Bool? = nil, key: String? = nil, url: String? = nil)
    /// 16.14a (v0.4.46 row 48): whose chat is read (`youtube`, `twitch`); an
    /// empty channel leaves it. YouTube's is read with a `key`, given once; an
    /// empty one forgets it.
    case chatSet(place: String, channel: String, key: String? = nil)

    // 16.4a the running order (v0.4.46 row 30). `before` is the item it goes
    // in front of; nil is the end.
    case rundownMove(itemId: String, before: String?)
    case rundownSkip(itemId: String, skip: Bool)
    /// Another airing of an item, or of a scene, with a graphic of its own.
    case rundownAdd(Added, before: String?, graphic: ItemGraphic? = nil)
    /// v0.4.46 row 34: a graphic that comes in with an item and goes with it;
    /// nil words take the template's off it.
    case rundownGraphic(itemId: String, templateId: String, fields: [String: String]?, seconds: Double? = nil)
    case rundownRemove(itemId: String)
    /// v0.4.46 row 37: a scene's name, or what is in it, the lowest first.
    case sceneSet(sceneId: String, name: String? = nil, elements: [SceneContent]? = nil)
    /// v0.4.46 row 44: files the board put in the show's media folder, each in
    /// the place of one the show was opened without.
    case assetSet(files: [FoundFile])
    /// v0.4.46 row 61: how the key of a transition goes; with nothing said,
    /// as the show was written.
    case transitionSet(kind: Transition, [TransitionSetting])
    /// The show as it was written.
    case rundownRestore
    case editUndo
    case editRedo

    /// A file for `assetSet`: the asset it is from now on, its name in the
    /// show's media folder, and what it is called.
    public struct FoundFile: Equatable, Sendable {
        public let assetId: String
        public let file: String
        public let name: String
        public init(assetId: String, file: String, name: String) {
            self.assetId = assetId
            self.file = file
            self.name = name
        }
    }

    public struct ItemGraphic: Equatable, Sendable {
        public let templateId: String
        public let fields: [String: String]
        public let seconds: Double?
        public init(templateId: String, fields: [String: String], seconds: Double? = nil) {
            self.templateId = templateId
            self.fields = fields
            self.seconds = seconds
        }

        var payload: [String: JSONValue] {
            ["templateId": .string(templateId), "fields": .object(fields.mapValues { .string($0) })].with(seconds: seconds)
        }
    }

    /// What `rundown.add` adds.
    public enum Added: Equatable, Sendable {
        case item(String)
        case scene(String)
        /// v0.4.46 row 36: a file the board put in the show's media folder,
        /// and what it is called.
        case file(String, name: String)
        /// v0.4.46 row 37: a scene made here, and what is in it, the lowest first.
        case made(name: String, [SceneContent])
        /// v0.4.46 row 68: the scenes of a story, one after the other.
        case story([StoryScene])

        var payload: [String: JSONValue] {
            switch self {
            case .item(let id): ["itemId": .string(id)]
            case .scene(let id): ["sceneId": .string(id)]
            case .file(let file, let name): ["file": .string(file), "name": .string(name)]
            case .made(let name, let elements): ["scene": .object(["name": .string(name), "elements": .array(elements.map(\.payload))])]
            case .story(let scenes): ["scenes": .array(scenes.map(\.payload))]
            }
        }
    }

    /// A scene of a story, and the graphic it comes with.
    public enum StoryScene: Equatable, Sendable {
        /// One the show has, shown again.
        case has(String, graphic: ItemGraphic?)
        case made(name: String, [SceneContent], graphic: ItemGraphic?)

        var payload: JSONValue {
            let (scene, graphic): ([String: JSONValue], ItemGraphic?) = switch self {
            case .has(let id, let graphic): (["sceneId": .string(id)], graphic)
            case .made(let name, let elements, let graphic): (["name": .string(name), "elements": .array(elements.map(\.payload))], graphic)
            }
            return .object(scene.merging(graphic.map { ["graphic": .object($0.payload)] } ?? [:]) { a, _ in a })
        }
    }

    /// Something in a scene (v0.4.46 row 37), as a command names it.
    public indirect enum SceneContent: Equatable, Sendable {
        /// What is in the scene now, by its id.
        case has(String)
        /// A group that is in the scene now, with these in it from now on.
        case holds(String, [String])
        /// These, which are in the scene, as one group.
        case group([String])
        /// Something new, by what it shows; with no box, over the whole picture.
        case source(SourceKind, String, box: ShowStateView.Box?)
        /// A file the board put in the show's media folder, and what it is called.
        case file(String, name: String, box: ShowStateView.Box?)
        /// Pictures one after the other (v0.4.46 row 62), and one that is in
        /// the scene now, going another way or with other pictures.
        case slideshow([Picture], box: ShowStateView.Box?)
        case slides(String, SlidesChange)
        /// A video that comes with its sound off, to be talked over (row 68).
        case quiet(SceneContent)
        /// A video or a picture behind somebody (v0.4.46 row 86): it covers the
        /// whole View, and a video goes round without a sound.
        case behind(SceneContent, video: Bool)
        /// Something new in a frame (v0.4.46 row 69), and words alone in one.
        case framed(SceneContent, FrameChange)
        case card(FrameChange, box: ShowStateView.Box?)

        var payload: JSONValue {
            switch self {
            case .has(let id): .object(["id": .string(id)])
            case .holds(let id, let children): .object(["id": .string(id), "children": .array(children.map(JSONValue.string))])
            case .group(let children): .object(["group": .array(children.map(JSONValue.string))])
            case .source(let kind, let id, let box): .object(["source": .object(["kind": .string(kind.rawValue), "id": .string(id)])].with(box: box))
            case .file(let file, let name, let box): .object(["file": .string(file), "name": .string(name)].with(box: box))
            case .slideshow(let pictures, let box): .object(["slides": SlidesChange(pictures: pictures).payload].with(box: box))
            case .slides(let id, let change): .object(["id": .string(id), "slides": change.payload])
            case .quiet(let content): content.payload(with: ["audio": .object(["muted": .bool(true)])])
            case .behind(let content, let video):
                content.payload(with: ["fill": .bool(true)].merging(video ? ["audio": .object(["muted": .bool(true)]), "atEnd": .string("again")] : [:]) { a, _ in a })
            case .framed(let content, let frame): content.payload(with: ["frame": .object(frame.json)])
            case .card(let frame, let box): .object(["frame": .object(frame.json)].with(box: box))
            }
        }

        private func payload(with more: [String: JSONValue]) -> JSONValue {
            guard case .object(let fields) = payload else { return payload }
            return .object(fields.merging(more) { a, _ in a })
        }
    }

    /// What an `element.set` changes, by the parts of its patch: two that
    /// change different things of an element both count.
    public var changes: String {
        guard case .elementSet = self, case .object(let patch)? = payload["patch"] else { return "" }
        return patch.keys.sorted().map { key in
            guard key != "transform", case .object(let parts)? = patch[key] else { return key }
            return key + parts.keys.sorted().map { ".\($0)" }.joined()
        }.joined(separator: " ")
    }

    /// A picture of a slideshow: one the show has, or a file the board put in
    /// the show's media folder.
    public enum Picture: Equatable, Sendable {
        case has(String)
        case file(String, name: String)

        fileprivate var payload: JSONValue {
            switch self {
            case .has(let id): .object(["assetId": .string(id)])
            case .file(let file, let name): .object(["file": .string(file), "name": .string(name)])
            }
        }
    }

    /// What a press changes about a slideshow; what it does not name stays as it is.
    public struct SlidesChange: Equatable, Sendable {
        /// All of them, in their order.
        public var pictures: [Picture]?
        public var seconds: Double?
        /// cut, mix, slide.
        public var change: String?
        public var loop: Bool?
        public var hideWhenDone: Bool?
        public var byHand: Bool?
        public var fill: Bool?
        public init(pictures: [Picture]? = nil, seconds: Double? = nil, change: String? = nil, loop: Bool? = nil, hideWhenDone: Bool? = nil,
                    byHand: Bool? = nil, fill: Bool? = nil) {
            self.pictures = pictures
            self.seconds = seconds
            self.change = change
            self.loop = loop
            self.hideWhenDone = hideWhenDone
            self.byHand = byHand
            self.fill = fill
        }

        fileprivate var payload: JSONValue {
            .object([
                "pictures": pictures.map { .array($0.map(\.payload)) }, "seconds": seconds.map { .number($0) }, "change": change.map { .string($0) },
                "loop": loop.map { .bool($0) }, "hideWhenDone": hideWhenDone.map { .bool($0) }, "byHand": byHand.map { .bool($0) }, "fill": fill.map { .bool($0) },
            ].compactMapValues { $0 })
        }
    }

    public enum SlidesStep: Equatable, Sendable {
        /// 1 on, -1 back.
        case by(Int)
        case picture(String)
    }

    public enum SourceKind: String, CaseIterable, Equatable, Sendable {
        case camera, guest, browser, screen, media, scene
    }

    /// What `browser.control` asks of a page.
    public enum PageAction: String, CaseIterable, Equatable, Sendable {
        case back, forward, reload, fill, unfill, seeThrough, solid, bigger, smaller, showControls, hideControls, hear, choose
    }

    /// The uses a board-minted guest link carries (`LINK_USES_MAX`).
    public static let browserLinkUses = 20
    // 16.2: fade the View to black and back.
    case viewFtb(on: Bool)
    // 16.8 soundboard
    case soundboardPlay(assetId: String)
    case soundboardStopAll
    /// One sound stopped (board v3: a playing sound is a temporary element
    /// with its own STOP).
    case soundboardStop(assetId: String)
    /// 16.8: a bus muted or unmuted (board v3: the microphone's MUTE).
    case audioBusMute(bus: String, muted: Bool)
    /// `guestHoldOpen`, of a bus.
    case audioBusHoldOpen(bus: String)
    /// 16.8: a bus's level, dB (board v3: a fader, sheet 2 A1). With a
    /// guest, `guest` is that guest's own level and `guestReturn` what they
    /// hear (v0.4.46 row 8).
    case audioBusGain(bus: String, gainDb: Double, guestId: String? = nil)
    /// v0.4.46 row 17: the library's (the `sfx` bus's) level in one item, dB;
    /// nil puts the item back on every scene's level.
    case audioSceneLevel(itemId: String, gainDb: Double?)

    /// v0.4.46 row 45: one web page's own level, dB, and its mute. Both last
    /// as long as the page is open.
    case audioPageGain(browserId: String, gainDb: Double)
    case audioPageMute(browserId: String, muted: Bool)

    /// A fader's key as its level command: `mic` is the mic bus, `guest:g1`
    /// guest g1's own level and `browser:web` that page's, the key the
    /// control plane keeps it under.
    public static func level(_ key: String, gainDb: Double) -> ShellCommand {
        guard let colon = key.firstIndex(of: ":") else { return .audioBusGain(bus: key, gainDb: gainDb) }
        let (of, id) = (String(key[..<colon]), String(key[key.index(after: colon)...]))
        return of == "browser" ? .audioPageGain(browserId: id, gainDb: gainDb) : .audioBusGain(bus: of, gainDb: gainDb, guestId: id)
    }
    /// v0.4.32: the operator's one-click switch for a master dynamics
    /// processor, `compressor` (off is a bypass) or `autoLevel`.
    case dynamicsSet(processor: DynamicsProcessor, active: Bool)
    /// v0.4.34: the operator's runtime compressor control, over the settings
    /// in force: a preset, any parameter, or both.
    case compressorSet(CompressorChange)
    /// v0.4.46 row 55: music goes this far down by itself while somebody
    /// speaks; nil never.
    case underVoice(depthDb: Double?)
    /// v0.4.35: the master spectrum analyzer on or off (off by default).
    case analyzerSet(active: Bool)
    // 16.14 outputs
    case recordStart(outputId: String?)
    case recordStop
    /// v0.4.46 row 14: `delaySeconds` puts the audience that far behind
    /// (0: live; at most 60).
    case streamStart(outputId: String?, delaySeconds: Int = 0)
    case streamStop
    /// v0.4.46 row 14: DUMP. What the stream's delay holds never airs.
    case streamDump
    /// The slate to air, or off again (v0.4.46 row 73): what was on air under
    /// it is there as it was.
    case viewFallback(on: Bool = true, reason: String? = nil)
    // 16.15 system
    case status
    /// `levels`: the fast levels as well (v0.4.46 row 26).
    case telemetrySubscribe(intervalMs: Int, levels: Bool = false, chat: Bool = false)

    public enum TransitionSetting: Equatable, Sendable {
        case durationFrames(Int), direction(Side), shape(Shape), softness(Double), color(String)
        /// A picture of the show, by its asset.
        case picture(String)
        /// One the board put in the show's media folder, and what it is called.
        case file(String, name: String)
        /// The way it runs: `right` begins at the left.
        public enum Side: String, CaseIterable, Sendable { case right, left, down, up }
        public enum Shape: String, CaseIterable, Sendable { case edge, diagonal, circle, clock, doors, blinds }

        var field: (String, JSONValue) {
            switch self {
            case .durationFrames(let n): ("durationFrames", .number(Double(n)))
            case .direction(let side): ("direction", .string(side.rawValue))
            case .shape(let shape): ("shape", .string(shape.rawValue))
            case .softness(let part): ("softness", .number(part))
            case .color(let hex): ("color", .string(hex))
            case .picture(let asset): ("picture", .object(["assetId": .string(asset)]))
            case .file(let file, let name): ("picture", .object(["file": .string(file), "name": .string(name)]))
            }
        }
    }
    public enum Transition: String, CaseIterable, Sendable { case cut, mix, wipe, sting, move, slide, swipe, dip, dve }
    public enum MicSound: Equatable, Sendable {
        case hissOff(Bool), tone(Tone), even(Even)
        public enum Tone: String, CaseIterable, Sendable { case natural, clear, warm }
        public enum Even: String, CaseIterable, Sendable { case off, gentle, firm }
    }
    public enum DynamicsProcessor: String, CaseIterable, Sendable { case compressor, autoLevel }
    /// The compressor's presets (v0.4.29, v0.4.33): starting points, not tuned.
    public static let compressorPresets = ["gentle", "medium", "strong", "voiceSoft", "voice", "voiceLoud", "instruments", "off"]
    public struct CompressorChange: Equatable, Sendable {
        public var preset: String?
        public var thresholdDbfs: Double?
        public var ratio: Double?
        public var kneeDb: Double?
        public var attackMs: Double?
        public var releaseMs: Double?
        public init(preset: String? = nil, thresholdDbfs: Double? = nil, ratio: Double? = nil, kneeDb: Double? = nil,
                    attackMs: Double? = nil, releaseMs: Double? = nil) {
            self.preset = preset
            self.thresholdDbfs = thresholdDbfs
            self.ratio = ratio
            self.kneeDb = kneeDb
            self.attackMs = attackMs
            self.releaseMs = releaseMs
        }
        var payload: [String: JSONValue] {
            var p: [String: JSONValue] = [:]
            if let v = preset { p["preset"] = .string(v) }
            if let v = thresholdDbfs { p["thresholdDbfs"] = .number(v) }
            if let v = ratio { p["ratio"] = .number(v) }
            if let v = kneeDb { p["kneeDb"] = .number(v) }
            if let v = attackMs { p["attackMs"] = .number(v) }
            if let v = releaseMs { p["releaseMs"] = .number(v) }
            return p
        }
    }

    public var name: String {
        switch self {
        case .showLoad: "show.load"
        case .showPreflight: "show.preflight"
        case .showStart, .showStartAnyway: "show.start"
        case .showStop: "show.stop"
        case .showLength: "show.length.set"
        case .getState: "show.getState"
        case .previewSet: "preview.set"
        case .previewPlay: "preview.play"
        case .viewTbar: "view.tbar"
        case .take, .takePreset: "view.take"
        case .cut: "view.cut"
        case .itemReset: "item.reset"
        case .elementToggle: "element.toggle"
        case .elementSet: "element.set"
        case .slidesStep: "slides.step"
        case .graphicShow: "graphic.show"
        case .graphicHide: "graphic.hide"
        case .breakingShow: "breaking.show"
        case .breakingHide: "breaking.hide"
        case .overlayShow: "overlay.show"
        case .overlayHide: "overlay.hide"
        case .tickerOverride: "ticker.override"
        case .tickerSource: "ticker.setSource"
        case .tickerSkip: "ticker.skip"
        case .tickerSet: "ticker.set"
        case .captionsSet: "captions.set"
        case .tickerFeedSet, .tickerFeedRemove: "ticker.feed.set"
        case .tickerRefresh: "ticker.refreshRss"
        case .routineSet: "routine.set"
        case .routineRemove: "routine.remove"
        case .routineRun: "routine.run"
        case .routineStop: "routine.stop"
        case .routineWatch: "routine.watch"
        case .automationHold: "automation.hold"
        case .guestConnect: "guest.connect"
        case .guestName: "guest.placeholder"
        case .guestDisconnect: "guest.disconnect"
        case .guestMute, .guestHoldOpen: "guest.mute"
        case .guestBackstage: "guest.backstage"
        case .guestMessage: "guest.message"
        case .audioTalkback: "audio.talkback"
        case .guestLink: "guest.link"
        case .browserOpen: "browser.open"
        case .browserControl: "browser.control"
        case .browserClose: "browser.close"
        case .inputSet, .micSound: "input.set"
        case .webcamSet: "webcam.set"
        case .streamPlaceSet: "stream.place.set"
        case .chatSet: "chat.set"
        case .rundownMove: "rundown.move"
        case .rundownSkip: "rundown.skip"
        case .rundownAdd: "rundown.add"
        case .rundownGraphic: "rundown.graphic"
        case .rundownRemove: "rundown.remove"
        case .sceneSet: "scene.set"
        case .assetSet: "asset.set"
        case .transitionSet: "transition.set"
        case .rundownRestore: "rundown.restore"
        case .editUndo: "edit.undo"
        case .editRedo: "edit.redo"
        case .viewFtb: "view.ftb"
        case .soundboardPlay: "soundboard.play"
        case .soundboardStopAll: "soundboard.stopAll"
        case .soundboardStop: "soundboard.stop"
        case .audioBusMute, .audioBusHoldOpen: "audio.bus.set"
        case .audioBusGain, .audioPageGain, .audioPageMute: "audio.bus.set"
        case .audioSceneLevel: "audio.sceneLevel.set"
        case .dynamicsSet: "audio.dynamics.set"
        case .underVoice: "audio.duck"
        case .compressorSet: "audio.compressor.set"
        case .analyzerSet: "audio.analyzer.set"
        case .recordStart: "record.start"
        case .recordStop: "record.stop"
        case .streamStart: "stream.start"
        case .streamStop: "stream.stop"
        case .streamDump: "stream.dump"
        case .viewFallback: "view.fallback"
        case .status: "system.status"
        case .telemetrySubscribe: "system.telemetry.subscribe"
        }
    }

    /// Whether the command only reads (the board's read-only mode may send
    /// these and nothing else). These are exactly the commands the §16.0
    /// matrix gives the `monitor` role; a test holds the two lists equal.
    public var isReadOnly: Bool {
        switch self {
        case .getState, .status, .telemetrySubscribe: true
        default: false
        }
    }

    /// `element.set`'s: what is named, and nothing else.
    private static func changing(
        _ id: String, _ scope: String?, _ visible: Bool?, _ opacity: Double?, _ box: ShowStateView.Box?, _ crop: ShowStateView.Crop?, _ wall: WallChange?,
        _ effects: [ShowStateView.Effect: Double]?, _ sound: SoundChange?, _ entrance: EntranceChange?, _ frame: FrameChange?, _ chart: ChartChange?,
        _ atEnd: ShowStateView.AtEnd?, _ over: Int?
    ) -> [String: JSONValue] {
        var patch: [String: JSONValue] = [:]
        if let visible { patch["visible"] = .bool(visible) }
        if let opacity { patch["opacity"] = .number(opacity) }
        if box != nil || crop != nil {
            var transform = box?.json ?? [:]
            if let crop { transform["crop"] = .object(crop.json) }
            patch["transform"] = .object(transform)
        }
        if let wall { patch["chromaKey"] = .object(wall.json) }
        if let effects {
            var much: [String: JSONValue] = [:]
            for (effect, value) in effects { much[effect.rawValue] = .number(value) }
            patch["effects"] = .object(much)
        }
        if let sound { patch["audio"] = .object(sound.json) }
        if let entrance { patch["entrance"] = .object(entrance.json) }
        if let frame { patch["frame"] = .object(frame.json) }
        if let chart { patch["chart"] = .object(chart.json) }
        if let atEnd { patch["atEnd"] = .string(atEnd.rawValue) }
        var payload: [String: JSONValue] = ["elementId": .string(id), "patch": .object(patch)]
        if let scope { payload["scope"] = .string(scope) }
        if let over { payload["overFrames"] = .number(Double(over)) }
        return payload
    }

    public var payload: [String: JSONValue] {
        switch self {
        case .showLoad(let path, let reload):
            reload ? ["packagePath": .string(path), "mode": .string("reload")] : ["packagePath": .string(path)]
        case .showPreflight, .showStart, .getState, .breakingHide, .soundboardStopAll, .recordStop, .streamStop, .streamDump, .status,
             .tickerRefresh: [:]
        case .showStartAnyway: ["allowWarnings": .bool(true)]
        case .overlayShow(let id), .overlayHide(let id): ["overlayId": .string(id)]
        case .tickerOverride(let items, let mode):
            ["items": .array(items.map(\.json)), "mode": .string(mode.rawValue)]
        case .tickerSource(let source): ["source": .string(source.rawValue)]
        case .tickerSkip(let id, let skipped): ["id": .string(id), "skipped": .bool(skipped)]
        case .captionsSet(let on, let at, let hear):
            ["on": on.map(JSONValue.bool), "at": at.map(JSONValue.string), "hear": hear.map(JSONValue.bool)].compactMapValues { $0 }
        case .tickerSet(let change):
            switch change {
            case .speed(let speed): ["speed": speed.map { .number(Double($0)) } ?? .null]
            case .paused(let paused): ["paused": .bool(paused)]
            case .way(let way): ["way": .string(way.rawValue)]
            }
        case .tickerFeedSet(let url, let on): ["url": .string(url), "on": on.map { .bool($0) }].compactMapValues { $0 }
        case .tickerFeedRemove(let url): ["url": .string(url), "remove": .bool(true)]
        case .routineSet(let id, let name, let steps, let when):
            ["routineId": id.map(JSONValue.string), "name": name.map(JSONValue.string), "steps": steps.map { .array($0.map(\.json)) }, "when": when?.json].compactMapValues { $0 }
        case .routineRemove(let id), .routineRun(let id): ["routineId": .string(id)]
        case .routineStop(let id): id.map { ["routineId": .string($0)] } ?? [:]
        case .routineWatch(let on, let id): ["on": .bool(on)].merging(id.map { ["routineId": .string($0)] } ?? [:]) { a, _ in a }
        case .automationHold(let hold): ["hold": .bool(hold)]
        case .guestConnect(let id, let url, let name):
            ["guestId": .string(id), "whipUrl": .string(url), "displayName": name.map(JSONValue.string)].compactMapValues { $0 }
        case .guestName(let id, let name): ["guestId": .string(id), "name": .string(name)]
        case .guestDisconnect(let id): ["guestId": .string(id)]
        case .browserOpen(let id, let url): ["browserId": .string(id), "url": .string(url)]
        case .browserControl(let id, let action): ["browserId": .string(id), "action": .string(action.rawValue)]
        case .browserClose(let id): ["browserId": .string(id)]
        case .micSound(let sound):
            switch sound {
            case .hissOff(let off): ["input": "mic", "hissOff": .bool(off)]
            case .tone(let tone): ["input": "mic", "tone": .string(tone.rawValue)]
            case .even(let even): ["input": "mic", "even": .string(even.rawValue)]
            }
        case .inputSet(let input, let device, let mirror):
            ["input": .string(input), "device": device.map { .string($0) }, "mirror": mirror.map { .bool($0) }].compactMapValues { $0 }
        case .webcamSet(let on): ["on": .bool(on)]
        case .streamPlaceSet(let place, let on, let key, let url):
            ["place": .string(place), "on": on.map { .bool($0) }, "key": key.map { .string($0) }, "url": url.map { .string($0) }].compactMapValues { $0 }
        case .chatSet(let place, let channel, let key):
            ["place": JSONValue.string(place), "channel": .string(channel)].merging(key.map { ["key": .string($0)] } ?? [:]) { a, _ in a }
        case .rundownMove(let id, let before): ["itemId": .string(id), "beforeItemId": before.map { .string($0) } ?? .null]
        case .rundownSkip(let id, let skip): ["itemId": .string(id), "skip": .bool(skip)]
        case .rundownAdd(let what, let before, let graphic):
            ["beforeItemId": before.map { .string($0) } ?? .null].merging(what.payload) { a, _ in a }
                .merging(graphic.map { ["graphic": .object($0.payload)] } ?? [:]) { a, _ in a }
        case .rundownGraphic(let item, let template, let fields, let seconds):
            ["itemId": .string(item), "templateId": .string(template), "fields": fields.map { .object($0.mapValues { .string($0) }) } ?? .null]
                .with(seconds: seconds)
        case .rundownRemove(let id): ["itemId": .string(id)]
        case .assetSet(let files):
            ["files": .array(files.map { .object(["assetId": .string($0.assetId), "file": .string($0.file), "name": .string($0.name)]) })]
        case .sceneSet(let id, let name, let elements):
            ["sceneId": .string(id)]
                .merging(name.map { ["name": .string($0)] } ?? [:]) { a, _ in a }
                .merging(elements.map { ["elements": .array($0.map(\.payload))] } ?? [:]) { a, _ in a }
        case .transitionSet(let kind, let settings):
            ["kind": .string(kind.rawValue)].merging(settings.map(\.field)) { _, last in last }
        case .rundownRestore, .editUndo, .editRedo: [:]
        // The guest portal (row 19) spends a use on each join and each
        // reconnect, never on a page load; the most §9.6.1 allows sees a
        // guest through a flaky evening, still for this guest's path only
        // and for an hour.
        case .guestLink(let id, let trusted):
            ["guestId": .string(id), "maxUses": .number(Double(ShellCommand.browserLinkUses)),
             "posture": .string(trusted ? "direct" : "relay")]
        case .guestMute(let id, let muted): ["guestId": .string(id), "muted": .bool(muted)]
        case .guestBackstage(let id, let backstage): ["guestId": .string(id), "backstage": .bool(backstage)]
        case .guestMessage(let id, let text): ["guestId": .string(id), "text": .string(text)]
        case .guestHoldOpen(let id): ["guestId": .string(id), "muted": .bool(false), "held": .bool(true)]
        case .audioTalkback(let on, let id): id.map { ["on": .bool(on), "guestId": .string($0)] } ?? ["on": .bool(on)]
        case .audioSceneLevel(let item, let db): ["itemId": .string(item), "bus": .string("sfx"), "gainDb": db.map { .number($0) } ?? .null]
        case .viewFtb(let on): ["on": .bool(on)]
        case .showStop(let force): ["force": .bool(force)]
        case .showLength(let frames): ["lengthFrames": frames.map { .number(Double($0)) } ?? .null]
        case .previewSet(let ref): ["itemRef": .string(ref)]
        case .previewPlay(let playing): ["playing": .bool(playing)]
        case .viewTbar(let position, let transition, let frames, let letGo):
            Self.airs(["position": .number(position)].merging(letGo ? ["letGo": .bool(true)] : [:]) { a, _ in a }, false)
                .merging(transition.map { ["transition": .string($0.rawValue)] } ?? [:]) { a, _ in a }
                .merging(frames.map { ["durationFrames": .number(Double($0))] } ?? [:]) { a, _ in a }
        case .viewFallback(let on, let reason): (on ? [:] : ["on": .bool(false)]).merging(reason.map { ["reason": .string($0)] } ?? [:]) { a, _ in a }
        case .take(let t, let frames, let anyway):
            Self.airs(["transition": .string(t.rawValue)].merging(frames.map { ["durationFrames": .number(Double($0))] } ?? [:]) { a, _ in a }, anyway)
        case .takePreset(let preset, let anyway): Self.airs(["preset": .string(preset)], anyway)
        case .cut(let ref, let anyway): Self.airs(["itemRef": .string(ref)], anyway)
        case .itemReset(let id): ["itemId": .string(id)]
        case .soundboardStop(let asset): ["assetId": .string(asset)]
        case .audioBusMute(let bus, let muted): ["bus": .string(bus), "muted": .bool(muted)]
        case .audioBusHoldOpen(let bus): ["bus": .string(bus), "muted": .bool(false), "held": .bool(true)]
        case .audioBusGain(let bus, let gainDb, let guestId):
            ["bus": .string(bus), "gainDb": .number(gainDb)].merging(guestId.map { ["guestId": .string($0)] } ?? [:]) { a, _ in a }
        case .audioPageGain(let id, let gainDb): ["bus": .string("clip"), "browserId": .string(id), "gainDb": .number(gainDb)]
        case .audioPageMute(let id, let muted): ["bus": .string("clip"), "browserId": .string(id), "muted": .bool(muted)]
        case .elementToggle(let id, let scope, let visible):
            ["elementId": .string(id)]
                .merging(scope.map { ["scope": .string($0)] } ?? [:]) { a, _ in a }
                .merging(visible.map { ["visible": .bool($0)] } ?? [:]) { a, _ in a }
        case .elementSet(let id, let scope, let visible, let opacity, let box, let crop, let wall, let effects, let sound, let entrance, let frame, let chart, let atEnd, let over):
            Self.changing(id, scope, visible, opacity, box, crop, wall, effects, sound, entrance, frame, chart, atEnd, over)
        case .slidesStep(let id, let scope, let step):
            ["elementId": .string(id)]
                .merging(scope.map { ["scope": .string($0)] } ?? [:]) { a, _ in a }
                .merging({ if case .picture(let id) = step { ["assetId": .string(id)] } else if case .by(let n) = step { ["by": .number(Double(n))] } else { [:] } }()) { a, _ in a }
        case .graphicShow(let template, let fields, let seconds):
            ItemGraphic(templateId: template, fields: fields, seconds: seconds).payload
        case .graphicHide(let template): ["templateId": .string(template)]
        case .breakingShow(let headline, let subhead, let seconds):
            (subhead.map { ["headline": .string(headline), "subhead": .string($0)] } ?? ["headline": .string(headline)]).with(seconds: seconds)
        case .soundboardPlay(let asset): ["assetId": .string(asset)]
        case .dynamicsSet(let processor, let active): ["processor": .string(processor.rawValue), "active": .bool(active)]
        case .underVoice(let depth):
            ["bus": "music", "trigger": "voice", "enabled": .bool(depth != nil)].merging(depth.map { ["depthDb": .number($0)] } ?? [:]) { a, _ in a }
        case .compressorSet(let change): change.payload
        case .analyzerSet(let active): ["active": .bool(active)]
        case .recordStart(let id): id.map { ["outputId": .string($0)] } ?? [:]
        case .streamStart(let id, let delay):
            (id.map { ["outputId": JSONValue.string($0)] } ?? [:])
                .merging(delay > 0 ? ["delaySeconds": .number(Double(delay))] : [:]) { a, _ in a }
        case .telemetrySubscribe(let ms, let levels, let chat):
            ["intervalMs": JSONValue.number(Double(ms))].merging(levels ? ["levels": .bool(true)] : [:]) { a, _ in a }
                .merging(chat ? ["chat": .bool(true)] : [:]) { a, _ in a }
        }
    }

    public func envelope(baseStateVersion: Int? = nil) -> CommandEnvelope {
        CommandEnvelope(command: name, payload: payload, baseStateVersion: baseStateVersion)
    }

    /// What puts a scene on air: the next one is in the Preview after it, so
    /// that a switch always has something to bring in (v0.4.46 row 75).
    private static func airs(_ payload: [String: JSONValue], _ anyway: Bool) -> [String: JSONValue] {
        payload.merging(anyway ? ["anyway": .bool(true), "ready": .string("next")] : ["ready": .string("next")]) { a, _ in a }
    }

    /// The same, asked for a second time (v0.4.46 row 73).
    public var allTheSame: ShellCommand {
        switch self {
        case .take(let t, let frames, _): .take(transition: t, durationFrames: frames, anyway: true)
        case .takePreset(let preset, _): .takePreset(preset: preset, anyway: true)
        case .cut(let item, _): .cut(itemRef: item, anyway: true)
        default: self
        }
    }

    /// One instance of every case, for the parity tests.
    public static let samples: [ShellCommand] = [
        .showLoad(packagePath: "/shows/dress"), .showLoad(packagePath: "/shows/dress", reload: true), .showPreflight, .showStart, .showStartAnyway, .showStop(force: false), .getState,
        .showLength(frames: 54000), .showLength(frames: nil),
        .previewSet(itemRef: "B2"), .previewPlay(playing: true), .previewPlay(playing: false),
        .viewTbar(position: 0.25, transition: .wipe, durationFrames: 20), .viewTbar(position: 1, transition: nil, durationFrames: nil),
        .viewTbar(position: 0.4, transition: .mix, durationFrames: 15, letGo: true),
        .take(transition: .cut, durationFrames: nil),
        .take(transition: .mix, durationFrames: 12), .takePreset(preset: "WIPE_IN"), .cut(itemRef: "B3"),
        .take(transition: .mix, durationFrames: 12, anyway: true), .takePreset(preset: "WIPE_IN", anyway: true), .cut(itemRef: "B3", anyway: true),
        .elementToggle(elementId: "lt1", visible: true), .elementToggle(elementId: "lt1", visible: nil),
        .elementToggle(elementId: "cam", scope: "SCN_HOST", visible: false),
        .elementSet(elementId: "cam", scope: "SCN_HOST", opacity: 0.5),
        .elementSet(elementId: "cam", scope: nil, visible: true, opacity: 1, box: .init(x: 0.65, y: 0.05, w: 0.3, h: 0.3)),
        .elementSet(elementId: "cam", scope: "SCN_HOST", crop: .init(u: 0.25, v: 0, w: 0.5, h: 1), wall: .init(enabled: true, color: "#000000", tolerance: 0.4)),
        .elementSet(elementId: "cam", scope: nil, box: .full, entrance: .init(kind: .slide, durationFrames: 15), over: 9),
        .elementSet(elementId: "cam", scope: "SCN_HOST", effects: [.warmth: -0.2, .corners: 1]),
        .elementSet(elementId: "clip", scope: "SCN_STORM", sound: .init(gainDb: -6, muted: false)),
        .elementSet(elementId: "clip", scope: "SCN_STORM", frame: .init(width: 0.2, band: .color("#c8102e"), heading: "The harbour reopens")),
        .elementSet(elementId: "clip", scope: nil, frame: .init(.none)),
        .elementSet(elementId: "clip", scope: "SCN_STORM", atEnd: .again),
        .graphicShow(templateId: "tpl_lt", fields: ["headline": "A headline"]), .graphicHide(templateId: "tpl_lt"),
        .breakingShow(headline: "BREAKING", subhead: "detail"), .breakingShow(headline: "BREAKING", subhead: nil),
        .graphicShow(templateId: "tpl_lt", fields: ["headline": "A headline"], seconds: 8), .breakingShow(headline: "BREAKING", subhead: nil, seconds: 8),
        .viewFallback(reason: "operator"), .viewFallback(), .viewFallback(on: false),
        .breakingHide, .soundboardPlay(assetId: "stab"), .soundboardStopAll, .soundboardStop(assetId: "stab"),
        .itemReset(itemId: "B2"), .audioBusMute(bus: "mic", muted: true), .audioBusMute(bus: "mic", muted: false), .audioBusHoldOpen(bus: "mic"),
        .audioBusGain(bus: "mic", gainDb: -6.5), .audioBusGain(bus: "master", gainDb: 12), .audioBusGain(bus: "sfx", gainDb: -60),
        .audioBusGain(bus: "guest", gainDb: -6, guestId: "g1"),
        .audioPageGain(browserId: "web", gainDb: -12), .audioPageMute(browserId: "web", muted: true),
        .audioSceneLevel(itemId: "A1", gainDb: -6), .audioSceneLevel(itemId: "A1", gainDb: nil),
        .overlayShow(overlayId: "ol_logo"), .overlayHide(overlayId: "ol_logo"),
        .tickerOverride(items: [.init("First story"), .init("Second story", ttlSec: 60)]), .tickerOverride(items: []),
        .tickerOverride(items: [.init("The harbour is shut", breaking: true)], mode: .prepend), .tickerOverride(items: [.init("One more")], mode: .append),
        .tickerSource(.rss), .tickerSkip(id: "feed-1:a", skipped: true), .tickerSkip(id: "feed-1:a", skipped: false),
        .captionsSet(on: true), .captionsSet(at: "top"), .captionsSet(hear: true), .tickerSet(.speed(6)), .tickerSet(.speed(nil)), .tickerSet(.paused(true)), .tickerSet(.way(.flip)),
        .tickerFeedSet(url: "https://example.com/rss"), .tickerFeedSet(url: "https://example.com/rss", on: false), .tickerFeedRemove(url: "https://example.com/rss"),
        .tickerRefresh,
        .routineSet(), .routineSet(name: "Go to the break", steps: [.init(.previewSet(itemRef: "B2")), .init(.take(transition: .mix, durationFrames: 15), afterMs: 500)], when: .itself(.init(.clock, at: "20:00"))),
        .routineSet(id: "3", when: .itself(.init(.guest, off: true))), .routineSet(id: "3", when: .itself(.init(.started, afterMs: 60000))),
        .routineSet(id: "3", when: .itself(.init(.onAir, itemRef: "B2"))), .routineSet(id: "3", when: .byHand),
        .routineRemove(id: "3"), .routineRun(id: "3"), .routineStop(id: "3"), .routineStop(), .routineWatch(on: true), .routineWatch(on: true, id: "3"), .routineWatch(on: false),
        .automationHold(true), .automationHold(false),
        .guestConnect(guestId: "g1", whipUrl: "http://127.0.0.1:8889/g1/whip"), .guestDisconnect(guestId: "g1"),
        .guestConnect(guestId: "g1", whipUrl: "http://127.0.0.1:8889/g1/whip", name: "Ana"), .guestName(guestId: "g1", name: "Ana"),
        .guestMute(guestId: "g1", muted: true), .guestBackstage(guestId: "g1", backstage: false), .guestMessage(guestId: "g1", text: "Please wrap up"), .guestHoldOpen(guestId: "g1"), .guestLink(guestId: "g1"), .guestLink(guestId: "g1", trusted: true),
        .browserOpen(browserId: "web", url: "https://example.com/"), .browserControl(browserId: "web", action: .fill), .browserClose(browserId: "web"),
        .micSound(.hissOff(true)), .micSound(.tone(.warm)), .micSound(.even(.gentle)),
        .inputSet(input: "mic", device: "auto"), .inputSet(input: "camera:main", device: "0x1420000005ac8600", mirror: false), .inputSet(input: "camera:main", mirror: true),
        .webcamSet(on: true),
        .streamPlaceSet(place: "youtube", on: false), .streamPlaceSet(place: "twitch", on: true, key: "sample-key"),
        .streamPlaceSet(place: "custom", key: "", url: "rtmps://live.example.com/app"),
        .chatSet(place: "twitch", channel: "somebody"), .chatSet(place: "twitch", channel: ""), .chatSet(place: "youtube", channel: "@somebody", key: "a-key"),
        .rundownMove(itemId: "B1", before: "A2"), .rundownMove(itemId: "B1", before: nil), .rundownSkip(itemId: "B1", skip: true),
        .rundownAdd(.item("B1"), before: nil), .rundownAdd(.scene("SCN_HOST"), before: "A2"), .rundownRemove(itemId: "B1-2"),
        .rundownAdd(.file("storm-1.mp4", name: "Storm"), before: "A2"),
        .rundownAdd(.made(name: "Two shot", [.source(.camera, "main", box: nil), .source(.guest, "g1", box: .init(x: 0.6, y: 0.1, w: 0.35, h: 0.35))]), before: nil),
        .rundownAdd(.story([
            .has("SCN_HOST", graphic: .init(templateId: "tpl_lower_third", fields: ["headline": "Fire"], seconds: 8)),
            .made(name: "Video: Fire", [.quiet(.file("fire-1.mp4", name: "Fire", box: nil))], graphic: nil),
            .made(name: "Ana: Fire", [.source(.media, "media-ana", box: nil)], graphic: .init(templateId: "tpl_name", fields: ["name": "Ana Ruiz"])),
        ]), before: "A2"),
        .sceneSet(sceneId: "SCN_HOST", name: "Me"),
        .sceneSet(sceneId: "SCN_HOST", elements: [.has("cam"), .source(.media, "media-storm", box: nil), .file("map-1.png", name: "Map", box: .full)]),
        .sceneSet(sceneId: "SCN_HOST", elements: [.behind(.source(.media, "media-storm", box: nil), video: true), .behind(.file("map-1.png", name: "Map", box: nil), video: false), .has("cam")]),
        .sceneSet(sceneId: "SCN_HOST", elements: [.has("cam"), .has("logo"), .source(.scene, "SCN_TALK", box: nil), .group(["cam", "logo"]), .holds("duo", ["left"])]),
        .sceneSet(sceneId: "SCN_HOST", elements: [
            .has("cam"), .framed(.source(.media, "media-storm", box: nil), .init(corners: 0.1, panel: "#0b1a2e", opacity: 0.9, whole: true)),
            .card(.init(heading: "Storm", text: "Nine days", font: .show), box: .init(x: 0.66, y: 0.08, w: 0.3, h: 0.56)),
        ]),
        .sceneSet(sceneId: "SCN_HOST", elements: [.has("cam"), .slideshow([.file("map-1.png", name: "Map"), .has("photo")], box: .full)]),
        .sceneSet(sceneId: "SCN_HOST", elements: [
            .slides("trip", .init(pictures: [.has("photo")], seconds: 8, change: "mix", loop: false, hideWhenDone: true, byHand: false, fill: true)), .slides("more", .init(byHand: true)),
        ]),
        .slidesStep(elementId: "trip", scope: "SCN_HOST", .by(1)), .slidesStep(elementId: "trip", .by(-1)), .slidesStep(elementId: "trip", .picture("photo")),
        .rundownAdd(.scene("SCN_HOST"), before: "A2", graphic: .init(templateId: "tpl_banner", fields: ["headline": "BREAKING"], seconds: 8)),
        .rundownGraphic(itemId: "B1", templateId: "tpl_lt", fields: ["headline": "A headline"], seconds: 8),
        .rundownGraphic(itemId: "B1", templateId: "tpl_lt", fields: ["headline": "A headline"]),
        .rundownGraphic(itemId: "B1", templateId: "tpl_lt", fields: nil),
        .assetSet(files: [.init(assetId: "storm", file: "storm-1.mp4", name: "Storm"), .init(assetId: "horn", file: "horn-1.wav", name: "Horn")]),
        .transitionSet(kind: .wipe, [.shape(.circle), .direction(.left), .softness(0.1), .durationFrames(30)]),
        .transitionSet(kind: .wipe, [.picture("RAMP")]), .transitionSet(kind: .wipe, [.file("ramp-1.png", name: "Ramp")]),
        .transitionSet(kind: .dip, [.color("#ffffff")]), .transitionSet(kind: .mix, []),
        .rundownRestore, .editUndo, .editRedo, .viewFtb(on: true), .viewFtb(on: false),
        .audioTalkback(on: true, guestId: "g1"), .audioTalkback(on: true, guestId: nil), .audioTalkback(on: false, guestId: nil),
        .dynamicsSet(processor: .compressor, active: false), .dynamicsSet(processor: .autoLevel, active: true),
        .underVoice(depthDb: -14), .underVoice(depthDb: nil),
        .compressorSet(.init(preset: "voice", ratio: 4)), .compressorSet(.init(thresholdDbfs: -22)),
        .analyzerSet(active: true),
        .recordStart(outputId: "ep01"), .recordStart(outputId: nil), .recordStop,
        .streamStart(outputId: nil), .streamStart(outputId: nil, delaySeconds: 7), .streamStop, .streamDump,
        .status, .telemetrySubscribe(intervalMs: 100), .telemetrySubscribe(intervalMs: 100, levels: true, chat: true),
    ]
}

/// AC-16: what a single operator must be able to do, each mapped to the
/// command that does it (SPEC Appendix AC-16).
public enum AC16Action: String, CaseIterable, Sendable {
    case loadPackage = "load a package"
    case runPreflight = "run preflight"
    case armFirstSequence = "arm first sequence"
    case startShow = "start show"
    case takeBetweenItems = "take between items"
    case triggerLowerThird = "trigger lower third"
    case triggerBreakingBanner = "trigger breaking banner"
    case playSoundboardEffect = "play soundboard effect"
    case startStopRecording = "start/stop recording"
    case startStopStream = "start/stop stream"

    public var commands: [ShellCommand] {
        switch self {
        case .loadPackage: [.showLoad(packagePath: "/shows/dress")]
        case .runPreflight: [.showPreflight]
        case .armFirstSequence: [.previewSet(itemRef: "S1")]
        case .startShow: [.showStart]
        case .takeBetweenItems: [.take(transition: .cut, durationFrames: nil)]
        case .triggerLowerThird: [.graphicShow(templateId: "tpl_lt", fields: ["headline": "A headline"]), .graphicHide(templateId: "tpl_lt")]
        case .triggerBreakingBanner: [.breakingShow(headline: "BREAKING", subhead: nil)]
        case .playSoundboardEffect: [.soundboardPlay(assetId: "stab")]
        case .startStopRecording: [.recordStart(outputId: nil), .recordStop]
        case .startStopStream: [.streamStart(outputId: nil), .streamStop]
        }
    }
}

extension ShowStateView.Box {
    fileprivate var json: [String: JSONValue] { ["x": .number(x), "y": .number(y), "w": .number(w), "h": .number(h)] }
}

extension ShowStateView.Crop {
    fileprivate var json: [String: JSONValue] { ["u": .number(u), "v": .number(v), "w": .number(w), "h": .number(h)] }
}

/// What a press changes of how an element comes and goes: the rest stays.
public struct EntranceChange: Equatable, Sendable {
    public let kind: ShowStateView.Entrance.Kind?
    public let durationFrames: Int?
    public init(kind: ShowStateView.Entrance.Kind? = nil, durationFrames: Int? = nil) {
        self.kind = kind
        self.durationFrames = durationFrames
    }

    fileprivate var json: [String: JSONValue] {
        (kind.map { ["kind": JSONValue.string($0.rawValue)] } ?? [:])
            .merging(durationFrames.map { ["durationFrames": .number(Double($0))] } ?? [:]) { a, _ in a }
    }
}

/// What a press changes of what is round a picture, and of its words (v0.4.46
/// row 69); what it does not name stays as it is.
public struct FrameChange: Equatable, Sendable {
    /// The band a heading is on: none is a change too.
    public enum Band: Equatable, Sendable {
        case none, color(String)
        public init(_ accent: String?) { self = accent.map(Band.color) ?? .none }
        var accent: String? { if case .color(let c) = self { c } else { nil } }
    }

    public var color: String?
    public var width: Double?
    public var corners: Double?
    public var panel: String?
    public var opacity: Double?
    public var band: Band?
    public var shadow: Double?
    public var heading: String?
    public var text: String?
    public var whole: Bool?
    public var font: ShowStateView.Frame.Font?

    public init(color: String? = nil, width: Double? = nil, corners: Double? = nil, panel: String? = nil, opacity: Double? = nil, band: Band? = nil,
                shadow: Double? = nil, heading: String? = nil, text: String? = nil, whole: Bool? = nil, font: ShowStateView.Frame.Font? = nil) {
        (self.color, self.width, self.corners, self.panel, self.opacity, self.band) = (color, width, corners, panel, opacity, band)
        (self.shadow, self.heading, self.text, self.whole, self.font) = (shadow, heading, text, whole, font)
    }

    /// All of it as `f` has it.
    public init(_ f: ShowStateView.Frame) {
        self.init(look: f)
        (heading, text) = (f.heading, f.text)
    }

    /// As `f` looks, whatever its words are.
    public init(look f: ShowStateView.Frame) {
        self.init(color: f.color, width: f.width, corners: f.corners, panel: f.panel, opacity: f.opacity, band: Band(f.accent), shadow: f.shadow, whole: f.whole, font: f.font)
    }

    fileprivate var json: [String: JSONValue] {
        var out: [String: JSONValue] = [:]
        for (key, value) in [("color", color), ("panel", panel), ("heading", heading), ("text", text), ("font", font?.rawValue)] { if let value { out[key] = .string(value) } }
        for (key, value) in [("width", width), ("corners", corners), ("opacity", opacity), ("shadow", shadow)] { if let value { out[key] = .number(value) } }
        if let band { out["accent"] = band.accent.map(JSONValue.string) ?? .null }
        if let whole { out["whole"] = .bool(whole) }
        return out
    }
}

/// What a press changes about a chart (v0.4.46 row 70).
public struct ChartChange: Equatable, Sendable {
    public enum Lines: Equatable, Sendable { case all, only([String]) }

    public var look: ShowStateView.Chart.Look?
    public var lines: Lines?

    public init(look: ShowStateView.Chart.Look? = nil, lines: Lines? = nil) { (self.look, self.lines) = (look, lines) }

    /// All of it as `c` has it.
    public init(_ c: ShowStateView.Chart) { self.init(look: c.look, lines: c.lines.map(Lines.only) ?? .all) }

    fileprivate var json: [String: JSONValue] {
        var out: [String: JSONValue] = [:]
        if let look { out["look"] = .string(look.rawValue) }
        if let lines { out["lines"] = if case .only(let ids) = lines { .array(ids.map(JSONValue.string)) } else { .null } }
        return out
    }
}

extension ShowStateView.Frame {
    /// The same after `c`.
    public func after(_ c: FrameChange) -> Self {
        .init(color: c.color ?? color, width: c.width ?? width, corners: c.corners ?? corners, panel: c.panel ?? panel, opacity: c.opacity ?? opacity,
              accent: c.band.map(\.accent) ?? accent, shadow: c.shadow ?? shadow, heading: c.heading ?? heading, text: c.text ?? text, whole: c.whole ?? whole, font: c.font ?? font)
    }
}

/// A line of the operator's own on the ticker (v0.4.46 row 71).
public struct TickerLine: Equatable, Sendable {
    public let text: String
    /// It goes alone, a red word before it, until it is taken off.
    public let breaking: Bool
    /// It goes by itself after them.
    public let ttlSec: Int?
    public init(_ text: String, breaking: Bool = false, ttlSec: Int? = nil) {
        self.text = text
        self.breaking = breaking
        self.ttlSec = ttlSec
    }

    fileprivate var json: JSONValue {
        .object((["text": .string(text), "breaking": breaking ? .bool(true) : nil, "ttlSec": ttlSec.map { .number(Double($0)) }] as [String: JSONValue?]).compactMapValues { $0 })
    }
}

/// Where new lines go: in place of all there are, before them, after them.
public enum TickerMode: String, Sendable {
    case replace, prepend, append
}

/// How the ticker goes (v0.4.46 row 71): one thing of it.
public enum TickerChange: Equatable, Sendable {
    /// Pixels a frame; nil: as the show has it.
    case speed(Int?)
    case paused(Bool)
    case way(ShowStateView.Ticker.Way)
}

/// What begins a routine (v0.4.46 row 72): a hand alone, or itself too.
public enum RoutineWhen: Equatable, Sendable {
    case byHand
    case itself(ShowStateView.Routine.When)

    fileprivate var json: JSONValue {
        guard case .itself(let w) = self else { return .null }
        let of: [String: JSONValue?] = [
            "kind": .string(w.kind.rawValue), "at": w.at.map(JSONValue.string), "afterMs": w.afterMs.map { .number(Double($0)) },
            "itemRef": w.itemRef.map(JSONValue.string), "guestId": w.guestId.map(JSONValue.string), "off": w.off == true ? .bool(true) : nil,
        ]
        return .object(of.compactMapValues { $0 })
    }
}

extension ShowStateView.Routine.Step {
    fileprivate var json: JSONValue {
        .object(["command": .string(command), "payload": .object(payload)].merging(afterMs.map { ["afterMs": .number(Double($0))] } ?? [:]) { a, _ in a })
    }
}

/// What a press changes of a video's own sound (v0.4.46 row 67); what it does
/// not name stays as it is.
public struct SoundChange: Equatable, Sendable {
    public var gainDb: Double?
    public var muted: Bool?
    public init(gainDb: Double? = nil, muted: Bool? = nil) {
        self.gainDb = gainDb
        self.muted = muted
    }

    fileprivate var json: [String: JSONValue] {
        (gainDb.map { ["gainDb": JSONValue.number($0)] } ?? [:]).merging(muted.map { ["muted": .bool($0)] } ?? [:]) { a, _ in a }
    }
}

/// What a press changes about what is taken out of a picture's background
/// (v0.4.46 row 57); what it does not name stays as it is.
public struct WallChange: Equatable, Sendable {
    public let enabled: Bool
    public let color: String?
    public let tolerance: Double?
    public init(enabled: Bool, color: String? = nil, tolerance: Double? = nil) {
        self.enabled = enabled
        self.color = color
        self.tolerance = tolerance
    }
    /// All of it as `wall` has it; without one, off.
    public init(_ wall: ShowStateView.Wall?) { self.init(enabled: wall != nil, color: wall?.color, tolerance: wall?.tolerance) }

    fileprivate var json: [String: JSONValue] {
        var out: [String: JSONValue] = ["enabled": .bool(enabled)]
        if let color { out.merge(color.hasPrefix("#") ? ["color": "custom", "customColorHex": .string(color)] : ["color": .string(color)]) { a, _ in a } }
        if let tolerance { out["tolerance"] = .number(tolerance) }
        return out
    }
}

extension [String: JSONValue] {
    /// The time a graphic stays, for one that has one.
    fileprivate func with(seconds: Double?) -> Self {
        merging(seconds.map { ["seconds": .number($0)] } ?? [:]) { a, _ in a }
    }

    /// Where something in a scene is, when that is said.
    fileprivate func with(box: ShowStateView.Box?) -> Self {
        merging(box.map { ["box": .object($0.json)] } ?? [:]) { a, _ in a }
    }
}
