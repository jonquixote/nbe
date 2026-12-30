import AppKit
import Combine
import NBEClient
import NBEProtocol
import NBEShell
import SwiftUI

// The board: the app's one window, laid out by when a hand needs a thing
// (v0.4.46 row 76). The scenes along the foot, over them the Preview and the
// transitions, and the View on top; the inputs and the scene in hand at the
// left, the outputs and the library at the right. Red is on air and green is
// next, in every zone; every module shown is a working control; nothing
// scrolls.
//
// Decisions live in NBEShell (`OperateDesign.swift`), where tests hold them.

struct OperateBoard: View {
    @ObservedObject var model: ShellModel
    @StateObject private var preview = ThumbFeed(bus: .preview)
    @StateObject private var viewFeed = ThumbFeed(bus: .view)
    @StateObject private var deck = ArmedFeed()
    @StateObject private var shots = SceneShots()
    /// The Preview monitor on or off: the safety level (principle 4).
    @AppStorage("operate.previewOn") private var previewOn = true
    /// The transition the operator picked last, by its switch's id.
    @AppStorage("operate.transition") private var picked = ""
    @State private var armed = ArmedStops()
    @State private var notice: String?
    /// The missing file that word is of (v0.4.46 row 44).
    @State private var finding: String?
    @StateObject private var dragging = SceneDragFeed()
    @StateObject private var hands = ElementHands()
    @StateObject private var holding = GraphicDragFeed()
    /// Files dragged in from the Mac, and those being brought in (row 36).
    @StateObject private var filing = FileDragFeed()
    @StateObject private var sourcing = SourceDragFeed()
    @StateObject private var media = MediaDesk()
    /// Breaking news as it is typed (row 35); its words stay until it goes.
    @State private var breaking = Breaking()
    @State private var breakingOpen = boardFixture && UserDefaults.standard.bool(forKey: "fixture.breaking")
    /// A whole story as it is put together (row 68); it stays until it goes.
    @State private var story = Story(boardFixture ? UserDefaults.standard.string(forKey: "fixture.story").flatMap(Story.Kind.init) ?? .reading : .reading)
    @State private var storyOpen = boardFixture && UserDefaults.standard.string(forKey: "fixture.story") != nil
    /// Something is looked for by its name (row 82).
    @State private var search = boardFixture ? UserDefaults.standard.string(forKey: "fixture.find").map { Search(typed: $0) } : nil
    @State private var second = SecondPress()
    @State private var slateKey = OnePress()
    /// The recall strip (v0.4.46 row 77): a double press of a key is one.
    @State private var slotKeys: [BoardKey: OnePress] = [:]
    @StateObject private var slotting = SlotDragFeed()
    /// A field has the keyboard.
    @State private var typing = false
    /// A graphic put up goes by itself after `GraphicsPane.time` (row 34).
    @AppStorage(GraphicsPane.timedKey) private var graphicsTimed = false
    @AppStorage("operate.library") private var library = LibraryTab.sounds.rawValue

