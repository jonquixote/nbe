import AppKit
import NBEClient
import NBEProtocol
import NBEShell
import SwiftUI

// Board v3's side columns: the inputs at the entrance (left), the outputs at
// the door (right). Nothing in them scrolls.

// MARK: - IN

/// The inputs at the entrance: the microphone, the cameras, the guests and
/// what is playing, each with its own controls; below them the library, a
/// panel with a switcher on top (principle 9).
struct InColumn: View {
    @ObservedObject var model: ShellModel
    @State private var links: [String: GuestLinkInfo] = [:]
    @AppStorage("operate.library") private var tab = LibraryTab.sounds.rawValue
    /// Principle 7: the operator's names for devices and guests, by source.
    @AppStorage(InputNames.storageKey) private var namesJSON = "{}"

    var body: some View {
        let names = InputNames.decode(namesJSON)
        let rows = Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show, names: names)
        VStack(spacing: OperateLayout.gap) {
            ZonePanel(title: "IN") {
                if rows.isEmpty {
                    Text("No inputs yet").font(.system(size: 13)).foregroundStyle(Color(BoardPalette.label))
                }
                ForEach(rows) { row in
                    InputRowView(model: model, row: row, link: links[String(row.id.dropFirst("guest:".count))], newLink: { g, trusted in
                        Task {
                            if let r = await model.request(.guestLink(guestId: g, trusted: trusted)), r.ok,
                               let info = try? r.data?.decode(GuestLinkInfo.self) {
                                links[g] = info
                            }
                        }
                    }, rename: { name in
                        namesJSON = InputNames.encode(
                            InputNames.renamed(InputNames.decode(namesJSON), id: row.id, to: name, defaultName: row.defaultName))
                    })
                }
            }
            LibraryPanel(model: model, inputs: rows, tab: Binding(get: { LibraryTab(rawValue: tab) ?? .sounds }, set: { tab = $0.rawValue }))
                .frame(maxHeight: .infinity, alignment: .top)
        }
    }
}

struct InputRowView: View {
    @ObservedObject var model: ShellModel
    let row: InputRow
    let link: GuestLinkInfo?
    let newLink: (String, Bool) -> Void
    let rename: (String) -> Void
    @State private var editing = false
    @State private var draft = ""
    @FocusState private var focused: Bool

