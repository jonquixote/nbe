import Foundation
import NBEProtocol
@testable import NBEShell
import XCTest

/// The board's lights (the operator's picture of 2026-12-24): what each line
/// and mark lights in, how far, and why. How it is drawn is the shell's.
@MainActor
final class LampsTests: XCTestCase {
    private func decode<T: Decodable>(_ json: String) throws -> T { try JSONDecoder().decode(T.self, from: Data(json.utf8)) }

    private func fills(_ line: LampLine) -> [Double] {
        guard case .segments(let all) = line else { return [] }
        return all.map { ($0.fill * 100).rounded() / 100 }
    }

    private func lamps(_ line: LampLine) -> [Lamp?] {
        guard case .segments(let all) = line else { return [] }
        return all.map { $0.isLit ? $0.lamp : nil }
    }

    // MARK: Lamps and lines

    /// One colour means one thing, whichever role asks for it.
    func testALampForEachState() {
        XCTAssertEqual(Lamp.of(.onAir), .gold)
        XCTAssertEqual(Lamp.of(.next), .green)
        XCTAssertEqual(Lamp.of(.live), .red)
        XCTAssertEqual(Lamp.of(.fallback), .blue)
        XCTAssertEqual(Lamp.of(.warning), .orange)
        XCTAssertNil(Lamp.of(.muted), "muted is a dark lamp")
        XCTAssertNil(Lamp.of(.done))
    }

    /// "Gold active, green next, red only for danger": what a key is full of.
    func testAKeyIsFullOfGoldGreenOrDangersRed() {
        for role in BoardRole.allCases {
            let red: Set<BoardRole> = [.live, .fault, .armed]
            for (lit, acts) in [(false, false), (false, true), (true, false), (true, true)] {
                let light = GlassLight.key(role, lit: lit, acts: acts)
                XCTAssertEqual(light.lamp == .red, red.contains(role) && light != .dark, "\(role): only danger is red")
            }
            XCTAssertNotEqual(GlassLight.key(role, lit: false), .full(.gold), "\(role): nothing is active before it is on")
        }
        XCTAssertEqual(GlassLight.key(.onAir, lit: true), .full(.gold))
        XCTAssertEqual(GlassLight.key(.neutral, lit: true), .full(.gold), "a switch that is on, a tab that is open")
        XCTAssertEqual(GlassLight.key(.next, lit: true), .full(.green))
        XCTAssertEqual(GlassLight.key(.fallback, lit: true), .within(.blue))
        XCTAssertEqual(GlassLight.key(.neutral, lit: false), .dark)
        XCTAssertEqual(GlassLight.key(.neutral, lit: false, acts: true), .within(.gold), "amber: the show is run with it")
        XCTAssertEqual(GlassLight.key(.live, lit: false, acts: true), .within(.red), "what ends something looks like it before it is pressed")
        XCTAssertEqual(GlassLight.key(.armed, lit: true), .full(.red), "and is full of it while it waits for the second press")
    }

    /// Words are written in a lamp's own light, or etched, on dark glass; on a
    /// pane that is lit in the pane's own ink.
    func testWordsAreLegibleOnTheGlass() {
        for glass in [BoardPalette.ground, BoardPalette.panel, BoardPalette.key] {
            for lamp in Lamp.allCases {
                XCTAssertGreaterThanOrEqual(BoardVision.contrast(lamp.core, glass), 4.5, "\(lamp)")
            }
            XCTAssertGreaterThanOrEqual(BoardVision.contrast(BoardPalette.label, glass), 4.5)
        }
        for lamp in Lamp.allCases {
            XCTAssertGreaterThanOrEqual(BoardVision.contrast(lamp.core, lamp.glass), 4.5, "\(lamp) on its own glass")
            XCTAssertGreaterThanOrEqual(BoardVision.contrast(BoardPalette.label, lamp.glass), 4, "\(lamp): a quiet word")
        }
        let lit = Lamp.allCases.map(GlassLight.within) + [.gold, .green, .orange, .white, .red].map(GlassLight.full)
        for light in lit { XCTAssertGreaterThanOrEqual(BoardVision.contrast(light.ink, light.ground), 4.5, "\(light)") }
    }

