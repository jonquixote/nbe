import NBEProtocol
import XCTest
@testable import NBEShell

/// A show opened without some of its files (v0.4.46 row 44): what the board
/// says of them, and what one press finds.
@MainActor
final class MissingFilesTests: XCTestCase {
    private typealias File = ShowStateView.Missing

    private let storm = File(id: "storm", kind: "video", source: "media/storm.mp4")
    private let map = File(id: "map", kind: "image", source: "media/maps/Map.png")
    private let horn = File(id: "horn", kind: "audio", source: "sounds/horn.wav")
    private let keyed = File(id: "keyed", kind: "alphaVideo", source: "media/keyed.mov")

    private func show(_ files: [File], warnings: [String]? = nil, items: [ShowStateView.Item] = [], sounds: [String]? = nil) -> ShowStateView {
        var s = ShowStateView()
        s.missing = files
        s.warnings = warnings
        s.rundown = .init(id: "R", items: items)
        s.sounds = sounds
        return s
    }

    /// An item that waits for one of the show's own files.
    private func item(_ id: String, waits file: File?) -> ShowStateView.Item {
        var i = ShowStateView.Item(id: id, durationFrames: 74, state: "READY", sceneRef: "SCN_\(id)", clip: true)
        i.media = file.map { .init(id: $0.id, name: $0.found ?? MissingFiles.name($0), file: $0.source, state: $0.state, reason: $0.reason) }
        return i
    }

    private func found(_ f: File, _ state: String, reason: String? = nil) -> File {
        File(id: f.id, kind: f.kind, source: f.source, found: "New", state: state, reason: reason)
    }

    // MARK: What is said

    func testItSaysWhichInPlainWords() {
        XCTAssertEqual(MissingFiles.words(storm), "storm.mp4 is missing")
        XCTAssertEqual(MissingFiles.words(found(storm, "failed", reason: "This video cannot be played.")), "New cannot be shown. This video cannot be played.")
        XCTAssertEqual(MissingFiles.words(keyed), "keyed.mov is missing: put it back in the show's folder, then open the show again")
        XCTAssertEqual(MissingFiles.open(show([storm, found(map, "ready"), found(horn, "loading")])).map(\.id), ["storm"], "found, it is missing no more")
        XCTAssertEqual(MissingFiles.next(show([keyed, map]))?.id, "map", "FIND is for what can be found")
        XCTAssertNil(MissingFiles.next(show([keyed])))
        XCTAssertEqual(MissingFiles.open(nil), [], "and a control plane that does not say has none")
    }

    func testStartSaysWhatIsMissingAndArms() {
        let without = show([storm, map], warnings: ["storm.mp4 is missing", "Map.png is missing", "x"])
        XCTAssertEqual(ShowStep.before(without, "LOADED"), "storm.mp4 is missing, and 2 more")
        XCTAssertEqual(ShowStep.before(show([storm], warnings: ["storm.mp4 is missing"]), "LOADED"), "storm.mp4 is missing")
        XCTAssertNil(ShowStep.before(without, "RUNNING"), "the operator knew, and started it")
        XCTAssertNil(ShowStep.before(show([], warnings: []), "LOADED"))
        XCTAssertEqual(ShowStep.start(without), .showStartAnyway)
        XCTAssertTrue(ArmedStops.needsArming(ShowStep.start(without)))
        XCTAssertEqual(ShowStep.start(without).payload, ["allowWarnings": .bool(true)])
        for whole in [show([], warnings: []), show([], warnings: nil)] {
            XCTAssertEqual(ShowStep.start(whole), .showStart)
            XCTAssertFalse(ArmedStops.needsArming(ShowStep.start(whole)))
        }
    }

    func testItsTileIsRedAndAClickSaysWhy() {
        let items = [item("A", waits: nil), item("B", waits: storm), item("C", waits: nil)]
        let s = show([storm], items: items)
        let tile = SceneTile.of(items[1], show: s, viewItem: "A", previewItem: nil, fallback: false, rate: 30)
        XCTAssertEqual([tile.role, .fault], [.fault, tile.role])
        XCTAssertEqual([tile.word, tile.detail, tile.reason], ["MISSING", "", "storm.mp4 is missing"])
        for previewOn in [true, false] {
            XCTAssertEqual(SceneClick.of(item: items[1], viewItem: "A", previewItem: nil, previewOn: previewOn, transition: .cut), .nothing("storm.mp4 is missing"))
        }
        let next = RunningOrder.next(after: "A", in: items)
        XCTAssertEqual([next.item?.id, next.passed.first?.id], ["C", "B"], "what goes on by itself passes over it")
        XCTAssertEqual(RunningOrder.note(passed: next.passed, show: s), "Passed over SCN B (missing)")
        // Found, it is as any scene of the show, and says so while it waits.
        let waits = item("B", waits: found(storm, "loading"))
        let after = SceneTile.of(waits, show: show([found(storm, "loading")], items: [waits]), viewItem: nil, previewItem: nil, fallback: false, rate: 30)
        XCTAssertEqual([after.word, after.detail], ["GETTING READY", "0:03"], "by its own name, not as a dropped file")
        XCTAssertEqual(RunningOrder.title("Undo", .init(did: "find", itemId: nil), show: s), "Undo Find Missing Files")
    }

