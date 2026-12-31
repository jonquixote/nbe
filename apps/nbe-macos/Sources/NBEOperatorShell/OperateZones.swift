import AppKit
import NBEClient
import NBEProtocol
import NBEShell
import SwiftUI

// The board's side columns, each two panels by when a hand needs them
// (v0.4.46 row 76). Left: the inputs, over what the scene in hand is made of.
// Right: the outputs and what needs the operator, over the library. Nothing in
// them scrolls, and none grows into another.

// MARK: - The left column

/// The microphone, the cameras, the guests and what is playing, each with its
/// own controls; below them the layers of the scene in hand.
struct LeftColumn: View {
    @ObservedObject var model: ShellModel
    let hands: ElementHands
    let layout: OperateLayout
    /// Files for a scene.
    let join: ([URL], InspectedScene, Slideshow.Use) -> Void
    /// A row in the hand, and what letting it go does.
    let sourcing: SourceDragFeed
    let put: (SourceDrag) -> Void
    /// A whole story is put together here (row 68).
    @Binding var story: Story
    let storyOpen: Bool
    let pick: (Int) -> Void
    let addStory: (_ next: Bool) -> Void
    let close: () -> Void
    @State private var links: [String: GuestLinkInfo] = [:]
    /// Principle 7: the operator's names for devices and guests, by source.
    @AppStorage(InputNames.storageKey) private var namesJSON = "{}"
    /// The row that is open while each is a line.
    @State private var open: String?
    /// Whether they are; nil until that was first asked.
    @State private var folded: Bool?

    var body: some View {
        let names = InputNames.decode(namesJSON)
        let rows = Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show, names: names)
        VStack(spacing: 0) {
            inputs(rows).frame(height: layout.inputs, alignment: .top).background(GlassTile())
            Group {
                if storyOpen {
                    StoryDesk(model: model, story: $story, pick: pick, add: addStory, close: close)
                } else {
                    ScenePane(model: model, hands: hands, inputs: rows, join: join)
                        .padding(.horizontal, 13).padding(.top, 9).padding(.bottom, 11)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        .background(GlassTile())
                }
            }
            .frame(height: layout.contentsFrame.height)
        }
    }

    /// A row for each input, its own sound at its foot, lit while it is on air
    /// or next.
    private func inputs(_ rows: [InputRow]) -> some View {
        let linked = Set(links.keys.map { "guest:\($0)" })
        let tight = InputFold.isTight(rows, links: linked, width: layout.side, height: layout.inputs)
        // Nothing folds away from under somebody who types in it.
        let typing = NSApp.keyWindow?.firstResponder is NSText
        let line = InputFold.lines(rows, links: linked, open: open, width: layout.side, height: layout.inputs)
        return VStack(spacing: 0) {
            // What the presenter reads, by what they say.
            HStack { Plate("INPUTS", size: 9.5); Spacer(); PrompterKey(model: model).padding(.trailing, -4) }
                .padding(.horizontal, 14).padding(.top, 5).frame(height: 24)
            if rows.isEmpty {
                Text("No inputs yet").font(.system(size: 13)).foregroundStyle(Color.faint)
                    .padding(14).frame(maxWidth: .infinity, alignment: .leading)
            }
            ForEach(rows) { row in
                InputRowView(model: model, row: row, sourcing: sourcing, put: put, fold: InputFold.row(row, tight: folded ?? tight, open: open), line: line,
                             toggle: { open = open == row.id ? nil : row.id },
                             link: links[String(row.id.dropFirst("guest:".count))], invite: invite, rename: { name in
                    namesJSON = InputNames.encode(
                        InputNames.renamed(InputNames.decode(namesJSON), id: row.id, to: name, defaultName: row.defaultName))
                })
                if row.id != rows.last?.id { Color.white.opacity(0.06).frame(height: 1).padding(.horizontal, 14).padding(.vertical, -0.5) }
            }
        }
        .onChange(of: [tight, typing], initial: true) { if !typing { folded = tight } }
        // An invite ends with the wait it was for.
        .onChange(of: (model.status.guests ?? []).map(\.guestId)) { was, now in
            for gone in was where !now.contains(gone) { links[gone] = nil }
        }
    }

    /// One press (v0.4.46 row 79): the show listens for the guest, and their
    /// invite is on the clipboard, to be sent.
    private func invite(_ guest: String, trusted: Bool) {
        open = "guest:\(guest)"
        links[guest] = nil
        Task {
            if model.status.guests?.contains(where: { $0.guestId == guest }) != true {
                model.run(.guestConnect(guestId: guest, whipUrl: GuestJoin.whipURL(guestId: guest, port: GuestJoin.port()),
                                        name: InputNames.decode(namesJSON)["guest:\(guest)"]))
            }
            if let r = await model.request(.guestLink(guestId: guest, trusted: trusted)), r.ok,
               let info = try? r.data?.decode(GuestLinkInfo.self) {
                links[guest] = info
                GuestLinkLine.copy(info)
            }
        }
    }
}

struct InputRowView: View {
    @ObservedObject var model: ShellModel
    let row: InputRow
    let sourcing: SourceDragFeed
    let put: (SourceDrag) -> Void
    let fold: InputFold.Row
    /// How high it is as a line.
    var line = 51.0
    let toggle: () -> Void
    let link: GuestLinkInfo?
    /// The guest, and whether they may learn this Mac's address.
    let invite: (String, Bool) -> Void
    let rename: (String) -> Void
    @State private var editing = false
    @State private var draft = ""
    @FocusState private var focused: Bool