    private var symbol: String {
        switch row.kind {
        case .microphone: row.muted ? "mic.slash.fill" : "mic.fill"
        case .camera: "video.fill"
        case .guest: row.muted ? "person.crop.circle.badge.xmark" : "person.crop.circle"
        case .sound: "speaker.wave.2.fill"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            // The name is always read: where it and the keys do not both
            // fit, the keys go under it.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    who
                    Spacer(minLength: 4)
                    controls
                    invite
                }
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 8) {
                        who
                        Spacer(minLength: 4)
                        invite
                    }
                    controls.padding(.leading, 12)
                }
            }
            if let level = row.level {
                LevelBar(dbfs: level).frame(height: 4).padding(.leading, 12)
            }
            if let bus = row.fader {
                FaderView(model: model, bus: bus, title: row.name).padding(.leading, 12)
            }
            if row.kind == .guest, let link {
                GuestLinkLine(guestId: String(row.id.dropFirst("guest:".count)), link: link)
            }
        }
        .padding(.vertical, 2)
    }

    private var who: some View {
        HStack(spacing: 8) {
            RoundedRectangle(cornerRadius: 2).fill(Color.ink(row.role)).frame(width: 4, height: 28)
            Image(systemName: symbol).font(.system(size: 14, weight: .semibold)).foregroundStyle(Color.ink(row.role)).frame(width: 20)
            VStack(alignment: .leading, spacing: 1) {
                name
                Text(row.detail).font(.system(size: 10, weight: .semibold)).foregroundStyle(Color(BoardPalette.label)).lineLimit(1)
            }
            // Room for a plain name; a longer one takes what there is.
            .frame(minWidth: 0, idealWidth: 84, alignment: .leading)
        }
    }

    /// Principle 7: the name renames in place (a double click, or the
    /// menu); Return keeps it, Escape leaves it as it was. No dialog.
    @ViewBuilder private var name: some View {
        if editing {
            TextField(row.defaultName ?? "", text: $draft)
                .textFieldStyle(.plain).font(.system(size: 13, weight: .bold))
                .focused($focused)
                .onAppear { focused = true }
                .onSubmit { rename(draft); editing = false }
                .onExitCommand { editing = false }
        } else {
            Text(row.name).font(.system(size: 13, weight: .bold)).lineLimit(1)
                .onTapGesture(count: 2) { startRename() }
                .help(row.defaultName == nil ? row.name : "Double-click to rename")
                .contextMenu {
                    if let plain = row.defaultName {
                        Button("Rename") { startRename() }
                        if plain != row.name { Button("Call it \(plain) again") { rename("") } }
                    }
                }
        }
    }

    private func startRename() {
        guard row.defaultName != nil else { return }
        draft = row.name
        editing = true
    }

    @ViewBuilder private var controls: some View {
        switch row.kind {
        case .microphone:
            HStack(spacing: 4) {
                // v0.4.46 row 11: talk to every guest, off the air.
                if model.status.guests?.isEmpty == false {
                    TalkKeyView(model: model, title: "TALK ALL", guestId: nil, to: "every guest")
                }
                RowButton(model: model, title: row.muted ? "UNMUTE" : "MUTE", command: .audioBusMute(bus: "mic", muted: !row.muted),
                          role: .warning, lit: row.muted)
            }
        case .camera:
            EmptyView()
        case .guest:
            let g = String(row.id.dropFirst("guest:".count))
            let connected = model.status.guests?.contains { $0.guestId == g } == true
            HStack(spacing: 4) {
                RowButton(model: model, title: connected ? "DROP" : "CONNECT",
                          command: connected ? .guestDisconnect(guestId: g)
                              : .guestConnect(guestId: g, whipUrl: GuestJoin.whipURL(guestId: g, port: GuestJoin.port())),
                          role: connected ? .neutral : .next)
                if connected {
                    TalkKeyView(model: model, title: "TALK", guestId: g, to: row.name)
                    RowButton(model: model, title: row.muted ? "UNMUTE" : "MUTE", command: .guestMute(guestId: g, muted: !row.muted),
                              role: .warning, lit: row.muted)
                }
            }
        case .sound:
            if let asset = row.asset {
                RowButton(model: model, title: "STOP", command: .soundboardStop(assetId: asset), role: .onAir)
            }
        }
    }

    /// Row 19: a click invites with this Mac's address hidden; a trusted
    /// guest (direct, faster) is the menu's, never the click's.
    @ViewBuilder private var invite: some View {
        if row.kind == .guest {
            let g = String(row.id.dropFirst("guest:".count))
            Menu {
                Button("Invite, address hidden") { newLink(g, false) }
                Button("Invite a trusted guest (shares this Mac's address)") { newLink(g, true) }
            } label: {
                Image(systemName: "link").font(.system(size: 11, weight: .bold))
            } primaryAction: {
                newLink(g, false)
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.visible)
            .fixedSize()
            .disabled(!model.may(.guestLink(guestId: g)))
            .help("A new invite for this guest (click). A trusted guest: the arrow")
        }
    }
}

/// A TALK key (v0.4.46 row 11; `TalkKey`): hold to talk while held, tap to
/// keep talking, tap again to stop. Lit while the mic talks to its guest
/// (every guest, for TALK ALL). Amber: the mic is off the air while it talks.
struct TalkKeyView: View {
    @ObservedObject var model: ShellModel
    let title: String
    /// The guest it talks to; nil for every guest.
    let guestId: String?
    /// Who that is, in the IN column's words.
    let to: String
    @State private var pressedAt: Date?
    @State private var wasLit = false

    var body: some View {
        let lit = TalkKey.lit(model.status.talkback, guestId: guestId)
        let enabled = model.may(.audioTalkback(on: true, guestId: guestId))
        Text(title).font(.system(size: 11, weight: .heavy)).tracking(0.5).lineLimit(1).fixedSize()
            .padding(.horizontal, 6).frame(minWidth: 52, minHeight: 24)
            .foregroundStyle(lit ? Color.white : Color.ink(.warning))
            .background(lit ? Color.fill(.warning) : Color.black.opacity(pressedAt == nil ? 0.3 : 0.6), in: .rect(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.ink(.warning).opacity(lit ? 0 : 0.75), lineWidth: 1.5))
            .opacity(enabled ? 1 : 0.35)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { _ in
                        guard enabled, pressedAt == nil else { return }
                        pressedAt = Date()
                        wasLit = lit
                        if let c = TalkKey.press(guestId: guestId, lit: lit) { model.setTalk(c) }
                    }
                    .onEnded { _ in
                        guard let at = pressedAt else { return }
                        pressedAt = nil
                        if let c = TalkKey.release(wasLit: wasLit, held: Date().timeIntervalSince(at)) { model.setTalk(c) }
                    }
            )
            .help(lit ? "Talking to \(to), off the air. Tap to stop" : "Talk to \(to), off the air: hold to talk, tap to keep talking")
            .accessibilityAddTraits(.isButton)
    }
}