    func testASoundsPadSaysSoToo() {
        let s = show([horn], sounds: ["stab", "horn"])
        let pads = SoundPad.pads(sounds: s.sounds!, voices: [], show: s)
        XCTAssertEqual(pads.map(\.missing), [nil, "horn.wav is missing"])
    }

    // MARK: What is found

    private func pairs(_ picked: [String], for asked: String, in files: [File], there: Set<String> = []) -> [String: String] {
        let out = MissingFiles.pairs(picked.map { URL(fileURLWithPath: $0) }, for: asked, in: show(files)) { there.contains($0.appendingPathComponent($1).path) }
        XCTAssertEqual(Set(out.map(\.file.id)).count, out.count, "one file for each")
        return Dictionary(uniqueKeysWithValues: out.map { ($0.file.id, $0.at.path) })
    }

    func testWhatIsPickedIsTheOneItWasPickedFor() {
        XCTAssertEqual(pairs(["/v/other.mov"], for: "map", in: [storm, map]), ["map": "/v/other.mov"], "whatever it is called")
        XCTAssertEqual(pairs(["/v/Storm.MP4"], for: "map", in: [storm, map]), ["storm": "/v/Storm.MP4"], "but one that is missing by its own name is that one")
        XCTAssertEqual(pairs(["/v/a.png", "/v/storm.mp4"], for: "map", in: [storm, map]), ["map": "/v/a.png", "storm": "/v/storm.mp4"])
        XCTAssertEqual(pairs(["/v/a.png"], for: "keyed", in: [storm, keyed]), [:], "nothing takes a see-through video's place")
        XCTAssertEqual(pairs(["/v/a.png"], for: "map", in: [found(map, "ready"), storm]), [:], "found by now")
        XCTAssertEqual(pairs([], for: "map", in: [map], there: ["/v/Map.png"]), [:])
    }

    func testTheOthersAreFoundWhereItWas() {
        let all = [storm, map, horn, keyed]
        // Beside it.
        XCTAssertEqual(pairs(["/usb/storm.mp4"], for: "storm", in: all, there: ["/usb/storm.mp4", "/usb/Map.png", "/usb/keyed.mov"]),
                       ["storm": "/usb/storm.mp4", "map": "/usb/Map.png"])
        // Where the show keeps them, in the folder the show was moved to.
        let moved: Set = ["/usb/Show/media/maps/Map.png", "/usb/Show/sounds/horn.wav", "/usb/Show/media/horn.wav"]
        XCTAssertEqual(pairs(["/usb/Show/media/storm.mp4"], for: "storm", in: all, there: moved.union(["/usb/Show/manifest.json"])),
                       ["storm": "/usb/Show/media/storm.mp4", "map": "/usb/Show/media/maps/Map.png", "horn": "/usb/Show/sounds/horn.wav"])
        // In a folder that is no show's, below the one that was picked from.
        XCTAssertEqual(pairs(["/usb/Show/media/storm.mp4"], for: "storm", in: all, there: moved),
                       ["storm": "/usb/Show/media/storm.mp4", "map": "/usb/Show/media/maps/Map.png", "horn": "/usb/Show/media/horn.wav"])
        XCTAssertEqual(pairs(["/Users/x/Downloads/storm.mp4"], for: "storm",
                             in: [File(id: "storm", kind: "video", source: "Downloads/storm.mp4"), File(id: "away", kind: "image", source: "Pictures/me.png")],
                             there: ["/Users/x/Pictures/me.png"]), ["storm": "/Users/x/Downloads/storm.mp4"], "a show does not say where to look in the house")
        // Never out of the folder it was moved to.
        let away = File(id: "away", kind: "image", source: "../private.png")
        XCTAssertEqual(pairs(["/usb/Show/media/storm.mp4"], for: "storm", in: [storm, away], there: ["/usb/Show/manifest.json", "/usb/Show/../private.png", "/usb/private.png"]),
                       ["storm": "/usb/Show/media/storm.mp4"])
        // One of another name says nothing of where the show is.
        XCTAssertEqual(pairs(["/usb/media/new.mp4"], for: "storm", in: all, there: ["/usb/sounds/horn.wav"]), ["storm": "/usb/media/new.mp4"])
    }