    func testALineLitPartWay() {
        XCTAssertEqual(fills(.along(.red, 0.6, of: 5)), [1, 1, 1, 0, 0])
        XCTAssertEqual(fills(.along(.red, 0.3, of: 2)), [0.6, 0])
        XCTAssertEqual(fills(.along(.red, 4, of: 2)), [1, 1], "never past its end")
        XCTAssertFalse(LampLine.along(.red, 0).isLit)
        XCTAssertEqual(LampLine.each([]), .dark)
    }

    /// A state lights the glass, and has no meter; what is measured is a meter,
    /// and leaves the glass dark.
    func testAStateLightsTheGlassAndAMeasureIsAMeter() {
        XCTAssertEqual(LampLine.dark.glass, .dark)
        XCTAssertEqual(LampLine.on(.green).glass, .within(.green))
        XCTAssertEqual(LampLine.running(.purple).glass, .within(.purple))
        XCTAssertNil(LampLine.on(.green).meter)
        XCTAssertEqual(LampLine.along(.gold, 0.5).glass, .dark)
        XCTAssertEqual(LampLine.along(.gold, 0.5).meter?.count, 4)
        XCTAssertEqual(LampLine.sound(bus: "mic", dbfs: nil).meter?.count, SoundScale.zones.count, "a sound that is quiet has its meter, dark")
        XCTAssertEqual(LampLine.bead(.green).glass, .dark)
        XCTAssertNil(LampLine.bead(.green).meter)
        XCTAssertNil(LampLine.each([nil, nil]).lamp)
        XCTAssertEqual(LampLine.each([.green, .red, .red]).lamp, .red)
        XCTAssertEqual(LampLine.segments([.init(.green, weight: 5), .init(.red, weight: 1)]).lamp, .green, "by share of the line, not by count")
    }

    // MARK: Sound

    func testALevelIsSplitWhereItStartsToMatter() {
        XCTAssertEqual(lamps(.level(dbfs: nil)), [nil, nil, nil, nil], "no reading: dark")
        XCTAssertEqual(fills(.level(dbfs: -39)), [0.5, 0, 0, 0])
        XCTAssertEqual(lamps(.level(dbfs: -12)), [.green, .green, nil, nil])
        XCTAssertEqual(lamps(.level(dbfs: -3)), [.green, .green, .orange, nil], "loud")
        XCTAssertEqual(lamps(.level(dbfs: -0.2)), [.green, .green, .orange, .red], "too loud")
        XCTAssertEqual(SoundScale.lamp(-20), .green)
        XCTAssertEqual(SoundScale.lamp(-6), .orange)
        XCTAssertEqual(SoundScale.lamp(-1), .red)
        XCTAssertEqual(SoundScale.lamp(-90), .green, "quieter than the scale")
        XCTAssertEqual(SoundScale.zones.map(\.weight).reduce(0, +), 1, accuracy: 0.0001)
    }

    func testTheSpectrumHasASegmentAnOctave() {
        var bands = [Double](repeating: -90, count: 31)
        bands[4] = -18
        guard case .segments(let all) = SoundSpectrum.line(bands) else { return XCTFail("no segments") }
        XCTAssertEqual(all.count, 11)
        XCTAssertEqual(all[1].strength, 1, accuracy: 0.001, "its octave's loudest band, at full")
        XCTAssertFalse(all[0].isLit)
        XCTAssertEqual(SoundSpectrum.line([]), .dark)
    }

    // MARK: The engine's last two minutes

