import AppKit
import Foundation
import NBEProtocol
import XCTest

@testable import NBEShell

/// Board v2 PR 7: saved layouts, presets, and the banner's own items.
final class BoardLayoutsTests: XCTestCase {
    private func defaults() -> UserDefaults {
        let name = "board-layouts-test-\(UUID().uuidString)"
        let d = UserDefaults(suiteName: name)!
        d.removePersistentDomain(forName: name)
        return d
    }

    func testCaptureThenApplyRoundTripsEveryBoardSetting() {
        let a = defaults()
        var grid = BoardGrid.standard
        grid.move("health", col: 0, row: 0)
        let layout = BoardLayoutFile(
            name: "Mine", mode: "grid", grid: grid,
            sizes: ["banner": .large, "rundown": .small, "outputs": .medium, "sounds": .small, "health": .large],
            panels: ["rundown": false, "outputs": true, "sounds": false, "health": true], previewEqual: true,
            bannerPreset: BannerPreset.custom.rawValue,
            banner: [BannerChoice(kind: .hostMic, icon: "mic.circle"), BannerChoice(kind: .rec)])
        layout.apply(to: a)
        XCTAssertEqual(BoardLayoutFile.capture(name: "Mine", from: a), layout)
    }

    func testAnEmptyBoardCapturesAsTheDefaults() {
        let c = BoardLayoutFile.capture(name: "Fresh", from: defaults())
        XCTAssertEqual(c.mode, "auto")
        XCTAssertEqual(c.grid, .standard)
        XCTAssertEqual(c.panels, BoardLayoutFile.defaultPanels)
        XCTAssertTrue(c.sizes.values.allSatisfy { $0 == .medium })
        XCTAssertEqual(c.bannerPreset, BannerPreset.rehearsal.rawValue)
    }

    /// Applying a layout never unlocks the board or starts editing it.
    func testApplyingNeverUnlocks() {
        let d = defaults()
        d.set(true, forKey: BoardSettings.layoutLocked)
        d.set(false, forKey: BoardSettings.layoutEditing)
        for p in BoardLayoutFile.presets { p.apply(to: d) }
        XCTAssertTrue(d.bool(forKey: BoardSettings.layoutLocked))
        XCTAssertFalse(d.bool(forKey: BoardSettings.layoutEditing))
    }

    func testThePresets() {
        XCTAssertEqual(BoardLayoutFile.presets.map(\.name), ["Standard", "Compact", "Distance"])
        for p in BoardLayoutFile.presets {
            XCTAssertTrue(p.grid.isValid, p.name)
            XCTAssertNotNil(BannerPreset(rawValue: p.bannerPreset), p.name)
        }
        XCTAssertTrue(BoardLayoutFile.presets[1].sizes.values.allSatisfy { $0 == .small })
        XCTAssertTrue(BoardLayoutFile.presets[2].sizes.values.allSatisfy { $0 == .large })
        XCTAssertEqual(BoardLayoutFile.presets[0].duplicate(as: "Copy").name, "Copy")
    }

    func testTheStoreSavesListsAndDeletesAndRefusesAPresetsName() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("board-layouts-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = BoardLayoutStore(directory: dir)
        XCTAssertEqual(store.list(), [])
        try store.save(BoardLayoutFile(name: "Studio B"))
        try store.save(BoardLayoutFile(name: "a/b:c"))
        XCTAssertEqual(store.list().map(\.name), ["a/b:c", "Studio B"])
        XCTAssertEqual(BoardLayoutStore.fileName("a/b:c"), "a_b_c.json", "a name is made safe as a file name")
        XCTAssertThrowsError(try store.save(BoardLayoutFile(name: "Standard")), "presets are read-only")
        try store.delete("Studio B")
        XCTAssertEqual(store.list().map(\.name), ["a/b:c"])
    }

    func testEditingTheBannersItems() {
        var c = BannerTileKind.allCases.map { BannerChoice(kind: $0) }
        c = BannerChoices.toggle(.disk, in: c, on: false)
        XCTAssertFalse(c.contains { $0.kind == .disk })
        c = BannerChoices.toggle(.disk, in: c, on: true)
        XCTAssertEqual(c.last?.kind, .disk, "turned back on, it joins at the end")
        XCTAssertEqual(BannerChoices.toggle(.rec, in: c, on: true), c, "already on: nothing changes")
        c = BannerChoices.move(.disk, by: -1, in: c)
        XCTAssertEqual(c[c.count - 2].kind, .disk)
        XCTAssertEqual(BannerChoices.move(.rec, by: -1, in: c), c, "at the top: nothing moves")
        c = BannerChoices.icon("camera", for: .cameras, in: c)
        XCTAssertEqual(c.first { $0.kind == .cameras }?.icon, "camera")
        c = BannerChoices.icon("video", for: .cameras, in: c)
        XCTAssertNil(c.first { $0.kind == .cameras }?.icon, "the default icon is stored as none")
        XCTAssertEqual(BannerChoices.icon("star", for: .cameras, in: c), c, "an icon outside the catalog is refused")
    }

    /// Every icon in the catalog exists, and has a filled form for on air,
    /// so the second cue survives the operator's choice.
    func testTheIconCatalog() {
        for kind in BannerTileKind.allCases {
            let options = BannerIcons.options(kind)
            XCTAssertFalse(options.isEmpty)
            for icon in options {
                XCTAssertNotNil(NSImage(systemSymbolName: icon, accessibilityDescription: nil), icon)
                let filled = BannerTiles.filled[icon]
                XCTAssertNotNil(filled, "\(icon) has a filled form")
                XCTAssertNotNil(NSImage(systemSymbolName: filled ?? "", accessibilityDescription: nil), filled ?? icon)
            }
        }
    }

    /// The custom banner draws the chosen items, in order, with their icons.
    func testTheCustomBannerUsesTheChoices() throws {
        let t = try JSONDecoder().decode(Telemetry.self, from: Data(#"{"recordState":"recording","engineConnected":true}"#.utf8))
        var s = StatusSnapshot()
        s.showState = "RUNNING"
        let tiles = BannerTiles.compute([BannerChoice(kind: .rec, icon: "circle.circle"), BannerChoice(kind: .sfx)], status: s, telemetry: t)
        XCTAssertEqual(tiles.map(\.kind), [.rec, .sfx])
        XCTAssertEqual(tiles.first?.symbol, "circle.circle")
        XCTAssertEqual(BannerTiles.glyph(tiles[0]), "circle.circle.fill", "on air: the chosen icon's filled form")
        let refused = BannerTiles.compute([BannerChoice(kind: .rec, icon: "star")], status: s, telemetry: t)
        XCTAssertEqual(refused.first?.symbol, "record.circle", "an icon outside the catalog draws the default")
    }

    /// The safety alerts are not banner items and not layout fields: no
    /// layout can hold a way to turn them off.
    func testNoLayoutCanTurnOffTheSafetyAlerts() throws {
        let kinds = Set(BannerTileKind.allCases.map(\.rawValue))
        for alert in BoardLayoutFile.safetyAlwaysOn { XCTAssertFalse(kinds.contains(alert), alert) }
        let keys = try JSONSerialization.jsonObject(with: JSONEncoder().encode(BoardLayoutFile(name: "x"))) as! [String: Any]
        XCTAssertEqual(Set(keys.keys), ["name", "mode", "grid", "sizes", "panels", "previewEqual", "bannerPreset", "banner"])
    }
}