    private var symbol: String {
        switch row.kind {
        case .microphone: row.role == .muted ? "mic.slash.fill" : "mic.fill"
        case .camera: "video.fill"
        case .guest: row.muted ? "person.crop.circle.badge.xmark" : "person.crop.circle"
        case .page: "globe"
        case .screen: "macwindow"
        case .sound: "speaker.wave.2.fill"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if fold == .line {
                HStack(spacing: 8) {
                    who
                    if row.kind == .camera { device } else { Spacer(minLength: 0) }
                    ViewThatFits(in: .horizontal) {
                        short(both: true)
                        short(both: false)
                    }
                    turn
                }
            } else { whole }
        }
        .padding(.leading, 14).padding(.trailing, 11).padding(.top, fold == .line ? 0 : 9).padding(.bottom, fold == .line ? 3 : 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .frame(height: fold == .line ? line : nil)
        .background { RowGlass(line: row.line, light: row.light, cut: Cut(inset: 4, radius: 7, rise: 4, thickness: 2.5, side: 10)) }
    }

    /// Opens the row, or shuts it, while there is room for a line of each.
    @ViewBuilder private var turn: some View {
        if fold != .whole, !InputFold.hasMore(row) {
            Color.clear.frame(width: 20, height: 27)
        } else if fold != .whole {
            Button(action: toggle) {
                Image(systemName: fold == .open ? "chevron.down" : "chevron.right").font(.system(size: 10, weight: .bold))
                    .foregroundStyle(Color.faint).frame(width: 20, height: 27).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(fold == .open ? "Close \(row.name)" : "More of \(row.name)")
            .accessibilityLabel(fold == .open ? "Close \(row.name)" : "More of \(row.name)")
        }
    }

    /// What a hand may need of it at any moment, on its line.
    @ViewBuilder private func short(both: Bool) -> some View {
        switch row.kind {
        case .microphone: voice(talk: both)
        case .guest where row.fader != nil: voice(talk: both)
        case .guest where row.waits && !both:
            Button { copyInvite(String(row.id.dropFirst("guest:".count))) } label: { KeyWord("COPY") }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).help("Copy the invite again")
        case .page:
            if let page { WebPageSoundKey(model: model, line: page) }
        default: controls
        }
    }

    private var whole: some View {
        VStack(alignment: .leading, spacing: 6) {
            // The name is always read: where it and the keys do not both
            // fit, the keys go under it.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    who
                    if row.kind == .camera { device } else { Spacer(minLength: 4) }
                    controls
                    turn
                }
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 8) {
                        who
                        Spacer(minLength: 4)
                        turn
                    }
                    controls.padding(.leading, 29)
                }
            }
            if row.kind == .microphone {
                HStack(spacing: 4) {
                    device
                    if let mic = row.device, !InputDevices.sound(mic).isEmpty { MicSoundKey(model: model, mic: mic) }
                }
                .padding(.leading, 29)
            }
            if let bus = row.fader {
                FaderView(model: model, bus: bus, title: row.name).padding(.leading, 29)
            }
            if row.kind == .guest, row.fader != nil {
                GuestWordsField(model: model, guestId: String(row.id.dropFirst("guest:".count)), name: row.name).padding(.leading, 29)
            }
            if let device = row.device, let (words, trouble) = InputDevices.note(device) {
                Text(words).font(.system(size: 10.5, weight: .medium)).foregroundStyle(trouble ? Color.core(.orange) : Color.faint)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 29)
            }
            if row.waits, let link {
                GuestLinkLine(link: link)
            }
            if row.kind == .page { WebAddressLine(model: model, row: row) }
            if let line = page, row.kind == .page || !WebPages.empty(line) {
                WebPageSound(model: model, row: row, line: line)
            }
        }
    }

    /// The open web page or screen share the row stands for.
    private var page: BrowserLine? {
        guard row.kind == .page || row.kind == .screen else { return nil }
        return model.telemetry.browsers?.first { $0.browserId == WebPages.id(of: row) }
    }

    /// The mark takes the state's colour; quiet states leave it grey.
    private var lamp: Lamp? {
        switch row.role {
        case .neutral, .preparing: nil
        default: Lamp.of(row.role)
        }
    }

    /// Its mark and its name: what a hand takes hold of to carry it onto a
    /// monitor or into a scene (v0.4.46 row 64).
    @ViewBuilder private var who: some View {
        Group {
            if let source = SourceDrag.source(of: row), model.may(.rundownAdd(.scene(""), before: nil)) {
                named.contentShape(Rectangle())
                    .modifier(Draggable(feed: sourcing, may: !editing, held: { SourceDrag(source: source, at: $0) }, drop: put))
            } else { named }
        }
        .modifier(Dots(corner: .bottomTrailing, room: EdgeInsets()) { naming })
    }

    private var named: some View {
        HStack(spacing: 9) {
            Mark(symbol, size: 15, strength: row.role == .done ? 0.5 : 1, lamp: lamp).frame(width: 20)
            VStack(alignment: .leading, spacing: 1) {
                name
                Text(row.detail).font(.system(size: 10, weight: .medium)).foregroundStyle(lamp.map(Color.core) ?? Color.faint).lineLimit(1)
            }
            // Room for a plain name; a longer one takes what there is.
            .frame(minWidth: 0, idealWidth: 84, alignment: .leading)
        }
    }

    /// Which camera or microphone it is: apart from what is carried, so that a
    /// click on it is never the start of a drag (v0.4.46 row 74).
    @ViewBuilder private var device: some View {
        if let device = row.device, let all = model.show?.devices {
            DeviceField(model: model, input: device, all: all)
        } else { Spacer(minLength: 0) }
    }

    /// Principle 7: the name renames in place (a double click, or the
    /// menu); Return keeps it, Escape leaves it as it was. No dialog.
    @ViewBuilder private var name: some View {
        if editing {
            TextField(row.defaultName ?? "", text: $draft)
                .textFieldStyle(.plain).font(.system(size: 13, weight: .semibold))
                .focused($focused)
                .onAppear { focused = true }
                .onSubmit { rename(draft); editing = false }
                .onExitCommand { editing = false }
        } else {
            Text(row.name).font(.system(size: 13, weight: .semibold)).foregroundStyle(Color.etched).lineLimit(1)
                .onTapGesture(count: 2) { startRename() }
                .help(SourceDrag.source(of: row) != nil ? "Drag \(row.name) onto a monitor or a scene. Double-click to rename"
                      : row.defaultName == nil ? row.name : "Double-click to rename")
                .contextMenu { naming }
        }
    }

    @ViewBuilder private var naming: some View {
        if row.kind == .guest, row.fader != nil || row.waits {
            let g = String(row.id.dropFirst("guest:".count))
            Group {
                Button("Copy a New Invite") { invite(g, false) }
                trusted(g)
            }
            .disabled(!model.may(.guestLink(guestId: g)))
            Divider()
            if row.fader != nil, !row.backstage {
                let back = ShellCommand.guestBackstage(guestId: g, backstage: true)
                Button("Send Backstage: Nobody Hears Them") { model.run(back) }
                    .disabled(!model.may(back) || model.status.viewSources?.contains(row.id) == true)
                Divider()
            }
            if row.fader != nil {
                Menu("Words for \(row.name)\u{2019}s Screen") {
                    GuestCards(model: model, guestId: g)
                    if GuestWords.now(g, status: model.status) != nil {
                        Divider()
                        Button("Take It Off Their Screen") { model.run(GuestWords.away(g)) }
                    }
                }
                .disabled(!model.may(GuestWords.away(g)))
                Divider()
            }
        }
        if let plain = row.defaultName {
            Button("Rename") { startRename() }
            if plain != row.name { Button("Call it \(plain) again") { rename("") } }
        }
    }

    private func startRename() {
        guard row.defaultName != nil else { return }
        draft = row.name
        editing = true
    }

    @ViewBuilder private var controls: some View {
        switch row.kind {
        case .microphone: voice()
        case .camera:
            EmptyView()
        case .guest:
            let g = String(row.id.dropFirst("guest:".count))
            if row.waits {
                HStack(spacing: 6) {
                    Button { copyInvite(g) } label: { KeyWord("COPY INVITE") }
                        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).disabled(!model.may(.guestLink(guestId: g)))
                        .help("The invite is on the clipboard already. Press to have it there again")
                    RowButton(model: model, title: "CANCEL", command: .guestDisconnect(guestId: g), tip: "Stop waiting for \(row.name). Their invite lets nobody in any more")
                }
            } else if row.fader != nil {
                // What ends the guest's call stands apart (principle 10).
                HStack(spacing: 6) {
                    RowButton(model: model, title: "DROP", command: .guestDisconnect(guestId: g), role: .live, tip: "End the call with \(row.name)")
                    voice()
                }
            } else {
                HStack(spacing: 0) {
                    Button { invite(g, false) } label: { KeyWord("INVITE") }
                        .buttonStyle(BoardButtonStyle(role: .next, lit: false))
                        .help("Make an invite for \(row.name) and copy it, to be sent to them. They need a web browser, and no password")
                    Menu { trusted(g) } label: {
                        Image(systemName: "chevron.down").font(.system(size: 9, weight: .bold)).foregroundStyle(Color.faint).frame(width: 20, height: 27).contentShape(Rectangle())
                    }
                    .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
                    .help("Another way to invite \(row.name)").accessibilityLabel("Another way to invite")
                }
                .disabled(!model.may(.guestLink(guestId: g)))
            }
        case .page:
            if let page { WebPageKeys(model: model, line: page) }
        case .screen:
            ScreenShareKeys(model: model, row: row, line: page)
        case .sound:
            if let asset = row.asset {
                RowButton(model: model, title: "STOP", command: .soundboardStop(assetId: asset), role: .live)
            }
        }
    }

    /// The keys of the microphone, or of a guest who is there: talk to them
    /// off the air (row 11), and mute.
    private func voice(talk: Bool = true) -> some View {
        HStack(spacing: 0) {
            if row.kind == .microphone {
                if talk, model.status.guests?.isEmpty == false {
                    TalkKeyView(model: model, title: "TALK ALL", guestId: nil, to: "every guest")
                }
                MuteKeyView(model: model, id: MuteHold.mic, name: "the microphone", muted: row.muted,
                            command: .audioBusMute(bus: "mic", muted: !row.muted), key: "M")
            } else {
                let g = String(row.id.dropFirst("guest:".count))
                if talk { TalkKeyView(model: model, title: "TALK", guestId: g, to: row.name) }
                GuestHeardKey(model: model, row: row, guestId: g)
            }
        }
        .fixedSize()
    }

    /// The invite that was made, else a new one: a board begun again has none.
    private func copyInvite(_ guest: String) {
        if let link, GuestInvite.again(link) { GuestLinkLine.copy(link) } else { invite(guest, false) }
    }

    /// Row 19: a press invites with this Mac's address hidden; a trusted guest
    /// (direct, faster) is the menu's, never the press's.
    @ViewBuilder private func trusted(_ guest: String) -> some View {
        Button("Invite Someone You Trust: faster, and they learn this Mac's address") { invite(guest, true) }
    }
}

/// The device a camera or the microphone has, by its name (v0.4.46 rows 39 and
/// 74): a field that any click opens, with the others in it. The one that is on
/// stays on until the chosen one is there.
struct DeviceField: View {
    @ObservedObject var model: ShellModel
    let input: Devices.Input
    let all: Devices

    var body: some View {
        Menu { choices } label: {
            HStack(spacing: 6) {
                Text(InputDevices.label(input)).font(.system(size: 11.5, weight: .medium)).lineLimit(1).truncationMode(.tail)
                Spacer(minLength: 0)
                Image(systemName: "chevron.up.chevron.down").font(.system(size: 8.5, weight: .bold)).foregroundStyle(Color.faint)
            }
            .foregroundStyle(Color.etched)
            .padding(.horizontal, 9).frame(height: 24)
            .background(Slot()).contentShape(Rectangle())
        }
        .menuStyle(.button).buttonStyle(.plain)
        .menuIndicator(.hidden)
        .contextMenu { choices }
        .frame(minWidth: 70, idealWidth: 90, maxWidth: .infinity)
        .disabled(!model.may(.inputSet(input: input.input, device: "auto")))
        .help("\(InputDevices.label(input)). Click for another: this one stays on until the other is there")
    }

    private var choices: some View {
        ForEach(InputDevices.menu(input, all), id: \.first!.id) { section in
            Section {
                ForEach(section) { choice in
                    Toggle(choice.title, isOn: Binding(get: { choice.on }, set: { _ in model.run(choice.command) }))
                }
            }
        }
    }
}

/// How the microphone sounds (v0.4.46 row 79): a key of its own beside the
/// microphone's name, and all three settings in sight behind it, each a row of
/// keys of which one is lit.
struct MicSoundKey: View {
    @ObservedObject var model: ShellModel
    let mic: Devices.Input
    @State private var open = false

    var body: some View {
        Button { open.toggle() } label: { KeyWord("VOICE").frame(height: 24) }
            .buttonStyle(BoardButtonStyle(role: .neutral, lit: open, inset: 3))
            .help("How you sound: the hiss, the tone, and how even your voice is")
            .popover(isPresented: $open, arrowEdge: .trailing) { MicSoundPanel(model: model, mic: mic).padding(14) }
    }
}

