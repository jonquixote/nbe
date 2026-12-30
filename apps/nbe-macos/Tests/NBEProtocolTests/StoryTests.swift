import NBEProtocol
import XCTest
@testable import NBEShell

/// A whole story put into the show in one step (v0.4.46 row 68): what each
/// kind is made of, what it still needs, and where something let go lands.
final class StoryTests: XCTestCase {
    private typealias Scene = ShellCommand.StoryScene
    /// The fixture's show, with a scene of the host alone.
    private let show: ShowStateView = {
        var s = Fixture.show
        s.set(scene: "SCN_HOST", name: nil, elements: [.source(.camera, "main", box: nil), .source(.media, "leaf", box: .full)])
        s.media = (s.media ?? []) + [.init(id: "world", kind: "chart", chart: .init(title: "The world", lines: [.init(id: "people", name: "People")], cases: ["People"]))]
        return s
    }()

    private func scenes(_ story: Story, show: ShowStateView? = nil, last: String? = nil, brought: [Int: ShellCommand.SceneContent] = [:], seconds: Double? = nil) -> [Scene]? {
        guard case .rundownAdd(.story(let scenes), _, nil)? = story.add(show: show ?? self.show, last: last, inputs: [], before: nil, brought: brought, seconds: seconds) else { return nil }
        return scenes
    }

    private func has(_ id: String) -> AddSource { MediaLibrary.sources(show).first { $0.source == id }! }

    private func headline(_ s: String, seconds: Double? = nil) -> ShellCommand.ItemGraphic { .init(templateId: "tpl_headline", fields: ["headline": s], seconds: seconds) }

    func testReadingIsTheSceneYouReadFromWithTheHeadline() {
        var story = Story(.reading)
        XCTAssertEqual(story.missing, "Type a headline first")
        XCTAssertNil(scenes(story))
        story.headline = "  Fire at the harbour "
        XCTAssertNil(story.missing)
        XCTAssertEqual(scenes(story, seconds: 8), [.has("SCN_HOST", graphic: headline("Fire at the harbour", seconds: 8))], "the host's own scene, dressed as it is")
        // The one of the last time, then the one picked by hand.
        XCTAssertEqual(scenes(story, last: "SCN_CLOSE"), [.has("SCN_CLOSE", graphic: headline("Fire at the harbour"))])
        XCTAssertEqual(scenes(story, last: "SCN_GONE"), [.has("SCN_HOST", graphic: headline("Fire at the harbour"))])
        story.scene = "SCN_FIELD"
        XCTAssertEqual(scenes(story, last: "SCN_CLOSE"), [.has("SCN_FIELD", graphic: headline("Fire at the harbour"))])
        // No scene of the host alone: a guest's empty place is nothing to read
        // beside. One is made.
        story.scene = nil
        var without = Fixture.show
        without.set(scene: "SCN_HOST", name: nil, elements: [])
        XCTAssertEqual(scenes(story, show: without), [.made(name: "You: Fire at the harbour", [.source(.camera, "main", box: nil)], graphic: headline("Fire at the harbour"))])
    }

    func testWhatIsTalkedOverHasItsSoundOffAndWhoSpeaksIsHeardAndNamed() {
        var story = Story(.said)
        story.headline = "Fire"
        story.parts[2].name = "Ana Ruiz, harbour master"
        XCTAssertEqual(story.missing, "Choose the video, the picture or the chart first")
        XCTAssertTrue(story.put(.has(has("field_report"), .video), at: 1))
        XCTAssertEqual(story.missing, "Choose the video they speak in first")
        XCTAssertFalse(story.put(.has(has("leaf"), .picture), at: 2), "a picture says nothing")
        XCTAssertTrue(story.put(.has(has("open_titles"), .video), at: 2))
        XCTAssertEqual(scenes(story), [
            .has("SCN_HOST", graphic: headline("Fire")),
            .made(name: "Video: Fire", [.quiet(.source(.media, "field_report", box: nil))], graphic: nil),
            .made(name: "Ana Ruiz: Fire", [.source(.media, "open_titles", box: nil)], graphic: .init(templateId: "tpl_name", fields: ["name": "Ana Ruiz", "role": "harbour master"])),
        ])
        // With nothing typed it is a story all the same.
        story.headline = ""
        story.parts[2].name = " "
        XCTAssertEqual(scenes(story)?.map(Self.name), ["SCN_HOST", "Video", "They speak"])
        XCTAssertEqual(scenes(story)?.compactMap(Self.graphic), [])
    }

