import Foundation
import NBEClient
import NBEProtocol
import SwiftUI

/// The shell's whole view of the show: the status snapshot and the latest
/// telemetry tick, as the control plane sent them. It decides nothing; a
/// button calls `run`, and what changes arrives as a `stateChange`.
@MainActor
public final class ShellModel: ObservableObject {
    public enum Connection: Equatable {
        case disconnected
        case connecting
        case connected(role: Role)
        /// The session ended under a connected shell (the control plane died
        /// or the socket dropped): the values shown are from before `since`,
        /// and no command can be sent.
        case lost(since: Date)
        case failed(String)
        case fixture
    }

    @Published public var connection: Connection = .disconnected
    @Published public var status = StatusSnapshot() {
        didSet {
            if (status.viewItem, status.previewItem) != (oldValue.viewItem, oldValue.previewItem) { monitors = (status.viewItem, status.previewItem) }
            if !lane.presses.isEmpty { lane.heard(status.stateVersion) }
            // v0.4.46 row 13: a show's kept graphics come with its package.
            let path = status.package?.path
            if path != oldValue.package?.path {
                graphicPages = GraphicPages.load(packagePath: path, from: pageDefaults)
                slots = SlotStore.load(packagePath: path, from: pageDefaults)
                graphicKey = .init()
                fromChat = ChatUse.load(packagePath: path, from: pageDefaults)
                moderated()
            }
        }
    }
    @Published public var telemetry = Telemetry() {
        didSet {
            if (telemetry.viewItem, telemetry.previewItem) != (oldValue.viewItem, oldValue.previewItem) {
                monitors = (telemetry.viewItem, telemetry.previewItem)
            }
        }
    }
    /// The scenes on the View and in the Preview, by the newest word of them
    /// (v0.4.46 row 74). A tick brings them ten times a second and a
    /// `stateChange` at once: until then the last tick won, and a scene was
    /// shown where it had been for a moment after each press.
    public private(set) var monitors: (view: String?, preview: String?) = (nil, nil)
    /// The presses for them that are not done yet.
    @Published public private(set) var lane = PressLane()
    /// The two when every press is done: what the next press is about.
    public var ahead: (view: String?, preview: String?) { lane.ahead(view: monitors.view, preview: monitors.preview) }
    /// The scene that is next: in the Preview, or on its way on the air.
    public var next: String? {
        let meant = lane.meant
        return meant == nil || meant == monitors.view ? ahead.preview : meant
    }
    /// When the show clock's frame in `telemetry` arrived (the board's clock
    /// runs on from it until the next). It moves with `telemetry`, so it does
    /// not redraw the board by itself.
    public private(set) var telemetryAt: Date?
    /// The engine's last two minutes, for the top bar (`FrameLog`). It moves
    /// with `telemetry`, so it does not redraw the board by itself.
    public private(set) var frames = FrameLog()
    /// The sound as it moves, for the lines it lights and nothing else.
    public let sound = LiveLevels()
    /// What the viewers write (v0.4.46 row 48), apart for the same reason.
    public let chat = ChatLog()
    @Published public private(set) var chatGlance = ChatGlance()
    /// Somebody talks into a muted microphone.
    @Published public private(set) var mutedTalk = MutedTalk()
    private var readingChat = false
    private var fromChat: [ChatUse] = []
    private var takingDown = false
    /// From `show.getState` (finding 1's proposal); nil until it answers.
    @Published public var show: ShowStateView? { didSet { takeDown() } }
    @Published public var showNote: String?
    /// The last refusal or failure, as the server or the catalog worded it.
    @Published public var lastProblem: String?
    /// The last press that was refused, to be said where it was made.
    public struct Refused: Equatable, Sendable {
        public let command: String
        public let words: String
        /// Another one with the same words is news.
        let number: Int
    }
    @Published public private(set) var refused: Refused?
    /// When the newest frame from the control plane was received (build
    /// step 2): past `ContactAge.limit` the NO CONTACT curtain is up, values
    /// are greyed, and no command can be sent. Frames come ten times a second:
    /// as with `now`, only a change in what the board says redraws it.
    public var contact = ContactAge() {
        willSet { if said(newValue, at: now) != said(contact, at: now) { objectWillChange.send() } }
    }
    /// The shell's own clock, advanced four times a second so the age counts.
    /// It redraws the board only when what the board says of that age
    /// changes: a still board is not drawn four times a second.
    public var now = Date() {
        willSet { if said(contact, at: newValue) != said(contact, at: now) { objectWillChange.send() } }
    }

    /// What the curtain says at `t`: nothing, or the whole seconds without contact.
    private func said(_ contact: ContactAge, at t: Date) -> Int? {
        contact.isStale(now: t) ? contact.age(now: t).map { Int($0.rounded(.down)) } : nil
    }
    /// The next reconnect attempt while lost (build step 3), for the curtain.
    @Published public var retryAttempt: Int?
    @Published public var log: [String] = []
    /// The deck's armed stops in a fixture run (`FixtureState.armed`).
    @Published public var fixtureArmed: [ArmedKey] = []
    /// What the sample show was asked to do, oldest first: nothing hears it.
    public private(set) var fixtureSent: [ShellCommand] = []
    /// Commands sent, and not yet answered or not yet seen on the board: the
    /// same again meanwhile is the same press. Any other is sent, whatever is
    /// on its way (v0.4.46 row 74): until then every press of the same kind
    /// was thrown away.
    @Published public private(set) var inFlight: [ShellCommand] = []

    public let catalog: CommandCatalog?
    private var session: ReconnectingSession?
    /// Which `connect` call the live consumer belongs to. A replaced
    /// session's consumer may still drain buffered events until its
    /// stream finishes; the generation check drops them instead of
    /// folding a predecessor's frames over the new session's state.
    private var connectGeneration = 0
    public internal(set) var role: Role = .operator