struct MicSoundPanel: View {
    @ObservedObject var model: ShellModel
    let mic: Devices.Input

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("How you sound").font(.system(size: 13, weight: .semibold)).foregroundStyle(Color.etched)
            ForEach(InputDevices.sound(mic)) { part in
                VStack(alignment: .leading, spacing: 3) {
                    Plate(part.title, size: 9)
                    HStack(spacing: 0) {
                        ForEach(part.choices) { c in
                            Button { model.run(c.command) } label: {
                                Text(c.title).font(.system(size: 12, weight: .semibold)).lineLimit(1).frame(width: 104, height: 30).contentShape(Rectangle())
                            }
                            .buttonStyle(BoardButtonStyle(role: .onAir, lit: c.on))
                            .disabled(!model.may(c.command))
                            .accessibilityAddTraits(c.on ? .isSelected : [])
                        }
                    }
                }
            }
        }
        .fixedSize()
    }
}

/// A TALK key (v0.4.46 row 11; `TalkKey`): hold to talk while held, tap to
/// keep talking, tap again to stop. Lit while the mic talks to its guest
/// (every guest, for TALK ALL). Orange: the mic is off the air while it talks.
struct TalkKeyView: View {
    @ObservedObject var model: ShellModel
    let title: String
    /// The guest it talks to; nil for every guest.
    let guestId: String?
    /// Who that is, in the IN column's words.
    let to: String
    @State private var pressedAt: Date?
    @State private var wasLit = false
    @State private var hovering = false

    var body: some View {
        let lit = TalkKey.lit(model.status.talkback, guestId: guestId)
        let enabled = model.may(.audioTalkback(on: true, guestId: guestId))
        let light = GlassLight.key(.warning, lit: lit)
        KeyWord(title, held: "hold to talk")
            .padding(.horizontal, 8)
            .foregroundStyle(Color(light.ink))
            .opacity(enabled ? 1 : 0.36)
            .background(GlassTile(light: light, cut: .key, pressed: pressedAt != nil, hovering: hovering && enabled, hint: .orange))
            .onHover { hovering = $0 }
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
            .help(lit ? "Talking to \(to), off the air. Tap to stop" : "Talk with \(to), off the air: hold to talk, tap to keep talking")
            .accessibilityAddTraits(.isButton)
    }
}

/// A MUTE key (v0.4.46 row 52; `MuteHold`): tap to mute or to open, hold to do
/// it for a moment. Its word is the one it was pressed for until it is let go.
struct MuteKeyView: View {
    @ObservedObject var model: ShellModel
    let id: String
    let name: String
    let muted: Bool
    let command: ShellCommand
    /// The keyboard's, where there is one.
    var key: String?
    @State private var pressedFor: Bool?

    var body: some View {
        let muted = pressedFor ?? muted
        return Button {} label: { KeyWord(muted ? "UNMUTE" : "MUTE", held: key == nil ? nil : muted ? "hold to speak" : "hold to cough") }
            .buttonStyle(BoardButtonStyle(role: .warning, lit: muted, down: { press($0) }))
            .disabled(!model.may(command))
            .help(model.may(command) ? MuteHold.help(name, muted: muted, key: key) : model.why(command))
            .accessibilityAction {
                press(true)
                press(false)
            }
            // Its release is not heard once it is gone or may not be pressed.
            .onDisappear { press(false) }
            .onChange(of: model.may(command)) { _, may in if !may { press(false) } }
    }

    private func press(_ down: Bool) {
        pressedFor = down ? muted : nil
        model.muteKey(id, [command], down: down)
    }
}

/// Whether a guest is heard (v0.4.46 row 92). LET IN while they are backstage,
/// and MUTE in its place once they are in the show. The one key becomes the
/// other under the hand, by a press or by a take that shows them; it stays lit
/// and does nothing for a moment first, so that a second click does not mute
/// whom the first let in.
struct GuestHeardKey: View {
    @ObservedObject var model: ShellModel
    let row: InputRow
    let guestId: String
    @State private var turning: Task<Void, Never>?

    var body: some View {
        let enter = ShellCommand.guestBackstage(guestId: guestId, backstage: false)
        HStack(spacing: 0) {
            if row.backstage || turning != nil {
                Button { if row.backstage { model.run(enter) } } label: { KeyWord("LET IN") }
                    .buttonStyle(BoardButtonStyle(role: .next, lit: !row.backstage))
                    .disabled(row.backstage && !model.may(enter))
                    .help(row.backstage && !model.may(enter) ? model.why(enter)
                          : "Backstage: nobody hears \(row.name). Press to have them heard now; put on the View, they are heard by themselves")
            } else {
                MuteKeyView(model: model, id: row.id, name: row.name, muted: row.muted,
                            command: .guestMute(guestId: guestId, muted: !row.muted))
            }
        }
        .onChange(of: row.backstage) { _, backstage in
            turning?.cancel()
            turning = backstage ? nil : Task {
                try? await Task.sleep(for: .milliseconds(600))
                if !Task.isCancelled { turning = nil }
            }
        }
    }
}

/// The cards of a menu, each sent by its press (v0.4.46 row 93).
struct GuestCards: View {
    @ObservedObject var model: ShellModel
    let guestId: String

    var body: some View {
        ForEach(GuestWords.cards, id: \.self) { card in
            Button(card) { if let go = GuestWords.send(card, to: guestId) { model.run(go) } }
        }
    }
}

/// What stands on a guest's own page, and what can be put there (v0.4.46 row
/// 93): a press opens the cards, one more sends one, and they are read at once.
struct GuestWordsField: View {
    @ObservedObject var model: ShellModel
    let guestId: String
    let name: String
    @State private var writes = false
    @State private var draft = ""

    var body: some View {
        let now = GuestWords.now(guestId, status: model.status)
        HStack(spacing: 4) {
            Menu {
                GuestCards(model: model, guestId: guestId)
                Divider()
                Button("Write Something Else\u{2026}") { draft = now.map { GuestWords.cards.contains($0) ? "" : $0 } ?? ""; writes = true }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "text.bubble").font(.system(size: 10)).foregroundStyle(Color.faint)
                    Text(now ?? "Words for \(name)\u{2019}s screen").font(.system(size: 11.5, weight: .medium)).lineLimit(1).truncationMode(.tail)
                        .foregroundStyle(now == nil ? Color.faint : Color.etched)
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.up.chevron.down").font(.system(size: 8.5, weight: .bold)).foregroundStyle(Color.faint)
                }
                .padding(.horizontal, 9).frame(height: 24)
                .background(Slot()).contentShape(Rectangle())
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
            .help(now.map { "On \(name)\u{2019}s screen: \($0)" } ?? "What you choose is on \(name)\u{2019}s own screen at once. The viewers do not see it")
            .popover(isPresented: $writes, arrowEdge: .trailing) { writing.padding(14).frame(width: 320) }
            if now != nil {
                Button { model.run(GuestWords.away(guestId)) } label: {
                    Image(systemName: "xmark").font(.system(size: 9, weight: .bold)).foregroundStyle(Color.faint).frame(width: 24, height: 24).contentShape(Rectangle())
                }
                .buttonStyle(.plain).help("Take it off \(name)\u{2019}s screen").accessibilityLabel("Take it off \(name)\u{2019}s screen")
            }
        }
        .disabled(!model.may(GuestWords.away(guestId)))
    }

    private var writing: some View {
        HStack(spacing: 8) {
            TextField("Words for \(name)\u{2019}s screen", text: $draft).font(.system(size: 13)).glassField().onSubmit(sendDraft)
            Button(action: sendDraft) { KeyWord("SEND") }
                .buttonStyle(BoardButtonStyle(role: .next, lit: false)).disabled(GuestWords.send(draft, to: guestId) == nil)
        }
    }

    private func sendDraft() {
        if let go = GuestWords.send(draft, to: guestId) { model.run(go) }
        writes = false
    }
}

/// What is on the clipboard for a guest, said once where it was asked for: the
/// invite itself is never shown and never logged.
struct GuestLinkLine: View {
    let link: GuestLinkInfo

    var body: some View {
        Text(GuestInvite.words(link)).lineLimit(1).font(.system(size: 10.5, weight: .medium)).foregroundStyle(Color.faint)
            .padding(.leading, 29)
    }

    static func copy(_ link: GuestLinkInfo) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(GuestJoin.inviteURL(guestId: link.guestId, token: link.token, origin: GuestJoin.origin()), forType: .string)
    }
}

/// A level fader (sheet 2 A1): a thin track, the knob at the level, a tick
/// at 0 dB, the level in plain dB beside it. A drag moves the knob from
/// where it is (a click alone changes nothing); a double click sets 0 dB.
/// No dialog, no menu: the hand on it is the control.
/// What a fader says, and, away from where it usually stands, the key that
/// puts it back there (v0.4.46 row 79).
struct FaderReadout: View {
    let text: String
    let away: Bool
    let width: Double
    let help: String
    let back: () -> Void

    var body: some View {
        if away {
            Button(action: back) { words.background(Slot()).contentShape(Rectangle()) }
                .buttonStyle(.plain).help(help).accessibilityLabel("\(text). \(help)")
        } else { words }
    }

