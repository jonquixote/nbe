import Foundation

/// `show.getState`'s data (PROPOSAL, finding 1): the loaded show as the
/// shell draws it. Every field optional: a control plane without the
/// command answers E_UNKNOWN_COMMAND and the shell says so.
public struct ShowStateView: Decodable, Equatable, Sendable {
    public struct Item: Decodable, Equatable, Sendable, Identifiable {
        public let id: String
        public let kind: String
        public let durationFrames: Int?
        public let autoFollow: Bool?
        /// §17.1: READY, ARMED, LIVE, PLAYING, DONE, MISSING, ERROR.
        public let state: String
        /// The engine's words for a clip that failed on air and is held (the
        /// View keeps its last frame); nil otherwise.
        public let heldFailure: String?
        /// The scene the item plays (SPEC v0.4.25 row 1); nil without one or
        /// from an older control plane.
        public var sceneRef: String?
        /// The item plays a clip that runs once through, so on the Preview
        /// it waits on its first frame until played (v0.4.46 row 4); nil
        /// from an older control plane.
        public var clip: Bool?
        /// v0.4.46 row 10: the transition preset this scene comes on air by
        /// when no switch is pressed for it; nil without one or from an older
        /// control plane.
        public var transitionIn: String?
        /// v0.4.46 row 10: pair presets, the on-air item's id to a preset's
        /// id; a pair wins over `transitionIn`.
        public var transitionFrom: [String: String]?
        /// v0.4.46 row 21: a live item's planned length in house frames, for
        /// the timing lane; it never ends the item. Nil without one or from
        /// an older control plane.
        public var plannedFrames: Int?
        /// v0.4.46 row 30: left out of the show for now: nothing goes on to
        /// it by itself. Nil from an older control plane.
        public var skipped: Bool?
        /// v0.4.46 row 30: the operator added it; the show was not written
        /// with it.
        public var added: Bool?
        /// v0.4.46 row 34: the graphics that come in with it and go with it.
        /// Nil from an older control plane.
        public var graphics: [ItemGraphic]?
        /// v0.4.46 row 36: the file put into the running show that it plays,
        /// or (row 44) one of the show's own that it waits for; nil for a
        /// scene that has all it shows, and from an older control plane.
        public var media: Media?

        /// That file: what it is called, its name in the show's media folder,
        /// and how far the render node has come with it.
        public struct Media: Decodable, Equatable, Sendable {
            /// v0.4.46 row 44: what an element that shows it names: its asset.
            public var id: String?
            public let name: String
            public let file: String
            /// loading, ready, failed; missing, for one of the show's own.
            public let state: String
            public let reason: String?
            public init(id: String? = nil, name: String, file: String, state: String, reason: String? = nil) {
                self.id = id
                self.name = name
                self.file = file
                self.state = state
                self.reason = reason
            }
        }

        /// A graphic of this item's: its template, its words, and the time it
        /// stays; nil for as long as the item.
        public struct ItemGraphic: Decodable, Equatable, Sendable {
            public let templateId: String
            public let fields: [String: JSONValue]
            public let seconds: Double?
            public init(templateId: String, fields: [String: String], seconds: Double? = nil) {
                self.templateId = templateId
                self.fields = fields.mapValues { .string($0) }
                self.seconds = seconds
            }
        }

        /// The state as the rundown draws it: a held failure carries its
        /// words, which begin "held:" (the engine's HELD_DETAIL_PREFIX).
        public var stateLabel: String {
            heldFailure.map { "\(state), \($0)" } ?? state
        }