    func testAPictureIsTalkedOverAndAReportIsAVideo() {
        var story = Story(.over)
        story.headline = "Map"
        XCTAssertTrue(story.put(.has(has("leaf"), .picture), at: 1))
        XCTAssertEqual(scenes(story)?.last, .made(name: "Picture: Map", [.source(.media, "leaf", box: nil)], graphic: nil), "a picture has no sound to turn off")
        XCTAssertTrue(story.put(.has(has("world"), .chart), at: 1))
        XCTAssertEqual(scenes(story)?.last, .made(name: "Chart: Map", [.source(.media, "world", box: nil)], graphic: nil))
        XCTAssertFalse(Story(.report).takes(.has(has("world"), .chart), at: 1), "a chart is no report")
        story.put(.has(has("leaf"), .picture), at: 1)
        story.begin(.report)
        XCTAssertEqual(story.missing, "Choose the report first", "a picture is no report")
        story.put(.has(has("field_report"), .video), at: 1)
        story.begin(.over)
        XCTAssertNil(story.missing, "what was chosen stays where it can be shown")
        XCTAssertEqual(scenes(story)?.last, .made(name: "Video: Map", [.quiet(.source(.media, "field_report", box: nil))], graphic: nil))
        story.begin(.report)
        XCTAssertEqual(story.choices(at: 1, show: show).map(\.source), ["open_titles", "studio_loop", "field_report"])
        story.begin(.over)
        XCTAssertEqual(story.choices(at: 1, show: show).map(\.source), ["open_titles", "studio_loop", "field_report", "leaf", "world"])
        XCTAssertEqual(story.choices(at: 0, show: show), [])
    }

    func testFilesOfTheMacAreBroughtInFirst() {
        let clip = URL(fileURLWithPath: "/tmp/Storm surge.mp4")
        let pictures = [URL(fileURLWithPath: "/tmp/Map.png"), URL(fileURLWithPath: "/tmp/Port.png")]
        var story = Story(.said)
        XCTAssertTrue(story.put(.files(.slideshow(pictures)), at: 1))
        XCTAssertFalse(story.put(.files(.slideshow(pictures)), at: 2))
        XCTAssertTrue(story.put(.files(.one(clip)), at: 2))
        XCTAssertEqual(story.files, [1: .slideshow(pictures), 2: .one(clip)])
        XCTAssertEqual(story.parts.map { story.words($0, show: show, last: nil, inputs: []) }, ["Host camera", "2 pictures", "Storm surge"])
        XCTAssertNil(scenes(story), "not before they are in the show's folder")
        let shown = ShellCommand.SceneContent.slideshow([.file("map-1.png", name: "Map"), .file("port-1.png", name: "Port")], box: nil)
        XCTAssertEqual(scenes(story, brought: [1: shown, 2: .file("storm-1.mp4", name: "Storm surge", box: nil)]), [
            .has("SCN_HOST", graphic: nil),
            .made(name: "Picture", [shown], graphic: nil),
            .made(name: "They speak", [.file("storm-1.mp4", name: "Storm surge", box: nil)], graphic: nil),
        ])
        story.begin(.over)
        XCTAssertEqual(story.files, [1: .slideshow(pictures)], "a part it has no more needs nothing")
    }

    func testAGuestIsSeenInTheScenesTheShowHasForThemElseInNewOnes() {
        var story = Story(.guest)
        story.headline = "Harbour"
        story.parts[2].name = "Ana Ruiz"
        XCTAssertNil(story.missing)
        let name = ShellCommand.ItemGraphic(templateId: "tpl_name", fields: ["name": "Ana Ruiz"])
        XCTAssertEqual(scenes(story), [.has("SCN_HOST", graphic: headline("Harbour")), .has("SCN_TWO_SHOT", graphic: nil), .has("SCN_GUEST", graphic: name)])
        let new = Story.guests(show: show, inputs: []).last!
        XCTAssertNotEqual(new.source, "g1")
        story = story.with(new, at: 2, show: show)!
        XCTAssertEqual(scenes(story)?.dropFirst().map { $0 }, [
            .made(name: "You and \(new.name)", [.source(.camera, "main", box: BoxPreset.left.box), .source(.guest, new.source, box: BoxPreset.right.box)], graphic: nil),
            .made(name: new.name, [.source(.guest, new.source, box: nil)], graphic: name),
        ])
        XCTAssertNil(story.with(new, at: 0, show: show), "you are not a guest")
        XCTAssertNil(story.with(has("leaf"), at: 1, show: show))
    }