    private var words: some View {
        HStack(spacing: 3) {
            if away { Image(systemName: "arrow.uturn.backward").font(.system(size: 7.5, weight: .bold)).foregroundStyle(Color.faint) }
            Spacer(minLength: 0)
            Text(text).font(.system(size: 10.5, weight: .medium, design: .monospaced)).foregroundStyle(Color.etched).lineLimit(1).fixedSize()
        }
        .padding(.horizontal, 5).frame(width: width, height: 18)
    }
}

struct FaderView: View {
    @ObservedObject var model: ShellModel
    let bus: String
    let title: String
    var readoutWidth: Double = 66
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
        let enabled = model.may(.level(bus, gainDb: 0))
            && (ownItem == nil || model.may(.audioSceneLevel(itemId: ownItem ?? "", gainDb: nil)))
        HStack(spacing: 8) {
            GeometryReader { g in
                let w = g.size.width
                let x = w * Fader.position(dB: db)
                ZStack(alignment: .leading) {
                    FaderGroove(to: x)
                    Rectangle().fill(Color.white.opacity(0.4)).frame(width: 1, height: 9).offset(x: w * Fader.position(dB: 0) - 0.5)
                    Knob().frame(width: 9, height: 15).offset(x: x - 4.5)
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
            FaderReadout(text: Fader.readout(db), away: abs(db) > 0.05, width: readoutWidth, help: "Back to 0 dB") {
                held = 0
                send(0)
                letGo()
            }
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
    case sounds, media, graphics, overlays, routines, chat

    var title: String {
        switch self {
        case .media: "Media"
        case .sounds: "Sounds"
        case .graphics: "Graphics"
        case .overlays: "Overlays"
        case .routines: "Routines"
        case .chat: "Chat"
        }
    }
}

extension LibraryTab {
    /// The words side by side in a column so wide, as large as it lets them
    /// be: in two rows where one would make them too small to read. Each key
    /// is as wide as its word, and what is left over is shared.
    static func rows(_ width: Double) -> [[LibraryTab]] {
        let all = allCases
        return width >= OutPlan.narrow ? [all] : [Array(all.prefix(3)), Array(all.dropFirst(3))]
    }
    static func letters(_ width: Double) -> Double { rows(width).map { max(9, size($0, width)) }.min()! }
    /// The glass at each side of a word.
    static func inset(_ row: [LibraryTab], _ width: Double) -> Double {
        max(2, (width - 2 * edge - words(row, letters(width))) / Double(2 * row.count))
    }

    static let edge = 6.0
    private static func size(_ row: [LibraryTab], _ width: Double) -> Double {
        min(11.5, 11.5 * (width - 2 * edge - Double(2 * row.count) * 6) / words(row, 11.5))
    }
    private static func words(_ row: [LibraryTab], _ size: Double) -> Double {
        let font = NSFont.systemFont(ofSize: size, weight: .semibold)
        return row.reduce(0) { $0 + ($1.title as NSString).size(withAttributes: [.font: font]).width }
    }
}

/// The library: one panel, a switcher on top (Logic Pro's way). A sound
/// played from here shows above, in IN, while it plays.
struct LibraryPanel: View {
    @ObservedObject var model: ShellModel
    let width: Double
    let holding: GraphicDragFeed
    let drop: (GraphicDrag) -> Void
    let sourcing: SourceDragFeed
    let put: (SourceDrag) -> Void
    /// A video or a picture is pressed, or files are let go over it.
    let cue: (AddSource) -> Void
    let bring: ([URL]) -> Void
    /// Breaking news is typed here (row 35), over whatever the library shows.
    @Binding var breaking: Breaking
    @Binding var breakingOpen: Bool
    let viewItem: String?
    let previewOn: Bool
    let goBreaking: () -> Void
    /// Something is looked for by its name (row 82), in the same place.
    @Binding var search: Search?
    let found: () -> [Found]
    let shots: [String: CGImage]
    let take: (Found) -> Void
    @AppStorage("operate.library") private var stored = LibraryTab.sounds.rawValue
    @AppStorage(InputNames.storageKey) private var namesJSON = "{}"
    /// The routine that is open to be made.
    @State private var routine: String? = boardFixture ? UserDefaults.standard.string(forKey: "fixture.routine") : nil

    private var tab: LibraryTab { LibraryTab(rawValue: stored) ?? .sounds }

    var body: some View {
        let inputs = Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show, names: InputNames.decode(namesJSON))
        let foot = RoutineDesk.foot(model.show?.routines, show: model.show, inputs: inputs)
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                ForEach(LibraryTab.rows(width), id: \.self) { row in
                    HStack(spacing: 0) {
                        ForEach(row, id: \.self) { t in
                            Button { (stored, breakingOpen, search) = (t.rawValue, false, nil) } label: {
                                Text(t.title).font(.system(size: LibraryTab.letters(width), weight: .semibold)).lineLimit(1).fixedSize()
                                    .frame(minHeight: LibraryTab.rows(width).count > 1 ? 26 : 32).contentShape(Rectangle())
                            }
                            .buttonStyle(BoardButtonStyle(role: .neutral, lit: tab == t && !breakingOpen && search == nil, acts: true, inset: LibraryTab.inset(row, width)))
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity).frame(height: OutPlan.libraryKeys(width) - LibraryTab.edge).padding(.top, LibraryTab.edge)
            if let looking = search {
                FindDesk(model: model, search: Binding { search ?? looking } set: { if search != nil { search = $0 } }, all: found(), shots: shots,
                         sourcing: sourcing, put: put, take: take) { search = nil }
            } else if breakingOpen {
                BreakingDesk(model: model, breaking: $breaking, viewItem: viewItem, previewOn: previewOn, go: goBreaking) { breakingOpen = false }
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    // These count what fits, so they are given all the room.
                    switch tab {
                    case .media: MediaPane(model: model, sourcing: sourcing, put: put, cue: cue, bring: bring).layoutPriority(1)
                    case .sounds: SoundsPane(model: model).layoutPriority(1)
                    case .graphics: GraphicsPane(model: model, holding: holding, drop: drop).layoutPriority(1)
                    case .overlays: OverlaysPane(model: model).layoutPriority(1)
                    case .routines: RoutinesPane(model: model, inputs: inputs, open: $routine).layoutPriority(1)
                    case .chat: ChatPane(model: model, chat: model.chat, holding: holding, drop: drop).layoutPriority(1)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 13).padding(.top, 11).padding(.bottom, foot == nil ? 11 : 5)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).clipped()
            }
            // Whatever the library shows: what goes by itself, and the press that stops it.
            if let foot {
                RoutineFoot(model: model, foot: foot) { made in
                    (stored, breakingOpen, search) = (LibraryTab.routines.rawValue, false, nil)
                    routine = made
                }
            }
        }
        .background(GlassTile(light: breakingOpen ? .within(.red) : .dark))
        // Asked for from elsewhere, as the chat is by the top bar.
        .onChange(of: stored) { (breakingOpen, search) = (false, nil) }
    }
}

/// The show's sounds, as many as there is room for: the fader and STOP ALL
/// are always there, and the Soundboard has every sound.
struct SoundsPane: View {
    @ObservedObject var model: ShellModel

    /// The fader's row, the keys' and the space above each.
    private static let foot = 78.0

    var body: some View {
        let sounds = model.show?.sounds ?? []
        let playing = Set((model.telemetry.soundboardVoices ?? []).map(\.assetId))
        if sounds.isEmpty {
            Text("No sounds in this show").font(.system(size: 13)).foregroundStyle(Color.faint)
        } else {
            GeometryReader { g in
                let shown = SoundTiles.shown(sounds.count, in: Double(g.size.height) - Self.foot)
                VStack(alignment: .leading, spacing: 9) {
                    LazyVGrid(columns: [GridItem(.flexible(), spacing: 0), GridItem(.flexible(), spacing: 0)], spacing: 0) {
                        ForEach(sounds.prefix(shown), id: \.self) { SoundTile(model: model, asset: $0, on: playing.contains($0)) }
                        if shown < sounds.count { OpenSoundboardButton(more: sounds.count - shown) }
                    }
                    HStack(spacing: 8) {
                        SceneScopeKey(model: model)
                        FaderView(model: model, bus: "sfx", title: "All sounds", sceneItem: model.status.viewItem)
                    }
                    HStack(spacing: 6) {
                        RowButton(model: model, title: "STOP ALL", command: .soundboardStopAll, role: .live, enabled: !playing.isEmpty)
                        Spacer(minLength: 0)
                        OpenSoundboardButton()
                    }
                }
            }
        }
    }
}

private struct SoundTile: View {
    @ObservedObject var model: ShellModel
    let asset: String
    let on: Bool
    @Environment(\.sayMissing) private var sayMissing

    var body: some View {
        let missing = MissingFiles.of(asset, model.show)
        let press = { if let missing { sayMissing(missing) } else if model.may(.soundboardPlay(assetId: asset)) { model.run(.soundboardPlay(assetId: asset)) } }
        Button(action: press) {
            HStack(spacing: 6) {
                if missing != nil { StateMark(role: .fault, size: 9) } else { Image(systemName: on ? "speaker.wave.2.fill" : "play.fill").font(.system(size: 9.5)) }
                VStack(alignment: .leading, spacing: 1) {
                    Text(SoundName.of(asset)).font(.system(size: 12, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.7)
                    if missing != nil { Text("missing").font(.system(size: 9.5, weight: .medium)).foregroundStyle(Color.ink(.fault)) }
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 2).frame(maxWidth: .infinity, minHeight: SoundTiles.height).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: on ? .onAir : .neutral, lit: on))
        .disabled(!model.may(.soundboardPlay(assetId: asset)))
        .help(missing.map { MissingFiles.words($0) } ?? "Play \(SoundName.of(asset))")
        .contextMenu { SlotLines(kept: .sound(asset)) }
        .modifier(SlotCarried(kept: .sound(asset), name: SoundName.of(asset), click: press))
        .modifier(Dots { SlotLines(kept: .sound(asset)) })
    }
}

/// What the library's fader moves (v0.4.46 row 17), in the label's place.
/// EVERY SCENE: every scene's level. THIS SCENE: the scene on the air has its
/// own, and the fader moves it alone. Turned to THIS SCENE it keeps the level
/// heard as its own (nothing jumps); turned back it goes to every scene's.
struct SceneScopeKey: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let every = model.status.audioBuses?["sfx"]?.gainDb ?? 0
        let levels = model.status.libraryLevels
        let view = model.status.viewItem
        let own = LibraryLevel.ownItem(viewItem: view, levels: levels) != nil
        let command = LibraryLevel.toggle(everyScene: every, viewItem: view, levels: levels)
        let turn = Binding(get: { !own }, set: { every in
            if every == own, case .audioSceneLevel(let item, let db)? = command { model.setSceneLevel(itemId: item, gainDb: db) }
        })
        ReachSwitch(every: turn, this: view == nil ? "Nothing is on the air" : "The fader moves the level of the scene on the air alone",
                    all: "The fader moves the level of every scene")
            .disabled(command.map { !model.may($0) } ?? true)
    }
}

/// One template at a time: its name picked on top and its fields; SHOW puts
/// it up over every scene, the key under it gives it to the scene in the
/// Preview, to come in with it and go with it (v0.4.46 row 34).
struct GraphicsPane: View {
    @ObservedObject var model: ShellModel
    let holding: GraphicDragFeed
    let drop: (GraphicDrag) -> Void
    @State private var text: [String: String] = [:]
    @State private var chosen: String?
    @AppStorage("operate.previewOn") private var previewOn = true
    @AppStorage(GraphicsPane.timedKey) private var timed = false