    /// The catalog is injected so a missing/corrupt bundled catalog can be
    /// told apart from a loaded one: `connect` then fails closed instead
    /// of sending unchecked (hardening N7).
    public init(catalog: CommandCatalog? = try? CommandCatalog.bundled()) {
        self.catalog = catalog
        Task { [weak self] in
            while let self {
                self.now = Date()
                self.sound.expire(now: self.now)
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
    }

    /// The NO CONTACT rule (build step 2): a session that has received
    /// nothing for `ContactAge.limit`.
    public var noContact: Bool { contact.isStale(now: now) }

    /// Seconds since the last frame, for the curtain's count.
    public var contactAgeSeconds: Int { Int((contact.age(now: now) ?? 0).rounded(.down)) }

    /// Whether this session's role may issue `command` (the §16.0 matrix, as
    /// exported). A button the role may not press is shown disabled, with why.
    public func may(_ command: ShellCommand) -> Bool {
        if isSent(command) { return false }
        if case .fixture = connection { return !noContact }
        guard case .connected = connection, !noContact else { return false }
        return catalog?[command.name]?.allows(role) ?? false
    }

    private func isSent(_ command: ShellCommand) -> Bool { !command.counts && inFlight.contains(command) }

    /// Another show package, in place of the one loaded (v0.4.46 row 27). The
    /// control plane takes a second load only as a reload.
    public func openShow(path: String) -> ShellCommand {
        .showLoad(packagePath: path, reload: status.package != nil)
    }

    /// Never while a show runs: the control plane refuses it then.
    public var mayOpenShow: Bool {
        ShowStep.of(OperatorView.pick(telemetry: telemetry.showState, status: status.showState)) != .stop && may(openShow(path: ""))
    }

    public func why(_ command: ShellCommand) -> String {
        if isSent(command) { return "\(command.name): pending (sent, no response yet)" }
        guard let desc = catalog?[command.name] else { return "\(command.name): not in the catalog" }
        return "\(command.name) — \(desc.roles.joined(separator: ", ")) (this session: \(role.rawValue))"
    }

    /// Connect, and keep reconnecting (build step 3): 0.25 s doubling to 2 s
    /// between attempts; on each return `system.status`, the telemetry
    /// subscription again (the session does both), then `show.getState`.
    /// The shell's endpoint URL from `NBE_SHELL_URL`'s text (the default
    /// local endpoint when unset), or nil when the text is not a URL at
    /// all — handled as `.failed`, never force-unwrapped (hardening N7).
    public static func connectionURL(_ text: String?) -> URL? {
        guard let url = URL(string: text ?? "ws://127.0.0.1:\(defaultPort)\(wsPath)"),
              ["ws", "wss"].contains(url.scheme?.lowercased() ?? ""),
              let host = url.host, !host.isEmpty else { return nil }
        return url
    }

    public func connect(url: URL, token: String, role: Role) {
        self.role = role
        connection = .connecting
        if (try? ControlPlaneClient.checkTransport(url)) == nil {
            connection = .failed("a token over ws:// to a remote host is refused (SPEC §5.3: use wss://)")
            return
        }
        guard catalog != nil else {
            connection = .failed("no command catalog loaded (bundled commands.v0.4.json missing or corrupt): refusing to connect unchecked")
            return
        }
        let session = ReconnectingSession(config: .init(url: url, token: token, role: role), catalog: catalog)
        // Stop the session this connect replaces (hardening N7): left
        // running, it keeps folding its frames into the model beside its
        // replacement, and its socket and consumer task leak for the
        // app's life. `stop()` finishes its event stream, ending the
        // consumer task below. Fired-and-forgotten: the new session
        // connects meanwhile, and the old socket closes within the stop.
        let prior = self.session
        self.session = session
        connectGeneration += 1
        let generation = connectGeneration
        if let prior { Task { await prior.stop() } }
        Task {
            await session.start()
            for await event in session.events {
                guard generation == self.connectGeneration else { break }
                switch event {
                case .connected(let hello):
                    contact.received(at: Date())
                    if let data = hello.data, let snap = try? data.decode(StatusSnapshot.self) { status = snap }
                    connection = .connected(role: role)
                    retryAttempt = nil
                    note("connected")
                    await refreshShow()
                case .frame(let frame):
                    fold(frame)
                case .lost(let at):
                    if case .lost = connection {} else {
                        connection = .lost(since: at)
                        note("lost contact")
                    }
                case .retrying(let attempt, _):
                    retryAttempt = attempt
                }
            }
        }
    }

    /// The `R` key: try again now instead of waiting out the backoff.
    public func retryNow() {
        guard let session else { return }
        Task { await session.retryNow() }
    }

    /// The fixture as last heard `staleSeconds` ago (the snapshot's
    /// `--stale N`, a look at the NO CONTACT curtain); nil leaves the fixture
    /// untracked, so an open `--fixture` window never goes stale.
    public func loadFixture(staleSeconds: Double? = nil, alerts: Bool = false) {
        if let staleSeconds { contact.received(at: Date().addingTimeInterval(-staleSeconds)) }
        connection = .fixture
        status = Fixture.status
        telemetry = alerts ? Fixture.telemetryWithAlerts : Fixture.telemetry
        // The take clocks, relative to now: REC 1:23 in, STREAM 4:05.
        let nowMs = Date().timeIntervalSince1970 * 1000
        telemetry.recordLiveSince = nowMs - 83_000
        telemetry.streamLiveSince = nowMs - 245_000
        show = Fixture.show
    }

    /// One of the fixture's states, for review (`--snapshot-all`, `--state`).
    public func loadFixture(state: FixtureState) {
        switch state {
        case .running: loadFixture()
        case .alerts: loadFixture(alerts: true)
        case .noContact: loadFixture(staleSeconds: 5)
        case .fallback:
            loadFixture()
            telemetry.fallbackActive = true
            telemetry.fallbackBy = ["held"]
            status.fallbackActive = true
        case .guestAway:
            loadFixture()
            // The guest in the Preview has not joined.
            telemetry.notThere = [NotThere(itemId: "B3", sources: ["guest:g1"])]
        case .lost:
            loadFixture()
            connection = .lost(since: Date().addingTimeInterval(-3))
        case .connecting:
            loadFixture()
            connection = .connecting
        case .failed:
            loadFixture()
            connection = .failed("sample failure: a token over ws:// to a remote host is refused")
        case .audioLost:
            loadFixture()
            telemetry.audioDevice = Fixture.lostDevice
        case .armed:
            loadFixture()
            fixtureArmed = [ArmedKey(key: "0/1/rec-stop", command: "record.stop", armedAtMs: 0, remainingMs: 2400)]
        case .stopped:
            loadFixture()
            status.showState = "LOADED"
            telemetry.showState = "LOADED"
            status.streamState = "idle"; telemetry.streamState = "idle"
            status.recordState = "idle"; telemetry.recordState = "idle"
            telemetry.streamLiveSince = nil; telemetry.recordLiveSince = nil
            telemetry.streamPlaces = []
            telemetry.soundboardVoices = []
        case .talking:
            loadFixture()
            status.talkback = StatusSnapshot.Talkback(guestId: "g1")
        case .kept:
            loadFixture()
            let ana = GraphicPage(templateId: "tpl_name", values: ["name": "Ana Ruiz", "role": "Reporter, Lisbon"])
            graphicPages = [ana, GraphicPage(templateId: "tpl_name", values: ["name": "Ben Ode", "role": "Economist"]),
                            GraphicPage(templateId: "tpl_name", values: ["name": "Cy Laurent", "role": "Live from the harbour"])]
            slots = [.graphic(ana), .graphic(graphicPages[1]), .media("field_report"), nil, .sound("bed_news"), .sound("hit_soft"), .routine("1"), .overlay("bug")]
            // One over every scene, one that comes in with the guest.
            show = Fixture.graphics
        case .chatting:
            loadFixture()
            heard(Fixture.chat)
        case .delayed:
            loadFixture()
            status.streamDelaySeconds = 7
        case .finishing:
            loadFixture()
            status.streamState = "idle"; telemetry.streamState = "idle"
            telemetry.streamLiveSince = nil
            telemetry.streamDrainLeftMs = 4200
            telemetry.streamPlaces = []
        case .refusedKey:
            loadFixture()
            telemetry.streamPlaces = [StreamPlaceLine(id: "youtube", state: "live"), StreamPlaceLine(id: "twitch", state: "reconnecting", trouble: "refused")]
        case .noShow:
            loadFixture()
            show = nil
            status = StatusSnapshot()
            status.showState = "UNLOADED"
            telemetry = Telemetry()
            telemetry.showState = "UNLOADED"
            telemetry.engineConnected = true
        case .reordered:
            loadFixture()
            show = Fixture.reordered
            status.previewItem = "C1"; telemetry.previewItem = "C1"
        case .panel:
            loadFixture()
            show?.guestIds = ["g1", "g2", "g3"]
        case .missing:
            loadFixture(state: .stopped)
            show = Fixture.missing
        case .sceneLevel:
            loadFixture()
            if let item = status.viewItem { status.libraryLevels = [item: -12] }
        }
    }

    /// A Command-Q on the air armed the quit until then (`QuitGuard`).
    @Published public var quitArmedUntil: Date?

    /// The graphics kept for this show (v0.4.46 row 13), in the order kept;
    /// saved per show package on this Mac.
    @Published public var graphicPages: [GraphicPage] = []
    /// Where they are saved (a test's own suite).
    public var pageDefaults: UserDefaults = .standard

    public func keepPage(_ page: GraphicPage) {
        graphicPages = GraphicPages.adding(page, to: graphicPages)
        GraphicPages.save(graphicPages, packagePath: status.package?.path, to: pageDefaults)
    }

    /// What the eight slots have in them (v0.4.46 row 77), kept the same way,
    /// and what G did last.
    @Published public private(set) var slots = SlotStore.load(packagePath: nil)
    @Published public private(set) var graphicKey = SceneGraphic.Memory()

    /// Nil empties it. A message that a moderator took away while it was in
    /// the hand goes into none.
    public func putInSlot(_ kept: Kept?, _ slot: Int) {
        guard slots.indices.contains(slot) else { return }
        slots[slot] = kept.flatMap { $0.isGraphic(in: takenAway) ? nil : $0 }
        SlotStore.save(slots, packagePath: status.package?.path, to: pageDefaults)
    }

    /// Asked for by the menu (v0.4.46 row 82): counted, for the board to see.
    @Published public private(set) var finds = 0
    public func findInShow() { finds += 1 }

    /// G or C was pressed: what G knows from now on.
    public func remember(_ memory: SceneGraphic.Memory) { graphicKey = memory.without(takenAway) }

    /// The graphics whose message a moderator took away, by their id.
    private var takenAway: Set<String> { Set(fromChat.filter(\.gone).map(\.page.id)) }

    public func removePage(_ id: String) {
        graphicPages = GraphicPages.removing(id, from: graphicPages)
        GraphicPages.save(graphicPages, packagePath: status.package?.path, to: pageDefaults)
    }

    /// The log's line for what is sent. Never a stream key, nor an address
    /// that may have one in it (v0.4.46 row 42).
    nonisolated static func sent(_ command: ShellCommand) -> String {
        // Of whichever command: an address may carry a key as well.
        let shown = command.payload.filter { !["key", "url"].contains($0.key) }
        return "→ \(command.name) \(shown.isEmpty ? "" : String(describing: shown))"
    }

    public func run(_ command: ShellCommand) {
        if case .fixture = connection {
            note(Self.sent(command))
            fixtureSent.append(command)
            switch command {
            case .sceneSet(let scene, let name, let elements): show?.set(scene: scene, name: name, elements: elements)
            case .graphicHide(let templateId): show?.graphics?.removeAll { $0.templateId == templateId }
            case .rundownGraphic(let item, let templateId, .none, _): show?.takeOff(templateId, from: item)
            default: break
            }
            return
        }
        // Before anything of an older press: what was wanted then is not
        // wanted over the slate.
        if case .viewFallback(on: true, _) = command { lane.drop() }
        if PressLane.takes(command) { return press([command]) }
        guard let task = sending(command) else { return }
        Task { _ = await task.value }
    }

    /// `command` on its way, now, so that two presses leave in their order;
    /// nil when it is not sent.
    private func sending(_ command: ShellCommand) -> Task<CommandResponse?, Never>? {
        guard let session else {
            // What the board would have asked for, for the hand's tests.
            if case .fixture = connection { fixtureSent.append(command) }
            return nil
        }
        guard !isSent(command) else {
            note("\(command.name) already pending: not sent again")
            return nil
        }
        note(Self.sent(command))
        inFlight.append(command)
        return Task {
            defer { if let i = inFlight.firstIndex(of: command) { inFlight.remove(at: i) } }
            let r = await answer(command, session)
            // What the panels draw from show.getState (the rundown's
            // states, the graphics on air) follows every accepted command.
            if r?.ok == true, command != .getState { await refreshShow() }
            return r
        }
    }

    private func answer(_ command: ShellCommand, _ session: ReconnectingSession) async -> CommandResponse? {
        let (r, why) = await ask(command, session)
        if let why { refuse(command.name, why) }
        return r
    }

    /// The answer, and why not where it is a refusal or did not come.
    private func ask(_ command: ShellCommand, _ session: ReconnectingSession) async -> (CommandResponse?, why: String?) {
        do {
            let r = try await session.send(command)
            note("← \(command.name) \(r.status) sv \(r.stateVersion)")
            return (r, r.error.map { "\($0.code) \(Refusal.words($0.message, show: show))" })
        } catch {
            return (nil, "\(error)")
        }
    }

    private func refuse(_ command: String, _ why: String) {
        let problem = "\(command): \(why)"
        lastProblem = problem
        refused = Refused(command: command, words: why.hasPrefix("E_") ? Notices.words(problem) : why, number: (refused?.number ?? 0) + 1)
    }

    /// One press for the scenes, the View and the Preview: all of `commands`,
    /// each once the one before is accepted, after the presses before it
    /// (`PressLane`). Nothing is lost while the show answers the last one.
    public func press(_ commands: [ShellCommand]) {
        guard commands.allSatisfy(PressLane.takes) else {
            if commands.count == 1 { run(commands[0]) } else { Task { await runSequence(commands) } }
            return
        }
        if case .fixture = connection {
            for c in commands { note(Self.sent(c)) }
            fixtureSent += commands
            return
        }
        guard session != nil else { return }
        let items = show?.rundown?.items ?? [], away = Set((telemetry.notThere ?? []).map(\.itemId))
        guard lane.press(commands, view: monitors.view, preview: monitors.preview, now: Date(), length: length(of: commands),
                         follows: { RunningOrder.follows($0, left: $1, in: items, away: away) }) else { return note("the same press again: not sent") }
        nextPress()
    }

    /// How long the scene that `commands` bring in is coming.
    private func length(of commands: [ShellCommand]) -> TimeInterval {
        let frames = commands.map { c -> Int in
            switch c {
            case .take(_, let frames, _): frames ?? 0
            case .takePreset(let id, _): show?.transitions?.first { $0.id == id }?.durationFrames ?? 0
            default: 0
            }
        }.max() ?? 0
        return Double(frames) / 30
    }

    private func nextPress() {
        guard let session else { return }
        let (press, late) = lane.next(now: Date())
        if late { refuse("preview.set", "The show did not answer in time: press again") }
        guard let press else { return }
        Task {
            var last: CommandResponse?
            // A scene that has run is made ready again first. By now it may be
            // ready already: then there is nothing to reset, and the press
            // goes on; what follows says itself whether it can be done.
            var reset: String?
            for c in press.commands {
                note(Self.sent(c))
                let (r, why) = await ask(c, session)
                last = r
                if r?.ok == true { continue }
                if case .itemReset = c, r != nil, press.commands.count > 1 {
                    reset = why
                    continue
                }
                refuse(c.name, reset ?? why ?? "")
                break
            }
            lane.answered(press.id, ok: last?.ok == true, version: last?.stateVersion)
            lane.heard(status.stateVersion)
            nextPress()
            await refreshShow()
        }
    }

    private let hand = HandSender()

    /// A control under the hand moved: `HandSender` paces it, and there is no
    /// show refresh after each move (the state change that follows carries
    /// the value back). `key` is the control's own.
    private func hold(_ key: String, _ command: ShellCommand) {
        note("→ \(command.name) \(String(describing: command.payload))")
        if case .fixture = connection {
            fixtureSent.append(command)
            return
        }
        guard session != nil else { return }
        hand.move(key, command) { [weak self] in await self?.sendHeld($0) }
    }

    private func sendHeld(_ command: ShellCommand) async {
        guard let session else { return }
        do {
            let r = try await session.send(command)
            if let e = r.error { refuse(command.name, "\(e.code) \(Refusal.words(e.message, show: show))") }
        } catch {
            refuse(command.name, "\(error)")
        }
    }

    /// A fader's level (sheet 2 A1). `bus` is the fader's key: `mic`,
    /// `guest:g1` for a guest's own level, or `browser:web` for a page's.
    public func setLevel(bus: String, gainDb: Double) {
        hold("level/\(bus)", .level(bus, gainDb: gainDb))
    }

    /// The library's level in `itemId` (v0.4.46 row 17; nil: back to every
    /// scene's).
    public func setSceneLevel(itemId: String, gainDb: Double?) {
        hold("scene/\(itemId)", .audioSceneLevel(itemId: itemId, gainDb: gainDb))
    }

    /// An element under the hand (v0.4.46 row 23), by itself and its scope.
    public func setElement(_ command: ShellCommand) {
        guard case .elementSet(let id, let scope, _, _, _, _, _, _, _, _, _, _, _, _) = command else { return run(command) }
        // Words let go of by a press on another key are sent with that press:
        // the one must not take the other's place.
        hold("element/\(scope ?? "")/\(id)/\(command.changes)", command)
    }

    /// The ticker's speed under the hand (v0.4.46 row 71); nil: as the show has it.
    public func setTickerSpeed(_ speed: Int?) { hold("ticker/speed", .tickerSet(.speed(speed))) }

    private var held: [String: TalkQueue] = [:]
    private var mutes: [String: MuteHold] = [:]

    /// A TALK key's press or release (v0.4.46 row 11), by `TalkQueue`: one
    /// send at a time, the latest waiting, none dropped.
    public func setTalk(_ command: ShellCommand) { setHeld(command, by: "talk") }

    /// The MUTE key `id` goes down or comes up (v0.4.46 row 52; `MuteHold`):
    /// what a press of it sends is `commands`.
    public func muteKey(_ id: String, _ commands: [ShellCommand] = [], down: Bool, now: Date = Date()) {
        var hold = mutes[id] ?? MuteHold()
        let send = down ? hold.down(commands, now: now) : hold.up(now: now)
        mutes[id] = hold
        for c in send { setHeld(c, by: MuteHold.whose(c)) }
    }

    private func setHeld(_ command: ShellCommand, by key: String) {
        note("→ \(command.name) \(String(describing: command.payload))")
        if case .fixture = connection {
            fixtureSent.append(command)
            return
        }
        guard session != nil else { return }
        if let now = held[key, default: TalkQueue()].want(command) { sendHeld(now, by: key) }
    }

    private func sendHeld(_ command: ShellCommand, by key: String, tries: Int = 10) {
        guard let session else {
            held[key] = nil
            return
        }
        Task {
            var again = false
            do {
                let r = try await session.send(command)
                if let e = r.error {
                    refuse(command.name, "\(e.code) \(Refusal.words(e.message, show: show))")
                    again = MuteHold.again(command, refusal: e.code)
                }
            } catch {
                refuse(command.name, "\(error)")
                again = MuteHold.again(command, refusal: nil)
            }
            if let next = held[key]?.answered() { return sendHeld(next, by: key) }
            guard again, tries > 1 else { return }
            try? await Task.sleep(for: .milliseconds(300))
            guard held[key]?.last == command, let once = held[key]?.want(command) else { return }
            sendHeld(once, by: key, tries: tries - 1)
        }
    }

    /// The T-bar moved to `position` (v0.4.46 row 9), with the switch in
    /// force for its first move; `letGo` when the hand left it there.
    public func setTbar(_ position: Double, inForce: TransitionChoice, letGo: Bool = false) {
        hold("tbar", TBar.command(position: position, inForce: inForce, letGo: letGo))
    }

    /// Send `command` and hand back the control plane's answer (a guest link
    /// is in its data). Nil when it was not sent or no answer came.
    public func request(_ command: ShellCommand) async -> CommandResponse? {
        await sending(command)?.value
    }

    /// Send `commands` in order, each once the one before is accepted (board
    /// v3: a scene click can be a reset, a Preview and a take). Stops at the
    /// first not sent or not accepted; its refusal is `lastProblem`. True
    /// when every one was accepted.
    @discardableResult
    public func runSequence(_ commands: [ShellCommand]) async -> Bool {
        for c in commands {
            if case .fixture = connection {
                note("→ \(c.name)")
                fixtureSent.append(c)
                continue
            }
            guard let r = await request(c), r.ok else { return false }
        }
        return true
    }

    /// Add a scene to the running order: whether it was taken, and the new
    /// item as the show has it now.
    public func addScene(_ command: ShellCommand) async -> (ok: Bool, item: ShowStateView.Item?) {
        if case .fixture = connection {
            fixtureSent.append(command)
            switch command {
            case .rundownAdd(.scene(let scene), let before, _): return (true, show?.add(scene: scene, before: before))
            case .rundownAdd(.made(let name, let elements), let before, _): return (true, show?.add(made: name, elements, before: before))
            case .rundownAdd(.story(let scenes), let before, _): return (true, show?.add(story: scenes, before: before))
            case .rundownAdd(.file(let file, let name), let before, _): return (true, show?.add(file: file, name: name, before: before, state: "loading"))
            default: return (true, nil)
            }
        }
        struct Added: Decodable { let itemId: String }
        guard let r = await request(command), r.ok else { return (false, nil) }
        let id = try? r.data?.decode(Added.self).itemId
        return (true, show?.rundown?.items.first { $0.id == id })
    }

    /// How long the item on the View has been on it, by the show's clock.
    public func onAirSeconds(rate: Int) -> Double? {
        guard let start = status.viewItemStartFrame, let now = telemetry.masterClockFrame else { return nil }
        return Double(max(0, now - start)) / Double(max(1, rate))
    }

    /// The scene breaking news went on with last, by show package on this Mac.
    public var breakingScene: String? {
        get { status.package.flatMap { pageDefaults.string(forKey: "nbe.breakingScene." + $0.path) } }
        set { if let path = status.package?.path { pageDefaults.set(newValue, forKey: "nbe.breakingScene." + path) } }
    }

    /// The scene the operator reads from in their stories, the same way (v0.4.46 row 68).
    public var readingScene: String? {
        get { status.package.flatMap { pageDefaults.string(forKey: "nbe.readingScene." + $0.path) } }
        set { if let path = status.package?.path { pageDefaults.set(newValue, forKey: "nbe.readingScene." + path) } }
    }

    /// Ask `show.getState` again (after connect and after a command). A control
    /// plane without it says so once.
    public func refreshShow() async { await reader.now() }

    private(set) lazy var reader = ShowReader { [weak self] in await self?.readShow() }

    private func readShow() async {
        guard let session else { return }
        guard let r = try? await session.send(.getState) else { return }
        if r.ok, let data = r.data, let view = try? data.decode(ShowStateView.self) {
            show = view
            showNote = nil
        } else if r.error?.code == "E_RATE_LIMITED" {
            // What is on the board is not the show as it is now: ask again.
            reader.soon()
        } else {
            showNote = "show.getState: \(r.error?.code ?? "no data") — the rundown needs it (finding 1)"
        }
    }

    /// Whether a state change is one the show's own picture is drawn from
    /// (`show.getState`): the rundown's states and its order, the package, the
    /// elements as they air, the graphics and the pages, whoever changed them:
    /// this board, the deck or another board (v0.4.46 rows 23, 30 and 31).
    /// One that does not say what changed counts.
    nonisolated static func showChanged(_ fields: [String]?) -> Bool {
        fields?.contains { drawnFrom.contains($0) } ?? true
    }

    private nonisolated static let drawnFrom: Set<String> = [
        "itemStates", "heldFailures", "rundown", "package", "showState", "elementPatches", "graphics", "breakingVisible", "ftbActive", "pages", "guests",
        "devices", "inputSettings", "webcam", "streamPlaces",
        "previewPlaying", "visibleOverlays", "slides", "clips", "routines", "automationHold", "engine:adopted",
    ]

    func fold(_ frame: InboundFrame) {
        switch frame {
        case .stateChange(let change):
            contact.received(at: Date())
            status.apply(change)
            if Self.showChanged(change.changed) {
                reader.soon()
            }
        case .telemetry(let t):
            heard(t.data, at: Date())
        case .levels(let l):
            contact.received(at: Date())
            sound.heard(l, at: Date())
        case .chat(let c):
            contact.received(at: Date())
            heard(c)
        case .heard(let h):
            contact.received(at: Date())
            spoken.heard(h)
        case .itemStatus:
            // v0.4.21 row 1: an item the render node ended, or found MISSING
            // or in ERROR, sends no stateChange; this frame is the only word.
            contact.received(at: Date())
            reader.soon()
        case .response, .unknown: break
        }
    }

    /// The last of what the operator said, as it was written down for the
    /// captions (v0.4.46 row 85). By itself: a word is no reason to draw the
    /// whole board anew.
    public let spoken = Spoken()

    func heard(_ frame: ChatFrame) {
        let new = chat.heard(frame) && !readingChat
        if !frame.gone.isEmpty { moderated() }
        let glance = ChatGlance(rooms: chat.rooms, new: !chat.messages.isEmpty && (chatGlance.new || new))
        if glance != chatGlance { chatGlance = glance }
    }

    /// What a moderator took away on the platform is kept no longer, in no
    /// slot either, and leaves the air and the scenes it was given to.
    private func moderated() {
        let new = fromChat.indices.filter { !fromChat[$0].gone && chat.took(fromChat[$0].message) }
        if !new.isEmpty {
            for i in new { fromChat[i].gone = true }
            ChatUse.save(fromChat, packagePath: status.package?.path, to: pageDefaults)
        }
        for use in fromChat where use.gone && graphicPages.contains(where: { $0.id == use.page.id }) { removePage(use.page.id) }
        // No key brings it back either.
        let gone = takenAway
        for (i, kept) in slots.enumerated() where kept?.isGraphic(in: gone) == true { putInSlot(nil, i) }
        if graphicKey != graphicKey.without(gone) { graphicKey = graphicKey.without(gone) }
        takeDown()
    }

    /// The show as it is now is looked at each time it is read, so what was
    /// taken away goes again when it comes back: by a press that was on its
    /// way, by an undo, or while this board was closed or cut off.
    private func takeDown() {
        guard !takingDown, !stillUp().isEmpty else { return }
        takingDown = true
        Task {
            let down = await TakeDown.until({ self.stillUp() }) { command in
                if case .fixture = self.connection {
                    self.run(command)
                    return true
                }
                guard let r = await self.request(command) else { return false }
                // Refused: perhaps it is down already, and the show was read before.
                if !r.ok { await self.refreshShow() }
                return true
            }
            takingDown = false
            if !down { lastProblem = "A message a moderator removed is still up: take it down" }
        }
    }

    /// What takes it down. Without a connection nothing can: the show is read
    /// again when there is one.
    private func stillUp() -> [ShellCommand] {
        switch connection {
        case .connected, .fixture: fromChat.filter(\.gone).flatMap { $0.page.takeAway(show) }
        default: []
        }
    }

    /// The operator has the chat open, or no more.
    public func readChat(_ open: Bool) {
        readingChat = open
        if open, chatGlance.new { chatGlance.new = false }
    }

    /// It is on the air or in a scene, or a press of the board can put it there.
    private func mayAir(_ page: GraphicPage) -> Bool {
        graphicPages.contains { $0.id == page.id } || slots.contains { $0?.isGraphic(in: [page.id]) == true }
            || graphicKey != graphicKey.without([page.id]) || !page.takeAway(show).isEmpty
    }

    /// `message` is about to be put up, given to a scene or kept, as `page`:
    /// when a moderator takes it away, that goes too. False when one has.
    public func using(_ message: ChatFrame.Message, as page: GraphicPage) -> Bool {
        guard chat.mayUse(message) else { return false }
        let use = ChatUse(message: message, page: page)
        if !fromChat.contains(use) {
            fromChat.append(use)
            // The oldest is forgotten, but never one that is or can come on the
            // air, which a moderator may still take away, nor one that was
            // taken away, which an undo may still bring back.
            if fromChat.count > ChatLog.held, let i = fromChat.dropLast().firstIndex(where: { !$0.gone && !mayAir($0.page) }) { fromChat.remove(at: i) }
            ChatUse.save(fromChat, packagePath: status.package?.path, to: pageDefaults)
        }
        return true
    }

    /// A tick. Ten come each second and the engine reports once, so most
    /// repeat the one before in all but its stamp: only a tick that says
    /// something new redraws the board.
    func heard(_ tick: Telemetry, at: Date) {
        contact.received(tickTs: tick.ts, at: at)
        frames.heard(workMs: tick.frameWorkMsMax, droppedTotal: tick.droppedFramesTotal, frameMs: 1000.0 / 30, at: at)
        var talk = mutedTalk
        talk.hear(tick, talkback: status.talkback != nil)
        if talk != mutedTalk { mutedTalk = talk }
        var again = tick
        again.ts = telemetry.ts
        guard again != telemetry else { return }
        if tick.masterClockFrame != telemetry.masterClockFrame { telemetryAt = at }
        telemetry = tick
    }

    private func note(_ line: String) {
        log.insert(line, at: 0)
        if log.count > 200 { log.removeLast() }
    }
}

/// The states the fixture can show, one picture each (`--snapshot-all`).
public enum FixtureState: String, CaseIterable, Sendable {
    case running, alerts, noContact, fallback, lost, connecting, failed
    /// The engine lost its audio device (2026-12-04, 08:50 PST: the lid closed).
    case audioLost
    /// STOP REC armed on the deck, waiting for its second press.
    case armed
    /// Loaded and not started; the outputs off (board v3: the View's START SHOW).
    case stopped
    /// The mic talking to Ana, off the air (v0.4.46 row 11).
    case talking
    /// Viewers writing (v0.4.46 row 48).
    case chatting
    /// Three kept graphics, Ana's name up (v0.4.46 row 13).
    case kept
    /// The stream live 7 s behind, DUMP ready (v0.4.46 row 14).
    case delayed
    /// END STREAM pressed on a delayed stream: the audience still being sent
    /// the end (v0.4.46 row 15).
    case finishing
    /// The scene on the air with its own library level, -12 dB under every
    /// scene's 0 dB (v0.4.46 row 17): THIS SCENE ONLY lit.
    case sceneLevel
    /// The stream live at YouTube, and Twitch not taking its key (v0.4.46
    /// row 42).
    case refusedKey
    /// The control plane up with no show loaded (v0.4.46 row 27): OPEN SHOW.
    case noShow
    /// The running order changed as the show runs (v0.4.46 row 30): the field
    /// report moved up, the guest skipped, the two-shot added again.
    case reordered
    /// Loaded without the field report's video and a sound (v0.4.46 row 44):
    /// what is missing, and the keys that find it.
    case missing
    /// Three guests, a page and a sound (v0.4.46 row 59): each input a line.
    case panel
    /// The guest whose scene is next has not joined (v0.4.46 row 73).
    case guestAway
}

/// What the shell draws with no control plane (`--fixture`): the spec's own
/// §10.1 example and a running show's snapshot.
public enum Fixture {
    public static let telemetry: Telemetry = telemetry(alerts: "[]")

    /// Three sample alerts, to see the banner (`--alerts`): a critical one, a
    /// warning, and an id this shell does not know.
    public static let alerts = """
    [{"id":"item.failed","severity":"critical","reason":"held: E_CLIP_DECODE: clip A1 stopped decoding at source frame 42","since":1768000000000,"auditEvent":"item.failed"},
     {"id":"audio.underrun","severity":"warning","reason":"3 underruns in the last 10 s","since":1768000000000,"auditEvent":"audio.underrun"},
     {"id":"sample.unknown","severity":"warning","reason":"a sample id the shell does not know","since":1768000000000,"auditEvent":null}]
    """

    public static let telemetryWithAlerts: Telemetry = telemetry(alerts: alerts)

    /// Viewers writing, as `chat` brings them (v0.4.46 row 48).
    public static let chat = ChatFrame(fresh: true, rooms: [
        .init(place: "youtube", channel: "@TheEveningShow", state: "open"), .init(place: "twitch", channel: "the_evening_show", state: "open"),
    ], keyed: true, add: [
        ("youtube", "Marta K", "good evening from Porto", nil, nil), ("twitch", "Theo", "is the sound a little low or is it me?", nil, nil),
        ("twitch", "NadiaMods", "Sound is fine here. Links are off tonight, please keep it friendly", "moderator", nil),
        ("twitch", "oskar77", "what a view \u{1F30A}\u{1F30A}", nil, nil),
        ("youtube", "Marta K", "Could you ask Ana how the harbour has changed since the storm last winter?", nil, nil),
        ("youtube", "Priya", "first time here, love it", "member", "\u{20AC}5.00"), ("twitch", "\u{1F680}\u{1F680}", "\u{1F525}\u{1F525}\u{1F525}", nil, nil),
        ("twitch", "Theo", "better now, thanks", nil, nil),
    ].enumerated().map { i, m in
        .init(id: "\(m.0):m\(i + 1)", n: 100 + i, place: m.0, author: "\(m.0):@\(m.1)", name: m.1, text: m.2, role: m.3, paid: m.4)
    })

    static func telemetry(alerts: String) -> Telemetry {
        let json = """
        {"ts":1768000000000,"showState":"RUNNING","masterClockFrame":54000,"viewItem":"B2","previewItem":"B3",
         "droppedFramesTotal":0,"renderGpuTimeMs":4.7,"engineCpuPercent":41,"frameWorkMsMax":14.2,"frameWorkMsMean":6.3,
         "gpu":{"setting":"discrete","source":"default","adapter":"AMD Radeon Pro 555X","kind":"discrete"},"decodeSessions":4,"streamState":"live","streamBufferMs":210,
         "streamTransportState":"live","streamPlaces":[{"id":"youtube","state":"live","dropped":0},{"id":"twitch","state":"live","dropped":0},{"id":"show","state":"live","dropped":0}],"recordState":"recording","recordSpaceMib":512000,"recordTake":{"state":"recording","reason":null,"guests":[{"guestId":"ana","ended":null},{"guestId":"ben","ended":null}]},"masterClockDriftMs":0.2,
         "fallbackActive":false,"qualityProfile":"consumer","degradationRung":0,"watchdogTripsTotal":0,
         "watchdogClearsTotal":0,"readAheadMissesTotal":0,"automationHold":false,"audioUnderrunsTotal":0,
         "audioDriftMs":0.4,"busPeakDbfs":{"master":-12.3,"mic":-18.0,"sfx":-24.0,"clip":-120},
         "audioDevice":{"state":"open","name":"MacBook Pro Speakers","rateHz":48000,"reason":null},
         "audioCompressor":{"preset":"gentle","source":"default","bypassed":false},"masterCompressorGrDb":2.4,
         "audioUnderVoice":{"depthDb":-14,"nowDb":-14},"audioAutoLevel":{"enabled":false,"source":"default","targetLufs":-16,"gainDb":0,"profile":"streaming-16","targetSource":"default"},
         "recordTapPath":"zeroCopy",
         "soundboardVoices":[{"playbackId":4,"assetId":"bed_news","elapsedMs":12133,"durationMs":60000}],
         "engineConnected":true,
         "liveInputs":[{"source":"camera:main","framesIn":900,"skips":0,"ageMs":20,"mic":false,"micUnderrunFrames":0},
                       {"source":"guest:g1","framesIn":880,"skips":2,"ageMs":40,"mic":true,"micUnderrunFrames":0},
                       {"source":"guest:g2","framesIn":120,"skips":40,"ageMs":3200,"mic":true,"micUnderrunFrames":480}],
         "browsers":[{"browserId":"web","state":"open","url":"https://apnews.com/hub/politics","title":"Politics: AP News","loading":false,"canGoBack":true,"canGoForward":false,"filled":false,"controlsShown":true,"sound":"heard","playing":true,"restarts":0}],
         "alerts":\(alerts)}
        """
        return (try? JSONDecoder().decode(Telemetry.self, from: Data(json.utf8))) ?? Telemetry()
    }

    /// The engine's words on 2026-12-04 at 08:50:05 PST.
    public static let lostDevice: AudioDevice? = try? JSONDecoder().decode(
        AudioDevice.self,
        from: Data(#"{"state":"lost","name":"MacBook Pro Speakers","rateHz":null,"reason":"the device stopped calling back for over 1s"}"#.utf8))

    public static let show = decode(showJSON)

    /// Ana over every scene; Ben comes in with the guest, who waits, and with
    /// the field report, there for eight seconds.
    public static let graphics: ShowStateView = {
        var show = decode(showJSON.replacingOccurrences(
            of: "\"templateId\":\"tpl_name\"}],\"breakingVisible\"",
            with: "\"templateId\":\"tpl_name\",\"fields\":{\"name\":\"Ana Ruiz\",\"role\":\"Reporter, Lisbon\"}}],\"breakingVisible\""))
        let ben = { (seconds: Double?) in [ShowStateView.Item.ItemGraphic(templateId: "tpl_name", fields: ["name": "Ben Ode", "role": "Economist"], seconds: seconds)] }
        show.give(ben(nil), to: "B3")
        show.give(ben(8), to: "C1")
        return show
    }()

    public static let reordered: ShowStateView = {
        var lines = showJSON.components(separatedBy: "\n")
        let at = { (id: String) in lines.firstIndex { $0.contains("{\"id\":\"\(id)\",\"kind\"") }! }
        let report = lines.remove(at: at("C1"))
        lines.insert(report.replacingOccurrences(of: "\"READY\"", with: "\"ARMED\""), at: at("B3"))
        lines[at("B3")] = lines[at("B3")].replacingOccurrences(of: "\"ARMED\"", with: "\"READY\",\"skipped\":true")
        lines.insert(lines[at("B2")].replacingOccurrences(of: "\"B2\"", with: "\"B2-2\",\"added\":true").replacingOccurrences(of: "LIVE", with: "READY"), at: at("C2"))
        return decode(lines.joined(separator: "\n")
            .replacingOccurrences(of: "\"previewItem\":\"B3\"", with: "\"previewItem\":\"C1\"")
            .replacingOccurrences(of: "\"lengthFrames\":63000,", with: "\"lengthFrames\":63000,\"changed\":true,\"undo\":{\"did\":\"skip\",\"itemId\":\"B3\"},\"redo\":null,"))
    }()

    /// Not started, and without two of its files.
    public static let missing: ShowStateView = decode(showJSON
        .replacingOccurrences(of: "\"state\":\"READY\",\"sceneRef\":\"SCN_FIELD\"",
                              with: "\"state\":\"READY\",\"media\":{\"id\":\"field\",\"name\":\"field-report.mp4\",\"file\":\"media/field-report.mp4\",\"state\":\"missing\",\"reason\":null},\"sceneRef\":\"SCN_FIELD\"")
        .replacingOccurrences(of: "\"MISSING\"", with: "\"READY\"").replacingOccurrences(of: "\"LIVE\"", with: "\"READY\"")
        .replacingOccurrences(of: "\"sounds\":", with: """
            "missing":[{"id":"field","kind":"video","source":"media/field-report.mp4","found":null,"state":"missing","reason":null},
                       {"id":"bed_news","kind":"audio","source":"sounds/bed_news.wav","found":null,"state":"missing","reason":null}],
            "warnings":["field-report.mp4 is missing","bed_news.wav is missing"],"sounds":
            """))

    private static func decode(_ json: String) -> ShowStateView {
        (try? JSONDecoder().decode(ShowStateView.self, from: Data(json.utf8))) ?? ShowStateView()
    }

    private static let showJSON = """
        {"stateVersion":413,"showState":"RUNNING","rundown":{"id":"rundown","lengthFrames":63000,"items":[
          {"id":"A1","kind":"clip","durationFrames":150,"autoFollow":true,"state":"DONE","sceneRef":"SCN_OPEN","clip":true},
          {"id":"A2","kind":"scene","durationFrames":null,"plannedFrames":600,"autoFollow":false,"state":"READY","sceneRef":"SCN_HOST"},
          {"id":"B2","kind":"scene","durationFrames":null,"plannedFrames":900,"autoFollow":false,"state":"LIVE","sceneRef":"SCN_TWO_SHOT"},
          {"id":"B3","kind":"scene","durationFrames":null,"plannedFrames":1800,"autoFollow":false,"state":"ARMED","sceneRef":"SCN_GUEST","transitionIn":"wipe"},
          {"id":"C1","kind":"clip","durationFrames":300,"autoFollow":false,"state":"READY","sceneRef":"SCN_FIELD","clip":true,"transitionFrom":{"B2":"wipe"}},
          {"id":"C2","kind":"clip","durationFrames":90,"autoFollow":false,"state":"MISSING","sceneRef":"SCN_CLOSE","clip":true}]},
         "viewItem":"B2","previewItem":"B3",
         "scenes":[{"id":"SCN_OPEN","name":"Open","elements":[{"id":"main","kind":"clip","source":{"kind":"asset","id":"open_titles"},"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":false,"declared":{"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1}},"changedHere":[],"changedEverywhere":[]}]},
                   {"id":"SCN_HOST","name":"Host camera","elements":[{"id":"cam","kind":"camera","source":{"kind":"camera","id":"main"},"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":false,"declared":{"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1}},"changedHere":[],"changedEverywhere":[]}]},
                   {"id":"SCN_TWO_SHOT","name":"Host and guest","elements":[
                     {"id":"name_box","kind":"graphic","source":{"kind":"template","id":"tpl_name"},"visible":true,"opacity":1,"box":{"x":0.06,"y":0.7,"w":0.42,"h":0.16},"boxFixed":true,
                      "entrance":{"kind":"fade","durationFrames":9},"declared":{"entrance":{"kind":"fade","durationFrames":9},"visible":true,"opacity":1,"box":{"x":0.06,"y":0.7,"w":0.42,"h":0.16}},"changedHere":[],"changedEverywhere":[]},
                     {"id":"guest","kind":"guest","source":{"kind":"guest","id":"g1"},"visible":true,"opacity":1,"box":{"x":0.51,"y":0.2,"w":0.46,"h":0.46},"boxFixed":false,
                      "entrance":{"kind":"fade","durationFrames":9},"declared":{"entrance":{"kind":"fade","durationFrames":9},"visible":true,"opacity":1,"box":{"x":0.51,"y":0.2,"w":0.46,"h":0.46}},"changedHere":[],"changedEverywhere":[]},
                     {"id":"cam","kind":"camera","source":{"kind":"camera","id":"main"},"visible":true,"opacity":0.8,"box":{"x":0.03,"y":0.04,"w":0.28,"h":0.28},"boxFixed":false,
                      "entrance":{"kind":"fade","durationFrames":9},"crop":{"u":0,"v":0,"w":1,"h":1},"wall":{"color":"green","tolerance":0.3},
                      "declared":{"entrance":{"kind":"fade","durationFrames":9},"visible":true,"opacity":1,"box":{"x":0.03,"y":0.2,"w":0.46,"h":0.46},"crop":{"u":0,"v":0,"w":1,"h":1},"wall":null},"changedHere":["chromaKey","opacity","transform"],"changedEverywhere":[]},
                     {"id":"bg","kind":"videoLoop","source":{"kind":"asset","id":"studio_loop"},"visible":false,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":false,
                      "entrance":{"kind":"fade","durationFrames":9},"declared":{"entrance":{"kind":"fade","durationFrames":9},"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1}},"changedHere":["visible"],"changedEverywhere":[]}]},
                   {"id":"SCN_GUEST","name":"Guest","elements":[
                     {"id":"guest","kind":"guest","source":{"kind":"guest","id":"g1"},"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":false,
                      "entrance":{"kind":"fade","durationFrames":9},"declared":{"entrance":{"kind":"fade","durationFrames":9},"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1}},"changedHere":[],"changedEverywhere":[]}]},
                   {"id":"SCN_FIELD","name":"Field report","elements":[{"id":"main","kind":"clip","source":{"kind":"asset","id":"field_report"},"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1},"boxFixed":false,"declared":{"visible":true,"opacity":1,"box":{"x":0,"y":0,"w":1,"h":1}},"changedHere":[],"changedEverywhere":[]}]},{"id":"SCN_CLOSE","name":"Close"}],
         "transitions":[{"id":"mix","kind":"mix","durationFrames":15},{"id":"wipe","kind":"wipe","durationFrames":20},{"id":"move","kind":"move","durationFrames":20},
                         {"id":"slide","kind":"slide","durationFrames":20},{"id":"dip","kind":"dip","durationFrames":30}],
         "switches":[{"kind":"mix","durationFrames":15,"changed":false},{"kind":"wipe","durationFrames":20,"changed":false},{"kind":"move","durationFrames":20,"changed":false},
                     {"kind":"slide","durationFrames":20,"changed":false},{"kind":"dip","durationFrames":30,"changed":false}],
         "pictures":[{"id":"leaf","name":"Leaf"}],
         "media":[{"id":"open_titles","name":null,"kind":"video","state":"ready","path":null,"durationFrames":150},{"id":"studio_loop","name":null,"kind":"video","state":"ready","path":null,"durationFrames":null},
                  {"id":"field_report","name":null,"kind":"video","state":"ready","path":null,"durationFrames":300},{"id":"leaf","name":null,"kind":"image","state":"ready","path":null,"durationFrames":null}],
         "elements":[{"id":"lt1","kind":"lowerThird"},{"id":"bug","kind":"image"}],"overlays":["lt1","bug","ol_ticker"],
         "ticker":{"source":"mixed","mine":[{"text":"Tonight at nine: the harbour, one year on","breaking":false,"endsAtMs":null}],
                   "news":[{"id":"post:1","text":"Storm closes the coast road until Friday","feed":"post","from":"The Post","skipped":false,"on":true},
                           {"id":"city:1","text":"New ferry makes its first crossing","feed":"city","from":"City Desk","skipped":false,"on":true},
                           {"id":"post:2","text":"Ten ways to tidy a drawer","feed":"post","from":"The Post","skipped":true,"on":false},
                           {"id":"city:2","text":"School roof to be mended by spring, says council","feed":"city","from":"City Desk","skipped":false,"on":true}],
                   "lines":4,"breaking":false,"speed":null,"showSpeed":4,"paused":false,"way":"scroll","overlays":["ol_ticker"]},
         "feeds":[{"id":"post","url":"https://post.example/rss","name":"The Post","on":true,"state":"open","readAt":1798444800000,"headlines":20},
                  {"id":"city","url":"https://city.example/atom","name":"City Desk","on":true,"state":"open","readAt":1798444800000,"headlines":12}],
         "routines":{"watching":null,"held":false,"list":[
                     {"id":"1","name":"Go to the break","when":null,"now":null,"stopped":null,"steps":[
                       {"command":"preview.set","payload":{"itemRef":"A1"}},{"command":"soundboard.play","payload":{"assetId":"bed_news"}},
                       {"command":"view.take","payload":{"transition":"mix","durationFrames":15},"afterMs":1000},{"command":"audio.bus.set","payload":{"bus":"mic","muted":true}}]},
                     {"id":"2","name":"Welcome Ana","when":{"kind":"guest","guestId":"g1"},"now":null,"stopped":null,"steps":[
                       {"command":"overlay.show","payload":{"overlayId":"bug"}},{"command":"graphic.show","payload":{"templateId":"tpl_name","fields":{"name":"Ana Ruiz","role":"Reporter"}}},
                       {"command":"graphic.hide","payload":{"templateId":"tpl_name"},"afterMs":8000}]},
                     {"id":"3","name":"Top of the hour","when":{"kind":"clock","at":"20:00"},"now":null,"stopped":null,"steps":[
                       {"command":"soundboard.play","payload":{"assetId":"sting_breaking"}},{"command":"view.cut","payload":{"itemRef":"A2"}}]}]},
         "templates":[{"id":"tpl_name","kind":"lowerThirdName","fields":[{"name":"name","label":"Name"},{"name":"role","label":"Role / location"}]},
                      {"id":"tpl_headline","kind":"lowerThirdHeadline","fields":[{"name":"headline","label":"Headline"},{"name":"subhead","label":"Subhead"}]},
                      {"id":"tpl_banner","kind":"breakingBanner","fields":[{"name":"headline","label":"Headline"},{"name":"subhead","label":"Subhead"}]},
                      {"id":"tpl_ticker","kind":"ticker","fields":[{"name":"text","label":"Item text"}]}],
         "graphics":[{"elementId":"rt_tpl_name","templateId":"tpl_name"}],"breakingVisible":false,"ftbActive":false,
         "sounds":["hit_soft","bed_news","sting_breaking"],"guestIds":["g1"],"cameraIds":["main"],"browsers":[{"browserId":"web","url":null}],
         "devices":{"cameras":[{"id":"built-in","name":"FaceTime HD Camera"},{"id":"phone","name":"iPhone Camera"}],"microphones":[{"id":"desk","name":"Desk microphone"},{"id":"cable","name":"VB-Cable"}],
                    "inputs":[{"input":"camera:main","device":"built-in","name":"FaceTime HD Camera","state":"on","reason":null,"runs":true,"asked":null,"mirror":false},
                              {"input":"mic","device":"desk","name":"Desk microphone","state":"on","reason":null,"runs":true,"asked":"desk","mirror":false,"sound":{"hissOff":true,"tone":"warm","even":"gentle"}}],
                    "webcam":{"on":false,"state":"off","reason":null}},
         "streamPlaces":[{"place":"youtube","on":true,"ready":true},{"place":"twitch","on":true,"ready":true},{"place":"custom","on":false,"ready":false}],
         "streamOwn":{"host":"127.0.0.1","thisMac":true}}
        """

    public static let status: StatusSnapshot = {
        let json = """
        {"showState":"RUNNING","package":{"path":"/shows/dress"},"preflightPassed":true,"masterClockState":"RUNNING",
         "stateVersion":413,"viewItem":"B2","viewItemStartFrame":53640,"previewItem":"B3",
         "viewSources":["camera:main","guest:g1"],"previewSources":[],
         "audioBuses":{"mic":{"muted":false,"gainDb":null},"browser:web":{"muted":false,"gainDb":-6}},
         "guests":[{"guestId":"g1","displayName":"Ana","muted":false},{"guestId":"g2","displayName":"Ben","muted":true},
                   {"guestId":"g3","displayName":"Cy","muted":false}],"visibleOverlays":["lt1","ol_ticker"],"fallbackActive":false,
         "recordState":"recording","streamState":"live","automationHold":false,"qualityProfile":"consumer",
         "captions":{"on":false,"at":"foot"},"lastError":null,"alerts":[]}
        """
        return (try? JSONDecoder().decode(StatusSnapshot.self, from: Data(json.utf8))) ?? StatusSnapshot()
    }()
}
