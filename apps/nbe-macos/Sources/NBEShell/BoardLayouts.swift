import Foundation

/// Board v2 PR 7: a whole board layout, saved by name. Everything the
/// board's settings hold: the layout mode and its grid, each component's
/// size, which panels show, the Preview's size, and the banner's items and
/// icons. The safety alerts (audio device lost, no contact, low disk, the
/// fallback) are not in it: they are the board's bars and curtains, always
/// on, so no layout can remove them.
public struct BoardLayoutFile: Codable, Equatable, Sendable, Identifiable {
    public var name: String
    public var mode: String
    public var grid: BoardGrid
    public var sizes: [String: BoardSize]
    /// rundown, outputs, sounds, health: shown or not.
    public var panels: [String: Bool]
    public var previewEqual: Bool
    /// The banner preset's raw value; with "custom", `banner` is its items.
    public var bannerPreset: String
    public var banner: [BannerChoice]

    public var id: String { name }

    public init(
        name: String, mode: String = "auto", grid: BoardGrid = .standard, sizes: [String: BoardSize] = [:],
        panels: [String: Bool] = BoardLayoutFile.defaultPanels, previewEqual: Bool = false,
        bannerPreset: String = BannerPreset.rehearsal.rawValue, banner: [BannerChoice] = []
    ) {
        self.name = name
        self.mode = mode
        self.grid = grid
        self.sizes = sizes
        self.panels = panels
        self.previewEqual = previewEqual
        self.bannerPreset = bannerPreset
        self.banner = banner
    }

    public static let defaultPanels = ["rundown": true, "outputs": false, "sounds": true, "health": true]

    /// The alerts no layout can turn off (named here so the rule is written
    /// down, and checked by a test against what a layout can hold).
    public static let safetyAlwaysOn = ["audio.device", "no contact", "disk.low", "fallback"]

    /// The built-in presets: apply one, or duplicate it and change the copy.
    public static let presets: [BoardLayoutFile] = [
        BoardLayoutFile(name: "Standard"),
        BoardLayoutFile(
            name: "Compact", sizes: Dictionary(uniqueKeysWithValues: BoardSettings.sizes.map { ($0, .small) }),
            panels: ["rundown": true, "outputs": false, "sounds": false, "health": true],
            bannerPreset: BannerPreset.minimal.rawValue),
        BoardLayoutFile(
            name: "Distance", sizes: Dictionary(uniqueKeysWithValues: BoardSettings.sizes.map { ($0, .large) }),
            panels: ["rundown": true, "outputs": false, "sounds": false, "health": true],
            bannerPreset: BannerPreset.show.rawValue),
    ]

    public static func isPreset(_ name: String) -> Bool { presets.contains { $0.name == name } }

    /// The board's current settings as a layout.
    public static func capture(name: String, from d: UserDefaults) -> BoardLayoutFile {
        let grid = d.string(forKey: BoardSettings.layoutGrid).flatMap { try? JSONDecoder().decode(BoardGrid.self, from: Data($0.utf8)) } ?? .standard
        let banner = d.string(forKey: BoardSettings.bannerCustom).flatMap { try? JSONDecoder().decode([BannerChoice].self, from: Data($0.utf8)) } ?? []
        func flag(_ key: String, _ fallback: Bool) -> Bool { d.object(forKey: key) == nil ? fallback : d.bool(forKey: key) }
        return BoardLayoutFile(
            name: name,
            mode: d.string(forKey: BoardSettings.layoutMode) ?? "auto",
            grid: grid,
            sizes: Dictionary(uniqueKeysWithValues: BoardSettings.sizes.map { ($0, BoardSize(rawValue: d.string(forKey: BoardSettings.size($0)) ?? "") ?? .medium) }),
            panels: [
                "rundown": flag(BoardSettings.rundown, true), "outputs": flag(BoardSettings.outputs, false),
                "sounds": flag(BoardSettings.sounds, true), "health": flag(BoardSettings.health, true),
            ],
            previewEqual: flag(BoardSettings.previewEqual, false),
            bannerPreset: d.string(forKey: BoardSettings.bannerPreset) ?? BannerPreset.rehearsal.rawValue,
            banner: banner)
    }