/// A guest's invite, shown once where it was asked for, copied on request,
/// never logged.
struct GuestLinkLine: View {
    let guestId: String
    let link: GuestLinkInfo

    var body: some View {
        let invite = GuestJoin.inviteURL(guestId: guestId, token: link.token, origin: GuestJoin.origin())
        HStack(spacing: 6) {
            Text(GuestInvite.words(link)).lineLimit(1)
            Spacer(minLength: 2)
            Button("Copy invite") { copy(invite) }
        }
        .font(.system(size: 10))
        .foregroundStyle(Color(BoardPalette.label))
        .padding(.leading, 12)
    }

    private func copy(_ s: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(s, forType: .string)
    }
}

struct LevelBar: View {
    let dbfs: Double?

    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Capsule().fill(Color.white.opacity(0.08))
                Capsule().fill(Color.ink(MeterRole.of(dbfs))).frame(width: g.size.width * MeterRole.fraction(dbfs))
            }
        }
    }
}

/// A level fader (sheet 2 A1): a thin track, the knob at the level, a tick
/// at 0 dB, the level in plain dB beside it. A drag moves the knob from
/// where it is (a click alone changes nothing); a double click sets 0 dB.
/// No dialog, no menu: the hand on it is the control.
struct FaderView: View {
    @ObservedObject var model: ShellModel
    let bus: String
    let title: String
    var readoutWidth: Double = 52
    /// The library's fader (v0.4.46 row 17): the item on the air, whose own
    /// level the fader moves when it has one (`LibraryLevel`).
    var sceneItem: String?
    /// The level under the hand, until the control plane's state carries it back.
    @State private var held: Double?
    @State private var startDb: Double?

    private var ownItem: String? { LibraryLevel.ownItem(viewItem: sceneItem, levels: model.status.libraryLevels) }

    private func send(_ dB: Double) {
        if let item = ownItem { model.setSceneLevel(itemId: item, gainDb: dB) } else { model.setLevel(bus: bus, gainDb: dB) }
    }

    var body: some View {
        let reported = LibraryLevel.heard(everyScene: model.status.audioBuses?[bus]?.gainDb ?? 0,
                                          viewItem: sceneItem, levels: model.status.libraryLevels)
        let db = held ?? reported
        let enabled = !model.readOnly && model.may(.level(bus, gainDb: 0))
            && (ownItem == nil || model.may(.audioSceneLevel(itemId: ownItem ?? "", gainDb: nil)))
        HStack(spacing: 8) {
            GeometryReader { g in
                let w = g.size.width
                let x = w * Fader.position(dB: db)
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.white.opacity(0.1)).frame(height: 4)
                    Capsule().fill(Color.white.opacity(0.35)).frame(width: max(0, x), height: 4)
                    Rectangle().fill(Color.white.opacity(0.45)).frame(width: 1, height: 10).offset(x: w * Fader.position(dB: 0))
                    RoundedRectangle(cornerRadius: 2).fill(Color.white).frame(width: 8, height: 14).offset(x: x - 4)
                }
                .frame(width: w, height: g.size.height)
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 1)
                        .onChanged { v in
                            let start = startDb ?? db
                            startDb = start
                            let next = Fader.dragged(from: start, by: v.translation.width, width: w)
                            if next != held {
                                held = next
                                send(next)
                            }
                        }
                        .onEnded { _ in
                            startDb = nil
                            letGo()
                        }
                )
                .simultaneousGesture(TapGesture(count: 2).onEnded {
                    held = 0
                    send(0)
                    letGo()
                })
            }
            .frame(height: 16)
            Text(Fader.readout(db)).font(.system(size: 11, weight: .semibold, design: .monospaced))
                .frame(width: readoutWidth, alignment: .trailing)
        }
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.5)
        .help(ownItem == nil
            ? "\(title): \(Fader.readout(db)). Drag to change it; double-click for 0 dB"
            : "\(title) in this scene only: \(Fader.readout(db)). Drag to change it; double-click for 0 dB")
    }

    /// Show the value let go of for a moment, then the control plane's.
    private func letGo() {
        let value = held
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            if held == value { held = nil }
        }
    }
}