    /// The networks' own shape: read in, pictures talked over, two who speak
    /// with their names, and back to the one who reads.
    func testAStoryIsGivenAnyShapeByHand() {
        var story = Story(.said)
        XCTAssertEqual(story.title, "Video, They Speak")
        story.headline = "Fire"
        story.put(.has(has("field_report"), .video), at: 1)
        story.put(.has(has("open_titles"), .video), at: 2)
        story.parts[2].name = "Ana Ruiz"
        story.add(.over, after: 2)
        story.add(.speaks, after: 3)
        XCTAssertEqual(story.shape, [.you, .over, .speaks, .over, .speaks])
        XCTAssertEqual(story.title, "Your Own Shape")
        XCTAssertEqual(story.missing, "Choose the video, the picture or the chart first", "a new part is empty")
        story.put(.has(has("leaf"), .picture), at: 3)
        story.put(.has(has("studio_loop"), .video), at: 4)
        story.parts[4].name = "Bo Lind, fire chief"
        XCTAssertTrue(story.hasRoom(of: Story.most))
        XCTAssertFalse(story.hasRoom(of: 5), "a small desk is full")
        story.add(.you, after: 4)
        var whole = story
        for i in 5..<Story.most { whole.add(.you, after: i) }
        XCTAssertEqual(whole.shape.count, Story.most)
        let full = whole
        whole.add(.you, after: 0)
        XCTAssertEqual(whole, full, "no more than a desk can show")
        XCTAssertEqual(scenes(story)?.map(Self.name), ["SCN_HOST", "Video: Fire", "Ana Ruiz: Fire", "Picture: Fire", "Bo Lind: Fire", "SCN_HOST"])
        XCTAssertEqual(scenes(story)?.map { Self.graphic($0)?.fields.first?.key }.map { $0 == nil }, [false, true, false, true, false, true], "the headline once, each name with its own")
        XCTAssertEqual(scenes(story).map { Self.graphic($0[4])?.fields }, ["name": "Bo Lind", "role": "fire chief"])

        // Straight into a video, with nobody reading it in.
        for _ in 0..<5 { story.takeOut(0) }
        XCTAssertEqual(story.shape, [.you])
        story.takeOut(0)
        XCTAssertEqual(story.shape, [.you], "a story has one part at least")
        story = Story(.over)
        story.put(.has(has("field_report"), .video), at: 1)
        story.takeOut(0)
        XCTAssertNil(story.missing)
        XCTAssertEqual(scenes(story), [.made(name: "Video", [.quiet(.source(.media, "field_report", box: nil))], graphic: nil)])
        // A kind chosen again is that kind's own shape.
        story.begin(.over)
        XCTAssertEqual(story.title, "You over a Video")
    }

    func testAShowWithNoTemplatesHasStoriesWithoutGraphics() {
        var bare = show
        bare.templates = []
        var story = Story(.reading)
        story.headline = "Fire"
        XCTAssertEqual(scenes(story, show: bare), [.has("SCN_HOST", graphic: nil)])
        XCTAssertNil(story.add(show: nil, last: nil, inputs: [], before: nil))
        XCTAssertEqual(Story.not(nil), "Open a show first")
        XCTAssertNil(Story.not(show))
    }

    func testNextIsStraightAfterTheOneOnTheAir() {
        XCTAssertEqual(Story.next(show: show, viewItem: "B2"), "B3")
        XCTAssertNil(Story.next(show: show, viewItem: "C2"), "it is the last")
        XCTAssertEqual(Story.next(show: show, viewItem: nil), "A1", "nothing on the air yet")
    }

    // MARK: The desk