    /// Put this layout on the board. It does not touch the lock or edit
    /// mode: applying a layout never unlocks one.
    public func apply(to d: UserDefaults) {
        d.set(mode, forKey: BoardSettings.layoutMode)
        d.set(String(decoding: (try? JSONEncoder().encode(grid)) ?? Data(), as: UTF8.self), forKey: BoardSettings.layoutGrid)
        for c in BoardSettings.sizes { d.set((sizes[c] ?? .medium).rawValue, forKey: BoardSettings.size(c)) }
        d.set(panels["rundown"] ?? true, forKey: BoardSettings.rundown)
        d.set(panels["outputs"] ?? false, forKey: BoardSettings.outputs)
        d.set(panels["sounds"] ?? true, forKey: BoardSettings.sounds)
        d.set(panels["health"] ?? true, forKey: BoardSettings.health)
        d.set(previewEqual, forKey: BoardSettings.previewEqual)
        d.set(bannerPreset, forKey: BoardSettings.bannerPreset)
        d.set(String(decoding: (try? JSONEncoder().encode(banner)) ?? Data(), as: UTF8.self), forKey: BoardSettings.bannerCustom)
    }

    /// A copy under a new name (a preset's starting point).
    public func duplicate(as name: String) -> BoardLayoutFile {
        var copy = self
        copy.name = name
        return copy
    }
}

/// The operator's saved layouts: one JSON file each in a directory
/// (~/Library/Application Support/NBE/board-layouts by default).
public struct BoardLayoutStore: Sendable {
    public let directory: URL

    public init(directory: URL) {
        self.directory = directory
    }

    public static var standardDirectory: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Library/Application Support")
        return base.appendingPathComponent("NBE/board-layouts", isDirectory: true)
    }

    /// A name as a file name: letters, digits, space, dash and underscore.
    public static func fileName(_ name: String) -> String {
        let kept = name.unicodeScalars.map { CharacterSet.alphanumerics.contains($0) || " -_".unicodeScalars.contains($0) ? Character($0) : "_" }
        let s = String(kept).trimmingCharacters(in: .whitespaces)
        return (s.isEmpty ? "layout" : s) + ".json"
    }

    /// Saved layouts, by name. A preset's name is refused (presets are
    /// read-only; duplicate one to change it).
    public func save(_ layout: BoardLayoutFile) throws {
        guard !BoardLayoutFile.isPreset(layout.name) else { throw CocoaError(.fileWriteNoPermission) }
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let enc = JSONEncoder()
        enc.outputFormatting = [.prettyPrinted, .sortedKeys]
        try enc.encode(layout).write(to: directory.appendingPathComponent(Self.fileName(layout.name)), options: .atomic)
    }

    public func list() -> [BoardLayoutFile] {
        let urls = (try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)) ?? []
        return urls.filter { $0.pathExtension == "json" }
            .compactMap { try? JSONDecoder().decode(BoardLayoutFile.self, from: Data(contentsOf: $0)) }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    public func delete(_ name: String) throws {
        try FileManager.default.removeItem(at: directory.appendingPathComponent(Self.fileName(name)))
    }
}

/// Editing the banner's items (the Board Layouts window), pure.
public enum BannerChoices {
    /// Turn an item on (it joins at the end) or off.
    public static func toggle(_ kind: BannerTileKind, in c: [BannerChoice], on: Bool) -> [BannerChoice] {
        let without = c.filter { $0.kind != kind }
        return on ? (c.contains { $0.kind == kind } ? c : c + [BannerChoice(kind: kind)]) : without
    }

    /// Choose an item's icon; only an icon from its catalog is kept.
    public static func icon(_ icon: String, for kind: BannerTileKind, in c: [BannerChoice]) -> [BannerChoice] {
        guard BannerIcons.options(kind).contains(icon) else { return c }
        let chosen = icon == BannerIcons.options(kind)[0] ? nil : icon
        guard let i = c.firstIndex(where: { $0.kind == kind }) else { return c + [BannerChoice(kind: kind, icon: chosen)] }
        var out = c
        out[i].icon = chosen
        return out
    }

    /// Move an item up (-1) or down (+1); at an end, nothing moves.
    public static func move(_ kind: BannerTileKind, by step: Int, in c: [BannerChoice]) -> [BannerChoice] {
        guard let i = c.firstIndex(where: { $0.kind == kind }) else { return c }
        let j = i + step
        guard c.indices.contains(j) else { return c }
        var out = c
        out.swapAt(i, j)
        return out
    }
}