// MARK: - The library

enum LibraryTab: String, CaseIterable {
    case scene, sounds, graphics, overlays

    var title: String {
        switch self {
        case .scene: "Scene"
        case .sounds: "Sounds"
        case .graphics: "Graphics"
        case .overlays: "Overlays"
        }
    }
}

/// The library: one panel, a switcher on top (Logic Pro's way). A sound
/// played from here shows above, in IN, while it plays.
struct LibraryPanel: View {
    @ObservedObject var model: ShellModel
    let inputs: [InputRow]
    @Binding var tab: LibraryTab

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 2) {
                ForEach(LibraryTab.allCases, id: \.self) { t in
                    Button { tab = t } label: {
                        Text(t.title).font(.system(size: 12, weight: .bold))
                            .frame(maxWidth: .infinity, minHeight: 24).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(tab == t ? Color.white : Color(BoardPalette.label))
                    .background(tab == t ? Color.white.opacity(0.14) : Color.clear, in: .rect(cornerRadius: 5))
                }
            }
            .padding(2)
            .background(Color.black.opacity(0.3), in: .rect(cornerRadius: 7))
            switch tab {
            // It counts the rows that fit, so it is given all the room.
            case .scene: ScenePane(model: model, inputs: inputs).layoutPriority(1)
            case .sounds: SoundsPane(model: model)
            case .graphics: GraphicsPane(model: model)
            case .overlays: OverlaysPane(model: model)
            }
            Spacer(minLength: 0)
        }
        .padding(10)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Color(BoardPalette.panel), in: .rect(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color(BoardPalette.rule)))
    }
}

struct SoundsPane: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let sounds = model.show?.sounds ?? []
        let playing = Set((model.telemetry.soundboardVoices ?? []).map(\.assetId))
        if sounds.isEmpty {
            Text("No sounds in this show").font(.system(size: 13)).foregroundStyle(Color(BoardPalette.label))
        } else {
            LazyVGrid(columns: [GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6)], spacing: 6) {
                ForEach(sounds, id: \.self) { a in
                    let on = playing.contains(a)
                    Button { model.run(.soundboardPlay(assetId: a)) } label: {
                        HStack(spacing: 6) {
                            Image(systemName: on ? "speaker.wave.2.fill" : "play.fill").font(.system(size: 11))
                            Text(SoundName.of(a)).font(.system(size: 12, weight: .bold)).lineLimit(1).minimumScaleFactor(0.7)
                            Spacer(minLength: 0)
                        }
                        .padding(.horizontal, 8).frame(maxWidth: .infinity, minHeight: 32).contentShape(Rectangle())
                    }
                    .buttonStyle(BoardButtonStyle(role: on ? .onAir : .neutral, lit: on))
                    .disabled(!model.may(.soundboardPlay(assetId: a)))
                    .help("Play \(SoundName.of(a))")
                }
            }
            HStack(spacing: 8) {
                SceneScopeKey(model: model)
                FaderView(model: model, bus: "sfx", title: "All sounds", sceneItem: model.status.viewItem)
            }
            HStack(spacing: 6) {
                RowButton(model: model, title: "STOP ALL", command: .soundboardStopAll, role: .onAir, enabled: !playing.isEmpty)
                Spacer(minLength: 0)
                OpenSoundboardButton()
            }
        }
    }
}