        public init(id: String, kind: String = "sceneRef", durationFrames: Int? = nil, autoFollow: Bool? = nil, state: String,
                    heldFailure: String? = nil, sceneRef: String? = nil, clip: Bool? = nil, plannedFrames: Int? = nil) {
            self.id = id
            self.kind = kind
            self.durationFrames = durationFrames
            self.autoFollow = autoFollow
            self.state = state
            self.heldFailure = heldFailure
            self.sceneRef = sceneRef
            self.clip = clip
            self.plannedFrames = plannedFrames
        }
    }
    public struct Rundown: Decodable, Equatable, Sendable {
        public let id: String?
        /// v0.4.46 row 21: the show's planned length in house frames, the
        /// operator's over the manifest's; nil without either.
        public var lengthFrames: Int?
        /// v0.4.46 row 30: the running order is not the show's as written.
        public var changed: Bool?
        /// What `edit.undo` and `edit.redo` would do; nil for nothing.
        public var undo: Edit?
        public var redo: Edit?
        public internal(set) var items: [Item]

        /// A change by hand, and what it was about: an item of the running
        /// order, or an element (v0.4.46 row 33).
        public struct Edit: Decodable, Equatable, Sendable {
            public let did: String
            public let itemId: String?
            public let elementId: String?
            /// The scene the element was changed in; nil for every scene.
            public let sceneId: String?

            public init(did: String, itemId: String?, elementId: String? = nil, sceneId: String? = nil) {
                self.did = did
                self.itemId = itemId
                self.elementId = elementId
                self.sceneId = sceneId
            }
        }

        public init(id: String?, lengthFrames: Int? = nil, items: [Item]) {
            self.id = id
            self.lengthFrames = lengthFrames
            self.items = items
        }
    }
    public struct Element: Decodable, Equatable, Sendable, Identifiable {
        public let id: String
        public let kind: String
    }

    /// A §6.5 graphic template: its id and class (`lowerThirdHeadline`, …).
    public struct Template: Decodable, Equatable, Sendable, Identifiable {
        public let id: String
        public let kind: String
        /// The template's declared fields, in manifest order; nil from an
        /// older control plane.
        public var fields: [Field]?
        public struct Field: Decodable, Equatable, Sendable, Identifiable {
            public let name: String
            public let label: String?
            public var id: String { name }
            public init(name: String, label: String?) {
                self.name = name
                self.label = label
            }
        }
        public init(id: String, kind: String, fields: [Field]? = nil) {
            self.id = id
            self.kind = kind
            self.fields = fields
        }
    }
    public struct Graphic: Decodable, Equatable, Sendable {
        public let elementId: String
        public let templateId: String
        /// v0.4.46 row 34: the words up now. Nil from an older control plane.
        public let fields: [String: JSONValue]?
    }