    private var showState: String? { OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState) }
    /// On the View, as the show says; in the Preview, and on the View next,
    /// once every press is done: what the next press is about (row 74).
    private var viewItem: String? { model.monitors.view }
    fileprivate var previewItem: String? { model.ahead.preview }
    fileprivate var airing: String? { model.ahead.view }
    private var slate: Slate { .of(status: model.status, telemetry: model.telemetry, show: model.show, name: model.inputName) }
    private var switches: [TransitionChoice] { TransitionSwitches.of(model.show) }
    fileprivate var transition: TransitionChoice { TransitionSwitches.inForce(model.show, picked: picked) }

    var body: some View {
        let slate = slate
        GeometryReader { geo in
            let l = OperateLayout.compute(width: geo.size.width, height: geo.size.height, switches: switches.count)
            ZStack(alignment: .top) {
                Ground().ignoresSafeArea()
                VStack(spacing: 0) {
                    TopBarView(model: model, previewOn: previewOn, slate: slate, leading: boardFixture ? 24 : 80)
                        .frame(height: OperateLayout.strip)
                        .zIndex(2)
                    HStack(alignment: .top, spacing: 0) {
                        LeftColumn(model: model, hands: hands, layout: l, join: { join($0, $1, $2) }, sourcing: sourcing, put: { drop($0, l) },
                                   story: $story, storyOpen: storyOpen, pick: pick, addStory: addStory, close: close)
                            .frame(width: l.side, height: l.body, alignment: .top)
                        centre(l)
                            .frame(width: l.centre, height: l.body, alignment: .top)
                        VStack(spacing: 0) {
                            OutColumn(model: model, armed: $armed, window: l.height,
                                      notices: Notices.of(status: model.status, telemetry: model.telemetry, slate: slate,
                                                          armed: boardFixture ? model.fixtureArmed : deck.keys, problem: model.lastProblem,
                                                          webcam: model.show?.devices?.webcam, mutedTalk: model.mutedTalk.isOn))
                                .frame(height: l.out, alignment: .top)
                            LibraryPanel(model: model, width: l.side, holding: holding, drop: { drop($0, l) }, sourcing: sourcing, put: { drop($0, l) },
                                         cue: { drop(SourceDrag(source: $0, at: .zero), on: previewOn ? .preview : .view) }, bring: { atTheEnd($0) },
                                         breaking: $breaking, breakingOpen: $breakingOpen, viewItem: viewItem, previewOn: previewOn, goBreaking: goBreaking,
                                         search: $search, found: { found }, shots: shots.shots, take: { take($0) })
                                .frame(height: l.library, alignment: .top)
                        }
                        .frame(width: l.side, height: l.body, alignment: .top)
                    }
                    SceneStrip(model: model, shots: shots.shots, viewItem: viewItem, previewItem: model.next, fallback: slate.on, notice: notice, missing: MissingFiles.of(finding, model.show), find: find, dragging: dragging,
                               media: media, breakingOpen: $breakingOpen, previewOn: previewOn, words: (l.previewFrame.minX, l.previewWidth), tell: tell,
                               bring: { atTheEnd($0, slideshow: $1) }, click: click, put: { drop($0, on: $1) }) { item, drag in drop(item, drag, l) }
                        .frame(width: l.width, height: l.scenes)
                    slotRow.frame(width: l.width, height: l.slotsHeight)
                }
                .environment(\.intoSlots, IntoSlots(feed: slotting, drop: { drop($0, l) }, put: { model.putInSlot($0, $1) }, find: { look(for: $0) }))
                .coordinateSpace(name: BoardSpace.name)
                .onDrop(of: FileDropping.types, delegate: FileDropping(
                    feed: filing, may: { model.may(.rundownAdd(.scene(""), before: nil)) },
                    target: { target($0, l) }, drop: { put(on: $0, files: $1) }))
                .overlay {
                    SceneDragView(feed: dragging, layout: l, show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn,
                                  running: showState == "RUNNING", transition: transition)
                    GraphicDragView(feed: holding, layout: l, show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn)
                    FileDragView(feed: filing, layout: l, show: model.show, viewItem: viewItem, previewItem: previewItem,
                                 running: showState == "RUNNING", story: storyOpen ? story : nil, target: { target($0, l) })
                    SourceDragView(feed: sourcing, layout: l, show: model.show, viewItem: viewItem, previewItem: previewItem,
                                   running: showState == "RUNNING", transition: transition, list: { hands.list?.frame }, story: storyOpen ? story : nil, target: { target($0, l) })
                    SlotDragView(feed: slotting, layout: l)
                }
                .saturation(model.noContact ? 0 : 1)
                .opacity(model.noContact ? 0.5 : 1)
                // State as light around the frame (board v2 PR 4).
                if !model.noContact {
                    let rings = BoardEdge.rings(status: model.status, telemetry: model.telemetry, fallback: slate.on)
                    EdgeRingsView(rings: rings)
                        .ignoresSafeArea().allowsHitTesting(false)
                }
                if model.noContact {
                    NoContactCurtain(seconds: model.contactAgeSeconds, retryAttempt: model.retryAttempt)
                }
            }
        }
        .environment(\.colorScheme, .dark)
        .environment(\.sayMissing) { say(MissingFiles.words($0), find: $0) }
        // Said where the press was made, not at the other side of the board.
        .onChange(of: model.refused) { r in
            guard let r, Refusal.isOfScenes(r.command) else { return }
            say(r.words, seconds: 6)
            model.lastProblem = nil
        }
        .background(KeyCatcher(handle: { press($0) }, letGo: { model.muteKey(MuteHold.mic, down: false) }, typing: { typing = $0 },
                               typed: { say("That was typing: the keys did nothing. Click a field first to type in it") }))
        .modifier(FirstClick())
        .modifier(NamesTold(model: model))
        .task {
            while !Task.isCancelled {
                if !slate.on { shots.look(.view, item: viewItem, picture: viewFeed.picture) }
                shots.look(.preview, item: previewItem, picture: preview.picture)
                try? await Task.sleep(for: .seconds(SceneShots.every))
            }
        }
        .onChange(of: model.status.package?.path) { shots.forget() }
        .onChange(of: viewItem) { hands.lock.onAir(viewItem) }
        // What a story is made of is in the library: it is there to be taken.
        .onChange(of: storyOpen) { if storyOpen { (library, breakingOpen, search) = (LibraryTab.media.rawValue, false, nil) } }
        .onChange(of: breakingOpen) { if breakingOpen { search = nil } }
        .onChange(of: model.finds) { press(.find) }
    }

    /// A key does what a click does (`BoardKey`, `KeyAction`).
    fileprivate func press(_ key: BoardKey) {
        // Escape puts back what is in the hand, and only that; then what was
        // where a story or breaking news is typed.
        if key == .escape, model.chat.letGo() { return }
        if key == .escape, dragging.cancel() || hands.cancel() || holding.cancel() || sourcing.cancel() || slotting.cancel() { return }
        if key == .escape, search != nil { return search = nil }
        if key == .escape, breakingOpen || storyOpen { return close() }
        switch KeyAction.of(key, show: model.show, viewItem: airing, previewItem: previewItem, previewOn: previewOn,
                            transition: transition, may: { model.may($0) }) {
        case .click(let item, let note):
            click(item)
            if let note { say(note) }
        case .send(let command): send([command])
        case .slate: pressSlate()
        case .disarm: armed.disarm()
        case .breaking: if breakingOpen, search != nil { search = nil } else { breakingOpen.toggle() }
        case .story: storyOpen.toggle()
        case .mute:
            let mute = ShellCommand.audioBusMute(bus: "mic", muted: model.status.audioBuses?["mic"]?.muted != true)
            guard model.may(mute) else { return say("The microphone cannot be muted now") }
            model.muteKey(MuteHold.mic, [mute], down: true)
        case .slot(let i): recall(key) { pressSlot(slots[i]) }
        case .graphic: recall(key) { pressGraphic() }
        case .clear: recall(key) { pressClear() }
        case .find: look(for: nil)
        case .nothing(let why): say(why)
        }
    }

    // MARK: By its name (v0.4.46 row 82)

    /// Open where a name is typed, or give it the keyboard back.
    private func look(for slot: Int?) {
        var now = search ?? Search()
        if slot != nil, slot != now.slot { now = Search(slot: slot) }
        now.asked += 1
        search = now
    }

    private var found: [Found] {
        Found.all(show: model.show, pages: model.graphicPages, slots: model.slots, slot: search?.slot, viewItem: viewItem, previewItem: previewItem,
                  previewOn: previewOn, rate: boardRate)
    }

    /// Into the Preview or onto a key; nothing is found onto the air.
    private func take(_ found: Found) {
        switch found.to {
        case .preview:
            guard previewOn else { return say(Found.previewOff) }
            switch found.holds {
            case .scene(let id):
                guard let item = model.show?.rundown?.items.first(where: { $0.id == id }) else { return }
                click(item)
            case .media(let id):
                guard let tile = MediaLibrary.tiles(model.show, rate: boardRate).first(where: { $0.id == id }) else { return }
                drop(SourceDrag(source: tile.source, at: .zero), on: .preview)
            default: return
            }
            search = nil
        case .slot(let i):
            model.putInSlot(found.holds, i)
            search = search.flatMap { $0.slot == nil ? $0.after("\(found.name) is on the \(RecallSlot.keys[i]) key. Another?") : nil }
        case .nowhere(let why): say("\(found.name): \(why)")
        }
    }

    // MARK: Fast recall (v0.4.46 row 77)

    private var slotsNow: SlotsNow {
        SlotsNow(show: model.show, visible: Set(model.status.visibleOverlays ?? model.show?.visibleOverlays ?? []),
                 playing: Set((model.telemetry.soundboardVoices ?? []).map(\.assetId)), viewItem: viewItem, previewItem: previewItem, previewOn: previewOn,
                 onAirSeconds: model.onAirSeconds(rate: boardRate), seconds: graphicsTimed ? GraphicsPane.time : nil)
    }

    private var slots: [RecallSlot] { RecallSlot.all(model.slots, slotsNow, rate: boardRate) }

    private var slotRow: some View {
        let now = slotsNow
        return SlotRow(model: model, slots: RecallSlot.all(model.slots, now, rate: boardRate), graphic: .of(model.graphicKey, now, inputs: model.namedInputs),
                       clears: !ClearGraphics.of(model.graphicKey, now).commands.isEmpty, typing: typing) { press($0) }
    }

    /// What goes back and forth on one key: a double press is one press of it.
    private func recall(_ key: BoardKey, _ go: () -> Void) {
        guard slotKeys[key, default: OnePress()].counts(now: Date()) else { return }
        go()
    }

    private func pressSlot(_ slot: RecallSlot) {
        switch slot.does {
        case .send(let command):
            guard model.may(command) else { return say("\(slot.name) cannot be used now") }
            send([command])
        case .cue(let source): drop(SourceDrag(source: source, at: .zero), on: previewOn ? .preview : .view)
        case .click(let item): click(item)
        case .find(let asset):
            if let file = MissingFiles.of(asset, model.show) { say(MissingFiles.words(file), find: file) }
        case .nothing(let why): say(why)
        }
    }

    private func pressGraphic() {
        let graphic = SceneGraphic.of(model.graphicKey, slotsNow, inputs: model.namedInputs)
        guard let command = graphic.press else { return say(graphic.why, seconds: 5) }
        guard model.may(command) else { return say("Graphics cannot be put up now") }
        model.remember(graphic.after)
        send([command])
    }

    private func pressClear() {
        let (commands, after) = ClearGraphics.of(model.graphicKey, slotsNow)
        guard !commands.isEmpty else { return say(ClearGraphics.none) }
        guard commands.allSatisfy({ model.may($0) }) else { return say("Graphics cannot be taken down now") }
        model.remember(after)
        send(commands)
    }

    /// Let go over a slot: it is that key's from now on.
    private func keep(_ kept: Kept, at: CGPoint, _ l: OperateLayout) -> Bool {
        guard let slot = l.slots.slot(at: at) else { return false }
        model.putInSlot(kept, slot)
        return true
    }

    /// From the library into a slot, or from one slot to another: what was
    /// there goes to where this came from.
    private func drop(_ drag: SlotDrag, _ l: OperateLayout) {
        guard let slot = l.slots.slot(at: drag.at), slot != drag.from else { return }
        if let from = drag.from { model.putInSlot(model.slots[slot], from) }
        model.putInSlot(drag.kept, slot)
    }

    private func close() { (breakingOpen, storyOpen, search) = (false, false, nil) }

    // MARK: - The centre: the View, the Preview and the bar

    private func centre(_ l: OperateLayout) -> some View {
        VStack(spacing: 0) {
            TimingStrip(model: model).frame(width: l.centre, height: OperateLayout.lane)
            VStack(alignment: .leading, spacing: OperateLayout.air) {
                viewMonitor(width: l.viewWidth)
                HStack(alignment: .top, spacing: OperateLayout.air) {
                    previewMonitor(width: l.previewWidth)
                    TransitionBar(model: model, previewOn: previewOn, switches: switches, inForce: transition,
                                  spaceGoes: TransitionSwitches.spaceGoes(show: model.show, viewItem: airing,
                                                                          previewItem: previewItem, previewOn: previewOn),
                                  hasPreview: previewItem != nil, plan: l.bar, media: media, slate: slate, pressSlate: pressSlate,
                                  send: { send([$0]) }, say: { say($0) }, picked: $picked, armed: $armed)
                        .frame(width: l.bar.width, height: l.barHeight)
                }
            }
            .padding(.leading, OperateLayout.air)
            .frame(width: l.viewWidth + 2 * OperateLayout.air, alignment: .leading)
            .frame(width: l.centre, height: l.body - OperateLayout.lane, alignment: .top)
        }
    }

    /// The Mac's own window for the missing file; what is picked goes in its place.
    private func find(_ file: MissingFiles.File) {
        FileDropping.find(file, show: model.status.package?.path) { put(in: file.id, $0) }
    }

    private func put(in asset: String, _ files: [URL]) {
        Task { if let why = await media.find(files, for: asset, model: model) { say(why) } }
    }

    private func click(_ item: ShowStateView.Item) {
        if let file = MissingFiles.of(item.media?.id, model.show) { return say(MissingFiles.words(file), find: file) }
        let pair = TransitionSwitches.pair(to: item, from: airing, show: model.show)
        act(SceneClick.of(item: item, viewItem: airing, previewItem: previewItem, previewOn: previewOn, transition: transition, pair: pair, slate: slate))
    }

    /// A dragged scene let go (v0.4.46 row 30).
    private func drop(_ item: ShowStateView.Item, _ drag: SceneDrag, _ l: OperateLayout) {
        if keep(.scene(item.id), at: drag.at, l) { return }
        drop(item, on: drag.target(in: l, count: model.show?.rundown?.items.count ?? 0, previewOn: previewOn))
    }

    private func drop(_ item: ShowStateView.Item, on target: SceneDrag.Target) {
        guard let does = SceneDrag.drop(item, on: target, show: model.show, viewItem: airing, previewItem: previewItem, previewOn: previewOn,
                                        running: showState == "RUNNING", transition: transition) else { return }
        act(does)
    }

    /// A dragged graphic let go (v0.4.46 row 34).
    private func drop(_ drag: GraphicDrag, _ l: OperateLayout) {
        if keep(.graphic(drag.page), at: drag.at, l) { return }
        guard let target = drag.target(in: l, show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn),
              let command = drag.drop(on: target, show: model.show, seconds: graphicsTimed ? GraphicsPane.time : nil) else { return }
        guard model.may(command) else { return say("That cannot be done now") }
        model.run(command)
    }

    /// Something of the show let go (v0.4.46 row 64).
    private func target(_ drag: SourceDrag, _ l: OperateLayout) -> SceneDrag.Target {
        if let list = hands.list, list.frame.contains(drag.at) { return list.locked ? .nowhere : .list(list.scene) }
        let target = Loose.target(drag.at, in: l, show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn)
        return storyOpen ? story.target(drag.at, in: l.contentsFrame, else: target) { story.with(drag.source, at: $0, show: model.show) != nil } : target
    }

    private func drop(_ drag: SourceDrag, _ l: OperateLayout) {
        if let list = hands.list, list.locked, list.frame.contains(drag.at) { return say(LiveLock.locked) }
        guard l.slots.slot(at: drag.at) != nil else { return drop(drag, on: target(drag, l)) }
        guard drag.source.kind == .media else { return say(Kept.onlyScenes) }
        _ = keep(.media(drag.source.source), at: drag.at, l)
    }

    /// Files of the Mac over the board.
    private func target(_ drag: FileDrag, _ l: OperateLayout) -> SceneDrag.Target {
        let target = drag.target(in: l, show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn)
        return storyOpen && drag.cannot == nil ? story.target(drag.at, in: l.contentsFrame, else: target) { story.takes(drag, at: $0) } : target
    }

    private func drop(_ drag: SourceDrag, on target: SceneDrag.Target) {
        if case .part(let part) = target { return story = story.with(drag.source, at: part, show: model.show) ?? story }
        switch drag.drop(on: target, show: model.show, viewItem: viewItem, previewItem: previewItem, running: showState == "RUNNING") {
        case .send(let commands):
            guard commands.allSatisfy({ model.may($0) }) else { return say("That cannot be done now") }
            send(commands)
        case .take(let item): drop(item, on: target)
        case .make(let add): Task { if let item = await model.addScene(add).item { drop(item, on: target) } }
        case .nothing(let why): say(why)
        case nil: break
        }
    }

    private func atTheEnd(_ files: [URL], slideshow: Bool = false) {
        put(on: .gap(model.show?.rundown?.items.count ?? 0), slideshow: slideshow) { files }
    }

    /// Files let go over the board (v0.4.46 row 36), one after the other from
    /// where the light was; the first goes where the hand put it.
    private func put(on target: SceneDrag.Target, slideshow: Bool = false, files: @escaping () async -> [URL]) {
        if case .missing(let i) = target {
            guard let items = model.show?.rundown?.items, items.indices.contains(i), let asset = items[i].media?.id else { return }
            Task { put(in: asset, await files()) }
            return
        }
        if case .part(let part) = target {
            Task { put(in: part, await files()) }
            return
        }
        // Into a scene that is there (row 64).
        if let scene = Loose.scene(target, show: model.show, viewItem: viewItem, previewItem: previewItem) {
            let corner: BoxPreset? = if case .corner(_, let corner) = target { corner } else { nil }
            Task { join(await files(), scene, .scene, at: corner?.box) }
            return
        }
        if target == .view, showState != "RUNNING" { return say("Start the show first: then a video or a picture can go on air") }
        let before = FileDrag.before(target, items: model.show?.rundown?.items ?? [], viewItem: viewItem)
        let aired = viewItem
        let dropped = Date()
        Task {
            let files = await files()
            // Among the scenes each is one; a monitor has one thing on it.
            let given = if slideshow { [Slideshow.Given.slideshow(files)] } else if case .gap = target { files.map(Slideshow.Given.one) } else { Slideshow.given(files) }
            for (i, what) in given.enumerated() {
                let (item, why) = switch what {
                case .one(let file): await media.bring(file, before: before, model: model)
                case .slideshow(let files): await media.bring(slideshow: files, before: before, model: model)
                }
                if let why { say(why) }
                guard i == 0, let item else { continue }
                if target == .preview { drop(item, on: target) }
                // The others do not wait for it.
                if target == .view { Task { await goOnAir(item.id, aired: aired, dropped: dropped) } }
            }
        }
    }

    /// Files let go over the Scene list, or picked for it (v0.4.46 row 37):
    /// into that scene, the last on top; several pictures as one slideshow
    /// (row 62), or into the one they were let go on.
    private func join(_ files: [URL], _ scene: InspectedScene, _ use: Slideshow.Use, at box: ShowStateView.Box? = nil) {
        Task {
            let given: [Slideshow.Given] = switch use {
            case .scene: Slideshow.given(files)
            case .shoulder, .behind: files.prefix(1).map { .one($0) }
            case .slideshow, .into: [.slideshow(files)]
            }
            for what in given {
                var add: ([ElementRow]) -> ShellCommand?
                switch what {
                case .one(let file):
                    let (there, why) = await media.fetch(file, model: model)
                    if let why { say(why) }
                    guard let there else { continue }
                    add = { AddMenu.put(file: there, name: MediaFiles.name(file), in: scene, rows: $0, at: box) }
                    if use == .shoulder { add = { FrameLook.shoulder(file: there, name: MediaFiles.name(file), in: scene, rows: $0, show: model.show) } }
                    if case .behind(let id) = use {
                        add = { Behind.put(file: there, name: MediaFiles.name(file), video: MediaFiles.kind(file) == .video, behind: id, rows: $0, in: scene) }
                    }
                case .slideshow(let files):
                    let (pictures, why) = await media.pictures(files, model: model)
                    if let why { say(why) }
                    guard !pictures.isEmpty else { continue }
                    add = { AddMenu.put(slideshow: pictures, in: scene, rows: $0, at: box) }
                    if case .into(let id) = use {
                        add = { rows in rows.first { $0.id == id }.map { Slideshow.add(pictures, to: $0, rows: rows, in: scene) } }
                    }
                }
                // As the scene is by now: they may have taken a while.
                if let command = add(ElementInspector.rows(show: model.show, scene: scene.id, inputs: [])) { await model.runSequence([command]) }
            }
        }
    }

    /// A file dropped on the View goes on once the show has it ready.
    private func goOnAir(_ id: String, aired: String?, dropped: Date) async {
        while true {
            let item = model.show?.rundown?.items.first { $0.id == id }
            let name = RunningOrder.name(id, show: model.show) ?? ""
            switch FileDrag.onAir(item, name: name, viewItem: viewItem, aired: aired, running: showState == "RUNNING",
                                  seconds: Date().timeIntervalSince(dropped)) {
            case .wait:
                notice = "\(name) goes on air as soon as it is ready"
                try? await Task.sleep(for: .milliseconds(40))
            case .go:
                notice = nil
                return drop(item!, on: .view)
            case .stop(let why):
                notice = nil
                if let why { say(why) }
                return
            }
        }
    }

    // MARK: A whole story (v0.4.46 row 68)

    private func tell(_ kind: Story.Kind) {
        story.begin(kind)
        storyOpen = true
    }

    private func pick(_ part: Int) {
        FileDropping.part(pictures: story.parts.indices.contains(part) && story.parts[part].shows.takesPictures) { put(in: part, $0) }
    }

    private func put(in part: Int, _ files: [URL]) {
        guard let what = Slideshow.given(files).map(Story.Chosen.files).first(where: { story.takes($0, at: part) }) else {
            return say(files.first.flatMap { [.picture, .chart].contains(MediaFiles.kind($0)) ? "This part of the story has to be a video" : nil } ?? "That is no video, picture or chart")
        }
        story.put(what, at: part)
    }

    /// Its files brought into the show, then every scene of it added at once.
    /// Refused, it is back on the desk as it was.
    private func addStory(next: Bool) {
        if let missing = story.missing { return say(missing) }
        let told = story
        let fresh = Story(told.kind)
        story = fresh
        storyOpen = false
        if let scene = told.scene { model.readingScene = scene }
        let seconds = graphicsTimed ? GraphicsPane.time : nil
        func back(_ why: String?) {
            if let why { say(why) }
            // Unless another has been begun since.
            if story == fresh { (story, storyOpen, breakingOpen) = (told, true, false) }
        }
        Task {
            var brought: [Int: ShellCommand.SceneContent] = [:]
            for (part, given) in told.files.sorted(by: { $0.key < $1.key }) {
                switch given {
                case .one(let file):
                    let (there, why) = await media.fetch(file, model: model)
                    guard let there else { return back(why) }
                    brought[part] = .file(there, name: MediaFiles.name(file), box: nil)
                case .slideshow(let files):
                    let (pictures, why) = await media.pictures(files, model: model)
                    guard !pictures.isEmpty else { return back(why) }
                    if let why { say(why) }
                    brought[part] = .slideshow(pictures, box: nil)
                }
            }
            // As the show is by now: they may have taken a while.
            guard let add = told.add(show: model.show, last: model.readingScene, inputs: model.namedInputs,
                                     before: next ? Story.next(show: model.show, viewItem: viewItem) : nil, brought: brought, seconds: seconds),
                  model.may(add) else { return back("That cannot be done now") }
            if await !model.addScene(add).ok { back(nil) }
        }
    }

    /// Breaking news (v0.4.46 row 35): its scene added next, then what a click
    /// on that scene's tile does. Refused, its words are back to try again.
    private func goBreaking() {
        let last = model.breakingScene
        guard let add = breaking.add(show: model.show, last: last, viewItem: viewItem) else { return }
        let typed = breaking
        model.breakingScene = typed.home(show: model.show, last: last, viewItem: viewItem)?.id
        breaking = Breaking()
        breakingOpen = false
        Task {
            let (ok, item) = await model.addScene(add)
            if !ok {
                breaking = typed
                breakingOpen = true
            } else if let item {
                click(item)
            }
        }
    }

    private func act(_ does: SceneClick) {
        switch does {
        case .send(let commands): send(commands)
        case .nothing(let why): say(why)
        }
    }

    /// `commands`, unless they would put on air a scene whose camera or guest
    /// is not there, which is the slate: that is asked first, and a second
    /// press sends it (v0.4.46 row 73).
    private func send(_ commands: [ShellCommand]) {
        var commands = commands
        if let item = Slate.airing(commands, previewItem: previewItem), item != airing, let away = Slate.notThere(item, model.telemetry).first {
            guard second.press(item, now: Date()) else { return say(Slate.asks(away, model.inputName(away)), seconds: SecondPress.window) }
            commands = commands.map(\.allTheSame)
        }
        notice = nil
        model.press(commands)
    }

    /// The slate up, or off again.
    private func pressSlate() {
        guard slateKey.counts(now: Date()) else { return }
        switch slate.press {
        case .send(let command):
            notice = nil
            model.run(command)
        case .nothing(let why): say(why, seconds: 5)
        }
    }

    /// A word over the scenes for three seconds: why nothing happened. With a
    /// file to be found, the key that finds it, and longer to reach it.
    private func say(_ why: String, find file: MissingFiles.File? = nil, seconds: TimeInterval = 3) {
        let why = Refusal.words(why, show: model.show)
        notice = why
        finding = file?.id
        Task {
            try? await Task.sleep(for: .seconds(file == nil ? seconds : 8))
            if notice == why { notice = nil }
        }
    }

    private func tile(_ id: String?) -> SceneTile? {
        guard let id, let item = model.show?.rundown?.items.first(where: { $0.id == id }) else { return nil }
        return SceneTile.of(item, show: model.show, viewItem: viewItem, previewItem: previewItem, fallback: slate.on, rate: boardRate)
    }

    private func viewMonitor(width: Double) -> some View {
        let slate = slate
        let program = ProgramMonitor.decide(
            streamState: OperatorView.pick(telemetry: model.telemetry.streamState, status: model.status.streamState),
            url: ProcessInfo.processInfo.environment["NBE_MONITOR_URL"])
        let source = ViewSource.pick(thumbsReceiving: viewFeed.receiving, thumbsOff: viewFeed.offText, program: program)
        let picture: BusPicture = {
            switch source {
            case .thumbnails: viewFeed.picture
            case .stream(let url): .web(url)
            case .off(let why): .off(why)
            }
        }()
        let running = showState == "RUNNING"
        let onAirItem = model.show?.rundown?.items.first { $0.id == viewItem }
        let clock = BoardTime.onAir(
            masterFrame: model.telemetry.masterClockFrame, startFrame: model.status.viewItemStartFrame,
            durationFrames: onAirItem?.durationFrames, plannedFrames: onAirItem?.plannedFrames, rate: boardRate)
        let step = ShowStep.of(showState)
        let ready = step == .open ? model.mayOpenShow : model.may(.showStart) && !ShowStep.isWaiting(showState)
        let start = ShowStep.start(model.show)
        let go = {
            if step == .open { return OpenShow.choose(model) }
            if !ArmedStops.needsArming(start) || armed.press(start.name, now: Date()) { model.run(start) }
        }
        return Monitor(
            role: slate.on ? .fallback : running ? .live : .done,
            tag: slate.on ? "VIEW · SLATE" : running ? "VIEW · ON AIR" : "VIEW",
            title: slate.on ? "Slate" : tile(viewItem)?.name, detail: slate.on ? nil : viewItem, clock: running ? clock : nil,
            picture: picture, fixtureItem: viewItem, width: width, prominent: true
        ) {
            EmptyView()
        } floating: {
            if !slate.on { pictures(.onAir, width: width) }
            if slate.on, step == .stop { SlateNote(model: model, slate: slate, under: tile(viewItem)?.name, width: width, back: pressSlate) }
            // Principle 3: a monitor is a switch. With the show not running,
            // the key on the View starts it, or opens one; a click beside the
            // key does nothing (v0.4.46 row 76).
            if step != .stop {
                TimelineView(.explicit(step == .start ? armed.ticks(start.name) : [.distantPast])) { context in
                    let left = step == .start ? armed.secondsLeft(start.name, now: context.date) : nil
                    VStack(spacing: 10) {
                        Button(action: go) {
                            Label(left == nil ? step.title : "START ALL THE SAME", systemImage: step == .open ? "folder.fill" : "play.fill")
                                .font(.system(size: 19.5, weight: .semibold)).tracking(0.6)
                                .padding(.horizontal, 24).padding(.vertical, 17)
                        }
                        .buttonStyle(BoardButtonStyle(role: left == nil ? .next : .armed, lit: true,
                                                      line: left.map { .along(.red, Double($0) / ArmedStops.window, of: Int(ArmedStops.window)) } ?? .dark, cut: .tile))
                        .disabled(!ready)
                        .help(step == .open ? "Choose the folder of a show to load"
                              : ready ? "Start the show: the View goes on air" : model.why(.showStart))
                        // v0.4.46 row 44: what there is to know first.
                        if let before = ShowStep.before(model.show, showState) {
                            NoticeLine(model: model, words: before, missing: MissingFiles.next(model.show), find: find).frame(maxWidth: width * 0.8)
                        }
                    }
                }
            }
        }
    }

    /// The pictures of the monitor's scene, to be moved where they are.
    @ViewBuilder private func pictures(_ place: InspectedScene.Place, width: Double) -> some View {
        if let scene = ElementInspector.underHand(place, show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn),
           // A scene that is in the one on the air is locked with it.
           !(hands.lock.isOn(viewItem: viewItem, previewOn: previewOn) && LiveLock.isSeen(scene.id, viewItem: viewItem, model.show)),
           model.may(.elementSet(elementId: "", scope: scene.id, box: .full)) {
            ElementHandsView(model: model, hands: hands, place: place, scene: scene, size: CGSize(width: width, height: width * 9 / 16))
                .id("\(place)/\(scene.id)")
        }
    }

    private func previewMonitor(width: Double) -> some View {
        Group {
            if previewOn {
                Monitor(
                    role: previewItem == nil ? .done : .next, tag: previewItem == nil || width < Self.roomy ? "PREVIEW" : "PREVIEW · NEXT",
                    title: previewItem == nil ? "Pick a scene below" : tile(previewItem)?.name, detail: width < Self.roomy ? nil : previewItem, clock: nil,
                    picture: preview.picture, fixtureItem: previewItem, width: width, prominent: false
                ) {
                    if previewItem != nil { goKey(room: width) }
                    Button { previewOn = false } label: {
                        Image(systemName: "eye.slash").font(.system(size: 12, weight: .semibold))
                    }
                    .buttonStyle(.plain).foregroundStyle(Color.faint)
                    .help("Turn the Preview off: a scene you click then goes straight to air")
                } floating: {
                    pictures(.next, width: width)
                    // Principle 8: a clip waits on its first frame; this runs it.
                    if let cue = PreviewCueSwitch.of(model.show) {
                        VStack {
                            Spacer()
                            HStack {
                                Button { model.run(cue.command) } label: {
                                    Label(cue.word, systemImage: cue.symbol)
                                        .font(.system(size: 12.5, weight: .semibold)).tracking(0.36)
                                        .padding(.horizontal, 8).padding(.vertical, 9)
                                }
                                .buttonStyle(BoardButtonStyle(role: .onAir, lit: cue.playing, acts: true))
                                .disabled(!model.may(cue.command))
                                .help(model.may(cue.command) ? cue.help : model.why(cue.command))
                                Spacer()
                            }
                        }
                        .padding(8)
                    }
                }
            } else {
                PreviewOff(width: width) { previewOn = true }
            }
        }
    }
}

