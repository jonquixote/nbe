import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// Who may send what, before anything is sent.
@MainActor
final class BoardTests: XCTestCase {
    /// The commands the shell calls reads are the ones the `monitor` role may
    /// send, and no other.
    func testTheReadOnlyCommandsAreExactlyTheMonitorRolesCommands() throws {
        let catalog = try CommandCatalog.bundled()
        for command in ShellCommand.samples {
            let monitorMay = try XCTUnwrap(catalog[command.name], command.name).allows(.monitor)
            XCTAssertEqual(command.isReadOnly, monitorMay, "\(command.name): read-only \(command.isReadOnly), monitor \(monitorMay)")
        }
        XCTAssertEqual(
            Set(ShellCommand.samples.filter(\.isReadOnly).map(\.name)),
            ["show.getState", "system.status", "system.telemetry.subscribe"])
    }

    /// One window for every session: what a role may not send, its board does
    /// not offer.
    func testAMonitorsBoardOffersNothingThatChangesTheShow() {
        let model = ShellModel()
        model.loadFixture(staleSeconds: 0)
        model.now = Date()
        model.connection = .connected(role: .monitor)
        model.role = .monitor
        for command in ShellCommand.samples {
            XCTAssertEqual(model.may(command), command.isReadOnly, command.name)
        }
        XCTAssertFalse(model.mayOpenShow)
        model.role = .admin
        XCTAssertTrue(model.may(.showStart), "§16.0 gives show.start to admin alone")
    }

    func testWithContactTheSampleShowMaySendEverything() {
        let model = ShellModel()
        model.loadFixture(staleSeconds: 0)
        model.now = Date()
        XCTAssertTrue(ShellCommand.samples.allSatisfy { model.may($0) })
        model.run(.take(transition: .cut, durationFrames: nil))
        XCTAssertTrue(model.log.first?.hasPrefix("→ view.take") == true, model.log.first ?? "")
    }

    /// File > Open Show… and the OPEN SHOW key: a second load is a reload, and
    /// never under a show that runs.
    func testAnotherShowOpensInPlaceOfTheOneLoadedButNotWhileItRuns() throws {
        let model = ShellModel()
        model.loadFixture(state: .noShow)
        model.now = Date()
        XCTAssertNil(model.status.package)
        XCTAssertTrue(model.mayOpenShow)
        XCTAssertEqual(model.openShow(path: "/shows/live").payload, ["packagePath": .string("/shows/live")])

        model.loadFixture(staleSeconds: 0)
        XCTAssertFalse(model.mayOpenShow, "it runs")
        model.status = try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"showState":"STOPPED","package":{"id":"a","name":"A","path":"/shows/a"}}"#.utf8))
        model.telemetry.showState = "STOPPED"
        XCTAssertTrue(model.mayOpenShow)
        XCTAssertEqual(model.openShow(path: "/shows/b").payload, ["packagePath": .string("/shows/b"), "mode": .string("reload")])
        model.status.showState = "STOPPED"
        model.telemetry.showState = "RUNNING"
        XCTAssertFalse(model.mayOpenShow, "the engine's own word wins over an older status")
    }

    /// The engine's ticks say the device was lost, then reopened (U5): the
    /// board says so while it is, and stops.
    func testALostAudioDeviceIsANoticeUntilItIsBack() throws {
        let model = ShellModel()
        model.loadFixture(state: .audioLost)
        let notice = BoardBanners.of(status: model.status, telemetry: model.telemetry).first
        XCTAssertEqual(notice?.title, "AUDIO LOST")
        XCTAssertEqual(notice?.role, .fault)
        XCTAssertTrue(notice?.detail.contains("retrying the device") == true, notice?.detail ?? "")
        model.telemetry.audioDevice = try JSONDecoder().decode(
            AudioDevice.self, from: Data(#"{"state":"open","name":"MacBook Pro Speakers","rateHz":48000,"reason":null}"#.utf8))
        XCTAssertEqual(BoardBanners.of(status: model.status, telemetry: model.telemetry), [])
    }
}

/// The tick's `soundboardVoices`.
final class BoardSoundsTests: XCTestCase {
    func testTheTickDecodesTheField() throws {
        let t = try JSONDecoder().decode(Telemetry.self, from: Data(#"{"soundboardVoices":[{"playbackId":1,"assetId":"stab","elapsedMs":10,"durationMs":400}]}"#.utf8))
        XCTAssertEqual(t.soundboardVoices?.first?.assetId, "stab")
        let old = try JSONDecoder().decode(Telemetry.self, from: Data(#"{"showState":"RUNNING"}"#.utf8))
        XCTAssertNil(old.soundboardVoices)
    }
}
