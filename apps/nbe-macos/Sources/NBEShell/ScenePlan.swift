import NBEProtocol

/// A scene as boxes, for a picture of it too small for more (v0.4.46 row 76):
/// each element where the viewers see it, by its symbol.
public enum ScenePlan {
    public struct Piece: Equatable, Sendable {
        public let box: ShowStateView.Box
        public let symbol: String
        /// It is as large as the frame: the ground the others stand on.
        public let fills: Bool
    }

    /// The lowest first. What is not seen is not there; a group is what is in
    /// it; and words are too small to draw a box for each.
    public static func pieces(_ scene: ShowStateView.Scene?, show: ShowStateView?) -> [Piece] {
        guard let scene else { return [] }
        return ElementInspector.rows(show: show, scene: scene.id, inputs: []).reversed().compactMap { row in
            guard row.visible, !row.isGroup, row.opacity > 0.02, row.box.w > 0.02, row.box.h > 0.02 else { return nil }
            return Piece(box: row.box, symbol: row.symbol, fills: row.box.w > 0.98 && row.box.h > 0.98)
        }
    }
}