    static let timedKey = "operate.graphicTimed"
    /// Long enough to read a name and a role twice.
    static let time = 8.0

    private var templates: [ShowStateView.Template] { (model.show?.templates ?? []).filter { $0.kind != "ticker" } }

    var body: some View {
        if templates.isEmpty {
            Text("No graphics in this show").font(.system(size: 13)).foregroundStyle(Color.faint)
        } else {
            let t = templates.first { $0.id == chosen } ?? templates[0]
            let onAir = GraphicControl.onAir(t, show: model.show)
            let seconds = timed ? Self.time : nil
            let viewItem = model.monitors.view
            let previewItem = model.ahead.preview
            let home = GraphicHome.of(show: model.show, viewItem: viewItem, previewItem: previewItem, previewOn: previewOn)
            let kept = model.graphicPages.filter { p in templates.contains { $0.id == p.templateId } }.count
            GeometryReader { g in
                let plan = GraphicsPlan.of(kept: kept, fields: GraphicControl.fields(t).count, height: g.size.height)
                VStack(alignment: .leading, spacing: plan.gap) {
                    KeptGraphics(model: model, holding: holding, drop: drop, templates: templates, viewItem: viewItem, previewItem: previewItem,
                                 home: home, seconds: seconds, rows: plan.rows)
                    HStack(spacing: 0) {
                        ForEach(templates) { x in
                            let live = GraphicControl.onAir(x, show: model.show)
                            Button { chosen = x.id } label: {
                                Text(GraphicControl.title(x)).font(.system(size: 11, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.7)
                                    .frame(maxWidth: .infinity, minHeight: 28).contentShape(Rectangle())
                            }
                            .buttonStyle(BoardButtonStyle(role: .neutral, lit: x.id == t.id, line: live ? .bead(.gold) : .dark))
                        }
                    }
                    // One under the other; in a low window side by side.
                    (plan.beside ? AnyLayout(HStackLayout(spacing: 6)) : AnyLayout(VStackLayout(spacing: plan.gap))) {
                        ForEach(GraphicControl.fields(t)) { f in
                            TextField(f.label ?? f.name, text: Binding(get: { text["\(t.id).\(f.name)"] ?? "" }, set: { text["\(t.id).\(f.name)"] = $0 }))
                                .glassField().font(.system(size: 13))
                        }
                    }
                    let values = Dictionary(uniqueKeysWithValues: GraphicControl.fields(t).map { ($0.name, text["\(t.id).\($0.name)"] ?? "") })
                    let page = GraphicPage.keep(t, values: values)
                    HStack(spacing: 6) {
                        HStack(spacing: 0) {
                            RowButton(model: model, title: "SHOW", command: GraphicControl.show(t, values: values, seconds: seconds) ?? GraphicControl.hide(t),
                                      role: .onAir, lit: onAir, enabled: page != nil, airs: viewItem != nil,
                                      tip: "On the air now, over every scene" + (timed ? ", for \(Int(Self.time)) seconds" : ""))
                            RowButton(model: model, title: "HIDE", command: GraphicControl.hide(t), enabled: onAir, tip: "Off the air")
                        }
                        Spacer(minLength: 0)
                        // v0.4.46 row 13: keep these words to put up again with one press.
                        let kept = page.map { p in model.graphicPages.contains { $0.id == p.id } } ?? false
                        Button { if let page { model.keepPage(page) } } label: {
                            KeyWord(kept ? "KEPT" : "KEEP")
                        }
                        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
                        .disabled(page == nil || kept)
                        .help(kept ? "These words are kept above" : "Keep these words above, to put up again with one press")
                    }
                    HStack(spacing: 6) {
                        WithSceneKey(model: model, page: page, home: home, seconds: seconds)
                        TimedKey()
                    }
                }
            }
        }
    }
}

/// Whether what is put up goes by itself: one switch, wherever it is put up from.
struct TimedKey: View {
    @AppStorage(GraphicsPane.timedKey) private var timed = false

    var body: some View {
        let time = Int(GraphicsPane.time)
        Button { timed.toggle() } label: {
            HStack(spacing: 0) {
                Image(systemName: "timer").font(.system(size: 10))
                KeyWord("\(time) S").padding(.leading, -8)
            }
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: timed))
        .help(timed ? "What you put up goes by itself after \(time) seconds. Press to have it stay"
              : "What you put up stays until you take it down. Press to have it go by itself after \(time) seconds")
    }
}

/// Gives the typed words to the scene in the Preview (with the Preview off, to
/// the one on the air), and takes them off it again. It wears the colour of
/// where that scene is.
private struct WithSceneKey: View {
    @ObservedObject var model: ShellModel
    let page: GraphicPage?
    let home: GraphicHome?
    let seconds: Double?

    var body: some View {
        let there = home.flatMap { h in page.map { $0.isWith(h.item, model.show) } } ?? false
        let command: ShellCommand? = home.flatMap { h in
            page.map { there ? .rundownGraphic(itemId: h.item, templateId: $0.templateId, fields: nil) : $0.give(to: h.item, seconds: seconds) }
        }
        Button { if let command { model.run(command) } } label: {
            Text(home.map { "WITH \($0.name.uppercased())" } ?? "WITH A SCENE")
                .font(.system(size: 11, weight: .semibold)).tracking(0.18).lineLimit(1).minimumScaleFactor(0.7)
                .frame(maxWidth: .infinity, minHeight: 27).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: home?.live == true ? .onAir : .next, lit: there, airs: home?.live == true && !there))
        .disabled(command.map { !model.may($0) } ?? true)
        .help(home.map { h in
            there ? "These words come with \(h.name). Press to take them off it"
                : "Give these words to \(h.name): they come in with it and go with it" + (h.live ? ". It is on the air: they are seen at once" : "")
        } ?? "Press a scene first: the words can then come in with it")
    }
}

/// The kept graphics (v0.4.46 row 13; sheet 3 B9, quick recall): each one
/// a button with the words it puts up. One press puts it up; a press on the
/// one up takes it down. Dragged onto the Preview or a scene's tile it is
/// given to that scene (row 34), and is green while that scene waits. The rest
/// is on its right-click menu.
struct KeptGraphics: View {
    @ObservedObject var model: ShellModel
    let holding: GraphicDragFeed
    let drop: (GraphicDrag) -> Void
    let templates: [ShowStateView.Template]
    let viewItem: String?
    let previewItem: String?
    let home: GraphicHome?
    let seconds: Double?
    /// As many as there is room for; the others are a page further.
    let rows: Int
    @State private var asked = 0