extension OperateBoard {
    /// What the Preview is for, on the Preview (v0.4.46 row 75): it goes on
    /// air by a press here as by the space bar, and the key says how.
    /// A Preview narrower than this says which scene it has, and nothing twice:
    /// its green light says "next", the switches how it goes.
    private static let roomy = 400.0

    fileprivate func goKey(room: Double) -> some View {
        let way = TransitionSwitches.spaceGoes(show: model.show, viewItem: airing, previewItem: previewItem, previewOn: true) ?? transition
        return Button { press(.next) } label: {
            HStack(spacing: 6) {
                Text("PUT ON AIR").font(.system(size: 11, weight: .semibold)).tracking(0.2)
                if room >= Self.roomy { Text(way.label(rate: boardRate)).font(.system(size: 9.5, weight: .medium)).monospacedDigit().foregroundStyle(.secondary) }
            }
            .lineLimit(1).fixedSize()
            .padding(.horizontal, 10).frame(height: 22).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .onAir, lit: false, acts: true))
        .disabled(!model.may(way.take))
        .help("Put the Preview on air: \(way.label(rate: boardRate)). Space does the same. The switches beside it go another way")
    }
}

// MARK: - A monitor

/// A picture with its label row: a coloured tag, the scene's own name, its
/// item id small, a clock; a corner control; a floating control on the
/// picture. The glass round it all is lit in the role's colour.
struct Monitor<Corner: View, Floating: View>: View {
    let role: BoardRole
    let tag: String
    let title: String?
    let detail: String?
    let clock: String?
    let picture: BusPicture
    let fixtureItem: String?
    let width: Double
    let prominent: Bool
    @ViewBuilder var corner: Corner
    @ViewBuilder var floating: Floating

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .center, spacing: 9) {
                MonitorTag(role: role, tag: tag)
                Text(title ?? "—")
                    .font(.system(size: prominent ? 15 : 13, weight: .semibold))
                    .foregroundStyle(title == nil ? Color.faint : Color.etched)
                    .lineLimit(1)
                if let detail {
                    Text(detail).font(.system(size: 10.5, design: .monospaced)).foregroundStyle(Color.faint)
                }
                Spacer(minLength: 4)
                if let clock {
                    Text(clock).font(.system(size: prominent ? 15 : 13, weight: .semibold, design: .monospaced)).monospacedDigit()
                        .foregroundStyle(Lamp.of(role).map(Color.core) ?? Color.faint)
                }
                corner
            }
            .padding(.horizontal, 4)
            .frame(height: OperateLayout.label)
            ZStack {
                Rectangle().fill(Color.black)
                if boardFixture {
                    FixtureCard(item: fixtureItem, role: role)
                } else {
                    switch picture {
                    case .web(let url): WebView(url: url)
                    case .image(let image): Image(decorative: image, scale: 1).resizable().aspectRatio(contentMode: .fit)
                    case .off(let why):
                        Text(why).font(.system(size: 13)).foregroundStyle(Color.faint)
                            .multilineTextAlignment(.center).padding()
                    }
                }
                floating
            }
            .frame(width: width, height: width * 9 / 16)
            .clipped()
        }
        .frame(width: width)
        .background { MonitorGlass(light: Lamp.of(role).map(GlassLight.within) ?? .dark) }
    }
}

