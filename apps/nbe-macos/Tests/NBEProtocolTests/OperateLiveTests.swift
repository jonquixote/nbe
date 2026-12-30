import AppKit
import XCTest
@testable import NBEClient
@testable import NBEProtocol
@testable import NBEShell

/// The operating board (spec v0.4.45 row 3), end to end. Every command the
/// board's controls send goes through the same `ShellCommand`, the same
/// client and the admin role the board connects as. It runs against a real
/// control plane, with the real engine and the operator's own show package
/// (`shows/live_show`). Each command is checked where the answer lives: the
/// control plane's state, or the engine's own report on the telemetry tick.
/// That makes this the run sheet (`docs/run-your-show.md`) played by a test.
///
/// Opt-in: skipped unless `NBE_SHELL_E2E_URL`, `NBE_SHELL_E2E_ADMIN_TOKEN`
/// and `NBE_SHELL_E2E_LIVE_SHOW` are set. `scripts/shell-e2e.sh` with
/// `NBE_ENGINE_BIN` sets them.
final class OperateLiveTests: XCTestCase {
    private var url: URL!
    private var token = ""
    private var package = ""

    override func setUpWithError() throws {
        let e = ProcessInfo.processInfo.environment
        guard let u = e["NBE_SHELL_E2E_URL"], let url = URL(string: u),
              let admin = e["NBE_SHELL_E2E_ADMIN_TOKEN"], let pkg = e["NBE_SHELL_E2E_LIVE_SHOW"]
        else { throw XCTSkip("no engine-attached control plane: NBE_SHELL_E2E_URL, the admin token and NBE_SHELL_E2E_LIVE_SHOW are unset") }
        self.url = url
        token = admin
        package = pkg
    }

    private final class Ticks: @unchecked Sendable {
        private let lock = NSLock()
        private var last: Telemetry?
        func set(_ t: Telemetry) { lock.lock(); last = t; lock.unlock() }
        func get() -> Telemetry? { lock.lock(); defer { lock.unlock() }; return last }
    }

    private func wait(_ what: String, _ ticks: Ticks, seconds: Double = 10, _ ok: (Telemetry) -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline {
            if let t = ticks.get(), ok(t) { return }
            try await Task.sleep(for: .milliseconds(100))
        }
        XCTFail("\(what): not reported within \(seconds) s; last tick \(String(describing: ticks.get()))")
    }

    private func state(_ c: ControlPlaneClient) async throws -> ShowStateView {
        let r = try await c.send(.getState)
        XCTAssertTrue(r.ok, "show.getState: \(r)")
        return try XCTUnwrap(r.data).decode(ShowStateView.self)
    }

    private func status(_ c: ControlPlaneClient) async throws -> StatusSnapshot {
        let r = try await c.send(.status)
        XCTAssertTrue(r.ok, "system.status: \(r)")
        return try XCTUnwrap(r.data).decode(StatusSnapshot.self)
    }

    @discardableResult
    private func ok(_ c: ControlPlaneClient, _ cmd: ShellCommand, _ what: String) async throws -> CommandResponse {
        let r = try await c.send(cmd)
        XCTAssertTrue(r.ok, "\(what): \(cmd.name) refused: \(String(describing: r.error))")
        return r
    }

    /// The T-bar pulled from the top to the bottom in three seconds, as the
    /// board sends it: how many moves went out, and what was refused.
    @MainActor
    private func dragTheTbar(_ c: ControlPlaneClient) async throws -> (moves: Int, refusals: [String]) {
        let hand = HandSender()
        var moves = 0
        var refusals: [String] = []
        for i in 1...180 {
            hand.move("tbar", .viewTbar(position: Double(i) / 180, transition: .mix, durationFrames: nil)) { command in
                moves += 1
                do {
                    if let e = try await c.send(command).error { refusals.append("\(e.code) \(e.message)") }
                } catch {
                    refusals.append("\(error)")
                }
            }
            try await Task.sleep(for: .milliseconds(16))
        }
        try await Task.sleep(for: .milliseconds(200))
        return (moves, refusals)
    }

    private func overlays(_ t: Telemetry) -> [String] { t.engineOverlayState?.overlays ?? [] }