    var body: some View {
        let pages = model.graphicPages.compactMap { p in templates.first { $0.id == p.templateId }.map { (p, $0) } }
        let since = model.onAirSeconds(rate: boardRate)
        let shown = ElementInspector.page(count: pages.count, capacity: rows, asked: asked)
        if !pages.isEmpty {
            HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(pages[shown.range], id: \.0.id) { page, t in
                    let role = page.role(show: model.show, viewItem: viewItem, previewItem: previewItem, onAirSeconds: since)
                    let press = page.press(show: model.show, viewItem: viewItem, onAirSeconds: since, seconds: seconds)
                    let title = page.title(t)
                    Button { if let press { model.run(press) } } label: {
                        HStack(spacing: 6) {
                            Text(title).font(.system(size: 12, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.7)
                            Spacer(minLength: 4)
                            KeyNote(GraphicControl.title(t))
                        }
                        .padding(.horizontal, 2).frame(maxWidth: .infinity, minHeight: GraphicsPlan.row).contentShape(Rectangle())
                    }
                    .buttonStyle(BoardButtonStyle(role: role, lit: role != .neutral, airs: viewItem != nil && role != .onAir))
                    .disabled(press.map { !model.may($0) } ?? true)
                    .help(role == .onAir ? "Take \(title) down" : "Put \(title) up. Drag it onto a scene to have it come in with that scene")
                    .contextMenu { menu(page, title) }
                    .modifier(Draggable(feed: holding, held: { GraphicDrag(page: page, at: $0) }, click: { if let press, model.may(press) { model.run(press) } }, drop: drop))
                    .modifier(Dots { menu(page, title) })
                }
            }
            if shown.of > 1 {
                (rows > 1 ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(spacing: 0))) {
                    turn("chevron.up", "Those before", shown.number > 0) { asked = shown.number - 1 }
                    turn("chevron.down", "More: \(pages.count) are kept", shown.number + 1 < shown.of) { asked = shown.number + 1 }
                }
            }
            }
            .padding(.bottom, 2)
        }
    }

    private func turn(_ symbol: String, _ help: String, _ may: Bool, _ go: @escaping () -> Void) -> some View {
        Button(action: go) { Image(systemName: symbol).font(.system(size: 10, weight: .semibold)).frame(width: 24, height: GraphicsPlan.row).contentShape(Rectangle()) }
            .buttonStyle(.plain).foregroundStyle(may ? Color.etched : Color.faint.opacity(0.4)).disabled(!may).help(help).accessibilityLabel(help)
    }

    @ViewBuilder private func menu(_ page: GraphicPage, _ title: String) -> some View {
        if let home {
            let there = page.isWith(home.item, model.show)
            let command: ShellCommand = there ? .rundownGraphic(itemId: home.item, templateId: page.templateId, fields: nil)
                : page.give(to: home.item, seconds: seconds)
            Button(there ? "Take Off \(home.name)" : "Bring In with \(home.name)") { model.run(command) }.disabled(!model.may(command))
            Divider()
        }
        SlotLines(kept: .graphic(page))
        Button("Remove \(title)") { model.removePage(page.id) }
    }
}

/// The overlays, each on or off, and the ticker's lines (`TickerPane`).
struct OverlaysPane: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let visible = Set(model.status.visibleOverlays ?? model.show?.visibleOverlays ?? [])
        let overlays = model.show?.overlays ?? []
        VStack(alignment: .leading, spacing: 10) {
            if overlays.isEmpty {
                Text("No overlays in this show").font(.system(size: 13)).foregroundStyle(Color.faint)
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: 0)], alignment: .leading, spacing: 0) {
                    ForEach(overlays, id: \.self) { id in
                        let on = visible.contains(id)
                        RowButton(model: model, title: OverlayLabel.of(id),
                                  command: on ? .overlayHide(overlayId: id) : .overlayShow(overlayId: id), role: .onAir, lit: on,
                                  airs: !on && model.monitors.view != nil)
                            .contextMenu { SlotLines(kept: .overlay(id)) }
                            .modifier(Dots(room: EdgeInsets(top: 3, leading: 3, bottom: 3, trailing: 3)) { SlotLines(kept: .overlay(id)) })
                    }
                }
            }
            if let ticker = model.show?.ticker { TickerPane(model: model, ticker: ticker, visible: visible) }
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
    /// The board's height.
    let window: Double
    let notices: [BoardBanner]
    /// v0.4.46 row 14: the delay the next START STREAM uses, kept on this Mac.
    @AppStorage("operate.streamDelaySeconds") private var streamDelay = 0
    /// The fields for the stream's keys are open (v0.4.46 row 42).
    @State private var streamKeys = false

    /// An output's glass is lit when it wants a look; that it is live is said by
    /// its word and its key, and by the top bar.
    private func light(_ state: String?, finishing: Double? = nil) -> GlassLight {
        switch OutputRole.of(state).role {
        case .warning: .within(.orange)
        case .fault: .within(.red)
        default: StreamDelay.finishing(finishing) != nil ? .within(.blue) : .dark
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            show.frame(height: OutPlan.row)
            stream.frame(height: OutPlan.stream)
            recording.frame(height: OutPlan.row)
            SetUpKeys(model: model).frame(height: OutPlan.more)
            NoticePlace(notices: notices, low: OutPlan.isLow(window)) { model.lastProblem = nil }.frame(height: OutPlan.notices(window))
        }
    }

    private var show: some View {
        let state = OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState)
        let st = ShowStatus.of(state), step = ShowStep.of(state), running = state == "RUNNING"
        // v0.4.46 row 44: what there is to know before START.
        let before = ShowStep.before(model.show, state)
        let length = model.show?.rundown?.lengthFrames.map { "\(max(1, $0 / (60 * boardRate))) MIN" } ?? "SET"
        return OutRow(role: st.role, word: st.word, detail: before ?? "\(model.telemetry.droppedFramesTotal ?? 0) dropped frames", trouble: before == nil ? nil : .warning,
                      field: step == .start && before == nil ? ShowLengthField(model: model) {
                          Text("LENGTH \(length)").font(.system(size: 10, weight: .semibold)).monospacedDigit().foregroundStyle(Color.etched).fixedSize()
                      } : nil) {
            // One key, always what can be done next.
            if step == .open {
                Button { OpenShow.choose(model) } label: { WideKeyWord(text: step.title) }
                    .buttonStyle(BoardButtonStyle(role: .next, lit: false, acts: true, cut: .tile))
                    .disabled(!model.mayOpenShow)
                    .help("Choose the folder of a show to load")
            } else {
                ArmedButton(model: model, armed: $armed, title: step.title,
                            command: running ? .showStop(force: false) : ShowStep.start(model.show), role: running ? .live : .next,
                            enabled: !ShowStep.isWaiting(state), acts: true)
            }
        }
        .background(GlassTile())
    }

    private var recording: some View {
        let t = model.telemetry, s = model.status
        let rec = OperatorView.pick(telemetry: t.recordState, status: s.recordState)
        let on = ["recording", "starting", "held"].contains(rec ?? "")
        let mayStart = ShowStep.outputsMayStart(OperatorView.pick(telemetry: t.showState, status: s.showState))
        let o = OutputRole.of(rec)
        let failure = OperatorView.pick(telemetry: t.recordFailure, status: s.recordFailure)
        return TimelineView(.beat(1)) { c in
            let time = BoardSignals.liveFor(t.recordLiveSince, now: c.date)
            let free = t.recordSpaceMib.map { String(format: "%.0f GB free", $0 / 1024) }
            let left = t.recordMinutesLeft.map { "\($0) min left" }
            OutRow(role: o.role, word: on ? o.word : "Recording \(o.word.lowercased())",
                   detail: failure ?? [on ? time : nil, on ? left ?? free : free, on ? RecordRoom.guests(t.recordTake) : nil].compactMap { $0 }.joined(separator: " · "), trouble: failure == nil ? nil : .fault) {
                ArmedButton(model: model, armed: $armed, title: on ? "STOP REC" : "START REC",
                            command: on ? .recordStop : .recordStart(outputId: nil), role: on ? .live : .onAir,
                            enabled: on || mayStart, acts: true)
                    .help(on || mayStart ? "" : ShowStep.outputsWait)
            }
        }
        .background(GlassTile(light: light(rec)))
    }

    /// Top to bottom as it is done before a show: where it goes, each with its
    /// key, how far behind it runs, and then its start.
    private var stream: some View {
        let t = model.telemetry, s = model.status
        let state = OperatorView.pick(telemetry: t.streamState, status: s.streamState)
        let on = ["live", "starting", "reconnecting"].contains(state ?? "")
        let mayStart = ShowStep.outputsMayStart(OperatorView.pick(telemetry: t.showState, status: s.showState))
        let o = OutputRole.of(state)
        let behind = on ? (s.streamDelaySeconds ?? 0) : 0
        let places = StreamPlaces.lines(model.show?.streamPlaces, t.streamPlaces, stream: state)
        let failure = OperatorView.pick(telemetry: t.streamFailure, status: s.streamFailure)
        // v0.4.46 row 15: the last stream holds the destination until its
        // audience has seen the end.
        let finishing = !on && StreamDelay.finishing(t.streamDrainLeftMs) != nil
        return VStack(spacing: 0) {
            HStack(spacing: 8) {
                TimelineView(.beat(1)) { c in
                    let up = BoardSignals.liveFor(t.streamLiveSince, now: c.date)
                    let buffer = t.streamBufferMs.map { String(format: "buffer %.0f ms", $0) }
                    OutLine(role: o.role, word: on ? o.word : "Stream \(o.word.lowercased())",
                            details: failure.map { [$0] } ?? [on ? up : nil, StreamDelay.behind(behind), on ? buffer : nil,
                                                              on ? nil : StreamDelay.finishing(t.streamDrainLeftMs) ?? StreamPlaces.nowhere(places, own: model.show?.streamOwn)].compactMap { $0 },
                            trouble: failure == nil ? nil : .fault)
                }
                if let captions = s.captions { CaptionKeys(model: model, captions: captions, running: mayStart) }
                if places != nil {
                    Button { streamKeys = true } label: {
                        Text("KEYS").font(.system(size: 10.5, weight: .semibold)).tracking(0.3).padding(.horizontal, 2).padding(.vertical, 5).contentShape(Rectangle())
                    }
                    .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
                    .help("The stream key of each place")
                }
            }
            .padding(.leading, 14).padding(.trailing, 6).frame(height: 34)
            Group {
                if let places {
                    StreamPlaceKeys(model: model, armed: $armed, lines: places) { streamKeys = true }
                        .popover(isPresented: $streamKeys, arrowEdge: .leading) {
                            StreamKeyFields(model: model, lines: places, streaming: on, captions: s.captions)
                        }
                } else {
                    Text(model.show == nil ? "" : "To the show's own address").font(.system(size: 11, weight: .medium)).foregroundStyle(Color.faint)
                        .frame(maxWidth: .infinity, alignment: .leading).padding(.leading, 8)
                }
            }
            .padding(.horizontal, 6).frame(height: 42)
            HStack(spacing: 6) {
                // v0.4.46 row 14: the delay is chosen before the stream goes
                // live; while it runs behind, DUMP stands apart from END STREAM.
                Group {
                    if !on {
                        DelayChoice(seconds: $streamDelay)
                    } else if behind > 0 {
                        Button { model.run(.streamDump) } label: { WideKeyWord(text: StreamDelay.dumpTitle(behind)) }
                            .buttonStyle(BoardButtonStyle(role: .warning, lit: false, acts: true, light: .within(.orange), cut: .tile))
                            .disabled(!model.may(.streamDump))
                            .help(StreamDelay.dumpHelp(behind))
                    } else {
                        Text("No delay").font(.system(size: 11, weight: .medium)).foregroundStyle(Color.faint).frame(maxWidth: .infinity, alignment: .leading).padding(.leading, 8)
                    }
                }
                .frame(maxWidth: .infinity)
                ArmedButton(model: model, armed: $armed, title: on ? "END STREAM" : "START STREAM",
                            command: on ? .streamStop : .streamStart(outputId: nil, delaySeconds: streamDelay), role: on ? .live : .onAir,
                            enabled: on || (mayStart && !finishing), acts: true, confirm: on ? nil : "GO LIVE NOW")
                    .frame(maxWidth: .infinity)
                    .help(StreamDelay.endHelp(behind) ?? (finishing ? "Ready once the audience has seen the end of the last stream."
                                                          : on ? "" : mayStart ? "Press twice: the second press, within 3 s, goes live" : ShowStep.outputsWait))
            }
            .padding(.leading, 6).frame(height: 44)
            Spacer(minLength: 0)
        }
        .background(GlassTile(light: light(state, finishing: on ? nil : t.streamDrainLeftMs)))
    }
}