/// The glass a monitor is set in: past its picture on three sides, into the
/// air round it.
struct MonitorGlass: View {
    let light: GlassLight

    var body: some View {
        GlassTile(light: light, cut: .monitor).padding(.horizontal, -6).padding(.bottom, -5).padding(.top, 1)
    }
}

/// A monitor's tag: its name, and the state's lamp and word beside it.
struct MonitorTag: View {
    let role: BoardRole
    let tag: String

    var body: some View {
        let parts = tag.components(separatedBy: " · ")
        HStack(spacing: 9) {
            Plate(parts[0], size: 10)
            if parts.count > 1 {
                HStack(spacing: 7) {
                    LampDot(dot: Lamp.of(role).map { .lit($0) } ?? .dark, size: 7)
                    Text(parts[1]).font(.system(size: 11.5, weight: .semibold)).tracking(0.54)
                        .foregroundStyle(Lamp.of(role).map(Color.core) ?? Color.faint)
                }
            }
        }
        .lineLimit(1).fixedSize()
    }
}

/// The Preview turned off: the View alone, so a scene goes straight to air.
/// The whole tile is the switch to turn it back on.
struct PreviewOff: View {
    let width: Double
    let turnOn: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                MonitorTag(role: .done, tag: "PREVIEW · OFF")
                Spacer()
            }
            .frame(height: OperateLayout.label)
            Button(action: turnOn) {
                VStack(spacing: 8) {
                    Image(systemName: "eye").font(.system(size: 26))
                    Text("Preview off").font(.system(size: 15, weight: .semibold))
                    Text("A scene you click goes straight to air.\nClick here to stage scenes in the Preview first.")
                        .font(.system(size: 12)).multilineTextAlignment(.center).foregroundStyle(.secondary)
                }
                .frame(width: width - 16, height: width * 9 / 16)
                .contentShape(Rectangle())
            }
            .buttonStyle(BoardButtonStyle(role: .next, lit: false, cut: .tile))
        }
        .frame(width: width)
        .background { MonitorGlass(light: .dark) }
    }
}

// MARK: - The transition bar

/// Snug on the Preview's right, under the View (principle 5). With the
/// Preview on, each switch puts the Preview on air with its transition (the
/// only way anything goes on air). With the View alone, a switch picks the
/// transition a clicked scene goes on air with. Below a rule: to black
/// (armed) and the slate (at once: it is the safety).
struct TransitionBar: View {
    @ObservedObject var model: ShellModel
    let previewOn: Bool
    let switches: [TransitionChoice]
    let inForce: TransitionChoice
    /// v0.4.46 row 10: the next scene's own way on air, which the space bar
    /// uses instead of the switch in force; nil when the switch decides.
    let spaceGoes: TransitionChoice?
    let hasPreview: Bool
    let plan: BarPlan
    let media: MediaDesk
    let slate: Slate
    let pressSlate: () -> Void
    let send: (ShellCommand) -> Void
    let say: (String) -> Void
    @Binding var picked: String
    @Binding var armed: ArmedStops
    /// The hand is on the T-bar: what happens if it lets go now.
    @State private var letGo: TBar.LetGo?

    var body: some View {
        let black = model.show?.ftbActive == true
        VStack(spacing: 0) {
            // Never dead without a word (v0.4.46 row 75).
            Plate(letGo?.words ?? (!previewOn ? "SCENES GO WITH" : hasPreview ? "TO AIR" : "PICK A SCENE"),
                  lamp: letGo.map { $0 == .back ? .green : .gold } ?? (previewOn && !hasPreview ? .orange : nil)).minimumScaleFactor(0.6)
                .padding(.horizontal, 6)
                .frame(maxWidth: .infinity, minHeight: BarPlan.title, maxHeight: BarPlan.title)
            HStack(alignment: .top, spacing: 0) {
                // Principle 6: the switches always fit (`BarPlan`): one
                // ladder of keys, or two columns of them.
                VStack(spacing: 0) {
                    ForEach(rows, id: \.first!.id) { row in
                        HStack(spacing: 0) { ForEach(row) { key($0) } }
                    }
                    spaceNote
                }
                if previewOn {
                    // v0.4.46 row 9: the T-bar, beside the switches.
                    TBarView(model: model, previewOn: previewOn, inForce: inForce, slateUp: slate.on, letGo: $letGo)
                        .padding(.vertical, 9)
                        .frame(width: 28)
                }
            }
            .frame(maxHeight: .infinity)
            .padding(.leading, 5).padding(.trailing, 1)
            // Principle 10: what ends the picture stands apart.
            Color.clear.frame(height: BarPlan.split)
            let stops = plan.columns == 1 ? AnyLayout(VStackLayout(spacing: BarPlan.split)) : AnyLayout(HStackLayout(spacing: BarPlan.split))
            stops {
                ArmedButton(model: model, armed: $armed, title: black ? "FROM BLACK" : "TO BLACK", command: .viewFtb(on: !black),
                            role: .warning, lit: black, compact: true)
                SlateKey(model: model, slate: slate, press: pressSlate)
            }
            .padding(.leading, 5).padding(.trailing, 1)
        }
        .background { GlassTile().padding(.trailing, -4).padding(.bottom, -4) }
    }

    private var rows: [[TransitionChoice]] {
        stride(from: 0, to: switches.count, by: plan.columns).map { Array(switches[$0..<min($0 + plan.columns, switches.count)]) }
    }

