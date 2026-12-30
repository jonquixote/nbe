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

    /// v0.4.46 row 72: the routines made for the show; nil with no show, and
    /// from an older control plane.
    public var routines: Routines?
    public struct Routines: Decodable, Equatable, Sendable {
        /// What the operator did since WATCH ME, as steps.
        public struct Watching: Decodable, Equatable, Sendable {
            /// The routine they are for; nil for a new one.
            public let routineId: String?
            public let steps: [Routine.Step]
            public init(routineId: String? = nil, steps: [Routine.Step] = []) {
                self.routineId = routineId
                self.steps = steps
            }
        }
        public var list: [Routine]
        public var watching: Watching?
        /// Nothing begins by itself (§13.5).
        public var held: Bool
        public init(list: [Routine] = [], watching: Watching? = nil, held: Bool = false) {
            self.list = list
            self.watching = watching
            self.held = held
        }
    }

    /// One key that does several things (§13.6).
    public struct Routine: Decodable, Equatable, Sendable, Identifiable {
        /// A command as the operator would give it, and how long it waits.
        public struct Step: Codable, Equatable, Sendable {
            public let command: String
            public let payload: [String: JSONValue]
            public var afterMs: Int?
            public init(_ command: String, _ payload: [String: JSONValue] = [:], afterMs: Int? = nil) {
                self.command = command
                self.payload = payload
                self.afterMs = afterMs
            }
            public init(_ c: ShellCommand, afterMs: Int? = nil) { self.init(c.name, c.payload, afterMs: afterMs) }
        }
        /// What begins it by itself.
        public struct When: Codable, Equatable, Sendable {
            public enum Kind: String, Codable, Equatable, Sendable { case clock, started, onAir, ended, guest }
            public let kind: Kind
            /// `clock`: "HH:mm".
            public var at: String?
            /// `started`: after START SHOW.
            public var afterMs: Int?
            /// `onAir`, `ended`: whose scene, whose video.
            public var itemRef: String?
            /// `guest`: nil for any of them.
            public var guestId: String?
            /// Kept, and does not begin it now.
            public var off: Bool?
            public init(_ kind: Kind, at: String? = nil, afterMs: Int? = nil, itemRef: String? = nil, guestId: String? = nil, off: Bool? = nil) {
                (self.kind, self.at, self.afterMs, self.itemRef, self.guestId, self.off) = (kind, at, afterMs, itemRef, guestId, off)
            }
        }
        /// Where it is, while it runs.
        public struct Now: Decodable, Equatable, Sendable {
            public enum By: String, Decodable, Equatable, Sendable { case hand, itself }
            /// Its step, from 0.
            public let step: Int
            public let by: By
            /// When a step that waits goes, in ms since 1970.
            public let untilMs: Double?
            public init(step: Int, by: By = .hand, untilMs: Double? = nil) { (self.step, self.by, self.untilMs) = (step, by, untilMs) }
        }
        /// The step that could not be done, and why.
        public struct Stopped: Decodable, Equatable, Sendable {
            public let step: Int
            public let why: String
            public init(step: Int, why: String) { (self.step, self.why) = (step, why) }
        }
        public let id: String
        public var name: String
        public var steps: [Step]
        public var when: When?
        public var now: Now?
        public var stopped: Stopped?
        public init(id: String, name: String, steps: [Step] = [], when: When? = nil, now: Now? = nil, stopped: Stopped? = nil) {
            (self.id, self.name, self.steps, self.when, self.now, self.stopped) = (id, name, steps, when, now, stopped)
        }
    }

    /// v0.4.46 row 71: what the ticker says and how it goes; nil in a show
    /// without one, and from an older control plane.
    public var ticker: Ticker?
    /// The feeds it reads, for a role that may choose them.
    public var feeds: [Feed]?

    public struct Ticker: Decodable, Equatable, Sendable {
        /// The operator's own lines, the news, or both of them.
        public enum Source: String, Decodable, Equatable, Sendable, CaseIterable {
            case manual, rss, mixed
        }
        public struct Mine: Decodable, Equatable, Sendable {
            public let text: String
            public let breaking: Bool
            /// When it goes by itself; nil for one that stays.
            public let endsAtMs: Double?
            public init(_ text: String, breaking: Bool = false, endsAtMs: Double? = nil) {
                self.text = text
                self.breaking = breaking
                self.endsAtMs = endsAtMs
            }
        }
        public struct News: Decodable, Equatable, Sendable, Identifiable {
            public let id: String
            public let text: String
            /// What its feed calls itself.
            public let from: String
            /// The operator left it out.
            public let skipped: Bool
            /// It goes by when the news does.
            public let on: Bool
            public init(id: String, _ text: String, from: String, skipped: Bool = false, on: Bool = true) {
                self.id = id
                self.text = text
                self.from = from
                self.skipped = skipped
                self.on = on
            }
        }
        public enum Way: String, Decodable, Equatable, Sendable {
            /// All in a row that goes by; one at a time.
            case scroll, flip
        }
        public var source: Source
        public var mine: [Mine]
        public var news: [News]
        /// Something breaking goes alone.
        public var breaking: Bool
        /// Pixels a frame, as the operator set it; nil: as the show has it.
        public var speed: Double?
        public var showSpeed: Double
        public var paused: Bool
        public var way: Way
        /// The overlays the show has it in.
        public var overlays: [String]
        public init(source: Source = .manual, mine: [Mine] = [], news: [News] = [], breaking: Bool = false, speed: Double? = nil, showSpeed: Double = 4,
                    paused: Bool = false, way: Way = .scroll, overlays: [String] = []) {
            self.source = source
            self.mine = mine
            self.news = news
            self.breaking = breaking
            self.speed = speed
            self.showSpeed = showSpeed
            self.paused = paused
            self.way = way
            self.overlays = overlays
        }
    }

    public struct Feed: Decodable, Equatable, Sendable, Identifiable {
        public let id: String
        public let url: String
        public let name: String
        public let on: Bool
        /// `off`, `reading`, `open` or `away`.
        public let state: String
        /// Why it is away, in words.
        public let why: String?
        /// When it last answered, in ms since 1970.
        public let readAt: Double?
        public let headlines: Int
        public init(id: String, url: String, name: String, on: Bool = true, state: String = "open", why: String? = nil, readAt: Double? = nil, headlines: Int = 0) {
            self.id = id
            self.url = url
            self.name = name
            self.on = on
            self.state = state
            self.why = why
            self.readAt = readAt
            self.headlines = headlines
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
    /// v0.4.46 row 64: every video, picture and chart there is to put into a scene, the
    /// show's own before the files put into it.
    public var media: [Media]?
    public struct Media: Decodable, Equatable, Sendable, Identifiable {
        /// What an element that shows it names: its asset.
        public let id: String
        /// What the operator calls it; nil for one of the show's own.
        public let name: String?
        /// video, image, chart.
        public let kind: String
        /// loading, ready, failed, missing.
        public let state: String
        /// Where it is, on the Mac the control plane runs on.
        public let path: String?
        /// A video's, when it has an end.
        public let durationFrames: Int?
        /// v0.4.46 row 69: how high its picture is by its width, 1 for one
        /// shaped as the View; nil for one that is not measured yet.
        public let shape: Double?
        /// v0.4.46 row 70: what there is to choose of a chart, once it is read.
        public let chart: ChartFacts?
        public init(id: String, name: String? = nil, kind: String, state: String = "ready", path: String? = nil, durationFrames: Int? = nil, shape: Double? = nil,
                    chart: ChartFacts? = nil) {
            self.id = id
            self.name = name
            self.kind = kind
            self.state = state
            self.path = path
            self.durationFrames = durationFrames
            self.shape = shape
            self.chart = chart
        }
    }
    /// A chart's lines, and the cases each of them has.
    public struct ChartFacts: Decodable, Equatable, Sendable {
        public struct Line: Decodable, Equatable, Sendable, Identifiable {
            public let id: String
            public let name: String
            public init(id: String, name: String) { (self.id, self.name) = (id, name) }
        }
        public let title: String
        public let lines: [Line]
        public let cases: [String]
        public init(title: String, lines: [Line], cases: [String]) { (self.title, self.lines, self.cases) = (title, lines, cases) }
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
    /// v0.4.46 row 61: the transition keys as they go now, in their places (a
    /// cut has nothing to it), and the pictures a wipe can go by.
    public var switches: [TransitionKey]?
    public var pictures: [Picture]?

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

    /// The part of an element's picture that is shown (v0.4.46 row 58), in the
    /// picture's own fractions.
    public struct Crop: Codable, Equatable, Sendable {
        public var u: Double
        public var v: Double
        public var w: Double
        public var h: Double
        public init(u: Double, v: Double, w: Double, h: Double) {
            self.u = u
            self.v = v
            self.w = w
            self.h = h
        }
        public static let all = Crop(u: 0, v: 0, w: 1, h: 1)
    }

    /// What is taken out of a picture's background (v0.4.46 row 57): "green",
    /// "blue" or a colour of its own, "#RRGGBB", and how much of it.
    public struct Wall: Codable, Equatable, Sendable {
        public var color: String
        public var tolerance: Double
        public init(color: String, tolerance: Double) {
            self.color = color
            self.tolerance = tolerance
        }
    }

    /// How a picture looks beside what is in it (v0.4.46 row 66), by the
    /// protocol's names: at 0 each does nothing.
    public enum Effect: String, Sendable, CaseIterable {
        case brightness, contrast, saturation, warmth, sharpness, blur, corners
        /// Less of it is there to be had, down to -1.
        public var bothWays: Bool { [.brightness, .contrast, .saturation, .warmth].contains(self) }
    }

    /// What is round a picture, and its words (v0.4.46 row 69): an edge, a
    /// panel under it, a band for its heading, a shadow.
    public struct Frame: Decodable, Equatable, Sendable {
        public var color: String
        public var width: Double
        public var corners: Double
        public var panel: String
        /// How much of the panel there is.
        public var opacity: Double
        /// The band's colour; nil: the heading is on the panel.
        public var accent: String?
        public var shadow: Double
        public var heading: String
        public var text: String
        /// All of the picture is seen, rather than its place being filled.
        public var whole: Bool
        /// Its words are in the show's own letters.
        public var font: Font
        public enum Font: String, Decodable, Sendable { case house, show }

        public init(color: String = "#ffffff", width: Double = 0, corners: Double = 0, panel: String = "#0b0e13", opacity: Double = 0, accent: String? = nil,
                    shadow: Double = 0, heading: String = "", text: String = "", whole: Bool = false, font: Font = .house) {
            (self.color, self.width, self.corners, self.panel, self.opacity) = (color, width, corners, panel, opacity)
            (self.accent, self.shadow, self.heading, self.text, self.whole, self.font) = (accent, shadow, heading, text, whole, font)
        }

        /// As a picture without one is.
        public static let none = Frame()
        /// Its words, as much of them as there can be.
        public static let headingMost = 160, textMost = 800
        public var hasWords: Bool { !heading.isEmpty || !text.isEmpty }
        /// There is something of it to see.
        public var isThere: Bool { width > 0 || opacity > 0 || shadow > 0 || hasWords }
    }

    /// How a chart is shown (v0.4.46 row 70): each of its lines in a panel of
    /// its own, or all in one; and which of them, nil for all.
    public struct Chart: Decodable, Equatable, Sendable {
        public enum Look: String, Decodable, Sendable, CaseIterable { case panels, combined }
        public var look: Look
        public var lines: [String]?
        public init(look: Look = .panels, lines: [String]? = nil) { (self.look, self.lines) = (look, lines) }
    }

    /// How an element comes into the picture, and goes the same way back
    /// (v0.4.46 row 65).
    public struct Entrance: Decodable, Equatable, Sendable {
        public enum Kind: String, Decodable, Sendable, CaseIterable { case cut, fade, slide, grow }
        public let kind: Kind
        /// Nil for a cut that says none.
        public let durationFrames: Int?
        public init(kind: Kind, durationFrames: Int?) {
            self.kind = kind
            self.durationFrames = durationFrames
        }
    }

    /// v0.4.46 row 67: how loud a video's own sound is in a scene, and
    /// whether it is on: off, it is as loud as it was when it is on again.
    public struct Sound: Decodable, Equatable, Sendable {
        public let gainDb: Double
        public let muted: Bool
        public init(gainDb: Double, muted: Bool) {
            self.gainDb = gainDb
            self.muted = muted
        }
    }

    /// What a video does after its last picture (v0.4.46 row 84).
    public enum AtEnd: String, Decodable, Sendable, CaseIterable {
        case stay, hide, again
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
            /// Nil: all of it, as from a control plane that does not say.
            public let crop: Crop?
            public let wall: Wall?
            /// By `Effect`'s names; one that is not there does nothing.
            public let effects: [String: Double]?
            public let sound: Sound?
            public let entrance: Entrance?
            public let frame: Frame?
            public let chart: Chart?
            public let atEnd: AtEnd?
            public init(visible: Bool, opacity: Double, box: Box, crop: Crop? = nil, wall: Wall? = nil, effects: [String: Double]? = nil, sound: Sound? = nil, entrance: Entrance? = nil,
                        frame: Frame? = nil, chart: Chart? = nil, atEnd: AtEnd? = nil) {
                self.visible = visible
                self.opacity = opacity
                self.box = box
                self.crop = crop
                self.wall = wall
                self.effects = effects
                self.sound = sound
                self.entrance = entrance
                self.frame = frame
                self.chart = chart
                self.atEnd = atEnd
            }
            /// Seen, all of it, at `box`, and it comes and goes as most do:
            /// as anything put in a scene is.
            init(_ box: Box, sound: Sound? = nil, frame: Frame? = nil, chart: Chart? = nil, atEnd: AtEnd? = nil) {
                self.init(visible: true, opacity: 1, box: box, sound: sound, entrance: .init(kind: .fade, durationFrames: 9), frame: frame, chart: chart, atEnd: atEnd)
            }
        }
        public let id: String
        public let kind: String
        public let source: Source?
        /// The group it is in (v0.4.46 row 60): its box is a part of that one's.
        public private(set) var group: String?
        public let visible: Bool
        public let opacity: Double
        public let box: Box
        public let crop: Crop?
        public let wall: Wall?
        /// Its colours and its edges (v0.4.46 row 66).
        public let effects: [String: Double]?
        /// Its own sound (v0.4.46 row 67); nil for what has none.
        public let sound: Sound?
        /// How it comes and goes (v0.4.46 row 65).
        public let entrance: Entrance?
        public let boxFixed: Bool
        /// How a slideshow goes, and its pictures (v0.4.46 row 62); nil for what is none.
        public var slides: Slides?
        /// What is round it, and its words (v0.4.46 row 69); nil where nothing
        /// was ever said of one.
        public private(set) var frame: Frame?
        /// How it is shown, where it is a chart (v0.4.46 row 70).
        public let chart: Chart?
        /// What a video does after its last picture (v0.4.46 row 84); nil for
        /// what has none.
        public let atEnd: AtEnd?
        public private(set) var declared: Declared
        /// The fields this scene's own change holds, and those the change to
        /// every element with the id holds.
        public let changedHere: [String]
        public let changedEverywhere: [String]
        public init(id: String, kind: String, source: Source?, group: String? = nil, visible: Bool, opacity: Double, box: Box, crop: Crop? = nil, wall: Wall? = nil,
                    effects: [String: Double]? = nil, sound: Sound? = nil, entrance: Entrance? = nil, frame: Frame? = nil, chart: Chart? = nil, atEnd: AtEnd? = nil, boxFixed: Bool, declared: Declared, changedHere: [String] = [], changedEverywhere: [String] = []) {
            self.id = id
            self.kind = kind
            self.source = source
            self.group = group
            self.visible = visible
            self.opacity = opacity
            self.box = box
            self.crop = crop
            self.wall = wall
            self.effects = effects
            self.sound = sound
            self.entrance = entrance
            self.frame = frame
            self.chart = chart
            self.atEnd = atEnd
            self.boxFixed = boxFixed
            self.declared = declared
            self.changedHere = changedHere
            self.changedEverywhere = changedEverywhere
        }

        /// The same as a slideshow that goes so.
        public func showing(_ slides: Slides) -> SceneElement {
            var e = self
            e.slides = slides
            return e
        }

        /// The same in this frame from the start, for a board on a fixture.
        public func wearing(_ frame: Frame) -> SceneElement {
            var e = self
            let d = declared
            (e.frame, e.declared) = (frame, .init(visible: d.visible, opacity: d.opacity, box: d.box, crop: d.crop, wall: d.wall, effects: d.effects, sound: d.sound, entrance: d.entrance, frame: frame, chart: d.chart, atEnd: d.atEnd))
            return e
        }

        /// The same in `group`, for a board on a fixture.
        func within(_ group: String?) -> SceneElement {
            var e = self
            e.group = group
            return e
        }
    }

    /// v0.4.46 row 62: pictures one after the other.
    public struct Slides: Decodable, Equatable, Sendable {
        public struct Picture: Decodable, Equatable, Sendable, Identifiable {
            public let id: String
            public let name: String
            /// ready, loading, failed, missing.
            public let state: String
            /// Where it is on this Mac.
            public let path: String?
            public init(id: String, name: String, state: String = "ready", path: String? = nil) {
                self.id = id
                self.name = name
                self.state = state
                self.path = path
            }
        }
        /// How long each stays.
        public var seconds: Double
        /// How the next one comes: cut, mix, slide.
        public var change: String
        public var loop: Bool
        /// After the last one there is nothing, rather than that one still.
        public var hideWhenDone: Bool
        /// It goes on only when it is told to.
        public var byHand: Bool
        /// A picture of another shape fills the place, rather than being seen whole.
        public var fill: Bool
        public var pictures: [Picture]
        public init(_ pictures: [Picture], seconds: Double = 5, change: String = "mix", loop: Bool = true, hideWhenDone: Bool = false, byHand: Bool = false, fill: Bool = false) {
            self.pictures = pictures
            self.seconds = seconds
            self.change = change
            self.loop = loop
            self.hideWhenDone = hideWhenDone
            self.byHand = byHand
            self.fill = fill
        }

        /// The same after `change`, for a board on a fixture.
        func after(_ c: ShellCommand.SlidesChange) -> Slides {
            var s = self
            if let new = c.pictures {
                s.pictures = new.map { p in
                    switch p {
                    case .has(let id): pictures.first { $0.id == id } ?? .init(id: id, name: id)
                    case .file(let file, let name): .init(id: "media-\(file)", name: name, state: "loading")
                    }
                }
            }
            (s.seconds, s.change, s.loop) = (c.seconds ?? seconds, c.change ?? change, c.loop ?? loop)
            (s.hideWhenDone, s.byHand, s.fill) = (c.hideWhenDone ?? hideWhenDone, c.byHand ?? byHand, c.fill ?? fill)
            return s
        }
    }

    /// Which picture each slideshow on a monitor is at, as the render node says.
    public var slides: [SlidesAt]?
    public struct SlidesAt: Decodable, Equatable, Sendable {
        /// view, preview.
        public let on: String
        /// The scene it is of; nil of one over the scenes.
        public let sceneId: String?
        public let elementId: String
        /// Nil with none up.
        public let assetId: String?
        public init(on: String, sceneId: String?, elementId: String, assetId: String?) {
            self.on = on
            self.sceneId = sceneId
            self.elementId = elementId
            self.assetId = assetId
        }
    }

    /// Which videos are on the View, and since when, as the render node says
    /// (v0.4.46 row 84).
    public var clips: [ClipOnAir]?
    public struct ClipOnAir: Decodable, Equatable, Sendable {
        /// The scene it is of; nil of one over the scenes.
        public let sceneId: String?
        public let elementId: String
        /// The master frame of its first picture, and how many it lasts.
        public let sinceFrame: Int
        public let frames: Int
        public init(sceneId: String?, elementId: String, sinceFrame: Int, frames: Int) {
            self.sceneId = sceneId
            self.elementId = elementId
            self.sinceFrame = sinceFrame
            self.frames = frames
        }
    }

    /// How a transition key goes. What its kind does not have, or goes without, is nil.
    public struct TransitionKey: Decodable, Equatable, Sendable {
        public let kind: String
        public var durationFrames: Int?
        /// right, left, down, up.
        public var direction: String?
        /// edge, diagonal, circle, clock, doors, blinds.
        public var shape: String?
        /// How wide its edge is, 0 to 1 of the whole way.
        public var softness: Double?
        /// The picture it goes by in place of the shape.
        public var matteAssetId: String?
        /// #rrggbb.
        public var color: String?
        /// The operator set it: it does not go as the show was written.
        public var changed: Bool?
        public init(kind: String, durationFrames: Int? = nil, direction: String? = nil, shape: String? = nil, softness: Double? = nil,
                    matteAssetId: String? = nil, color: String? = nil, changed: Bool? = nil) {
            self.kind = kind
            self.durationFrames = durationFrames
            self.direction = direction
            self.shape = shape
            self.softness = softness
            self.matteAssetId = matteAssetId
            self.color = color
            self.changed = changed
        }
    }

    public struct Picture: Decodable, Equatable, Sendable, Identifiable {
        public let id: String
        public let name: String
        public init(id: String, name: String) {
            self.id = id
            self.name = name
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
        let id = (2...).lazy.map { "\(scene)-\($0)" }.first { id in !items.contains { $0.id == id } }!
        let item = Item(id: id, state: "READY", sceneRef: scene)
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
        let stem = "scene-\(name.lowercased().replacingOccurrences(of: " ", with: "-"))"
        let id = ([stem] + (2...50).map { "\(stem)-\($0)" }).first { id in scenes?.contains { $0.id == id } != true } ?? stem
        scenes?.append(Scene(id: id, name: name, elements: []))
        set(scene: id, name: nil, elements: elements)
        return add(scene: id, before: before)
    }

    /// The same of a whole story: the first of it.
    public mutating func add(story: [ShellCommand.StoryScene], before: String?) -> Item? {
        var first: Item?
        for scene in story {
            let (item, graphic): (Item?, ShellCommand.ItemGraphic?) = switch scene {
            case .has(let id, let graphic): (add(scene: id, before: before), graphic)
            case .made(let name, let elements, let graphic): (add(made: name, elements, before: before), graphic)
            }
            if let item, let g = graphic { give([.init(templateId: g.templateId, fields: g.fields, seconds: g.seconds)], to: item.id) }
            first = first ?? item
        }
        return first
    }

    /// What `scene.set` does to a fixture's scene.
    public mutating func set(scene id: String, name: String?, elements: [ShellCommand.SceneContent]?) {
        guard let i = scenes?.firstIndex(where: { $0.id == id }), let was = scenes?[i] else { return }
        // What is in which group, from the groups the command names and those it leaves as they are.
        var groups: [String: String] = [:]
        for content in elements ?? [] {
            switch content {
            case .has(let g): for e in was.elements ?? [] where e.group == g { groups[e.id] = g }
            case .holds(let g, let children): for e in children { groups[e] = g }
            case .group(let children): for e in children { groups[e] = "group" }
            default: break
            }
        }
        let files = media
        // The board is told the top first.
        let now = elements?.reversed().compactMap { given -> SceneElement? in
            let (inner, frame): (ShellCommand.SceneContent, Frame?) = if case .framed(let inner, let change) = given { (inner, Frame.none.after(change)) } else { (given, nil) }
            let (content, quiet, round): (ShellCommand.SceneContent, Bool, Bool) = switch inner {
            case .quiet(let inner): (inner, true, false)
            case .behind(let inner, let video): (inner, video, video)
            default: (inner, false, false)
            }
            let made = { (kind: String, source: String, asset: String, box: Box?) in
                let is_ = files?.first { $0.id == asset }?.kind ?? Self.kind(asset)
                let chart = kind == "clip" && is_ == "chart"
                let video = kind == "clip" && is_ == "video"
                let at = Declared(box ?? .full, sound: video ? .init(gainDb: 0, muted: quiet) : nil, chart: chart ? Chart() : nil, atEnd: video ? round ? .again : .stay : nil)
                return SceneElement(id: "\(source)-\(asset)", kind: chart ? "chart" : kind, source: .init(kind: source, id: asset), visible: true, opacity: 1, box: at.box, sound: at.sound, entrance: at.entrance,
                                    chart: at.chart, atEnd: at.atEnd, boxFixed: false, declared: at)
            }
            let element: SceneElement? = switch content {
            case .has(let e), .holds(let e, _): was.elements?.first { $0.id == e }?.within(groups[e])
            case .group: SceneElement(id: "group", kind: "group", source: nil, visible: true, opacity: 1, box: .full, entrance: Declared(.full).entrance, boxFixed: false, declared: Declared(.full))
            case .source(let kind, let source, let box): made(kind == .media ? "clip" : kind == .scene ? "sceneRef" : kind.rawValue, kind == .media ? "asset" : kind.rawValue, source, box)
            case .file(let file, _, let box): made("clip", "asset", file, box)
            case .slides(let e, let change): was.elements?.first { $0.id == e }.map { $0.showing(($0.slides ?? Slides([])).after(change)) }
            case .slideshow(let pictures, let box):
                SceneElement(id: "slideshow", kind: "slideshow", source: nil, visible: true, opacity: 1, box: box ?? .full, entrance: Declared(.full).entrance, boxFixed: false, declared: Declared(box ?? .full))
                    .showing(Slides([]).after(.init(pictures: pictures)))
            case .card(let change, let box):
                SceneElement(id: "words", kind: "card", source: nil, visible: true, opacity: 1, box: box ?? .full, entrance: Declared(.full).entrance, boxFixed: false, declared: Declared(box ?? .full))
                    .wearing(Frame.none.after(change))
            case .quiet, .behind, .framed: nil
            }
            return frame.flatMap { f in element?.wearing(f) } ?? element
        }
        scenes?[i] = Scene(id: id, name: name ?? was.name, elements: now ?? was.elements)
    }

    private typealias Declared = SceneElement.Declared

    /// What a file of a fixture's show is, by its name.
    private static func kind(_ file: String) -> String {
        file.hasSuffix(".png") ? "image" : file.hasSuffix(".json") || file.hasSuffix(".csv") ? "chart" : "video"
    }

    /// How far a fixture's file has come.
    @discardableResult
    public mutating func come(_ item: String, _ media: Item.Media) -> Item? {
        guard let i = rundown?.items.firstIndex(where: { $0.id == item }) else { return nil }
        rundown?.items[i].media = media
        rundown?.items[i].added = true
        rundown?.items[i].clip = Self.kind(media.file) == "video"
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