    func testTheFrameLogSaysWhatWentWrongAndWhen() {
        var log = FrameLog()
        let t0 = Date(timeIntervalSince1970: 1_000_000)
        log.heard(workMs: 12, droppedTotal: 3, frameMs: 33.3, at: t0)
        XCTAssertFalse(log.line.isLit, "frames dropped before this board listened are not news")
        XCTAssertNil(log.words)

        log.heard(workMs: 40, droppedTotal: 3, frameMs: 33.3, at: t0.addingTimeInterval(1))
        XCTAssertEqual(lamps(log.line).last, .orange, "a frame past its time")
        XCTAssertEqual(log.words, "a frame ran late just now")
        log.heard(workMs: 12, droppedTotal: 4, frameMs: 33.3, at: t0.addingTimeInterval(2))
        XCTAssertEqual(lamps(log.line).last, .red, "dropped outranks late")
        log.heard(workMs: 40, droppedTotal: 4, frameMs: 33.3, at: t0.addingTimeInterval(3))
        XCTAssertEqual(lamps(log.line).last, .red, "and is not put out by a later late one")

        log.heard(workMs: 12, droppedTotal: 4, frameMs: 33.3, at: t0.addingTimeInterval(30))
        XCTAssertEqual(lamps(log.line)[FrameLog.slots - 4], .red, "it moves left as time passes")
        XCTAssertEqual(log.words, "a frame dropped 30 s ago")
        log.heard(workMs: 12, droppedTotal: 0, frameMs: 33.3, at: t0.addingTimeInterval(40))
        XCTAssertNil(lamps(log.line).last!, "a new engine counts from nothing: no drop")
        log.heard(workMs: 12, droppedTotal: 0, frameMs: 33.3, at: t0.addingTimeInterval(160))
        XCTAssertFalse(log.line.isLit, "gone after two minutes")
    }

    // MARK: Recording, and the rundown

    func testTheRoomLeftToRecordIsFourHours() {
        XCTAssertEqual(fills(RecordRoom.line(minutesLeft: 90, .red)), [1, 0.5, 0, 0])
        XCTAssertEqual(fills(RecordRoom.line(minutesLeft: 9000, .red)), [1, 1, 1, 1])
        XCTAssertEqual(RecordRoom.line(minutesLeft: nil, .red), .on(.red), "not known: simply lit")
        XCTAssertEqual(RecordRoom.words(minutesLeft: 42), "42 min of room left")
        XCTAssertEqual(RecordRoom.words(minutesLeft: 95), "1 h 35 min of room left")
        XCTAssertEqual(RecordRoom.words(minutesLeft: 300), "over 4 hours of room left")
    }