    public var templates: [Template]?
    /// The graphics up over every scene.
    public var graphics: [Graphic]?
    public var breakingVisible: Bool?
    /// v0.4.46 row 34: the breaking banner's words, while it is up.
    public var breakingFields: Breaking?
    public struct Breaking: Decodable, Equatable, Sendable {
        public let headline: String
        public let subhead: String?
    }
    public var stateVersion: Int?
    public var showState: String?
    /// The items on the View and in the Preview, as of this answer.
    public var viewItem: String?
    public var previewItem: String?
    /// The Preview's clip runs (`preview.play`); false while it waits on its
    /// cue (v0.4.46 row 4). Nil from an older control plane.
    public var previewPlaying: Bool?
    public var rundown: Rundown?
    public var elements: [Element]?
    public var overlays: [String]?
    public var visibleOverlays: [String]?
    /// The package's audio assets, in manifest order: the soundboard's pads.
    public var sounds: [String]?
    /// Every guest the package's scenes and overlays name.
    public var guestIds: [String]?
    /// v0.4.46 row 37: every camera the show's scenes name. Nil from an older
    /// control plane.
    public var cameraIds: [String]?
    /// v0.4.46 row 39: this Mac's cameras and microphones, and the one each
    /// input has. Nil for a role that may not choose, and from an older
    /// control plane.
    public var devices: Devices?
    /// v0.4.46 row 42: where the stream goes, without a key. Nil for a role
    /// that has no say in it, and from an older control plane.
    public var streamPlaces: [StreamPlace]?
    /// The show's own address, where a stream goes with no place on: its
    /// server's name, and whether that is this Mac. Nil without one.
    public var streamOwn: StreamOwn?
    public struct StreamOwn: Decodable, Equatable, Sendable {
        public let host: String
        public let thisMac: Bool
        public init(host: String, thisMac: Bool) {
            self.host = host
            self.thisMac = thisMac
        }
    }
    public struct StreamPlace: Decodable, Equatable, Sendable {
        /// `youtube`, `twitch` or `custom`.
        public let place: String
        public let on: Bool
        /// It has what it needs: a key, or (custom) an address.
        public let ready: Bool
        /// Custom's server, by its name alone.
        public let host: String?
        public init(_ place: String, on: Bool = false, ready: Bool = false, host: String? = nil) {
            self.place = place
            self.on = on
            self.ready = ready
            self.host = host
        }
    }
    public struct Devices: Decodable, Equatable, Sendable {
        public struct Device: Decodable, Equatable, Sendable {
            public let id: String
            public let name: String
            public init(id: String, name: String) {
                self.id = id
                self.name = name
            }
        }
        public struct Input: Decodable, Equatable, Sendable {
            /// `mic`, or `camera:<cameraId>`.
            public let input: String
            /// The device it has or waits for, and what that is called.
            public var device: String?
            public var name: String?
            /// opening, on, unplugged, failed, off.
            public var state: String
            public var reason: String?
            /// A device gives it a picture or a sound now: this one or the
            /// one before.
            public var runs: Bool
            /// What the operator chose: a device's id, `auto`, `none`, or nil
            /// for nothing yet.
            public var asked: String?
            public var mirror: Bool
            /// v0.4.46 row 56: how the microphone sounds. Nil for a camera,
            /// and from a control plane that does not know of it.
            public var sound: Sound?
            public init(_ input: String, device: String? = nil, name: String? = nil, state: String = "on", reason: String? = nil,
                        runs: Bool = true, asked: String? = nil, mirror: Bool = false, sound: Sound? = nil) {
                self.input = input
                self.device = device
                self.name = name
                self.state = state
                self.reason = reason
                self.runs = runs
                self.asked = asked
                self.mirror = mirror
                self.sound = sound
            }
        }
        public struct Sound: Decodable, Equatable, Sendable {
            public var hissOff: Bool
            /// natural, clear, warm.
            public var tone: String
            /// off, gentle, firm.
            public var even: String
            public init(hissOff: Bool = false, tone: String = "natural", even: String = "off") {
                self.hissOff = hissOff
                self.tone = tone
                self.even = even
            }
        }
        /// v0.4.46 row 51: the show as a camera in other programs.
        public struct Webcam: Decodable, Equatable, Sendable {
            /// What the operator chose.
            public let on: Bool
            /// off, opening, on, missing, failed.
            public let state: String
            public let reason: String?
            public init(on: Bool, state: String, reason: String? = nil) {
                self.on = on
                self.state = state
                self.reason = reason
            }
        }
        public var cameras: [Device]
        public var microphones: [Device]
        public var inputs: [Input]
        /// Nil from a control plane that does not know of it.
        public var webcam: Webcam?
        public init(cameras: [Device], microphones: [Device], inputs: [Input], webcam: Webcam? = nil) {
            self.cameras = cameras
            self.microphones = microphones
            self.inputs = inputs
            self.webcam = webcam
        }
    }
    /// v0.4.46 row 28: every web page the package's scenes and overlays name,
    /// and the address the show gives each to start from.
    public var browsers: [Browser]?
    public struct Browser: Decodable, Equatable, Sendable {
        public let browserId: String
        public let url: String?
        public init(browserId: String, url: String?) {
            self.browserId = browserId
            self.url = url
        }
        /// It is a window or a screen of this Mac, not a page (v0.4.46 row 50).
        public var isScreen: Bool { url == WebAddress.screen }
    }
    public var ftbActive: Bool?
    /// v0.4.46 row 36: where files put into the running show go, on the Mac
    /// the control plane runs on. Nil without a show and from an older one.
    public var mediaFolder: String?
    /// The files put into it, in the order they came.
    public var files: [File]?
    public struct File: Decodable, Equatable, Sendable, Identifiable {
        /// What an element that shows it names: its asset.
        public let id: String
        public let name: String
        /// video, image.
        public let kind: String
        /// loading, ready, failed.
        public let state: String
        public init(id: String, name: String, kind: String, state: String) {
            self.id = id
            self.name = name
            self.kind = kind
            self.state = state
        }
    }
    /// v0.4.46 row 44: the files the show was opened without. Nil without a
    /// show and from an older control plane.
    public var missing: [Missing]?
    public struct Missing: Decodable, Equatable, Sendable, Identifiable {
        /// Its asset.
        public let id: String
        /// video, alphaVideo, image, audio.
        public let kind: String
        /// Where the show has it, from its own folder.
        public let source: String
        /// What was found for it is called; nil when nothing was.
        public let found: String?
        /// missing; then loading, ready, failed.
        public let state: String
        public let reason: String?
        public init(id: String, kind: String, source: String, found: String? = nil, state: String = "missing", reason: String? = nil) {
            self.id = id
            self.kind = kind
            self.source = source
            self.found = found
            self.state = state
            self.reason = reason
        }
    }
    /// v0.4.46 row 44: what there is to know before the show starts, in words;
    /// with any, `show.start` is refused unless it says to start all the same.
    public var warnings: [String]?
    /// Board v3 (2026-12-19): each scene by its own name, in manifest order;
    /// nil from an older control plane.
    public var scenes: [Scene]?
    /// The package's transition presets, for the transition switches.
    public var transitions: [Transition]?