/// The library fader's key (v0.4.46 row 17), in the label's place: it says
/// what the fader moves. EVERY SCENE: every scene's level. THIS SCENE, lit:
/// the scene on the air has its own level, and the fader moves it alone.
/// Pressed on EVERY SCENE, the scene keeps the level heard as its own
/// (nothing jumps); pressed on THIS SCENE, it goes back to every scene's.
struct SceneScopeKey: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let every = model.status.audioBuses?["sfx"]?.gainDb ?? 0
        let levels = model.status.libraryLevels
        let view = model.status.viewItem
        let own = LibraryLevel.ownItem(viewItem: view, levels: levels) != nil
        let command = LibraryLevel.toggle(everyScene: every, viewItem: view, levels: levels)
        Button {
            if case .audioSceneLevel(let item, let db)? = command { model.setSceneLevel(itemId: item, gainDb: db) }
        } label: {
            Text(own ? "THIS SCENE" : "EVERY SCENE").font(.system(size: 10, weight: .heavy)).tracking(0.3).lineLimit(1)
                .fixedSize()
                .padding(.horizontal, 6).frame(minWidth: 96, minHeight: 22).contentShape(Rectangle())
        }
        // Latched (THIS SCENE): dark on white, the brightest thing in the
        // row; EVERY SCENE: the board's plain outlined key.
        .buttonStyle(LatchKeyStyle(latched: own))
        .disabled(command.map { model.readOnly || !model.may($0) } ?? true)
        .help(view == nil ? "Nothing is on the air"
              : own ? "This scene has its own sound level. Press to put it back on every scene's level"
              : "The sound level is every scene's. Press to give this scene its own")
    }
}

/// A key that stays down: dark on white while latched, the board's plain
/// outlined key otherwise.
struct LatchKeyStyle: ButtonStyle {
    let latched: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(latched ? Color.black : Color.white)
            .background(latched ? Color.white.opacity(configuration.isPressed ? 0.7 : 0.92) : Color.black.opacity(configuration.isPressed ? 0.6 : 0.3),
                        in: .rect(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.white.opacity(latched ? 0 : 0.75), lineWidth: 1.5))
    }
}

/// One template at a time: its name picked on top, its fields, SHOW and
/// HIDE.
struct GraphicsPane: View {
    @ObservedObject var model: ShellModel
    @State private var text: [String: String] = [:]
    @State private var chosen: String?

    private var templates: [ShowStateView.Template] { (model.show?.templates ?? []).filter { $0.kind != "ticker" } }

    var body: some View {
        if templates.isEmpty {
            Text("No graphics in this show").font(.system(size: 13)).foregroundStyle(Color(BoardPalette.label))
        } else {
            let t = templates.first { $0.id == chosen } ?? templates[0]
            let onAir = GraphicControl.onAir(t, show: model.show)
            VStack(alignment: .leading, spacing: 6) {
                KeptGraphics(model: model, templates: templates)
                HStack(spacing: 4) {
                    ForEach(templates) { x in
                        let live = GraphicControl.onAir(x, show: model.show)
                        Button { chosen = x.id } label: {
                            Text(GraphicControl.title(x)).font(.system(size: 11, weight: .heavy)).lineLimit(1).minimumScaleFactor(0.7)
                                .frame(maxWidth: .infinity, minHeight: 24).contentShape(Rectangle())
                        }
                        .buttonStyle(BoardButtonStyle(role: live ? .onAir : .neutral, lit: x.id == t.id))
                    }
                }
                ForEach(GraphicControl.fields(t)) { f in
                    TextField(f.label ?? f.name, text: Binding(get: { text["\(t.id).\(f.name)"] ?? "" }, set: { text["\(t.id).\(f.name)"] = $0 }))
                        .textFieldStyle(.roundedBorder).font(.system(size: 13))
                }
                HStack(spacing: 6) {
                    let values = Dictionary(uniqueKeysWithValues: GraphicControl.fields(t).map { ($0.name, text["\(t.id).\($0.name)"] ?? "") })
                    if let show = GraphicControl.show(t, values: values) {
                        RowButton(model: model, title: "SHOW", command: show, role: .onAir, lit: onAir)
                    } else {
                        RowButton(model: model, title: "SHOW", command: GraphicControl.hide(t), role: .onAir, enabled: false)
                    }
                    RowButton(model: model, title: "HIDE", command: GraphicControl.hide(t), enabled: onAir)
                    Spacer(minLength: 0)
                    // v0.4.46 row 13: keep these words to put up again with one press.
                    let page = GraphicPage.keep(t, values: values)
                    let kept = page.map { p in model.graphicPages.contains { $0.id == p.id } } ?? false
                    Button { if let page { model.keepPage(page) } } label: {
                        Text(kept ? "KEPT" : "KEEP").font(.system(size: 11, weight: .heavy)).tracking(0.5).lineLimit(1)
                            .padding(.horizontal, 6).frame(minWidth: 52, minHeight: 24).contentShape(Rectangle())
                    }
                    .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
                    .disabled(page == nil || kept)
                    .help(kept ? "These words are kept above" : "Keep these words above, to put up again with one press")
                }
            }
        }
    }
}