    func testThePartsFillTheDeskInOrderAtEverySize() {
        for size in [CGSize(width: 1180, height: 760), CGSize(width: 1440, height: 900), CGSize(width: 2560, height: 1440)] {
            let desk = OperateLayout.compute(width: size.width, height: size.height, switches: 6).contentsFrame
            let longest: [Story.Shows] = [.you, .over, .speaks, .over, .speaks, .you]
            let most = StoryDeskPlan.most(in: desk)
            XCTAssertGreaterThanOrEqual(most, size.width < 1440 ? 6 : Story.most, "\(size)")
            XCTAssertTrue(Story(.said).hasRoom(of: most))
            for kind in Story.Kind.allCases.map(\.shape) + (most == Story.most ? [longest] : [[.you, .over, .speaks, .over, .you]]) {
                let (parts, names) = StoryDeskPlan.parts(kind, in: desk)
                XCTAssertEqual(parts.count, kind.count)
                XCTAssertEqual(names.keys.sorted(), kind.indices.filter { kind[$0].names })
                for (i, name) in names { XCTAssertEqual([name.minX, name.midY], [parts[i].maxX + 6, parts[i].midY], "beside whom it names") }
                let all = parts + names.values
                for (i, r) in all.enumerated() {
                    XCTAssertTrue(desk.contains(r), "\(kind) \(size)")
                    // The least window has two parts beside each other.
                    XCTAssertGreaterThan(r.width, size.width < 1440 ? 50 : 150, "\(kind) \(size)")
                    XCTAssertGreaterThanOrEqual(r.height, 20, "\(kind) \(size): a hand can hit it")
                    XCTAssertGreaterThanOrEqual(r.minY, desk.minY + StoryDeskPlan.head(desk), "clear of the headline")
                    XCTAssertLessThanOrEqual(r.maxY, StoryDeskPlan.key(next: true, in: desk).minY, "and of the keys")
                    for other in all[(i + 1)...] { XCTAssertFalse(r.intersects(other), "\(kind) \(size)") }
                }
                for (i, r) in parts.enumerated() {
                    XCTAssertEqual(StoryDeskPlan.part(at: CGPoint(x: r.midX, y: r.midY), kind, in: desk), i)
                    // One after the other, as one reads.
                    if i > 0 { XCTAssertTrue(r.minY > parts[i - 1].maxY || (r.minY == parts[i - 1].minY && r.minX > parts[i - 1].maxX)) }
                }
            }
        }
    }

    /// The desk is beside the scenes, not over them (row 76): what lands on a
    /// scene or in a gap lands there still.
    func testOnTheDeskAPartIsHitAndEverythingElseIsAsItWas() {
        let l = OperateLayout.compute(width: 1440, height: 900, switches: 6)
        let story = Story(.said)
        let desk = l.contentsFrame
        let part = { (i: Int) in StoryDeskPlan.parts(story.shape, in: desk).parts[i] }
        let target = { (at: CGPoint, other: SceneDrag.Target) in story.target(at, in: desk, else: other) { $0 > 0 } }
        XCTAssertEqual(target(CGPoint(x: part(2).midX, y: part(2).midY), .nowhere), .part(2))
        XCTAssertEqual(target(CGPoint(x: part(0).midX, y: part(0).midY), .nowhere), .nowhere, "it takes nothing")
        XCTAssertEqual(target(CGPoint(x: desk.midX, y: desk.maxY - 10), .nowhere), .nowhere, "on a key")
        XCTAssertEqual(target(CGPoint(x: l.tilesFrame.maxX - 10, y: l.tilesFrame.midY), .gap(6)), .gap(6))
        XCTAssertEqual(target(CGPoint(x: l.tilesFrame.minX + 60, y: l.tilesFrame.midY), .tile(0)), .tile(0))
        XCTAssertEqual(target(CGPoint(x: l.viewFrame.midX, y: l.viewFrame.midY), .view), .view)
        let drag = { (names: [String]) in FileDrag(files: names.map { URL(fileURLWithPath: "/tmp/\($0)") }, at: .zero) }
        XCTAssertEqual([drag(["a.mp4"]), drag(["a.png"]), drag(["a.png", "b.mp4"]), drag(["a.txt"]), drag([])].map { story.takes($0, at: 2) }, [true, false, true, false, true])
        XCTAssertEqual([drag(["a.png"]), drag(["a.txt"])].map { story.takes($0, at: 1) }, [true, false])
        XCTAssertFalse(story.takes(drag(["a.mp4"]), at: 0))
    }

    func testTheKeyAndTheUndoSayStory() {
        let act = { (show: ShowStateView?, may: Bool) in KeyAction.of(.story, show: show, viewItem: nil, previewItem: nil, previewOn: true, transition: .cut, may: { _ in may }) }
        XCTAssertEqual(BoardKey.of(characters: "t", isRepeat: false, menuModifier: false), .story)
        XCTAssertEqual([act(show, true), act(show, false), act(nil, true)], [.story, .nothing("A scene cannot be added now"), .nothing("Open a show first")])
        var s = show
        s.rundown?.undo = .init(did: "story", itemId: "A2")
        XCTAssertEqual(RunningOrder.title("Undo", s.rundown?.undo, show: s), "Undo Add Story", "all of it, not its first scene")
    }

    private static func name(_ s: Scene) -> String { switch s { case .has(let id, _): id; case .made(let name, _, _): name } }
    private static func graphic(_ s: Scene) -> ShellCommand.ItemGraphic? { switch s { case .has(_, let g): g; case .made(_, _, let g): g } }
}