    private func key(_ s: TransitionChoice) -> some View {
        // What the space bar uses (`BoardKey.next`): a point of light in its
        // corner says so.
        let space = s == inForce && spaceGoes == nil
        let usable = previewOn ? model.may(s.take) : true
        let ready = usable && (hasPreview || !previewOn)
        return Button {
            guard ready else { return say(KeyAction.pickFirst) }
            picked = s.id
            if previewOn { send(s.take) }
        } label: {
            GeometryReader { g in
                let tall = g.size.height >= 34
                HStack(spacing: tall ? 8 : 6) {
                    if g.size.width >= 74 { TransitionGlyph(kind: s.kind, way: s.way).frame(width: 16, height: 10.5) }
                    let words = tall ? AnyLayout(VStackLayout(alignment: .leading, spacing: 0)) : AnyLayout(HStackLayout(spacing: 4))
                    words {
                        Text(s.word).font(.system(size: tall ? 12 : 10.5, weight: .semibold))
                        if let length = s.length(rate: boardRate) {
                            Text(length).font(.system(size: 9, weight: .medium)).monospacedDigit().foregroundStyle(.secondary)
                        }
                    }
                    .lineLimit(1).minimumScaleFactor(0.6)
                    Spacer(minLength: 0)
                }
                .frame(width: g.size.width, height: g.size.height)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .onAir, lit: !previewOn && s == inForce, acts: true, line: previewOn && space && ready ? .bead(.green) : .dark, inset: 7))
        .disabled(!usable)
        .opacity(usable && !ready ? 0.45 : 1)
        .frame(minHeight: plan.key, maxHeight: BarPlan.mostKey)
        .help(help(s))
        // v0.4.46 row 61: how it goes, never whether.
        .contextMenu { menu(s) }
    }

    private func help(_ s: TransitionChoice) -> String {
        let way = TransitionMenu.words(s, pictures: model.show?.pictures ?? [], rate: boardRate)
        if previewOn, !hasPreview { return KeyAction.pickFirst }
        return (previewOn
            ? "Put the Preview on air with \(way)" + (s == inForce ? ". Space does the same" : "")
            : "Scenes you click go on air with \(way). Space puts the next scene on air")
            + (s.way == nil || s.kind == .sting ? "" : ". Right-click to change how it goes")
    }

    @ViewBuilder private func menu(_ s: TransitionChoice) -> some View {
        ForEach(TransitionMenu.of(s, pictures: model.show?.pictures ?? [], rate: boardRate)) { part in
            if let title = part.title {
                Menu(title) {
                    choices(part)
                    if part.picture {
                        if !part.choices.isEmpty { Divider() }
                        Button("Choose a Picture…") { FileDropping.picture { file in Task { if let why = await media.wipe(by: file, model: model) { say(why) } } } }
                    }
                }
            } else {
                if part.id == "written" { Divider() }
                choices(part)
                if part.id != "written" { Divider() }
            }
        }
    }

    private func choices(_ part: TransitionMenu.Part) -> some View {
        ForEach(part.choices) { c in
            Toggle(c.title, isOn: Binding(get: { c.on }, set: { _ in model.run(c.command) })).disabled(!model.may(c.command))
        }
    }

    /// The switches, for the space bar to go with, and how the one it goes with
    /// goes (row 79): its length, its side, its shape. Nothing in it touches the
    /// air.
    @ViewBuilder private var spaceMenu: some View {
        if let own = spaceGoes { Text("The next scene has its own way: \(own.label(rate: boardRate))") }
        Section("Space Goes With") {
            ForEach(switches) { s in
                Toggle(s.label(rate: boardRate), isOn: Binding(get: { s == inForce }, set: { _ in picked = s.id }))
            }
        }
        if !TransitionMenu.of(inForce, pictures: [], rate: boardRate).isEmpty {
            Section("How a \(inForce.kind.rawValue.capitalized) Goes") { menu(inForce) }
        }
    }

    /// v0.4.46 row 10: what the space bar does. The next scene may come in
    /// its own way. Pressed, it has `spaceMenu`.
    private var spaceNote: some View {
        let own = spaceGoes
        return VStack(spacing: 0) {
            Menu { spaceMenu } label: {
                HStack(spacing: 5) {
                    Plate("SPACE", size: 7.5)
                    Text((own ?? inForce).label(rate: boardRate)).font(.system(size: 10.5, weight: .bold)).monospacedDigit()
                        .foregroundStyle(own == nil ? Color.etched : Color.core(.green))
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.down").font(.system(size: 8, weight: .bold)).foregroundStyle(Color.faint)
                }
                .lineLimit(1).minimumScaleFactor(0.6).padding(.horizontal, 7)
                .frame(maxWidth: .infinity).frame(height: BarPlan.note - 6).background(Slot()).contentShape(Rectangle())
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
            .contextMenu { spaceMenu }
            .padding(.horizontal, 4).padding(.vertical, 3)
            .help(own.map { "Space puts the next scene on air its own way: \($0.label(rate: boardRate).lowercased()). Press for how the others go" }
                  ?? "Space goes with a \(inForce.kind.rawValue). Press for another, or for how long it takes")
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, minHeight: BarPlan.note, maxHeight: .infinity)
    }
}

/// A transition, drawn: the old picture an outline, the new one filled.
struct TransitionGlyph: View {
    let kind: ShellCommand.Transition
    /// v0.4.46 row 61: the way it goes, which the drawing has too.
    var way: ShowStateView.TransitionKey?

    var body: some View {
        Canvas { g, size in
            let w = size.width, h = size.height, line = 1.0
            let all = CGRect(x: 0.5, y: 0.5, width: w - 1, height: h - 1)
            let ink = GraphicsContext.Shading.foreground
            let side = way.map(TransitionMenu.side) ?? .right
            // Drawn as it runs from the left, and turned to the side it does.
            func turned(_ q: (Double, Double)) -> (Double, Double) {
                switch side {
                case .right: q
                case .left: (1 - q.0, q.1)
                case .down: (q.1, q.0)
                case .up: (q.1, 1 - q.0)
                }
            }
            func shape(_ points: [(Double, Double)]) -> Path {
                Path { p in
                    for (i, q) in points.map(turned).enumerated() {
                        let at = CGPoint(x: all.minX + q.0 * all.width, y: all.minY + q.1 * all.height)
                        if i == 0 { p.move(to: at) } else { p.addLine(to: at) }
                    }
                    p.closeSubpath()
                }
            }
            func fill(_ points: [(Double, Double)]) { g.fill(shape(points), with: ink) }
            switch kind {
            case .cut:
                g.stroke(Path(all), with: ink, lineWidth: line)
                fill([(0.5, 0), (1, 0), (1, 1), (0.5, 1)])
            case .mix:
                g.stroke(Path(CGRect(x: 0.5, y: 0.5, width: w * 0.64, height: h - 1)), with: ink, lineWidth: line)
                var half = g
                half.opacity = 0.62
                half.fill(Path(CGRect(x: w * 0.36, y: 0, width: w * 0.64, height: h)), with: ink)
            case .wipe:
                g.stroke(Path(all), with: ink, lineWidth: line)
                let closes = side == .left || side == .up
                switch way.map(TransitionMenu.shape) {
                case .some(.edge), .none:
                    fill([(0, 0), (0.55, 0), (0.55, 1), (0, 1)])
                case .some(.diagonal):
                    let corner: [(Double, Double)] = switch side {
                    case .right: [(0, 0), (1, 0), (0, 1)]
                    case .left: [(1, 1), (1, 0), (0, 1)]
                    case .down: [(1, 0), (0, 0), (1, 1)]
                    case .up: [(0, 1), (0, 0), (1, 1)]
                    }
                    g.fill(Path { p in p.addLines(corner.map { CGPoint(x: all.minX + $0.0 * all.width, y: all.minY + $0.1 * all.height) }); p.closeSubpath() }, with: ink)
                case .some(.circle):
                    let r = h * 0.3
                    var hole = Path(ellipseIn: CGRect(x: w / 2 - r, y: h / 2 - r, width: 2 * r, height: 2 * r))
                    if closes { hole.addRect(all) }
                    g.fill(hole, with: ink, style: FillStyle(eoFill: true))
                case .some(.clock):
                    var on = g
                    on.clip(to: Path(all))
                    on.fill(Path { p in
                        p.move(to: CGPoint(x: w / 2, y: h / 2))
                        p.addArc(center: CGPoint(x: w / 2, y: h / 2), radius: w, startAngle: .degrees(-90), endAngle: .degrees(closes ? -210 : 30), clockwise: closes)
                        p.closeSubpath()
                    }, with: ink)
                case .some(.doors):
                    let across = side == .right || side == .left
                    let middle = across ? CGRect(x: w * 0.3, y: 0.5, width: w * 0.4, height: h - 1) : CGRect(x: 0.5, y: h * 0.28, width: w - 1, height: h * 0.44)
                    var open = Path(middle)
                    if closes { open.addRect(all) }
                    g.fill(open, with: ink, style: FillStyle(eoFill: true))
                case .some(.blinds):
                    for i in 0..<4 { fill([(Double(i) / 4, 0), (Double(i) / 4 + 0.13, 0), (Double(i) / 4 + 0.13, 1), (Double(i) / 4, 1)]) }
                case .some(nil):
                    // A picture: its dark parts, then its light ones.
                    for i in 0..<4 {
                        var part = g
                        part.opacity = 1 - Double(closes ? 3 - i : i) * 0.28
                        part.fill(Path(CGRect(x: all.minX + all.width * Double(i) / 4, y: all.minY, width: all.width / 4, height: all.height)), with: ink)
                    }
                }
            case .move:
                // It has no side to run from.
                g.stroke(Path(CGRect(x: 0.5, y: 0.5, width: w * 0.36, height: h * 0.46)), with: ink, lineWidth: line)
                g.stroke(Path { $0.move(to: CGPoint(x: w * 0.4, y: h * 0.42)); $0.addLine(to: CGPoint(x: w * 0.56, y: h * 0.56)) }, with: ink, lineWidth: line)
                fill([(0.52, 0.4), (1, 0.4), (1, 1), (0.52, 1)])
            case .slide:
                g.stroke(shape([(0.68, 0), (1, 0), (1, 1), (0.68, 1)]), with: ink, lineWidth: line)
                fill([(0, 0), (0.54, 0), (0.54, 1), (0, 1)])
            case .swipe:
                g.stroke(Path(all), with: ink, lineWidth: line)
                fill([(0, 0), (0.46, 0), (0.46, 1), (0, 1)])
                fill([(0.6, 0), (0.68, 0), (0.68, 1), (0.6, 1)])
            case .dip:
                g.stroke(Path(all), with: ink, lineWidth: line)
                fill([(0.08, 0), (0.92, 0), (0.5, 0.95)])
            default:
                fill([(0.5, 0), (1, 0.5), (0.5, 1), (0, 0.5)])
            }
        }
        .accessibilityHidden(true)
    }
}

/// The T-bar (v0.4.46 row 9; principle 5): drag it down to bring the
/// Preview on air by hand, as a mix (or the wipe in force). Let go part way
/// and the blend holds; take hold again and it carries on; it never moves
/// back; the bottom puts the item fully on air and the bar returns to the
/// top. The part brought in is lit gold: it is on air.
struct TBarView: View {
    @ObservedObject var model: ShellModel
    let previewOn: Bool
    let inForce: TransitionChoice
    let slateUp: Bool
    /// While the hand is on the bar: what happens if it lets go there.
    @Binding var letGo: TBar.LetGo?
    /// Where the hand has the bar or, let go, where the bar goes by itself.
    @State private var dragging: Double?
    @State private var holding = false
    @State private var start = 0.0
    @State private var finished = false
    @State private var glide: Task<Void, Never>?