/// The kept graphics (v0.4.46 row 13; sheet 3 B9, quick recall): each one
/// a button with the words it puts up. One press puts it up; a press on the
/// one up takes it down. Remove one from its right-click menu.
struct KeptGraphics: View {
    @ObservedObject var model: ShellModel
    let templates: [ShowStateView.Template]

    var body: some View {
        let pages = model.graphicPages.compactMap { p in templates.first { $0.id == p.templateId }.map { (p, $0) } }
        if !pages.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(pages, id: \.0.id) { page, t in
                    let lit = page.isOnAir(show: model.show, shown: model.shownPages)
                    let press = page.press(show: model.show, shown: model.shownPages)
                    let title = page.title(t)
                    Button { if let press { model.run(press) } } label: {
                        HStack(spacing: 6) {
                            Text(title).font(.system(size: 12, weight: .bold)).lineLimit(1).minimumScaleFactor(0.7)
                            Spacer(minLength: 4)
                            Text(GraphicControl.title(t)).font(.system(size: 9, weight: .heavy)).tracking(0.5)
                                .foregroundStyle(Color(BoardPalette.label))
                        }
                        .padding(.horizontal, 8).frame(maxWidth: .infinity, minHeight: 28).contentShape(Rectangle())
                    }
                    .buttonStyle(BoardButtonStyle(role: lit ? .onAir : .neutral, lit: lit))
                    .disabled(press.map { !model.may($0) } ?? true)
                    .help(lit ? "Take \(title) down" : "Put \(title) up")
                    .contextMenu { Button("Remove \(title)") { model.removePage(page.id) } }
                }
            }
            .padding(.bottom, 2)
        }
    }
}

/// The overlays, each on or off; the ticker's items typed.
struct OverlaysPane: View {
    @ObservedObject var model: ShellModel
    @State private var items = ""

    var body: some View {
        let visible = Set(model.status.visibleOverlays ?? model.show?.visibleOverlays ?? [])
        let overlays = model.show?.overlays ?? []
        let lines = TickerItems.of(items)
        VStack(alignment: .leading, spacing: 6) {
            if overlays.isEmpty {
                Text("No overlays in this show").font(.system(size: 13)).foregroundStyle(Color(BoardPalette.label))
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 74), spacing: 6)], spacing: 6) {
                    ForEach(overlays, id: \.self) { id in
                        let on = visible.contains(id)
                        RowButton(model: model, title: OverlayLabel.of(id),
                                  command: on ? .overlayHide(overlayId: id) : .overlayShow(overlayId: id), role: .onAir, lit: on)
                    }
                }
            }
            Text("Ticker, one item per line").font(.system(size: 10)).foregroundStyle(Color(BoardPalette.label))
            TextEditor(text: $items)
                .font(.system(size: 12)).scrollContentBackground(.hidden).padding(3)
                .frame(height: 54)
                .background(Color.black.opacity(0.3), in: .rect(cornerRadius: 5))
            HStack(spacing: 6) {
                RowButton(model: model, title: "SET TICKER", command: .tickerOverride(items: lines), role: .next, enabled: !lines.isEmpty)
                RowButton(model: model, title: "SHOW'S OWN", command: .tickerClearOverride)
            }
        }
    }
}

// MARK: - OUT

/// The outputs at the door: the show, the stream, the recording, the sound
/// that leaves; each stop armed. At the foot, what the board has to say
/// (`Notices`): always there, so nothing moves when it speaks.
struct OutColumn: View {
    @ObservedObject var model: ShellModel
    @Binding var armed: ArmedStops
    let notices: [BoardBanner]
    /// v0.4.46 row 14: the delay the next START STREAM uses, kept on this Mac.
    @AppStorage("operate.streamDelaySeconds") private var streamDelay = 0