/// An output in one line: how it is, and beside it the one key it has.
struct OutRow<Key: View, Field: View>: View {
    let role: BoardRole
    let word: String
    let detail: String
    /// What the detail is, where it is something to act on.
    var trouble: BoardRole? = nil
    /// What can be set, in the detail's place while it can.
    var field: Field?
    @ViewBuilder let key: Key

    private var lamp: Lamp? { role == .neutral || role == .done ? nil : Lamp.of(role) }

    var body: some View {
        HStack(spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                StateMark(role: role, size: 9)
                VStack(alignment: .leading, spacing: 2) {
                    Text(word).font(.system(size: 14, weight: .semibold)).tracking(0.3)
                        .foregroundStyle(lamp.map(Color.core) ?? Color.etched).lineLimit(1).minimumScaleFactor(0.7)
                    if let field { field } else {
                        Text(detail).font(.system(size: 10, weight: .medium)).monospacedDigit().foregroundStyle(trouble.flatMap(Lamp.of).map(Color.core) ?? Color.faint)
                            .lineLimit(trouble == nil ? 1 : 2).minimumScaleFactor(0.75)
                    }
                }
            }
            .help(field == nil ? detail : "")
            .frame(maxWidth: .infinity, alignment: .leading)
            key.frame(maxWidth: .infinity)
        }
        .padding(.leading, 14)
        .frame(maxHeight: .infinity)
    }
}

extension OutRow where Field == EmptyView {
    init(role: BoardRole, word: String, detail: String, trouble: BoardRole? = nil, @ViewBuilder key: () -> Key) {
        self.init(role: role, word: word, detail: detail, trouble: trouble, field: nil, key: key)
    }
}

/// What is set up before a show and then left alone, folded into a key each:
/// the sound out, whose level is always in sight, and the camera for Zoom.
struct SetUpKeys: View {
    @ObservedObject var model: ShellModel
    private enum Open { case sound, camera }
    @State private var open: Open?

    var body: some View {
        // Its meter is the peak, split where a level starts to matter.
        let out = model.telemetry.busPeakDbfs?["master"] ?? nil
        HStack(spacing: 0) {
            key(.sound, "SOUND", out.map { String(format: "%.1f dB", $0) } ?? "no sound", light: out.map { $0 >= -6 ? SoundScale.lamp($0) : nil } ?? nil, line: .sound(bus: "master", dbfs: out))
                .help("How loud the whole show is: its level, and how it is held together")
                .popover(isPresented: shown(.sound), arrowEdge: .leading) { SoundOutPanel(model: model).frame(width: 380).padding(.vertical, 6) }
            if let camera = CameraOut.line(model.show?.devices?.webcam) {
                key(.camera, "ZOOM, MEET", camera.on ? "on" : "off", light: camera.trouble ? .orange : nil, line: camera.light)
                    .help(CameraOut.help)
                    .popover(isPresented: shown(.camera), arrowEdge: .leading) { CameraOutPanel(model: model, camera: camera).frame(width: 340).padding(.vertical, 6) }
            }
        }
    }

    private func shown(_ what: Open) -> Binding<Bool> { Binding { open == what } set: { open = $0 ? what : nil } }

    private func key(_ what: Open, _ title: String, _ word: String, light: Lamp?, line: LampLine) -> some View {
        Button { open = open == what ? nil : what } label: {
            HStack(spacing: 7) {
                Text(title).font(.system(size: 10, weight: .semibold)).tracking(0.3).lineLimit(1)
                Spacer(minLength: 0)
                Text(word).font(.system(size: 10.5, weight: .medium)).monospacedDigit().foregroundStyle(light.map(Color.core) ?? Color.faint).lineLimit(1)
                Image(systemName: "chevron.left").font(.system(size: 8, weight: .bold)).foregroundStyle(Color.faint)
            }
            .minimumScaleFactor(0.7).frame(maxWidth: .infinity, maxHeight: .infinity).padding(.bottom, 4).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: open == what, line: line, cut: .tile, inset: 8))
    }
}

/// The show's sound as it goes out: how loud, its level, and how it is held.
struct SoundOutPanel: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let out = model.telemetry.busPeakDbfs?["master"] ?? nil
        ZonePanel(title: "SOUND OUT", line: .sound(bus: "master", dbfs: out)) {
            Text(out.map { String(format: "peak %.1f dB", $0) } ?? "no sound")
                .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                .foregroundStyle(out.map { $0 >= -6 ? Color.core(SoundScale.lamp($0)) : Color.faint } ?? Color.faint)
        } content: {
            let loud = LoudnessMeter(model.telemetry)
            HStack(spacing: 8) {
                Text("Loudness").font(.system(size: 11, weight: .medium)).foregroundStyle(Color.etched).frame(width: 56, alignment: .leading)
                LightLine(line: .along(Lamp.of(loud.role) ?? .white, loud.level ?? 0, of: 6), mark: loud.mark).frame(height: 12)
                Text(loud.caption).font(.system(size: 10.5, weight: .medium, design: .monospaced)).foregroundStyle(Color.etched).frame(width: 66, alignment: .trailing)
            }
            .help(loud.value)
            HStack(spacing: 8) {
                Text("Level").font(.system(size: 11, weight: .medium)).foregroundStyle(Color.etched).frame(width: 56, alignment: .leading)
                FaderView(model: model, bus: "master", title: "The whole show", readoutWidth: 66)
            }
            SoundHoldRows(model: model)
        }
    }
}

/// The show as a camera in Zoom and the like (v0.4.46 row 51): on or off, and
/// which camera to choose there.
struct CameraOutPanel: View {
    @ObservedObject var model: ShellModel
    let camera: CameraOut.Line

