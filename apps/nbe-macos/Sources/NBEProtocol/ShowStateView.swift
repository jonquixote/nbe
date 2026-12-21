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
        public let items: [Item]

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
    }

    public var templates: [Template]?
    public var graphics: [Graphic]?
    public var breakingVisible: Bool?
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
    public var ftbActive: Bool?
    /// Board v3 (2026-12-19): each scene by its own name, in manifest order;
    /// nil from an older control plane.
    public var scenes: [Scene]?
    /// The package's transition presets, for the transition switches.
    public var transitions: [Transition]?

    public struct Scene: Decodable, Equatable, Sendable, Identifiable {
        public let id: String
        public let name: String?
        public init(id: String, name: String?) {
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
}