    var body: some View {
        let held = model.status.tbar
        let usable = TBar.usable(previewOn: previewOn, previewItem: model.ahead.preview, held: held, slateUp: slateUp)
            && model.may(.viewTbar(position: 1, transition: nil, durationFrames: nil))
        let shown = TBar.shown(dragging: dragging, status: model.status)
        GeometryReader { g in
            let h = g.size.height
            ZStack(alignment: .top) {
                // The slot it runs in, and the light of the part brought in.
                Capsule().fill(Color(BoardRGB(0x050505))).overlay { Capsule().strokeBorder(Color(BoardRGB(0x3C3C3A)), lineWidth: 0.75) }
                    .frame(width: 5).frame(maxWidth: .infinity)
                // Half way: above it the bar goes back when it is let go.
                Rectangle().fill(letGo.map { Color.core($0 == .back ? .green : .gold) } ?? Color.faint)
                    .frame(width: 13, height: 1).offset(y: h / 2)
                    .opacity(usable || held != nil ? 1 : 0.35)
                if shown > 0 {
                    Capsule().fill(Color.body(.gold)).frame(width: 3, height: max(3, h * shown))
                }
                Knob(lamp: shown > 0 ? .gold : nil, horizontal: true)
                    .frame(width: 20, height: 12)
                    .opacity(usable || held != nil ? 1 : 0.35)
                    .offset(y: max(0, min(h - 12, h * shown - 6)))
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 1)
                    .onChanged { v in
                        guard usable, !finished else { return }
                        if !holding {
                            glide?.cancel()
                            holding = true
                            start = held?.position ?? 0
                            dragging = start
                        }
                        let p = TBar.position(start: start, dy: v.translation.height, height: h)
                        guard p != dragging else { return }
                        dragging = p
                        model.setTbar(p, inForce: inForce)
                        letGo = p > 0 && p < 1 ? .at(p) : nil
                        if p >= 1 { finished = true }
                    }
                    .onEnded { _ in leave() }
            )
        }
        .onDisappear(perform: leave)
        .help(slateUp ? "The slate is up: a switch brings the Preview on over it, or SLATE takes it off"
              : held != nil ? "Half way over: drag it down to finish, up to go back"
              : "Drag down to bring the Preview on air by hand. Let go before the mark and it goes back; past it, it finishes")
    }

    /// The hand has left the bar: no half of a picture stays on the air. The
    /// bar goes where the picture goes, in the time it takes.
    private func leave() {
        defer { (holding, finished, letGo) = (false, false, nil) }
        guard holding, let at = dragging else { return }
        guard at < 1 else {
            dragging = nil
            return
        }
        model.setTbar(at, inForce: inForce, letGo: true)
        let takes = TBar.seconds(from: at, inForce: inForce, rate: Double(boardRate))
        withAnimation(.linear(duration: takes)) { dragging = TBar.LetGo.at(at).end }
        glide = Task {
            try? await Task.sleep(for: .seconds(takes))
            guard !Task.isCancelled else { return }
            dragging = nil
        }
    }
}

/// A button whose command may arm first (`ArmedStops`): the first press
/// arms it, full of red, counting down; a second, deliberate press fires. Any
/// other command fires at once. No dialog.
struct ArmedButton: View {
    @ObservedObject var model: ShellModel
    @Binding var armed: ArmedStops
    let title: String
    let command: ShellCommand
    var role: BoardRole = .neutral
    var lit = false
    var enabled = true
    var compact = false
    var acts = false
    /// What it says for the second press; "CONFIRM" and its title without.
    var confirm: String?

    var body: some View {
        // Still at rest: only while it is armed does it count.
        TimelineView(.explicit(armed.ticks(command.name))) { context in
            let left = armed.secondsLeft(command.name, now: context.date)
            Button {
                if ArmedStops.needsArming(command) {
                    if armed.press(command.name, now: Date()) { model.run(command) }
                } else {
                    model.run(command)
                }
            } label: {
                WideKeyWord(text: left == nil ? title : confirm ?? "CONFIRM \(title)", compact: compact)
            }
            // Armed, its meter runs out with the time left to press again.
            .buttonStyle(BoardButtonStyle(role: left != nil ? .armed : role, lit: left != nil || lit, acts: acts,
                                          line: left.map { .along(.red, Double($0) / ArmedStops.window, of: Int(ArmedStops.window)) } ?? .dark,
                                          cut: compact ? .key : .tile))
            .padding(.horizontal, compact ? 0 : 6)
            .disabled(!enabled || !model.may(command))
            .help(ArmedStops.needsArming(command) ? "Press twice: the first press arms, the second within 3 s acts" : model.why(command))
        }
    }
}

/// SLATE: at once, and lit while the slate is up, when a press takes it off
/// (v0.4.46 row 73).
struct SlateKey: View {
    @ObservedObject var model: ShellModel
    let slate: Slate
    let press: () -> Void

    var body: some View {
        Button(action: press) { WideKeyWord(text: slate.on && slate.comesOff ? "SLATE OFF" : "SLATE", compact: true) }
            .buttonStyle(BoardButtonStyle(role: .fallback, lit: slate.on, cut: .key))
            .disabled(!model.may(.viewFallback()))
            .help(slate.on ? "The slate is on air. \(slate.words). Key S"
                  : "The slate on air at once, for when something has gone wrong. Press again to go back to the scene that was on. Key S")
    }
}

/// Over the slate in the View, on this board only: why it is up, whether it
/// goes by itself, and the key that goes back to what was on air.
struct SlateNote: View {
    @ObservedObject var model: ShellModel
    let slate: Slate
    let under: String?
    let width: Double
    let back: () -> Void

    var body: some View {
        VStack {
            Spacer()
            HStack(spacing: 12) {
                Text(slate.comesOff ? slate.why : slate.words).font(.system(size: 13, weight: .semibold)).foregroundStyle(Color.core(.blue))
                    .lineLimit(2).minimumScaleFactor(0.8)
                if slate.comesOff {
                    Button(action: back) {
                        Text(under.map { "BACK TO \($0)" } ?? "SLATE OFF").font(.system(size: 13, weight: .semibold)).lineLimit(1)
                            .padding(.horizontal, 12).padding(.vertical, 10).contentShape(Rectangle())
                    }
                    .buttonStyle(BoardButtonStyle(role: .onAir, lit: true, acts: true))
                    .disabled(!model.may(.viewFallback(on: false)))
                    .help("Take the slate off: the scene under it is on air again, as it was. Key S")
                }
            }
            .padding(.leading, 14).padding(.trailing, slate.comesOff ? 0 : 14).padding(.vertical, slate.comesOff ? 0 : 10)
            .background(GlassTile(light: .within(.blue), cut: Cut(inset: 0, radius: 7)))
            .frame(maxWidth: width * 0.9)
        }
        .padding(.bottom, 14)
    }
}

/// What is written on a key as wide as its zone.
struct WideKeyWord: View {
    let text: String
    var compact = false

    var body: some View {
        Text(text)
            .font(.system(size: compact ? 12 : 14, weight: .semibold)).tracking(0.3)
            .lineLimit(1).minimumScaleFactor(0.55)
            .frame(maxWidth: .infinity, minHeight: compact ? BarPlan.stop : 38)
            .contentShape(Rectangle())
    }
}

// MARK: - The scenes

/// A line that says what is in the way, never in a click's way itself; for a
/// missing file with the key that finds it (v0.4.46 row 44).
struct NoticeLine: View {
    @ObservedObject var model: ShellModel
    let words: String
    let missing: MissingFiles.File?
    let find: (MissingFiles.File) -> Void

    var body: some View {
        let file = missing.flatMap { MissingFiles.canFind($0) ? $0 : nil }
        HStack(spacing: 10) {
            Text(words).font(.system(size: 12, weight: .semibold)).foregroundStyle(Color.core(.orange))
                .lineLimit(2).fixedSize(horizontal: false, vertical: true).allowsHitTesting(false)
            if let file {
                Button { find(file) } label: {
                    Text("FIND").font(.system(size: 12, weight: .semibold)).tracking(0.3)
                        .padding(.horizontal, 6).padding(.vertical, 7).contentShape(Rectangle())
                }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: true))
                .disabled(!model.may(.assetSet(files: [])))
                .help("Show the board where \(MissingFiles.name(file)) is. Others that are missing are found beside it")
            }
        }
        .padding(.leading, 10).padding(.trailing, file == nil ? 10 : 0).padding(.vertical, file == nil ? 4 : 0)
        .background(GlassTile(light: .within(.orange), cut: Cut(inset: 0, radius: 7)))
    }
}

/// The show's scenes, as tiles in the rundown's order along the board's foot,
/// always in sight, and the only place that loads one (v0.4.46 row 76). Gold on
/// air, green in the Preview. One click: the same gesture everywhere
/// (`SceneClick`).
struct SceneStrip: View {
    @ObservedObject var model: ShellModel
    /// What a monitor has shown of each, by its item.
    let shots: [String: CGImage]
    let viewItem: String?
    let previewItem: String?
    let fallback: Bool
    let notice: String?
    /// The missing file it is about.
    let missing: MissingFiles.File?
    let find: (MissingFiles.File) -> Void
    let dragging: SceneDragFeed
    @ObservedObject var media: MediaDesk
    @Binding var breakingOpen: Bool
    let previewOn: Bool
    /// Where words about the scenes stand: over the Preview's foot.
    let words: (x: Double, width: Double)
    let tell: (Story.Kind) -> Void
    let bring: ([URL], _ slideshow: Bool) -> Void
    let click: (ShowStateView.Item) -> Void
    /// Onto that monitor, as if carried there.
    let put: (ShowStateView.Item, SceneDrag.Target) -> Void
    let drop: (ShowStateView.Item, SceneDrag) -> Void
    /// The item whose scene is getting another name.
    @State private var renaming: String?

    var body: some View {
        HStack(spacing: 0) {
            tiles
            VStack(spacing: 0) {
                AddSceneKey(model: model, bring: bring, tell: tell)
                BreakingKey(not: Breaking.not(model.show), open: $breakingOpen)
            }
            .frame(width: SceneGrid.add)
        }
    }