    var body: some View {
        let t = model.telemetry, s = model.status
        let show = OperatorView.pick(telemetry: t.showState, status: s.showState)
        let running = show == "RUNNING"
        let stream = OperatorView.pick(telemetry: t.streamState, status: s.streamState)
        let rec = OperatorView.pick(telemetry: t.recordState, status: s.recordState)
        let streamOn = ["live", "starting", "reconnecting"].contains(stream ?? "")
        let recOn = ["recording", "starting", "held"].contains(rec ?? "")
        VStack(spacing: OperateLayout.gap) {
            ZonePanel(title: "SHOW") {
                let st = ShowStatus.of(show)
                OutLine(role: st.role, word: st.word, detail: "\(t.droppedFramesTotal ?? 0) dropped frames")
                ArmedButton(model: model, armed: $armed, title: running ? "STOP SHOW" : "START SHOW",
                            command: running ? .showStop(force: false) : .showStart, role: running ? .onAir : .next)
            }
            ZonePanel(title: "STREAM") {
                let o = OutputRole.of(stream)
                let behind = streamOn ? (s.streamDelaySeconds ?? 0) : 0
                TimelineView(.periodic(from: .now, by: 1)) { c in
                    let up = BannerTiles.liveFor(t.streamLiveSince, now: c.date)
                    let buffer = t.streamBufferMs.map { String(format: "buffer %.0f ms", $0) }
                    OutLine(role: o.role, word: o.word,
                            detail: [streamOn ? up : nil, StreamDelay.behind(behind), streamOn ? buffer : nil,
                                     streamOn ? nil : StreamDelay.finishing(t.streamDrainLeftMs)].compactMap { $0 }.joined(separator: " · "))
                }
                if let f = OperatorView.pick(telemetry: t.streamFailure, status: s.streamFailure) {
                    Text(f).font(.system(size: 11)).foregroundStyle(Color.ink(.fault)).lineLimit(2)
                }
                // v0.4.46 row 14: the delay is chosen before the stream goes
                // live; while it runs behind, DUMP stands apart from END STREAM.
                // One row, always: STOP REC stays put when the stream starts.
                Group {
                    if !streamOn {
                        DelayChoice(seconds: $streamDelay)
                    } else if behind > 0 {
                        RowButton(model: model, title: StreamDelay.dumpTitle(behind), command: .streamDump, role: .warning)
                            .help(StreamDelay.dumpHelp(behind))
                    } else {
                        Text("No delay").font(.system(size: 11, weight: .semibold)).foregroundStyle(Color(BoardPalette.label))
                    }
                }
                .frame(maxWidth: .infinity, minHeight: 24, maxHeight: 24, alignment: .leading)
                // v0.4.46 row 15: the last stream holds the destination
                // until its audience has seen the end.
                let finishing = !streamOn && StreamDelay.finishing(t.streamDrainLeftMs) != nil
                ArmedButton(model: model, armed: $armed, title: streamOn ? "END STREAM" : "START STREAM",
                            command: streamOn ? .streamStop : .streamStart(outputId: nil, delaySeconds: streamDelay), role: .onAir, lit: streamOn,
                            enabled: !finishing)
                    .help(StreamDelay.endHelp(behind) ?? (finishing ? "Ready once the audience has seen the end of the last stream." : ""))
            }
            ZonePanel(title: "RECORDING") {
                let o = OutputRole.of(rec)
                TimelineView(.periodic(from: .now, by: 1)) { c in
                    let time = BannerTiles.liveFor(t.recordLiveSince, now: c.date)
                    let free = t.recordSpaceMib.map { String(format: "%.0f GB free", $0 / 1024) }
                    let left = t.recordMinutesLeft.map { "\($0) min left" }
                    OutLine(role: o.role, word: o.word, detail: [recOn ? time : nil, free, recOn ? left : nil].compactMap { $0 }.joined(separator: " · "))
                }
                if let f = OperatorView.pick(telemetry: t.recordFailure, status: s.recordFailure) {
                    Text(f).font(.system(size: 11)).foregroundStyle(Color.ink(.fault)).lineLimit(2)
                }
                ArmedButton(model: model, armed: $armed, title: recOn ? "STOP REC" : "START REC",
                            command: recOn ? .recordStop : .recordStart(outputId: nil), role: .onAir, lit: recOn)
            }
            ZonePanel(title: "SOUND OUT") {
                let loud = LoudnessMeter(t)
                HStack(spacing: 8) {
                    Text("Loudness").font(.system(size: 11, weight: .semibold)).frame(width: 64, alignment: .leading)
                    GeometryReader { g in
                        ZStack(alignment: .leading) {
                            Capsule().fill(Color.white.opacity(0.08))
                            Capsule().fill(Color.ink(loud.role)).frame(width: g.size.width * (loud.level ?? 0))
                            if let m = loud.mark { Rectangle().fill(Color.white).frame(width: 2).offset(x: g.size.width * m - 1) }
                        }
                    }
                    .frame(height: 6)
                    Text(loud.caption).font(.system(size: 11, weight: .semibold, design: .monospaced)).frame(width: 66, alignment: .trailing)
                }
                .help(loud.value)
                HStack(spacing: 8) {
                    Text("Peak").font(.system(size: 11, weight: .semibold)).frame(width: 64, alignment: .leading)
                    LevelBar(dbfs: t.busPeakDbfs?["master"] ?? nil).frame(height: 6)
                    Text((t.busPeakDbfs?["master"] ?? nil).map { String(format: "%.1f dB", $0) } ?? "—")
                        .font(.system(size: 11, weight: .semibold, design: .monospaced)).frame(width: 66, alignment: .trailing)
                }
                HStack(spacing: 8) {
                    Text("Level").font(.system(size: 11, weight: .semibold)).frame(width: 64, alignment: .leading)
                    FaderView(model: model, bus: "master", title: "The program", readoutWidth: 66)
                }
            }
            NoticeList(notices: notices) { model.lastProblem = nil }
        }
    }
}