    public struct Scene: Decodable, Equatable, Sendable, Identifiable {
        public let id: String
        public let name: String?
        /// v0.4.46 row 23: its elements as they air in it, top first (the
        /// inspector's stack). Nil from a control plane that does not say.
        public let elements: [SceneElement]?
        public init(id: String, name: String?, elements: [SceneElement]? = nil) {
            self.id = id
            self.name = name
            self.elements = elements
        }
    }

    /// An element's box, in the frame's fractions.
    public struct Box: Codable, Equatable, Sendable {
        public var x: Double
        public var y: Double
        public var w: Double
        public var h: Double
        public init(x: Double, y: Double, w: Double, h: Double) {
            self.x = x
            self.y = y
            self.w = w
            self.h = h
        }
        public static let full = Box(x: 0, y: 0, w: 1, h: 1)
    }

    /// v0.4.46 row 23: one element of a scene as it airs in that scene.
    public struct SceneElement: Decodable, Equatable, Sendable, Identifiable {
        public struct Source: Decodable, Equatable, Sendable {
            public let kind: String
            public let id: String
            public init(kind: String, id: String) {
                self.kind = kind
                self.id = id
            }
        }
        public struct Declared: Decodable, Equatable, Sendable {
            public let visible: Bool
            public let opacity: Double
            public let box: Box
            public init(visible: Bool, opacity: Double, box: Box) {
                self.visible = visible
                self.opacity = opacity
                self.box = box
            }
            /// Seen, all of it, at `box`: as anything put in a scene is.
            init(_ box: Box) { self.init(visible: true, opacity: 1, box: box) }
        }
        public let id: String
        public let kind: String
        public let source: Source?
        public let visible: Bool
        public let opacity: Double
        public let box: Box
        public let boxFixed: Bool
        public let declared: Declared
        /// The fields this scene's own change holds, and those the change to
        /// every element with the id holds.
        public let changedHere: [String]
        public let changedEverywhere: [String]
        public init(id: String, kind: String, source: Source?, visible: Bool, opacity: Double, box: Box, boxFixed: Bool,
                    declared: Declared, changedHere: [String] = [], changedEverywhere: [String] = []) {
            self.id = id
            self.kind = kind
            self.source = source
            self.visible = visible
            self.opacity = opacity
            self.box = box
            self.boxFixed = boxFixed
            self.declared = declared
            self.changedHere = changedHere
            self.changedEverywhere = changedEverywhere
        }
    }