    private var tiles: some View {
        GeometryReader { g in
            let items = model.show?.rundown?.items ?? []
            let shape = SceneGrid.shape(count: items.count, width: g.size.width)
            // Words about the scenes stand over the Preview's foot, at the left:
            // never over SLATE or TO BLACK, and never in a click's way.
            ZStack(alignment: .topLeading) {
                GlassTile()
                if items.isEmpty {
                    Text(model.show?.rundown == nil ? "No scenes: open a show" : "No scenes yet: drop a video or a picture here").font(.system(size: 14)).foregroundStyle(Color.faint)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                ForEach(Array(items.enumerated()), id: \.element.id) { i, item in
                    let t = SceneTile.of(item, show: model.show, viewItem: viewItem, previewItem: previewItem, fallback: fallback, notThere: Slate.notThere(item.id, model.telemetry),
                                         rate: boardRate)
                    let through = t.role == .onAir ? SceneTile.progress(item, startFrame: model.status.viewItemStartFrame, masterFrame: model.telemetry.masterClockFrame) : nil
                    let at = SceneGrid.frame(i, count: items.count, in: CGRect(origin: .zero, size: g.size))
                    Group {
                        if renaming == item.id {
                            NameDesk(name: t.name) { name in
                                renaming = nil
                                if let name, let scene = item.sceneRef { model.run(.sceneSet(sceneId: scene, name: name)) }
                            }
                        } else {
                            SceneTileView(tile: t, compact: shape.rows > 1, key: BoardKey.label(tile: i), progress: through,
                                          picture: at.height < SceneGrid.pictured ? nil : ScenePicture(
                                            scene: item.sceneRef.flatMap { ref in model.show?.scenes?.first { $0.id == ref } }, show: model.show, shot: shots[item.id],
                                            height: SceneTileView.pictureHeight(at.size))) { click(item) }
                                .contextMenu { menu(item) }
                                .modifier(Draggable(feed: dragging, held: { SceneDrag(item: item.id, at: $0) }, click: { click(item) }) { drop(item, $0) })
                                .modifier(Dots { menu(item) })
                        }
                    }
                        .frame(width: at.width, height: at.height)
                        .offset(x: at.minX, y: at.minY)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
            .overlay { if !previewOn, !items.isEmpty { LampFrame(lamp: .red) } }
            .overlay(alignment: .topLeading) {
                Group { if let notice {
                    NoticeLine(model: model, words: notice, missing: missing, find: find)
                        // Over the strip: up from its top, as high as its words need.
                        .frame(maxWidth: words.width, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(height: 0, alignment: .bottomLeading)
                        .offset(y: -7)
                } else if let slow = media.making.last {
                    // v0.4.46 row 36: how far it has come is its meter.
                    HStack(spacing: 10) {
                        Text(slow.words).font(.system(size: 12, weight: .semibold)).monospacedDigit()
                        Button("STOP") { media.stop(slow.id) }.buttonStyle(.plain).font(.system(size: 11.5, weight: .semibold))
                            .help("Do not put \(slow.name) in the show")
                    }
                    .padding(.horizontal, 10).padding(.top, 4).padding(.bottom, 9)
                    .background(GlassTile(line: .along(.gold, slow.part, of: 1), cut: Cut(inset: 0, radius: 7, rise: 4, thickness: 2)))
                    .offset(y: -33)
                } else if !previewOn, !items.isEmpty {
                    // The same click does something else now: that is said for
                    // as long as it does (v0.4.46 row 75).
                    Text("A CLICK GOES ON AIR").font(.system(size: 12, weight: .bold)).tracking(0.6).foregroundStyle(Color.core(.red))
                        .padding(.horizontal, 10).frame(height: 24)
                        .background(GlassTile(light: .within(.red), cut: Cut(inset: 0, radius: 7)))
                        .offset(y: -31).allowsHitTesting(false)
                } }
                .padding(.leading, words.x)
            }
        }
    }
}

extension SceneStrip {
    /// A right-click: what else can be done with a scene (`SceneMenu`).
    @ViewBuilder private func menu(_ item: ShowStateView.Item) -> some View {
        // What a scene is there for, first (v0.4.46 row 75).
        Button("Preview") { put(item, .preview) }.disabled(item.id == viewItem || item.id == previewItem)
        Button("Put on Air") { put(item, .view) }.disabled(item.id == viewItem)
        Divider()
        if let scene = item.sceneRef {
            Button("Rename…") { renaming = item.id }.disabled(!model.may(.sceneSet(sceneId: scene, name: "")))
            Divider()
        }
        ForEach(SceneMenu.of(item, show: model.show, viewItem: viewItem, previewItem: previewItem)) { c in
            Button(c.not.map { "\(c.title) (\($0))" } ?? c.title) { model.run(c.command) }
                .disabled(c.not != nil || !model.may(c.command))
        }
        Divider()
        Button("Put the Show Back as Written") { model.run(.rundownRestore) }
            .disabled(model.show?.rundown?.changed != true || !model.may(.rundownRestore))
    }
}

/// A scene's tile while its name is typed (v0.4.46 row 37).
private struct NameDesk: View {
    let name: String
    let done: (String?) -> Void

    var body: some View {
        NameField(name: name, size: 13, done: done)
            .padding(.horizontal, 10)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(GlassTile(light: .within(.gold), cut: .tile))
    }
}

/// A name as it is typed, a scene's or an element's: Return keeps it, Escape
/// or a click elsewhere puts the old one back.
struct NameField: View {
    @State private var text: String
    let size: Double
    let done: (String?) -> Void
    @FocusState private var typing: Bool

    init(name: String, size: Double, done: @escaping (String?) -> Void) {
        _text = State(initialValue: name)
        self.size = size
        self.done = done
    }

    var body: some View {
        TextField("Name", text: $text)
            .glassField().font(.system(size: size, weight: .semibold)).focused($typing)
            .onSubmit {
                let name = text.trimmingCharacters(in: .whitespacesAndNewlines)
                done(name.isEmpty ? nil : name)
            }
            .onExitCommand { done(nil) }
            .onAppear { typing = true }
            .onChange(of: typing) { was, now in if was, !now { done(nil) } }
    }
}

struct SceneTileView: View {
    let tile: SceneTile
    let compact: Bool
    /// The key that clicks it ("1"), shown quietly in its corner.
    var key: String? = nil
    /// How far through its time it is: its meter runs that far along its foot.
    var progress: Double? = nil
    /// The scene, small: where the tile has the height for it.
    var picture: ScenePicture? = nil
    let action: () -> Void

    /// What the name and its line leave, between the number and the marks.
    static func pictureHeight(_ tile: CGSize) -> Double { max(20, min(tile.height - 54, (tile.width - 2 * 32) * 9 / 16)) }

    private var strong: Bool { tile.role == .onAir || tile.role == .next || tile.role == .fallback }

    var body: some View {
        Button(action: action) {
            VStack(spacing: compact ? 0 : 2) {
                if let picture { picture.equatable().padding(.bottom, 2) }
                Text(tile.name).font(.system(size: compact ? 12.5 : 14, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.7)
                HStack(spacing: 6) {
                    if !tile.detail.isEmpty { Text(tile.detail).font(.system(size: 9.5, design: .monospaced)).foregroundStyle(.secondary) }
                    if strong || tile.waits || tile.away || tile.role == .fault || tile.role == .done {
                        Text(tile.word).font(.system(size: compact ? 9.5 : 10.5, weight: .semibold)).tracking(0.18)
                    } else if let comesIn = tile.comesIn {
                        // v0.4.46 row 10: the scene's own way on air.
                        Text(comesIn).font(.system(size: 9.5, weight: .semibold)).foregroundStyle(.secondary)
                    }
                }
                .lineLimit(1)
                // A scene's own way rides on this line: it shrinks to fit
                // rather than cutting the length short.
                .minimumScaleFactor(0.7)
            }
            // The key's number and the marks keep the corners of a low tile.
            .padding(.horizontal, compact ? 11 : 2).padding(.bottom, progress != nil && strong ? 5 : 0)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .overlay(alignment: .topLeading) {
                // Read from a chair: it is the key that puts it in the Preview.
                if let key { Text(key).font(.system(size: compact ? 11 : 17, weight: .semibold, design: .rounded)).foregroundStyle(.secondary).padding(.top, compact ? 4 : 7) }
            }
            .overlay(alignment: .topTrailing) {
                HStack(spacing: 4) {
                    if tile.role == .fault || tile.role == .warning { StateMark(role: tile.role, size: 9) }
                    // v0.4.46 row 34: words come in with it.
                    if !tile.graphics.isEmpty { Image(systemName: "textformat").font(.system(size: 8, weight: .bold)).foregroundStyle(.secondary) }
                }
                .padding(.top, compact ? 6 : 9)
            }
            .opacity(tile.skipped ? 0.4 : tile.role == .done ? 0.55 : 1)
            .contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: tile.role, lit: strong, acts: true, line: strong ? progress.map { .along(.gold, $0, of: 1) } ?? .dark : .dark,
                                      cut: compact ? .key : .tile, inset: compact ? 7 : 11))
        .help(help)
    }

    private var help: String {
        var out = ["\(tile.name) (\(tile.id)): \(tile.word.lowercased())"]
        if let reason = tile.reason { out[0] += ". " + reason.trimmingCharacters(in: ["."]) }
        if let comesIn = tile.comesIn { out.append("Comes on air with its own \(comesIn.lowercased())") }
        if !tile.graphics.isEmpty { out.append("With " + tile.graphics.joined(separator: ", and ")) }
        if let key { out.append("Key \(key)") }
        return out.joined(separator: ". ")
    }
}

// MARK: - The timing lane

/// The timing lane at the head of the centre column, over the View: the
/// show's state, its times, and at its foot the whole rundown as one meter
/// (`RundownLine`): what has aired, how far the scene on air has run,
/// what waits in the Preview, and what is still to come.
struct TimingStrip: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let state = OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState)
        let status = ShowStatus.of(state)
        TimelineView(.beat(0.25)) { context in
            let running = (model.telemetry.masterClockState ?? model.status.masterClockState) == "RUNNING"
            let frame = BoardTime.liveFrame(frame: model.telemetry.masterClockFrame, receivedAt: model.telemetryAt,
                                            now: context.date, rate: boardRate, running: running)
            let length = model.show?.rundown?.lengthFrames
            let lane = TimingLane.of(
                items: model.show?.rundown?.items ?? [],
                viewItem: model.monitors.view,
                viewStartFrame: model.status.viewItemStartFrame, masterFrame: frame,
                lengthFrames: length, running: state == "RUNNING", rate: boardRate)
            HStack(spacing: 18) {
                HStack(spacing: 8) {
                    StateMark(role: status.role, size: 8)
                    Text(status.word).font(.system(size: 12, weight: .semibold)).tracking(0.48)
                        .foregroundStyle(Lamp.of(status.role).map(Color.core) ?? Color.faint)
                }
                .fixedSize()
                Spacer(minLength: 0)
                TimingLaneView(model: model, lane: lane)
            }
            .padding(.horizontal, 12).padding(.bottom, 8)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            // Its meter is the rundown: a segment for each scene.
            .background(GlassTile(line: RundownLine.line(
                items: model.show?.rundown?.items ?? [],
                viewItem: model.monitors.view,
                previewItem: model.next,
                startFrame: model.status.viewItemStartFrame, masterFrame: frame, running: state == "RUNNING")))
        }
    }
}

/// The timing lane's cells (v0.4.46 row 21), a word beside a time each. The
/// end cell is a menu: the show's length, set as the show runs. On a narrow
/// board the lane keeps what it can: its time on air and its end first.
struct TimingLaneView: View {
    @ObservedObject var model: ShellModel
    let lane: TimingLane

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 18) {
                cell(lane.onAir)
                cell(lane.toGo)
                    .help(lane.untimed > 0
                          ? "Still to come: \(lane.untimed) scene\(lane.untimed == 1 ? " has" : "s have") no planned length, so this counts only the rest"
                          : "Still to come: what the scene on air has left of its plan, and every scene after it")
                if let runs = lane.runs {
                    cell(runs).help("If everything to come keeps to its plan, the show ends this far from its length")
                }
                endCell
            }
            HStack(spacing: 16) { cell(lane.onAir); endCell }
            cell(lane.onAir)
        }
    }

    private func cell(_ c: TimingLane.Cell) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            // Going out live is said by the word; its time is read as the others are.
            Plate(c.label, size: 8.5, lamp: c.role == .live ? .red : nil)
            Text(c.value).font(.system(size: 13.5, weight: .medium, design: .monospaced)).monospacedDigit()
                .foregroundStyle(c.role == .live ? Color.etched : Color.ink(c.role))
        }
        .lineLimit(1).fixedSize()
    }

    private var endCell: some View {
        ShowLengthField(model: model) { cell(lane.end ?? TimingLane.Cell(label: "LENGTH", value: "SET", role: .neutral)) }
    }
}