/// The notices, most urgent first, in the room that is left: every one, else
/// as many as fit and how many more there are.
struct NoticeList: View {
    let notices: [BoardBanner]
    let clear: () -> Void

    var body: some View {
        ViewThatFits(in: .vertical) {
            ForEach(Array((0...notices.count).reversed()), id: \.self) { n in
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(notices.prefix(n)) { NoticeRow(notice: $0, clear: clear) }
                    if let rest = Notices.rest(notices.count - n) {
                        Text(rest).font(.system(size: 11, weight: .semibold)).foregroundStyle(Color(BoardPalette.label)).padding(.leading, 10)
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

struct NoticeRow: View {
    let notice: BoardBanner
    let clear: () -> Void

    var body: some View {
        let refusal = notice.id == Notices.refusal
        let dark = notice.role == .warning || notice.role == .armed
        HStack(alignment: .top, spacing: 6) {
            VStack(alignment: .leading, spacing: 2) {
                Text(notice.title).font(.system(size: 13, weight: .heavy)).tracking(0.6).lineLimit(1).minimumScaleFactor(0.7)
                Text(notice.detail).font(.system(size: 11, weight: .medium)).lineLimit(3).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
            if refusal {
                Button(action: clear) { Image(systemName: "xmark").font(.system(size: 11, weight: .bold)).frame(width: 24, height: 24).contentShape(Rectangle()) }
                    .buttonStyle(.plain).help("Clear")
            }
        }
        .foregroundStyle(dark ? Color.black : .white)
        .padding(.horizontal, 10).padding(.vertical, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(notice.role == .warning ? Color.ink(.warning) : .fill(notice.role), in: .rect(cornerRadius: 8))
        .help(notice.detail)
    }
}

struct OutLine: View {
    let role: BoardRole
    let word: String
    let detail: String

    var body: some View {
        HStack(spacing: 8) {
            StateMark(role: role, size: 10)
            Text(word).font(.system(size: 15, weight: .heavy)).tracking(0.6).foregroundStyle(Color.ink(role)).lineLimit(1).fixedSize()
            Spacer(minLength: 4)
            Text(detail).font(.system(size: 11, weight: .semibold, design: .monospaced)).foregroundStyle(Color(BoardPalette.label))
                .lineLimit(1).minimumScaleFactor(0.6)
        }
    }
}

/// v0.4.46 row 14: how far behind the audience the next stream runs. One
/// press picks; the choice is kept for the next show.
struct DelayChoice: View {
    @Binding var seconds: Int

    var body: some View {
        HStack(spacing: 4) {
            Text("Delay").font(.system(size: 11, weight: .semibold)).frame(width: 40, alignment: .leading)
            ForEach(StreamDelay.choices, id: \.self) { c in
                Button { seconds = c } label: {
                    Text(StreamDelay.label(c)).font(.system(size: 11, weight: .heavy)).lineLimit(1)
                        .padding(.horizontal, 4).frame(minWidth: 34, minHeight: 22).contentShape(Rectangle())
                }
                .buttonStyle(BoardButtonStyle(role: .next, lit: seconds == c))
            }
            Spacer(minLength: 0)
        }
        .help("How far behind the audience runs: time to DUMP what must not air. Chosen before the stream starts.")
    }
}