    /// A scene tile's click as the board sends it: `SceneClick`'s commands,
    /// in order, each accepted.
    private func click(_ c: ControlPlaneClient, _ id: String, previewOn: Bool, transition: TransitionChoice) async throws {
        let s = try await state(c)
        let item = try XCTUnwrap(s.rundown?.items.first { $0.id == id }, id)
        guard case .send(let commands) = SceneClick.of(
            item: item, viewItem: s.viewItem, previewItem: s.previewItem, previewOn: previewOn, transition: transition)
        else { return XCTFail("a click on \(id) (\(item.state)) sent nothing") }
        for cmd in commands { try await ok(c, cmd, "a click on \(id)") }
    }

    private func until(_ what: String, seconds: Double, _ ok: () async throws -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline {
            if try await ok() { return }
            try await Task.sleep(for: .milliseconds(250))
        }
        XCTFail("\(what): not within \(seconds) s")
    }

    func testTheOperatorRunsTheLiveShowFromTheBoard() async throws {
        let c = ControlPlaneClient(config: .init(url: url, token: token, role: .admin, responseGuard: .seconds(30)))
        _ = try await c.connect()
        let ticks = Ticks()
        let pump = Task {
            for await frame in c.pushes {
                if case .telemetry(let t) = frame { ticks.set(t.data) }
            }
        }
        defer { pump.cancel() }
        try await ok(c, .telemetrySubscribe(intervalMs: 250), "telemetry")

        // The package, and what the board's panels are built from.
        try await ok(c, .showLoad(packagePath: package), "load the live show")
        var s = try await state(c)
        XCTAssertEqual(s.guestIds, ["g1"], "the guest the two-shot and the guest item name")
        XCTAssertTrue((s.sounds ?? []).contains("hit_soft"), "a pad per sound: \(String(describing: s.sounds))")
        let templates = s.templates ?? []
        let name = try XCTUnwrap(templates.first { $0.id == "tpl_name" }, "the name template")
        XCTAssertEqual(GraphicControl.fields(name).map(\.name), ["name", "role"], "its own fields, in order")
        let banner = try XCTUnwrap(templates.first { $0.kind == "breakingBanner" }, "the breaking banner")

        // START SHOW.
        try await ok(c, .showPreflight, "preflight")
        try await wait("the engine has the show", ticks, seconds: 30) { $0.showState == "LOADED" }
        try await ok(c, .showStart, "START SHOW")
        try await wait("the show running", ticks) { $0.showState == "RUNNING" && $0.masterClockFrame ?? 0 > 0 }

        // A rundown click sets NEXT; MIX takes it. A double click cuts.
        try await ok(c, .previewSet(itemRef: "A2"), "rundown click")
        try await wait("A2 in NEXT", ticks) { $0.previewItem == "A2" }
        try await ok(c, .take(transition: .mix, durationFrames: 15), "MIX")
        try await wait("A2 on air", ticks) { $0.viewItem == "A2" }
        try await ok(c, .cut(itemRef: "A3"), "rundown double click")
        try await wait("A3 on air", ticks) { $0.viewItem == "A3" }

        // Board v3 (2026-12-19): one click on a scene, by the monitors on
        // screen. The View alone: the scene goes on air with the transition
        // in force.
        try await click(c, "A2", previewOn: false, transition: TransitionChoice(kind: .mix, durationFrames: 15))
        try await wait("A2 on air from one click", ticks) { $0.viewItem == "A2" }
        // v0.4.46 row 61: how a key goes, set by its menu; undone, it goes as
        // the show was written.
        let keys = TransitionSwitches.of(try await state(c))
        let wipe = try XCTUnwrap(keys.first { $0.kind == .wipe })
        let circle = try XCTUnwrap(TransitionMenu.of(wipe, pictures: [], rate: 30).flatMap(\.choices).first { $0.title == "Circle" })
        try await ok(c, circle.command, "WIPE, Circle")
        let set = try await state(c)
        XCTAssertEqual(TransitionSwitches.of(set).first { $0.kind == .wipe }?.way?.shape, "circle")
        XCTAssertEqual(RunningOrder.title("Undo", set.rundown?.undo, show: set), "Undo Change of Transition")
        try await ok(c, .editUndo, "undo")
        let after = TransitionSwitches.of(try await state(c))
        XCTAssertEqual(after, keys)
        // A clip that has played (DONE) is made ready again by the same
        // click; with the Preview on, it is staged there and nothing else.
        try await ok(c, .cut(itemRef: "A1"), "the open")
        try await until("the open played out (DONE)", seconds: 20) { try await self.state(c).rundown?.items.first { $0.id == "A1" }?.state == "DONE" }
        try await ok(c, .cut(itemRef: "A2"), "back to the host")
        try await wait("A2 on air", ticks) { $0.viewItem == "A2" }
        try await click(c, "A1", previewOn: true, transition: .cut)
        try await wait("A1 staged in the Preview, the View untouched", ticks) { $0.previewItem == "A1" && $0.viewItem == "A2" }
        try await ok(c, .take(transition: .cut, durationFrames: nil), "the open again")
        try await wait("the open on air again", ticks) { $0.viewItem == "A1" }

        // The overlay toggles.
        try await ok(c, .overlayShow(overlayId: "ol_ticker"), "TICKER on")
        try await wait("the engine drawing the ticker", ticks) { self.overlays($0).contains("ol_ticker") }
        try await ok(c, .overlayHide(overlayId: "ol_ticker"), "TICKER off")
        try await wait("the ticker gone", ticks) { !self.overlays($0).contains("ol_ticker") }

        // The manual ticker: typed lines, then the show's own text again.
        try await ok(c, .tickerOverride(items: [.init("First story"), .init("Second story")], mode: .append), "two lines on the ticker")
        try await wait("the engine's ticker override", ticks) { $0.engineOverlayState?.tickerOverrideItems == 2 }
        try await ok(c, .tickerOverride(items: []), "no line of one's own")
        try await wait("the override cleared", ticks) { ($0.engineOverlayState?.tickerOverrideItems ?? 0) == 0 }

        // A graphic's fields, SHOW and HIDE; the banner through breaking.*.
        let nameShow = try XCTUnwrap(GraphicControl.show(name, values: ["name": "Alex Doe", "role": "Studio"]))
        try await ok(c, nameShow, "NAME SHOW")
        try await wait("the engine drawing the name", ticks) { !($0.engineOverlayState?.graphics ?? []).isEmpty }
        s = try await state(c)
        XCTAssertTrue(GraphicControl.onAir(name, show: s), "the board reads it on air")
        try await ok(c, GraphicControl.hide(name), "NAME HIDE")
        try await wait("the name gone", ticks) { ($0.engineOverlayState?.graphics ?? []).isEmpty }
        let bannerShow = try XCTUnwrap(GraphicControl.show(banner, values: ["headline": "Breaking"]))
        XCTAssertEqual(bannerShow.name, "breaking.show")
        try await ok(c, bannerShow, "BREAKING SHOW")
        try await wait("the engine drawing the banner", ticks) { $0.engineOverlayState?.breaking == true }
        try await ok(c, GraphicControl.hide(banner), "BREAKING HIDE")
        try await wait("the banner gone", ticks) { $0.engineOverlayState?.breaking == false }

        // The inspector (v0.4.46 row 23): the two-shot in the Preview, its
        // guest moved, dimmed and hidden in that scene alone, then put back.
        // Each reply waits on the render node, so an accepted press is one
        // the engine took.
        s = try await state(c)
        let twoShot = try XCTUnwrap(s.rundown?.items.first { $0.sceneRef == "SCN_TWO_SHOT" }, "the two-shot")
        try await ok(c, .previewSet(itemRef: twoShot.id), "the two-shot in the Preview")
        func inspected() async throws -> (InspectedScene, [ElementRow], ShowStateView) {
            let v = try await self.state(c)
            let scenes = ElementInspector.scenes(show: v, viewItem: v.viewItem, previewItem: v.previewItem, previewOn: true)
            let held = try XCTUnwrap(ElementInspector.held(scenes, picked: .next))
            return (held, ElementInspector.rows(show: v, scene: held.id, inputs: []), v)
        }
        var (held, rows, _) = try await inspected()
        XCTAssertEqual(held.id, "SCN_TWO_SHOT")
        XCTAssertFalse(held.live)
        XCTAssertEqual(rows.map(\.id), ["guest", "cam", "bg"], "top first, as the engine draws them")
        XCTAssertFalse(rows.contains(where: \.changed), "as the show has it")
        try await ok(c, ElementInspector.place(.bottomRight, rows[0], in: held, everyScene: false), "a corner")
        try await ok(c, ElementInspector.opacity(0.5, rows[0], in: held, everyScene: false), "half solid")
        try await ok(c, ElementInspector.eye(rows[0], in: held, everyScene: false), "the eye")
        var view: ShowStateView
        (held, rows, view) = try await inspected()
        XCTAssertEqual([rows[0].visible, rows[0].changed, rows[1].changed], [false, true, false])
        XCTAssertEqual(rows[0].opacity, 0.5)
        XCTAssertEqual(BoxPreset.of(rows[0]), .bottomRight)
        XCTAssertEqual(ElementInspector.rows(show: view, scene: "SCN_GUEST", inputs: []).first?.changed, false, "the guest's own scene is as it was")
        try await ok(c, try XCTUnwrap(ElementInspector.asPlanned(rows[0], in: held)), "AS PLANNED")
        (held, rows, view) = try await inspected()
        XCTAssertFalse(rows.contains(where: \.changed), "back as the show has it")

        // The guest dragged on the Preview (row 33): many values, one ⌘Z,
        // and the engine took what each step left.
        for x in [0.3, 0.2, 0.1] {
            try await ok(c, ElementInspector.put(.init(x: x, y: 0.1, w: 0.4, h: 0.4), rows[0], in: held, everyScene: false), "the guest at \(x)")
        }
        (held, rows, view) = try await inspected()
        XCTAssertEqual(rows[0].box.x, 0.1)
        XCTAssertEqual(RunningOrder.title("Undo", view.rundown?.undo, show: view), "Undo Move Guest")
        try await ok(c, .editUndo, "⌘Z")
        (held, rows, _) = try await inspected()
        XCTAssertFalse(rows.contains(where: \.changed), "the whole drag is taken back")
        try await ok(c, .editRedo, "⇧⌘Z")
        (held, rows, _) = try await inspected()
        XCTAssertEqual(rows[0].box, .init(x: 0.1, y: 0.1, w: 0.4, h: 0.4))
        try await ok(c, .editUndo, "⌘Z")
        (held, rows, view) = try await inspected()
        XCTAssertFalse(rows.contains(where: \.changed), "back as the show has it")

        // The running order (v0.4.46 row 30): the two-shot dragged to the
        // front, added again and put on air as itself, then all taken back.
        let written = try XCTUnwrap(view.rundown?.items.map(\.id))
        let first = try XCTUnwrap(written.first)
        let drag = SceneDrag.drop(twoShot, on: .gap(0), show: view, viewItem: view.viewItem, previewItem: view.previewItem, previewOn: true, running: true, transition: .cut)
        XCTAssertEqual(drag, .send([.rundownMove(itemId: twoShot.id, before: first)]))
        try await ok(c, .rundownMove(itemId: twoShot.id, before: first), "the two-shot first")
        try await ok(c, .rundownSkip(itemId: first, skip: true), "Skip")
        try await ok(c, .rundownAdd(.item(twoShot.id), before: nil), "Add Again")
        s = try await state(c)
        let again = try XCTUnwrap(s.rundown?.items.last)
        XCTAssertEqual([again.id, again.sceneRef, s.rundown?.items.first?.id], ["\(twoShot.id)-2", "SCN_TWO_SHOT", twoShot.id])
        XCTAssertEqual([again.added, s.rundown?.changed, s.rundown?.items[1].skipped], [true, true, true])
        let onAir = try XCTUnwrap(s.viewItem, "a scene on air")
        try await ok(c, .cut(itemRef: again.id), "the added scene on air")
        try await wait("the added scene on air", ticks) { $0.viewItem == again.id }
        let refused = try await c.send(.rundownRemove(itemId: again.id))
        XCTAssertEqual(refused.error?.code, "E_FORBIDDEN_STATE", "not from under the viewers")
        try await ok(c, .cut(itemRef: onAir), "back to what was on air")
        for _ in 0..<3 { try await ok(c, .editUndo, "⌘Z") }
        s = try await state(c)
        XCTAssertEqual(s.rundown?.items.map(\.id), written, "the show as written")
        XCTAssertEqual(s.rundown?.changed, false)
        XCTAssertEqual(s.rundown?.undo?.elementId, "guest", "what comes back next is the change before the order's")

        // A video and a picture dropped on the board (row 36): the show's own
        // copies, scenes at once, ready soon after, and on air as themselves.
        // Taken out again, the show is as it was written.
        let folder = URL(fileURLWithPath: try XCTUnwrap(s.mediaFolder, "where files go"))
        let fixtures = URL(fileURLWithPath: #filePath).appendingPathComponent("../../../../../tests/fixtures/media").standardizedFileURL
        let still = FileManager.default.temporaryDirectory.appendingPathComponent("Map \(UUID().uuidString).png")
        defer { try? FileManager.default.removeItem(at: still) }
        let paper = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 900, pixelsHigh: 600, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
                                                   isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        try XCTUnwrap(paper.representation(using: .png, properties: [:])).write(to: still)
        for (file, clip) in [(fixtures.appendingPathComponent("phone_sideways_720_vfr.mp4"), true), (still, false)] {
            let there = try await MediaFiles.bring(file, into: folder)
            let before = FileDrag.before(.view, items: s.rundown?.items ?? [], viewItem: s.viewItem)
            let reply = try await ok(c, .rundownAdd(.file(there, name: MediaFiles.name(file)), before: before), "a file dropped on the View")
            struct Added: Decodable { let itemId: String }
            let id = try XCTUnwrap(reply.data).decode(Added.self).itemId
            let dropped = Date()
            var step = FileDrag.Step.wait
            while step == .wait {
                s = try await state(c)
                step = FileDrag.onAir(s.rundown?.items.first { $0.id == id }, name: "it", viewItem: s.viewItem, aired: onAir, running: true,
                                      seconds: Date().timeIntervalSince(dropped))
                if step == .wait { try await Task.sleep(for: .milliseconds(250)) }
            }
            XCTAssertEqual(step, .go, "\(file.lastPathComponent): \(String(describing: s.rundown?.items.first { $0.id == id }))")
            let item = try XCTUnwrap(s.rundown?.items.first { $0.id == id })
            XCTAssertEqual([item.clip, item.durationFrames != nil], [clip, clip])
            guard case .send(let commands)? = SceneDrag.drop(item, on: .view, show: s, viewItem: s.viewItem, previewItem: nil, previewOn: false,
                                                             running: true, transition: .cut) else { return XCTFail("nothing to send") }
            for command in commands { try await ok(c, command, "on air") }
            try await wait("\(file.lastPathComponent) on air", ticks) { $0.viewItem == id }
            try await ok(c, .cut(itemRef: onAir), "back to what was on air")
            try await ok(c, .editUndo, "⌘Z takes it out again")
            s = try await state(c)
        }
        XCTAssertEqual(s.rundown?.items.map(\.id), written, "the show as written")

        // A scene made on the board (row 37): SCENE and the camera, ADD and
        // the guest, the guest dragged under the camera, a name typed on its
        // tile; on the air as itself, and all of it taken back by name.
        let menu = AddMenu.sources(show: s, inputs: [])
        let camera = try XCTUnwrap(menu.first?.first)
        let guest = try XCTUnwrap(menu.dropFirst().first?.first)
        XCTAssertEqual([camera.kind, guest.kind], [.camera, .guest])
        try await ok(c, AddMenu.scene(of: camera), "SCENE, the camera")
        s = try await state(c)
        let made = try XCTUnwrap(s.rundown?.items.last)
        let sceneId = try XCTUnwrap(made.sceneRef)
        try await ok(c, .previewSet(itemRef: made.id), "the made scene next")
        let its = { (s: ShowStateView) in ElementInspector.rows(show: s, scene: sceneId, inputs: []) }
        let there = InspectedScene(place: .next, id: sceneId, item: made.id, name: camera.name, live: false)
        XCTAssertEqual(its(s).map(\.box), [.full])
        try await ok(c, AddMenu.put(guest, in: there, rows: its(s)), "ADD, the guest")
        s = try await state(c)
        XCTAssertEqual(its(s).map(\.id), ["guest", "cam"], "over the camera, by the ids the show knows them by")
        XCTAssertEqual(its(s).first?.box, BoxPreset.bottomRight.box)
        try await ok(c, try XCTUnwrap(Layers.move("guest", to: 2, rows: its(s), in: there)), "the guest dragged under the camera")
        try await ok(c, .sceneSet(sceneId: sceneId, name: "Two of us"), "Rename")
        s = try await state(c)
        XCTAssertEqual(its(s).map(\.id), ["cam", "guest"])
        XCTAssertEqual(RunningOrder.name(made.id, show: s), "Two of us")
        try await ok(c, .cut(itemRef: made.id), "the made scene on air")
        try await wait("the made scene on air", ticks) { $0.viewItem == made.id }
        try await ok(c, .cut(itemRef: onAir), "back to what was on air")
        var undone: [String] = []
        for _ in 0..<4 {
            s = try await state(c)
            undone.append(RunningOrder.title("Undo", s.rundown?.undo, show: s))
            try await ok(c, .editUndo, "⌘Z")
        }
        s = try await state(c)
        XCTAssertEqual(undone, ["Undo Rename Two of us", "Undo Rearrange \(camera.name)", "Undo Add Guest", "Undo Add \(camera.name)"])
        XCTAssertEqual(s.rundown?.items.map(\.id), written, "the show as written")
        let behind = try XCTUnwrap(written.firstIndex(of: onAir)) + 1
        XCTAssertEqual(s.previewItem, written[behind], "the one after what is on air is next by itself, not the scene taken out")
        try await ok(c, .previewSet(itemRef: twoShot.id), "the two-shot next again")

        // The T-bar, three seconds under a hand (row 32): every move is
        // taken, the bottom puts the two-shot on air, and so is the CUT the
        // moment after. Refused moves were a jerky bar and a red line.
        let before = try XCTUnwrap(view.viewItem, "a scene on air")
        let (moves, refusals) = try await dragTheTbar(c)
        try await wait("the two-shot on air by the T-bar", ticks) { $0.viewItem == twoShot.id }
        XCTAssertEqual(refusals, [], "of \(moves) moves")
        XCTAssertGreaterThan(moves, 30, "the picture follows the hand")
        try await ok(c, .cut(itemRef: before), "a CUT right after the T-bar")
        try await wait("back to what was on air", ticks) { $0.viewItem == before }

        // TO BLACK and FROM BLACK.
        try await ok(c, .viewFtb(on: true), "TO BLACK")
        s = try await state(c)
        XCTAssertEqual(s.ftbActive, true, "to black")
        try await ok(c, .viewFtb(on: false), "FROM BLACK")
        s = try await state(c)
        XCTAssertEqual(s.ftbActive, false, "from black")

        // SLATE, and the next take clears it.
        try await ok(c, .viewFallback(reason: "operator"), "SLATE")
        try await wait("the slate on air", ticks) { $0.fallbackActive == true }
        try await ok(c, .previewSet(itemRef: "A2"), "NEXT after the slate")
        try await ok(c, .take(transition: .cut, durationFrames: nil), "CUT after the slate")
        try await wait("the slate cleared by the take", ticks) { $0.fallbackActive == false && $0.viewItem == "A2" }

        // A sound pad, and STOP ALL.
        try await ok(c, .soundboardPlay(assetId: "hit_soft"), "the hit_soft pad")
        try await wait("the sfx bus sounding", ticks) { (($0.busPeakDbfs?["sfx"] ?? nil) ?? -120) > -60 }
        try await ok(c, .soundboardStopAll, "STOP ALL SOUNDS")

        // The guest: NEW LINK (enough uses for a browser), CONNECT, MUTE,
        // DISCONNECT.
        let linkReply = try await ok(c, .guestLink(guestId: "g1"), "NEW LINK")
        let link = try XCTUnwrap(linkReply.data).decode(GuestLinkInfo.self)
        XCTAssertEqual(link.guestId, "g1")
        XCTAssertEqual(link.maxUses, ShellCommand.browserLinkUses)
        try await ok(c, .guestConnect(guestId: "g1", whipUrl: GuestJoin.whipURL(guestId: "g1", port: 8889)), "CONNECT")
        try await ok(c, .guestMute(guestId: "g1", muted: true), "MUTE")
        let muted = try await status(c)
        XCTAssertEqual(muted.guests?.first { $0.guestId == "g1" }?.muted, true, "the guest muted")
        try await ok(c, .guestMute(guestId: "g1", muted: false), "UNMUTE")
        try await ok(c, .guestDisconnect(guestId: "g1"), "DISCONNECT")

        // STOP SHOW, and leave the control plane as it was found.
        try await ok(c, .showStop(force: false), "STOP SHOW")
        let unload = try await c.send(CommandEnvelope(command: "show.unload", payload: [:], baseStateVersion: nil))
        XCTAssertTrue(unload.ok, "show.unload: \(String(describing: unload.error))")
        await c.disconnect()
    }
}