    public struct Transition: Decodable, Equatable, Sendable, Identifiable {
        public let id: String
        public let kind: String?
        public let durationFrames: Int?
        public init(id: String, kind: String?, durationFrames: Int?) {
            self.id = id
            self.kind = kind
            self.durationFrames = durationFrames
        }
    }

    public init() {}

    /// What `rundown.add` of a scene does to the running order, for a board on
    /// a fixture: the new item, in its place.
    public mutating func add(scene: String, before: String?) -> Item? {
        guard var items = rundown?.items else { return nil }
        let item = Item(id: "\(scene)-2", state: "READY", sceneRef: scene)
        items.insert(item, at: items.firstIndex { $0.id == before } ?? items.endIndex)
        rundown?.items = items
        return item
    }

    /// The same of a file put into the show.
    public mutating func add(file: String, name: String, before: String?, state: String) -> Item? {
        let scene = "media-\(name.lowercased())"
        if scenes?.contains(where: { $0.id == scene }) != true { scenes?.append(Scene(id: scene, name: name)) }
        guard let id = add(scene: scene, before: before)?.id else { return nil }
        return come(id, .init(name: name, file: file, state: state))
    }

    /// The same of a scene made on the board.
    public mutating func add(made name: String, _ elements: [ShellCommand.SceneContent], before: String?) -> Item? {
        let id = "scene-\(name.lowercased().replacingOccurrences(of: " ", with: "-"))"
        scenes?.append(Scene(id: id, name: name, elements: []))
        set(scene: id, name: nil, elements: elements)
        return add(scene: id, before: before)
    }

    /// What `scene.set` does to a fixture's scene.
    public mutating func set(scene id: String, name: String?, elements: [ShellCommand.SceneContent]?) {
        guard let i = scenes?.firstIndex(where: { $0.id == id }), let was = scenes?[i] else { return }
        // The board is told the top first.
        let now = elements?.reversed().compactMap { content -> SceneElement? in
            let made = { (kind: String, source: String, asset: String, box: Box?) in
                let at = Declared(box ?? .full)
                return SceneElement(id: "\(source)-\(asset)", kind: kind, source: .init(kind: source, id: asset), visible: true, opacity: 1, box: at.box, boxFixed: false, declared: at)
            }
            return switch content {
            case .has(let e): was.elements?.first { $0.id == e }
            case .source(let kind, let source, let box): made(kind == .media ? "clip" : kind.rawValue, kind == .media ? "asset" : kind.rawValue, source, box)
            case .file(let file, _, let box): made("clip", "asset", file, box)
            }
        }
        scenes?[i] = Scene(id: id, name: name ?? was.name, elements: now ?? was.elements)
    }

    private typealias Declared = SceneElement.Declared

    /// How far a fixture's file has come.
    @discardableResult
    public mutating func come(_ item: String, _ media: Item.Media) -> Item? {
        guard let i = rundown?.items.firstIndex(where: { $0.id == item }) else { return nil }
        rundown?.items[i].media = media
        rundown?.items[i].added = true
        rundown?.items[i].clip = !media.file.hasSuffix(".png")
        return rundown?.items[i]
    }

    /// The item with these graphics of its own (a fixture's).
    public mutating func give(_ graphics: [Item.ItemGraphic], to item: String) {
        guard let i = rundown?.items.firstIndex(where: { $0.id == item }) else { return }
        rundown?.items[i].graphics = graphics
    }

    /// The item without its graphic from `templateId` (a fixture's).
    public mutating func takeOff(_ templateId: String, from item: String) {
        guard let i = rundown?.items.firstIndex(where: { $0.id == item }) else { return }
        rundown?.items[i].graphics?.removeAll { $0.templateId == templateId }
    }
}
