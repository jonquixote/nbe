import Foundation
import NBEProtocol

// With the Preview on, nothing reaches the air by a hand that strays
// (v0.4.46 row 78; the review of 2026-12-28, G10: "The Preview protects scene
// changes and nothing else"). What the scene on the air is made of is locked
// until it is unlocked, and locks itself when another scene comes on.

public struct LiveLock: Equatable, Sendable {
    /// The item on the View it was opened for.
    private var open: String?

    public init() {}

    public static let locked = "It is on the air: press UNLOCK to change it"
    public static let elsewhere = "It is on the air too: unlock that scene first, or change it in this scene alone"

    /// Unlocked, or locked again.
    public mutating func turn(viewItem: String?) { open = open == nil ? viewItem : nil }

    /// Another scene is on the air: it is locked, as every one is at first.
    public mutating func onAir(_ item: String?) { if open != item { open = nil } }

    /// With the Preview off everything goes straight to the air, and the board
    /// says so in red: there is nothing to lock.
    public func isOn(viewItem: String?, previewOn: Bool) -> Bool { previewOn && viewItem != nil && open != viewItem }

    /// A change of what `scene` is made of would be seen by the viewers.
    public static func isSeen(_ scene: String, viewItem: String?, _ show: ShowStateView?) -> Bool { seen(viewItem, show).contains(scene) }

    /// A change of `element` in every scene would be.
    public static func isSeen(element: String, viewItem: String?, _ show: ShowStateView?) -> Bool {
        let scenes = seen(viewItem, show)
        return (show?.scenes ?? []).contains { s in scenes.contains(s.id) && s.elements?.contains { $0.id == element } == true }
    }

    /// The scene on the View, and the scenes that are in it.
    private static func seen(_ item: String?, _ show: ShowStateView?) -> Set<String> {
        var out: Set<String> = []
        var next = [show?.rundown?.items.first { $0.id == item }?.sceneRef].compactMap { $0 }
        while let id = next.popLast() {
            guard out.insert(id).inserted else { continue }
            next += show?.scenes?.first { $0.id == id }?.elements?.compactMap { $0.source?.kind == "scene" ? $0.source?.id : nil } ?? []
        }
        return out
    }
}