    /// SPEC v0.4.46 row 94: whose own files are written beside the recording.
    func testTheRecordingSaysHowManyGuestsHaveAFileOfTheirOwn() throws {
        func said(_ take: String) throws -> String? {
            RecordRoom.guests(try JSONDecoder().decode(Telemetry.self, from: Data(#"{"recordTake":\#(take)}"#.utf8)).recordTake)
        }
        XCTAssertNil(try said(#"{"state":"recording","reason":null}"#))
        XCTAssertEqual(try said(#"{"state":"recording","reason":null,"guests":[{"guestId":"g1","ended":null},{"guestId":"g2","ended":"3000 MiB free"}]}"#), "1 guest file")
        XCTAssertEqual(try said(#"{"state":"recording","reason":null,"guests":[{"guestId":"g1","ended":null},{"guestId":"g2","ended":null}]}"#), "2 guest files")
        XCTAssertNil(try said(#"{"state":"failed","reason":"gone","guests":[{"guestId":"g1","ended":null}]}"#), "with the take they are over")
    }

    func testTheRundownIsOneLineOfLight() {
        let items = [ShowStateView.Item(id: "A1", durationFrames: 300, state: "DONE"), ShowStateView.Item(id: "A2", durationFrames: 900, state: "LIVE"),
                     ShowStateView.Item(id: "B1", state: "READY"), ShowStateView.Item(id: "C1", durationFrames: 30, state: "READY")]
        guard case .segments(let all) = RundownLine.line(items: items, viewItem: "A2", previewItem: "C1", startFrame: 1000, masterFrame: 1450, running: true)
        else { return XCTFail("no segments") }
        XCTAssertEqual(all.map(\.lamp), [.white, .gold, nil, .green], "aired, on air, to come, in the Preview")
        XCTAssertLessThan(all[0].strength, 0.5, "what has aired is dim")
        XCTAssertEqual(all[1].fill, 0.5, accuracy: 0.001, "half way through its plan")
        XCTAssertEqual(all.map(\.weight), [300, 900, 410, 102.5], "as long as its plan; no plan: the average; and never too short to see")
        XCTAssertEqual(RundownLine.line(items: items, viewItem: "A2", previewItem: nil, startFrame: 0, masterFrame: 9, running: false), .dark)
        XCTAssertEqual(RundownLine.line(items: [], viewItem: nil, previewItem: nil, startFrame: nil, masterFrame: nil, running: true), .dark)
    }

    // MARK: The top bar

    private func cells(status: String = "{}", telemetry: String = "{}", show: ShowStateView = ShowStateView(), previewOn: Bool = true,
                       slate: Slate = .off) throws -> [TopBarCell.Kind: TopBarCell] {
        let s: StatusSnapshot = try decode(status), t: Telemetry = try decode(telemetry)
        let all = TopBar.cells(status: s, telemetry: t, show: show, rows: Inputs.rows(status: s, telemetry: t, show: show),
                               previewOn: previewOn, slate: slate)
        XCTAssertEqual(all.map(\.kind), TopBarCell.Kind.allCases, "always the ten, in the picture's order")
        return Dictionary(uniqueKeysWithValues: all.map { ($0.kind, $0) })
    }

    func testTheMicrophonesPieceSaysHowItIsAndWhereItsKeyIs() throws {
        let open = try XCTUnwrap(cells(status: #"{"audioBuses": {"mic": {"muted": false, "gainDb": 0}}}"#, telemetry: #"{"busPeakDbfs": {"mic": -12}}"#)[.host])
        XCTAssertEqual(open.dots, [.lit(.green)])
        XCTAssertEqual(open.line, .sound(bus: "mic", dbfs: -12), "its line is its sound")
        XCTAssertEqual([open.tag, open.keys], ["MIC", "MUTE is on its row, at the left, and on the key M"])
        let muted = try XCTUnwrap(cells(status: #"{"audioBuses": {"mic": {"muted": true, "gainDb": 0}}}"#, telemetry: #"{"busPeakDbfs": {"mic": -12}}"#)[.host])
        XCTAssertTrue(muted.struck)
        XCTAssertEqual(muted.line, .dark, "muted: no light, whatever it hears")
        XCTAssertEqual([muted.tag, muted.keys], ["MIC OFF", "UNMUTE is on its row, at the left, and on the key M"])
    }

    func testTheGuestsPieceHasALampForEach() throws {
        var show = ShowStateView()
        show.guestIds = ["g1", "g2", "g3"]
        let status = #"{"guests": [{"guestId": "g1", "displayName": "Ana", "muted": true}, {"guestId": "g2", "displayName": "Ben", "muted": false}]}"#
        let some = try XCTUnwrap(cells(status: status, show: show)[.guests])
        XCTAssertEqual(some.dots.count, 3, "a lamp for each guest in the show")
        XCTAssertEqual(some.dots[2], .dark, "no one there")
        XCTAssertEqual(some.details.map(\.name).count, 3)
        show.guestIds = ["g1", "g2", "g3", "g4", "g5", "g6"]
        let many = try XCTUnwrap(cells(status: status, show: show)[.guests])
        XCTAssertEqual(many.dots.count, TopBar.maxDots)
        XCTAssertEqual(many.more, 2)
    }

    func testRecordAndStreamSayHowTheyAreUnderTheirMarks() throws {
        let idle = try cells(status: #"{"showState": "RUNNING"}"#)
        XCTAssertEqual([idle[.record]?.tag, idle[.stream]?.tag], ["REC OFF", "STREAM OFF"])
        XCTAssertEqual([idle[.record]?.keys, idle[.stream]?.keys], ["START REC is at the right", "START STREAM is at the right"])
        XCTAssertEqual(idle[.record]?.line, .dark)
        let on = try cells(telemetry: #"{"showState": "RUNNING", "recordState": "recording", "recordMinutesLeft": 60, "streamState": "live"}"#)
        XCTAssertEqual([on[.record]?.tag, on[.stream]?.tag], ["REC", "LIVE"])
        XCTAssertEqual([on[.record]?.keys, on[.stream]?.keys], ["STOP REC is at the right", "END STREAM is at the right"])
        XCTAssertEqual(on[.record]?.lamp, .red)
        XCTAssertEqual(fills(on[.record]?.line ?? .dark), [1, 0, 0, 0], "the room left")
        XCTAssertEqual(on[.stream]?.line, .running(.blue))
        let ending = try cells(telemetry: #"{"showState": "RUNNING", "streamState": "idle", "streamDrainLeftMs": 4200}"#)
        XCTAssertEqual(ending[.stream]?.tag, "ENDING")
        XCTAssertNil(ending[.stream]?.keys, "no key does anything until the audience has seen the end")
        let failed = try cells(telemetry: #"{"showState": "RUNNING", "recordState": "failed", "recordFailure": "the disk is full"}"#)
        XCTAssertEqual(failed[.record]?.alert, .fault, "a mark, not only the colour of recording")
        XCTAssertEqual([failed[.record]?.words, failed[.record]?.tag], ["the disk is full", "FAILED"])
    }

    /// The control plane refuses a stream or a recording of a show that does
    /// not run, so their marks wait, dark, and say for what.
    func testRecordAndStreamWaitForTheShow() throws {
        for show in ["UNLOADED", "LOADED", "STOPPED"] {
            let all = try cells(status: #"{"showState": "\#(show)"}"#)
            for cell in [all[.record], all[.stream]] {
                XCTAssertEqual(cell?.keys, "Start the show first")
                XCTAssertEqual(cell?.present, false, "dark")
            }
        }
        let failed = try cells(telemetry: #"{"showState": "STOPPED", "recordState": "failed", "recordFailure": "the disk is full"}"#)
        XCTAssertEqual(failed[.record]?.present, true, "what went wrong stays lit")
        let ending = try cells(telemetry: #"{"showState": "STOPPED", "recordState": "recording", "streamState": "live"}"#)
        XCTAssertEqual([ending[.record]?.keys, ending[.stream]?.keys], ["STOP REC is at the right", "END STREAM is at the right"], "what is on can always be stopped")
    }

    func testTheEnginesPiece() throws {
        let busy = try XCTUnwrap(cells(telemetry: #"{"engineConnected": true, "frameWorkMsMax": 16.67, "droppedFramesTotal": 0}"#)[.engine])
        XCTAssertEqual(busy.gauge ?? 0, 0.5, accuracy: 0.01)
        XCTAssertNil(busy.alert)
        let late = try XCTUnwrap(cells(telemetry: #"{"engineConnected": true, "frameWorkMsMax": 40}"#)[.engine])
        XCTAssertEqual(late.gauge, 1)
        XCTAssertEqual(late.alert, .warning)
        let gone = try XCTUnwrap(cells(telemetry: #"{"engineConnected": false, "frameWorkMsMax": 10}"#)[.engine])
        XCTAssertNil(gone.gauge, "a gauge of an engine that does not answer would be a lie")
        XCTAssertEqual(gone.alert, .fault)
    }

    /// Which of the Mac's two graphics chips draws the show, and the engine's
    /// share of the processor: said when the engine says it.
    func testTheGearNamesTheGraphicsChipAndTheProcessor() throws {
        func details(_ json: String) throws -> [String: String] {
            Dictionary(uniqueKeysWithValues: try XCTUnwrap(cells(telemetry: json)[.engine]).details.map { ($0.name, $0.value) })
        }
        let said = try details(#"{"engineConnected": true, "frameWorkMsMax": 9, "engineCpuPercent": 62.4, "gpu": {"setting": "discrete", "source": "default", "adapter": "AMD Radeon Pro 5500M", "kind": "discrete"}}"#)
        XCTAssertEqual(said["Processor"], "62% of one core")
        XCTAssertEqual(said["Graphics"], "AMD Radeon Pro 5500M")
        let unsaid = try details(#"{"engineConnected": true, "frameWorkMsMax": 9, "engineCpuPercent": -1, "gpu": {"setting": "discrete", "source": "default", "adapter": "none", "kind": "none"}}"#)
        XCTAssertNil(unsaid["Processor"])
        XCTAssertNil(unsaid["Graphics"])
    }

    /// Principle 4: the Preview showing is the safety; the shield says which.
    func testTheShieldSaysWhetherAClickGoesStraightToAir() throws {
        let on = try XCTUnwrap(cells(previewOn: true)[.safety]), off = try XCTUnwrap(cells(previewOn: false)[.safety])
        XCTAssertEqual([on.tag, off.tag], ["PREVIEW", "NO PREVIEW"])
        XCTAssertEqual(on.line, .bead(.green))
        XCTAssertEqual(off.line, .on(.red), "off: a click goes straight to air")
        XCTAssertEqual(try cells(slate: Slate(on: true, by: ["held"]))[.safety]?.line, .on(.blue))
    }

    /// Row 79: the bar shows and changes nothing. A press on any piece opens
    /// what it knows, and each says in a word what it is.
    func testEveryPieceHasAWordAndSaysWhereItsKeysAre() throws {
        let all = try cells(status: #"{"showState": "RUNNING", "audioBuses": {"mic": {"muted": false, "gainDb": 0}}, "guests": [{"guestId": "g1", "muted": false}]}"#,
                            telemetry: #"{"liveInputs": [{"source": "camera:main", "ageMs": 40}], "engineConnected": true, "frameWorkMsMax": 9}"#)
        for (kind, cell) in all {
            XCTAssertFalse(cell.words.isEmpty, "\(kind)")
            XCTAssertTrue((2...12).contains(cell.tag.count), "\(kind): \(cell.tag)")
            XCTAssertEqual(cell.opens, kind == .chat ? .chat : .details, "\(kind)")
        }
        XCTAssertEqual(all.filter { $0.value.keys == nil }.map(\.key).sorted { $0.rawValue < $1.rawValue }, [.destination, .engine, .guests], "nothing to change there, or nobody")
    }

    /// The bar never scrolls and drops nothing: narrower marks where it must.
    func testTheTopBarFillsItsWidthAtEverySize() throws {
        let all = TopBar.cells(status: StatusSnapshot(), telemetry: Telemetry(), show: nil, rows: [], previewOn: true)
        for w in [1024.0, 1280, 1512, 2560, 3840] {
            for globe in [72.0, 190] {
                let p = TopBar.plan(all, width: w, nameLeast: 98, globeLeast: globe)
                XCTAssertEqual(p.whole, w, accuracy: 0.001, "\(w): from edge to edge")
                XCTAssertEqual(p.widths.count, all.count)
                XCTAssertGreaterThanOrEqual(p.name, 98)
                XCTAssertGreaterThanOrEqual(p.globe, globe - 0.001, "\(w)")
                XCTAssertGreaterThanOrEqual(p.widths.min() ?? 0, 60, "\(w): a piece a hand can hit")
                XCTAssertEqual(p.x(2), p.name + p.widths[0] + p.widths[1], accuracy: 0.001)
            }
        }
    }

    func testTheGlobeSpeaksOnlyWhenSomethingIsWrong() {
        XCTAssertFalse(TopBar.link(.connected(role: .admin)).loud)
        XCTAssertNil(TopBar.link(.connected(role: .admin)).lamp)
        XCTAssertTrue(TopBar.link(.lost(since: Date())).loud)
        XCTAssertEqual(TopBar.link(.lost(since: Date())).alert, .fault)
        XCTAssertEqual(TopBar.link(.failed("no key")).words, "failed: no key", "the whole reason, under a hand")
        XCTAssertEqual(TopBar.link(.failed(String(repeating: "x", count: 200))).said, "FAILED", "however long it is, the bar says it in a word")
    }
}