    /// With real files: each gets its copy in the show's folder, a sound too,
    /// and all go in as one change.
    func testOnePressFindsThemAll() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("nbe-missing-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let folder = root.appendingPathComponent("copies"), moved = root.appendingPathComponent("moved")
        for d in [folder, moved.appendingPathComponent("media"), moved.appendingPathComponent("sounds")] {
            try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        }
        let clips = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("tests/fixtures/media")
        try FileManager.default.copyItem(at: clips.appendingPathComponent("cfr_30.mp4"), to: moved.appendingPathComponent("media/storm.mp4"))
        try FileManager.default.copyItem(at: clips.appendingPathComponent("tone_44k1.wav"), to: moved.appendingPathComponent("sounds/horn.wav"))

        try Data("{}".utf8).write(to: moved.appendingPathComponent("manifest.json"))
        // A link that has the map's name leads somewhere else.
        let elsewhere = root.appendingPathComponent("elsewhere")
        try FileManager.default.createDirectory(at: elsewhere, withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: clips.appendingPathComponent("cfr_30.mp4"), to: elsewhere.appendingPathComponent("Map.png"))
        try FileManager.default.createSymbolicLink(at: moved.appendingPathComponent("media/Map.png"), withDestinationURL: elsewhere.appendingPathComponent("Map.png"))
        try FileManager.default.createSymbolicLink(at: moved.appendingPathComponent("media/maps"), withDestinationURL: elsewhere)
        XCTAssertTrue(FileManager.default.fileExists(atPath: moved.appendingPathComponent("media/maps/Map.png").path))
        // And so does the Finder's own kind.
        let still = File(id: "still", kind: "image", source: "media/still.png")
        let alias = try elsewhere.appendingPathComponent("Map.png").bookmarkData(options: .suitableForBookmarkFile)
        try URL.writeBookmarkData(alias, to: moved.appendingPathComponent("media/still.png"))

        let model = ShellModel()
        model.loadFixture()
        var s = show([storm, horn, map, still])
        s.mediaFolder = folder.path
        model.show = s
        let desk = MediaDesk()
        let why = await desk.find([moved.appendingPathComponent("media/storm.mp4")], for: "storm", model: model)
        XCTAssertNil(why)
        guard case .assetSet(let files) = model.fixtureSent.last else { return XCTFail("\(model.fixtureSent)") }
        XCTAssertEqual(model.fixtureSent.count, 1, "one change, so one undo")
        XCTAssertEqual(files.map(\.assetId), ["storm", "horn"], "the map is not where a link leads")
        XCTAssertEqual(files.map(\.name), ["storm", "horn"])
        XCTAssertEqual(files.map { URL(fileURLWithPath: $0.file).pathExtension }, ["mp4", "wav"])
        for f in files { XCTAssertTrue(FileManager.default.fileExists(atPath: folder.appendingPathComponent(f.file).path)) }

        // What is no sound is not put in a sound's place, and it says so.
        let no = await desk.find([moved.appendingPathComponent("media/storm.mp4")], for: "horn", model: model)
        XCTAssertNil(no, "storm.mp4 is the storm")
        let film = moved.appendingPathComponent("film.mp4")
        try FileManager.default.copyItem(at: clips.appendingPathComponent("cfr_30.mp4"), to: film)
        model.show?.missing = [horn]
        let sent = model.fixtureSent.count
        let not = await desk.find([film], for: "horn", model: model)
        XCTAssertEqual(not, "film.mp4 is not a sound the show can play: pick a .wav, .mp3, .m4a or .aiff")
        XCTAssertEqual(model.fixtureSent.count, sent)
    }

    // MARK: Dropped on its tile

    func testAFileDroppedOnTheRedTileIsThatFile() {
        let layout = OperateLayout.compute(width: 1440, height: 900, switches: 4)
        let items = [item("A", waits: nil), item("B", waits: storm), item("C", waits: found(map, "loading")), item("D", waits: keyed)]
        let s = show([storm, found(map, "loading"), keyed], items: items)
        let over = { (i: Int) in
            let tile = SceneGrid.frame(i, count: 4, in: layout.tilesFrame)
            return FileDrag(files: [URL(fileURLWithPath: "/v/new.mp4")], at: CGPoint(x: tile.minX + 10, y: tile.midY)).target(in: layout, show: s, viewItem: nil, previewItem: nil, previewOn: true)
        }
        XCTAssertEqual([over(0), over(1), over(2), over(3)], [.gap(0), .missing(1), .gap(2), .gap(3)], "elsewhere it is a scene more")
        XCTAssertEqual(FileDrag(files: [], at: .zero).words(.missing(1)), "Let go: this is the missing file")
    }
}