/// The show's length: a field like the others that open (v0.4.46 row 79). On
/// the timing lane, which counts back to it, and beside START SHOW. A press
/// has the lengths beside it (a popover, never a dialog).
struct ShowLengthField<Label: View>: View {
    @ObservedObject var model: ShellModel
    @ViewBuilder let label: Label
    @State private var choosing = false

    var body: some View {
        Button { choosing = true } label: {
            HStack(spacing: 6) {
                label
                Image(systemName: "chevron.down").font(.system(size: 8, weight: .bold)).foregroundStyle(Color.faint)
            }
            .padding(.horizontal, 7).frame(height: 21).background(Slot()).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!model.may(.showLength(frames: nil)))
        .help("How long the show is: the clocks count back to its end. Press to change it")
        .popover(isPresented: $choosing, arrowEdge: .bottom) { lengths }
    }

    private var lengths: some View {
        let minute = 60 * boardRate
        let length = model.show?.rundown?.lengthFrames
        return VStack(alignment: .leading, spacing: 4) {
            Plate("SHOW LENGTH")
            LazyVGrid(columns: Array(repeating: GridItem(.fixed(66), spacing: 0), count: 3), spacing: 0) {
                ForEach(TimingLane.lengthChoices, id: \.self) { m in
                    lengthButton("\(m) min", frames: m * minute, lit: length == m * minute)
                }
            }
            if let length {
                HStack(spacing: 0) {
                    lengthButton("+1 min", frames: length + minute, lit: false)
                    if length > minute { lengthButton("−1 min", frames: length - minute, lit: false) }
                }
            }
            lengthButton("The show's own", frames: nil, lit: false)
        }
        .padding(10)
    }

    private func lengthButton(_ title: String, frames: Int?, lit: Bool) -> some View {
        Button {
            model.run(.showLength(frames: frames))
            choosing = false
        } label: {
            Text(title).font(.system(size: 12, weight: .semibold)).frame(maxWidth: .infinity, minHeight: 30).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: lit))
    }
}

// MARK: - The panels' frame

/// A panel with its name, lit where the thing in it wants a look, and its
/// meter at its foot.
struct ZonePanel<Content: View, Trailing: View>: View {
    let title: String
    /// What it says where there is no room for that.
    var short: String?
    var line: LampLine = .dark
    var spacing = 8.0
    /// A key stands under it on the same glass, which is then its owner's.
    var keyed = false
    @ViewBuilder var trailing: Trailing
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: spacing) {
            HStack(spacing: 6) { heading; Spacer(minLength: 4); trailing }
            content
        }
        .padding(.horizontal, 14).padding(.top, 11).padding(.bottom, keyed ? 3 : 13)
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .background { if !keyed { GlassTile(line: line) } }
    }

    @ViewBuilder private var heading: some View {
        if let short {
            ViewThatFits(in: .horizontal) { Plate(title, size: 9.5); Plate(short, size: 9.5) }
        } else {
            Plate(title, size: 9.5)
        }
    }
}

extension ZonePanel where Trailing == EmptyView {
    init(title: String, line: LampLine = .dark, spacing: Double = 8, keyed: Bool = false, @ViewBuilder content: () -> Content) {
        self.init(title: title, line: line, spacing: spacing, keyed: keyed, trailing: { EmptyView() }, content: content)
    }
}

/// One output on its glass: how it is, and under it its key.
struct OutPiece<Content: View>: View {
    var light: GlassLight = .dark
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 0) { content }.padding(.bottom, 6).background(GlassTile(light: light))
    }
}

/// A small control button for rows (MUTE, STOP, CONNECT).
struct RowButton: View {
    @ObservedObject var model: ShellModel
    let title: String
    /// Its mark, in place of its word, where every browser and player
    /// already draws one.
    var symbol: String? = nil
    let command: ShellCommand
    var role: BoardRole = .neutral
    var lit = false
    var enabled = true
    /// A press is seen by the viewers at once.
    var airs = false
    /// What it does, in the operator's words; else the command and who may
    /// send it.
    var tip: String? = nil

    var body: some View {
        Button { model.run(command) } label: {
            if let symbol {
                Image(systemName: symbol).font(.system(size: 11)).frame(width: 16, height: 27).contentShape(Rectangle())
            } else {
                KeyWord(title)
            }
        }
        .accessibilityLabel(title)
        .buttonStyle(BoardButtonStyle(role: role, lit: lit, airs: airs))
        .disabled(!enabled || !model.may(command))
        .help(tip ?? model.why(command))
    }
}

/// A small key's word.
struct KeyWord: View {
    let word: String
    /// What holding it does, under its word (v0.4.46 row 79).
    let held: String?

    init(_ word: String, held: String? = nil) { (self.word, self.held) = (word, held) }

    var body: some View {
        VStack(spacing: 0) {
            Text(word).font(.system(size: held == nil ? 11 : 10.5, weight: .semibold)).tracking(0.18)
            if let held { Text(held).font(.system(size: 8, weight: .medium)).opacity(0.75).padding(.top, -1.5) }
        }
        .lineLimit(1).fixedSize()
        .padding(.horizontal, 2).frame(minWidth: 42, minHeight: held == nil ? 27 : 30).contentShape(Rectangle())
    }
}

// MARK: - Keys

/// Hears the board's keys (`BoardKey`) while its window is in front, and
/// leaves every other key where it was going: a key typed into a field (a
/// name being changed), a key with Command, Control or Option (the menus'),
/// a key held down does not repeat. **M** is held as well as tapped, and is let
/// go when it comes up or when the board's window is no longer in front.
struct KeyCatcher: NSViewRepresentable {
    let handle: (BoardKey) -> Void
    /// M came up.
    let letGo: () -> Void
    /// Whether a field has the keyboard.
    let typing: (Bool) -> Void
    /// Letters that were typed, not pressed, did nothing (`TypingGuard`).
    let typed: () -> Void

    func makeNSView(context: Context) -> CatcherView {
        let v = CatcherView()
        updateNSView(v, context: context)
        return v
    }

    func updateNSView(_ v: CatcherView, context: Context) {
        v.handle = handle
        v.letGo = letGo
        v.typing = typing
        v.typed = typed
    }

    final class CatcherView: NSView {
        var handle: ((BoardKey) -> Void)?
        var letGo: (() -> Void)?
        var typing: ((Bool) -> Void)?
        var typed: (() -> Void)?
        private var typist = TypingGuard()
        private var field: AnyCancellable?
        private var monitor: Any?
        private var away: (any NSObjectProtocol)?
        private var isHeld = false

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            forget()
            guard let window else { return }
            // AppKit's header: "firstResponder is Key Value Observing (KVO) compliant."
            field = window.publisher(for: \.firstResponder).map { $0 is NSText }.removeDuplicates().receive(on: RunLoop.main)
                .sink { [weak self] now in MainActor.assumeIsolated { self?.typing?(now) } }
            away = NotificationCenter.default.addObserver(forName: NSWindow.didResignKeyNotification, object: window, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.release() }
            }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp]) { [weak self] event in
                let menu = !event.modifierFlags.intersection([.command, .control, .option]).isEmpty
                let (up, again) = (event.type == .keyUp, event.type == .keyDown && event.isARepeat)
                let (from, at) = (event.window, event.timestamp)
                if !up, !menu, let characters = event.charactersIgnoringModifiers {
                    MainActor.assumeIsolated { self?.wrote(characters, in: from, at: at) }
                }
                guard let key = BoardKey.of(characters: event.charactersIgnoringModifiers, isRepeat: false, menuModifier: menu && !up) else { return event }
                let heard = MainActor.assumeIsolated { () -> Bool in
                    guard let self else { return false }
                    if up {
                        guard key == .mute, self.isHeld else { return false }
                        self.release()
                        return true
                    }
                    guard let from, self.hears(from) else { return false }
                    // Held down: heard, or the Mac would beep at each repeat.
                    if again { return true }
                    guard self.typist.isPress(key, at: at) else {
                        self.typed?()
                        return true
                    }
                    if key == .mute { self.isHeld = true }
                    self.handle?(key)
                    return true
                }
                return heard ? nil : event
            }
        }

        /// The board's own window, and the soundboard's in front of it
        /// (v0.4.46 row 74): a key is the same key in both. Not what hangs on
        /// them or asks something, and not where something is being typed.
        private func hears(_ from: NSWindow) -> Bool {
            guard !(from.firstResponder is NSText) else { return false }
            return from === window || !(from is NSPanel) && from.parent == nil
        }

        /// Return, Tab and Escape end what is typed in a field.
        private func wrote(_ characters: String, in from: NSWindow?, at: TimeInterval) {
            guard let from, from.firstResponder is NSText else { return }
            typist.field(ends: ["\r", "\u{3}", "\t", "\u{1b}"].contains(characters), at: at)
        }

        private func release() {
            guard isHeld else { return }
            isHeld = false
            letGo?()
        }

        private func forget() {
            release()
            if let monitor { NSEvent.removeMonitor(monitor) }
            if let away { NotificationCenter.default.removeObserver(away) }
            (monitor, away, field) = (nil, nil, nil)
        }

        override func removeFromSuperview() {
            forget()
            super.removeFromSuperview()
        }
    }
}

/// A guest renamed anywhere on the board (v0.4.46 row 90) is renamed for the
/// viewers too.
private struct NamesTold: ViewModifier {
    let model: ShellModel
    @AppStorage(InputNames.storageKey) private var namesJSON = "{}"

    func body(content: Content) -> some View {
        content.onChange(of: namesJSON) { was, now in
            for told in InputNames.told(was: InputNames.decode(was), now: InputNames.decode(now), guests: model.status.guests ?? []) { model.run(told) }
        }
    }
}
