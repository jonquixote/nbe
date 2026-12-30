import NBEProtocol
@testable import NBEShell
import XCTest

/// v0.4.46 row 78: with the Preview on, what the scene on the air is made of
/// is locked until it is unlocked.
final class LiveLockTests: XCTestCase {
    func testTheSceneOnTheAirIsLockedUntilUnlockedAndEachNewOneAgain() {
        var lock = LiveLock()
        XCTAssertTrue(lock.isOn(viewItem: "A", previewOn: true))
        XCTAssertFalse(lock.isOn(viewItem: nil, previewOn: true), "nothing is on the air")
        XCTAssertFalse(lock.isOn(viewItem: "A", previewOn: false), "every click goes to the air, and the board says so")

        lock.turn(viewItem: "A")
        XCTAssertFalse(lock.isOn(viewItem: "A", previewOn: true))
        lock.onAir("A")
        XCTAssertFalse(lock.isOn(viewItem: "A", previewOn: true), "it is the same scene")
        XCTAssertTrue(lock.isOn(viewItem: "B", previewOn: true), "before the board is told, too")
        lock.onAir("B")
        XCTAssertTrue(lock.isOn(viewItem: "B", previewOn: true))
        lock.onAir("A")
        XCTAssertTrue(lock.isOn(viewItem: "A", previewOn: true), "back again, it is locked as any")

        lock.turn(viewItem: "A")
        lock.turn(viewItem: "A")
        XCTAssertTrue(lock.isOn(viewItem: "A", previewOn: true), "the key locks it too")
    }

    func testASceneInTheOneOnTheAirIsSeenWithIt() {
        func scene(_ id: String, _ inside: [(String, String?)]) -> ShowStateView.Scene {
            .init(id: id, name: nil, elements: inside.map { e, scene in
                .init(id: e, kind: scene == nil ? "camera" : "sceneRef", source: scene.map { .init(kind: "scene", id: $0) }, group: nil, visible: true, opacity: 1, box: .full,
                      boxFixed: false, declared: .init(visible: true, opacity: 1, box: .full))
            })
        }
        var show = ShowStateView()
        show.rundown = .init(id: "R", items: [("1", "OUTER"), ("2", "OTHER"), ("3", nil)].map { .init(id: $0, state: "READY", sceneRef: $1) })
        show.scenes = [scene("OUTER", [("cam", nil), ("in", "MIDDLE")]), scene("MIDDLE", [("in2", "INNER")]), scene("INNER", [("pic", nil)]), scene("OTHER", [("cam", nil), ("logo", nil)])]
        func seen(_ item: String?) -> [String] { ["OUTER", "MIDDLE", "INNER", "OTHER"].filter { LiveLock.isSeen($0, viewItem: item, show) } }
        XCTAssertEqual(seen("1"), ["OUTER", "MIDDLE", "INNER"])
        XCTAssertEqual(seen("2"), ["OTHER"])
        XCTAssertEqual(seen("3"), [], "a clip by itself has no scene")
        XCTAssertEqual(seen(nil), [])
        // In every scene: what the viewers see of it counts, wherever the hand is.
        func element(_ id: String, _ item: String?) -> Bool { LiveLock.isSeen(element: id, viewItem: item, show) }
        XCTAssertEqual(["cam", "pic", "logo"].map { element($0, "1") }, [true, true, false])
        XCTAssertEqual(["cam", "pic", "logo"].map { element($0, "2") }, [true, false, true])
        XCTAssertFalse(element("cam", nil))
    }
}
