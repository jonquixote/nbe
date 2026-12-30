import Foundation
import NBEProtocol

// What a video does by itself (v0.4.46 row 84; sheet 3 C7: "restart on
// active, hide on end ... adopt in inspector"). It plays from its first
// picture each time it is shown, and there is nothing to set about that. What
// it does after its last one is one key of its own.

public enum ClipPlay {
    /// Where a video on the air is.
    public enum Now: Equatable, Sendable {
        /// So many seconds are left of it.
        case plays(Int)
        /// Its last picture stands, or it is gone.
        case over
    }

    /// Of the scene on the View alone: in the Preview it waits on its first
    /// picture. Nil of one that is hidden, goes round, or is no video.
    public static func now(_ row: ElementRow, in scene: InspectedScene, show: ShowStateView?, masterFrame: Int?, rate: Int) -> Now? {
        guard scene.live, row.visible, let ends = row.atEnd, ends != .again, let now = masterFrame, rate > 0,
              let clip = show?.clips?.first(where: { $0.elementId == row.id && $0.sceneId == scene.id }) else { return nil }
        let left = clip.sinceFrame + clip.frames - now
        return left <= 0 ? .over : .plays((left + rate - 1) / rate)
    }

    /// Its row's word for it: "0:12 left".
    public static func words(_ now: Now) -> String {
        switch now {
        case .plays(let seconds): "\(seconds / 60):\(String(format: "%02d", seconds % 60)) left"
        case .over: "over"
        }
    }

    /// Whether nothing of it is to be seen, though it is switched on.
    public static func gone(_ row: ElementRow, _ now: Now?) -> Bool { now == .over && row.atEnd == .hide }

    /// It plays once more, from its first picture. In its own scene alone: in
    /// any other it is not over.
    public static func again(_ row: ElementRow, in scene: InspectedScene) -> ShellCommand {
        .elementSet(elementId: row.id, scope: scene.id, visible: true)
    }

    /// The key for what it does at its end: it stands under "0:12 left".
    public static func setting(_ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> Slideshow.Setting? {
        guard let now = row.atEnd else { return nil }
        let words: [(ShowStateView.AtEnd, String, String)] = [
            (.again, "THEN REPEATS", "Start Again from the First Picture"), (.stay, "THEN STOPS", "Stay on Its Last Picture"), (.hide, "THEN HIDES", "Hide the Video"),
        ]
        return .init(word: words.first { $0.0 == now }!.1, title: "After Its End", choices: words.map { end, _, title in
            .init(title: title, on: end == now, command: .elementSet(elementId: row.id, scope: ElementInspector.scope(scene, everyScene), atEnd: end))
        })
    }
}