    var body: some View {
        ZonePanel(title: "CAMERA FOR ZOOM, MEET", short: "ZOOM, MEET", line: camera.light, spacing: 2) {
            HStack(spacing: 0) {
                ForEach([false, true], id: \.self) { on in
                    ChoiceKey(title: on ? "On" : "Off", lit: camera.on == on, off: !on) { if camera.on != on { model.run(.webcamSet(on: on)) } }
                        .disabled(!model.may(.webcamSet(on: on)))
                }
            }
        } content: {
            Text(camera.words).font(.system(size: 11, weight: .medium)).lineLimit(2)
                .foregroundStyle(camera.trouble ? Color.core(.orange) : Color.faint)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .help(CameraOut.help)
    }
}

/// How the show's sound is held together (`SoundHold`), under its level:
/// one press each, what each is doing now at the right.
struct SoundHoldRows: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let t = model.telemetry
        let comp = t.audioCompressor, level = t.audioAutoLevel
        let now = SoundHold.inForce(comp)
        VStack(alignment: .leading, spacing: 4) {
            row("Even out", reading: SoundHold.holding(comp, reductionDb: t.masterCompressorGrDb)) {
                ForEach(SoundHold.choices(comp)) { c in
                    let sends = SoundHold.picking(c.id, comp)
                    ChoiceKey(title: c.title, lit: c.id == now, off: c.title == "Off") {
                        if sends.count == 1 { model.run(sends[0]) } else { Task { await model.runSequence(sends) } }
                    }
                    .disabled(!SoundHold.known(comp) || !sends.allSatisfy { model.may($0) })
                }
            }
            .help("Draws loud and quiet together, so no one is too loud or lost. Off keeps the setting for later")
            row("Auto level", reading: SoundHold.riding(level)) {
                ForEach([false, true], id: \.self) { on in
                    let send: ShellCommand = .dynamicsSet(processor: .autoLevel, active: on)
                    let lit = SoundHold.known(level) && level?.enabled == on
                    ChoiceKey(title: on ? "On" : "Off", lit: lit, off: !on) { if !lit { model.run(send) } }
                        .disabled(!SoundHold.known(level) || !model.may(send))
                }
            }
            .help("Keeps the whole show near its loudness target by itself, slowly")
            row("Music", reading: SoundHold.under(t.audioUnderVoice)) {
                ForEach(SoundHold.depths(t.audioUnderVoice), id: \.db) { d in
                    let send: ShellCommand = .underVoice(depthDb: d.db == 0 ? nil : d.db)
                    let lit = t.audioUnderVoice?.depthDb == d.db
                    ChoiceKey(title: d.title, lit: lit, off: d.db == 0) { if !lit { model.run(send) } }
                        .disabled(t.audioUnderVoice == nil || !model.may(send))
                }
            }
            .help("Music goes down by itself while you or a guest speaks, and comes back after: Some keeps it well heard, Low puts it far behind. Stings and other short sounds stay as they are")
        }
    }

    /// The reading is the first thing to go where the column is narrow.
    private func row<Keys: View>(_ title: String, reading: String?, @ViewBuilder keys: () -> Keys) -> some View {
        let name = Text(title).font(.system(size: 11, weight: .medium)).foregroundStyle(Color.etched).lineLimit(1)
            .frame(width: 56, alignment: .leading)
        let row = HStack(spacing: 0) { keys() }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                name
                row.fixedSize()
                Spacer(minLength: 0)
                Text(reading ?? "").font(.system(size: 10.5, weight: .medium, design: .monospaced)).foregroundStyle(Color.etched).lineLimit(1)
                    .frame(width: 58, alignment: .trailing)
            }
            HStack(spacing: 8) { name; row; Spacer(minLength: 0) }
        }
        .frame(height: 27)
    }
}

/// One of a few choices in a row, lit while it is the one in force: gold, and
/// pale where what is in force is nothing.
struct ChoiceKey: View {
    let title: String
    let lit: Bool
    var off = false
    let press: () -> Void

    var body: some View {
        Button(action: press) {
            Text(title).font(.system(size: 10.5, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.65)
                .frame(minWidth: 26, idealWidth: 46, maxWidth: 46, minHeight: 27).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: lit, light: lit && off ? .within(.white) : nil, inset: 3))
    }
}

/// What needs the operator, always in the same place and never smaller (v0.4.46
/// row 76): the most urgent notice, how many more there are, and a press on it
/// for all of them; and that nothing needs them, for most of a show.
struct NoticePlace: View {
    let notices: [BoardBanner]
    /// One line of it.
    let low: Bool
    let clear: () -> Void
    @State private var all = false

    var body: some View {
        if let first = notices.first {
            let lamp = Lamp.of(first.role) ?? .white
            HStack(spacing: 8) {
                StateMark(role: first.role, size: 10)
                VStack(alignment: .leading, spacing: 1) {
                    Text(first.title).font(.system(size: 13, weight: .semibold)).tracking(0.18).lineLimit(1).minimumScaleFactor(0.7).foregroundStyle(Color.core(lamp))
                    if !low { Text(first.detail).font(.system(size: 10.5, weight: .medium)).lineLimit(2).minimumScaleFactor(0.85).foregroundStyle(.white) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if notices.count > 1 {
                    Text("+\(notices.count - 1)").font(.system(size: 13, weight: .semibold)).monospacedDigit().foregroundStyle(Color.core(lamp))
                        .help(Notices.rest(notices.count - 1) ?? "")
                } else if first.id == Notices.refusal {
                    Button(action: clear) { Image(systemName: "xmark").font(.system(size: 11, weight: .bold)).frame(width: 24, height: 24).contentShape(Rectangle()) }
                        .buttonStyle(.plain).help("Clear")
                }
            }
            .padding(.leading, 14).padding(.trailing, 12)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(GlassTile(light: .within(lamp)))
            .contentShape(Rectangle())
            .onTapGesture { all = true }
            .help(notices.count > 1 ? "All \(notices.count): press" : first.detail)
            .popover(isPresented: $all, arrowEdge: .leading) {
                VStack(spacing: 0) { ForEach(notices) { NoticeRow(notice: $0, clear: clear) } }.frame(width: 360).padding(6)
            }
        } else {
            HStack(spacing: 8) {
                Image(systemName: "checkmark").font(.system(size: 9, weight: .bold))
                Text("Nothing needs you").font(.system(size: 11.5, weight: .medium))
                Spacer(minLength: 0)
            }
            .foregroundStyle(Color.faint).padding(.leading, 14)
            .frame(maxWidth: .infinity, maxHeight: .infinity).background(GlassTile())
            .help("Warnings are shown here")
        }
    }
}

struct NoticeRow: View {
    let notice: BoardBanner
    let clear: () -> Void

    var body: some View {
        let refusal = notice.id == Notices.refusal
        let lamp = Lamp.of(notice.role) ?? .white
        HStack(alignment: .top, spacing: 8) {
            StateMark(role: notice.role, size: 10).padding(.top, 3)
            VStack(alignment: .leading, spacing: 2) {
                Text(notice.title).font(.system(size: 13.5, weight: .semibold)).tracking(0.18).lineLimit(1).minimumScaleFactor(0.7)
                    .foregroundStyle(Color.core(lamp))
                Text(notice.detail).font(.system(size: 11, weight: .medium)).lineLimit(3).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
            if refusal {
                Button(action: clear) { Image(systemName: "xmark").font(.system(size: 11, weight: .bold)).frame(width: 24, height: 24).contentShape(Rectangle()) }
                    .buttonStyle(.plain).help("Clear")
            }
        }
        .foregroundStyle(.white)
        .padding(.leading, 14).padding(.trailing, 10).padding(.vertical, 11)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(GlassTile(light: .within(lamp)))
        .help(notice.detail)
    }
}

struct OutLine: View {
    let role: BoardRole
    let word: String
    /// The one that matters most first: where there is no room, the last go.
    let details: [String]
    var trouble: BoardRole? = nil

    private var lamp: Lamp? { role == .neutral || role == .done ? nil : Lamp.of(role) }

    var body: some View {
        HStack(spacing: 8) {
            StateMark(role: role, size: 9)
            Text(word).font(.system(size: 14, weight: .semibold)).tracking(0.3)
                .foregroundStyle(lamp.map(Color.core) ?? Color.etched).lineLimit(1).fixedSize()
            Spacer(minLength: 4)
            ViewThatFits(in: .horizontal) {
                ForEach((1 ... max(details.count, 1)).reversed(), id: \.self) { said($0) }
                said(1).minimumScaleFactor(0.6)
            }
        }
        .help(details.joined(separator: " · "))
    }

    private func said(_ count: Int) -> some View {
        Text(details.prefix(count).joined(separator: " · ")).font(.system(size: 10.5, weight: .medium)).monospacedDigit()
            .foregroundStyle(trouble.flatMap(Lamp.of).map(Color.core) ?? Color.faint).lineLimit(1)
    }
}

/// v0.4.46 row 14: how far behind the audience the next stream runs. One
/// press picks; the choice is kept for the next show.
struct DelayChoice: View {
    @Binding var seconds: Int

    var body: some View {
        Menu {
            ForEach(StreamDelay.choices, id: \.self) { c in
                Toggle(c == 0 ? "No Delay" : "\(StreamDelay.label(c)) behind", isOn: Binding { seconds == c } set: { if $0 { seconds = c } })
            }
        } label: {
            HStack(spacing: 6) {
                Text("DELAY").font(.system(size: 11, weight: .semibold)).tracking(0.3)
                Spacer(minLength: 0)
                Text(StreamDelay.label(seconds)).font(.system(size: 12, weight: .semibold)).foregroundStyle(seconds == 0 ? Color.faint : Color.core(.gold))
                Image(systemName: "chevron.up.chevron.down").font(.system(size: 8, weight: .bold)).foregroundStyle(Color.faint)
            }
            .lineLimit(1).frame(maxWidth: .infinity, minHeight: 38).contentShape(Rectangle())
        }
        .menuStyle(.button).menuIndicator(.hidden)
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false, cut: .tile))
        .help("How far behind the audience runs: time to DUMP what must not air. Chosen before the stream starts.")
    }
}
