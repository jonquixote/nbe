import Foundation

/// The board's settings, kept between runs (the Board menu).
public enum BoardSettings {
    public static let rundown = "board.panel.rundown"
    /// v2: off by default (REC and STREAM are in the banner).
    public static let outputs = "board.panel.outputs.v2"
    public static let sounds = "board.panel.sounds"
    public static let health = "board.panel.health"
    public static let previewEqual = "board.previewEqual"
    public static let bannerPreset = "board.banner.preset"
    /// Each component's size class (board v2 PR 5), by component.
    public static let sizes = ["banner", "rundown", "outputs", "sounds", "health"]
    public static func size(_ component: String) -> String { "board.size.\(component)" }
    /// The layout (board v2 PR 6): "auto" (the fluid layout) or "grid".
    public static let layoutMode = "board.layout.mode"
    /// The grid, as JSON (`BoardGrid`).
    public static let layoutGrid = "board.layout.grid"
    /// Locked by default: nothing moves until the operator unlocks.
    public static let layoutLocked = "board.layout.locked"
    public static let layoutEditing = "board.layout.editing"
    /// The banner's own items when its preset is "custom" (board v2 PR 7),
    /// as JSON ([BannerChoice]).
    public static let bannerCustom = "board.banner.custom"
}
