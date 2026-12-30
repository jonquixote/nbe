import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

/// What the viewers write (v0.4.46 row 48), the newest at the foot. A press
/// lines a message up, the next one puts it on the air as the show's headline
/// (row 78), a press on the one that is on it takes it down, and it is dragged
/// onto a scene: what a kept graphic does. The list stands still while the hand
/// is over it or a message is lined up, so that none moves away from under a
/// press.
struct ChatPane: View {
    @ObservedObject var model: ShellModel
    @ObservedObject var chat: ChatLog
    let holding: GraphicDragFeed
    let drop: (GraphicDrag) -> Void
    @AppStorage("operate.previewOn") private var previewOn = true
    @AppStorage(GraphicsPane.timedKey) private var timed = false
    @State private var letters: CharacterSet?
    /// The last message shown: while the hand is over the list or carries one
    /// of its messages, and while the operator has turned back.
    @State private var still: Int?
    @State private var back: Int?
    @State private var over = false
    @State private var carries = false

    @State private var fields = false

    private var whose: some View {
        Text("What your viewers write is read here, and put on the air with a press. Whose chat is it?")
            .font(.system(size: 13)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if chat.rooms.isEmpty, chat.messages.isEmpty {
                // Whole where there is room; in a low window its fields open beside it.
                ViewThatFits(in: .vertical) {
                    VStack(alignment: .leading, spacing: 8) {
                        whose
                        ChatFields(model: model, chat: chat)
                    }
                    VStack(alignment: .leading, spacing: 10) {
                        whose
                        Button { fields = true } label: { KeyWord("SET IT UP") }.buttonStyle(BoardButtonStyle(role: .neutral, lit: true))
                            .help("Your channel on YouTube and on Twitch")
                            .popover(isPresented: $fields, arrowEdge: .leading) { ChatFields(model: model, chat: chat).frame(width: 340).padding(16) }
                    }
                }
                Spacer(minLength: 0)
            } else if chat.messages.isEmpty {
                Text("Nothing written yet").font(.system(size: 13)).foregroundStyle(Color.faint)
                Spacer(minLength: 0)
                ChatFoot(model: model, chat: chat) { Spacer(minLength: 0) }
            } else {
                let both = chat.rooms.count > 1
                GeometryReader { g in
                    let heights = chat.messages.map { ChatRow.height($0, both: both, width: g.size.width) }
                    let end = ChatRows.end(chat.messages, upTo: back ?? still)
                    // What the row below the list turns to.
                    let list = Double(g.size.height) - ChatFoot<EmptyView>.height(chat.rooms)
                    let shown = ChatRows.fit(heights, in: list, end: end)
                    VStack(alignment: .leading, spacing: 0) {
                        Spacer(minLength: 0)
                        VStack(spacing: 0) {
                            ForEach(Array(zip(chat.messages[shown], heights[shown])), id: \.0.id) { row($0, both: both, height: $1) }
                        }
                        .onHover { over = $0 }
                        // A row that left the list would end the drag it began.
                        .onReceive(holding.$drag.map { $0 != nil }.removeDuplicates()) { carries = $0 }
                        .onChange(of: over || carries || chat.ready != nil) { _, hand in still = hand ? still ?? chat.messages[shown].last?.n : nil }
                        ChatFoot(model: model, chat: chat) {
                            Spacer(minLength: 0)
                            HStack(spacing: 0) {
                                turn("chevron.up", "Earlier messages", shown.lowerBound > 0) { back = chat.messages[shown.lowerBound - 1].n }
                                newer(heights, list, end)
                            }
                            Spacer(minLength: 0)
                        }
                        .padding(.top, 8)
                    }
                }
            }
        }
        .frame(maxHeight: .infinity, alignment: .top)
        .onAppear { model.readChat(true) }
        .onDisappear {
            chat.letGo()
            model.readChat(false)
        }
        .task(id: model.status.package?.path) {
            let path = model.status.package?.path
            letters = await Task.detached { ShowLetters.of(packagePath: path) }.value
        }
    }

    /// Down again: how many wait below, and one press to the newest.
    @ViewBuilder private func newer(_ heights: [Double], _ list: Double, _ end: Int) -> some View {
        let waiting = chat.messages.count - end
        turn("chevron.down", "Later messages", waiting > 0) {
            let to = ChatRows.later(heights, in: list, end: end)
            back = to < chat.messages.count ? chat.messages[to - 1].n : nil
            still = nil
        }
        Button {
            back = nil
            still = nil
        } label: { KeyWord(waiting > 0 ? "\(waiting) NEW" : "NEWEST") }
            .buttonStyle(BoardButtonStyle(role: .neutral, lit: waiting > 0)).disabled(waiting == 0)
            .help(waiting > 0 ? "To the newest message" : "The newest message is shown")
    }

    private func turn(_ symbol: String, _ words: String, _ may: Bool, _ go: @escaping () -> Void) -> some View {
        Button(action: go) { Image(systemName: symbol).font(.system(size: 11)).frame(width: 14, height: 27).contentShape(Rectangle()) }
            .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).disabled(!may).help(words).accessibilityLabel(words)
    }

    @ViewBuilder private func row(_ m: ChatFrame.Message, both: Bool, height: Double) -> some View {
        let viewItem = model.monitors.view
        let previewItem = model.ahead.preview
        let since = model.onAirSeconds(rate: boardRate)
        switch ChatGraphic.of(m, show: model.show, letters: letters) {
        case .cannot(let why):
            Button {} label: { ChatRow(message: m, both: both, lit: false, height: height) }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).disabled(true).help("\(m.name): \(m.text)\n\(why)")
        case .page(let page):
            let role = page.role(show: model.show, viewItem: viewItem, previewItem: previewItem, onAirSeconds: since)
            let press = page.press(show: model.show, viewItem: viewItem, onAirSeconds: since, seconds: timed ? GraphicsPane.time : nil)
            let ready = chat.ready == m.id && role != .onAir
            let go = {
                guard let press, model.may(press), role == .onAir || chat.press(m), model.using(m, as: page) else { return }
                model.run(press)
            }
            Button(action: go) {
                ChatRow(message: m, both: both, lit: ready || role != .neutral, height: height)
                    .overlay(alignment: .bottomTrailing) { if ready { Again() } }
            }
                .buttonStyle(BoardButtonStyle(role: ready ? .next : role, lit: ready || role != .neutral, airs: ready))
                .disabled(press.map { !model.may($0) } ?? true)
                .help("\(m.name): \(m.text)\n" + (role == .onAir ? "Press to take it down"
                    : ready ? "Press again: on the air. Escape lets it go" : "Press to line it up, press again to put it on the air. Or drag it onto a scene"))
                .contextMenu {
                    Button("Keep in Graphics") {
                        if model.using(m, as: page) { model.keepPage(page) }
                    }.disabled(model.graphicPages.contains { $0.id == page.id })
                }
                .modifier(Draggable(feed: holding, held: { GraphicDrag(page: page, at: $0) },
                                    click: go, drop: { if model.using(m, as: page) { drop($0) } }))
        }
    }
}

/// What the next press on a message does, on the message.
private struct Again: View {
    var body: some View {
        Text("PRESS AGAIN: ON AIR").font(.system(size: 9, weight: .bold)).tracking(0.5).foregroundStyle(.white).lineLimit(1)
            .padding(.horizontal, 6).padding(.vertical, 2).background(RoundedRectangle(cornerRadius: 3).fill(.black.opacity(0.85))).padding(5)
    }
}

/// One message on its piece of glass, as tall as its words: three lines at most.
struct ChatRow: View {
    let message: ChatFrame.Message
    /// More than one place is read: each says where it is from.
    let both: Bool
    /// It is on the air, or comes in with what is next: its pane is full of light.
    let lit: Bool
    let height: Double

    private static let nameFont = NSFont.systemFont(ofSize: 12, weight: .bold)
    private static let textFont = NSFont.systemFont(ofSize: 12, weight: .medium)
    private static let side = 6.0, above = 7.0, below = 7.0, lines = 3.0
    private static let line = Double(NSLayoutManager().defaultLineHeight(for: textFont))

    static func height(_ m: ChatFrame.Message, both: Bool, width: Double) -> Double {
        let all = NSMutableAttributedString(string: from(m, both) + lead(m), attributes: [.font: nameFont])
        all.append(NSAttributedString(string: m.text, attributes: [.font: textFont]))
        let room = width - 2 * side - (symbol(m) == nil ? 0 : 14)
        let tall = all.boundingRect(with: CGSize(width: max(40, room), height: 1000), options: [.usesLineFragmentOrigin, .usesFontLeading]).height
        return (min(lines, max(1, (tall / line).rounded())) * line).rounded(.up) + above + below
    }

    private static func from(_ m: ChatFrame.Message, _ both: Bool) -> String { both ? ChatPlaces.short(m.place) + "  " : "" }
    private static func lead(_ m: ChatFrame.Message) -> String { m.name + "  " + (m.paid.map { $0 + "  " } ?? "") }

    /// Who somebody is, as the platforms mark them.
    private static func symbol(_ m: ChatFrame.Message) -> (name: String, says: String)? {
        switch m.role {
        case "host": ("person.wave.2.fill", "The channel's own")
        case "moderator": ("shield.fill", "A moderator")
        case "vip": ("star.fill", "A VIP")
        case "member": ("heart.fill", m.place == "youtube" ? "A member" : "A subscriber")
        default: nil
        }
    }

    var body: some View {
        let m = message
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            if let s = Self.symbol(m) { Image(systemName: s.name).font(.system(size: 8)).foregroundStyle(.secondary).frame(width: 10).accessibilityLabel(s.says) }
            (Text(Self.from(m, both)).font(Font(Self.nameFont)).foregroundStyle(.secondary)
                + Text(m.name + "  ").font(Font(Self.nameFont))
                + Text(m.paid.map { $0 + "  " } ?? "").font(Font(Self.nameFont)).foregroundStyle(lit ? AnyShapeStyle(.primary) : AnyShapeStyle(Color.core(.green)))
                + Text(m.text).font(Font(Self.textFont)))
                .lineLimit(Int(Self.lines)).multilineTextAlignment(.leading)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Self.side).padding(.top, Self.above)
        .frame(maxWidth: .infinity, minHeight: height, maxHeight: height, alignment: .topLeading).contentShape(Rectangle())
    }
}

/// Below the list: whose chat it is, the list's keys, and how it is when
/// there is something to say.
struct ChatFoot<Keys: View>: View {
    @ObservedObject var model: ShellModel
    @ObservedObject var chat: ChatLog
    @ViewBuilder let keys: () -> Keys
    @State private var choosing = false

    /// Its height with the space above it.
    static func height(_ rooms: [ChatFrame.Room]) -> Double { ChatPlaces.words(ChatPlaces.telling(rooms)) == nil ? 36 : 52 }

    var body: some View {
        let telling = ChatPlaces.telling(chat.rooms), away = telling.map { $0.state != "joining" } ?? false
        VStack(alignment: .leading, spacing: 3) {
            if let words = ChatPlaces.words(telling) {
                Text(words).font(.system(size: 10.5, weight: .medium)).lineLimit(1).minimumScaleFactor(0.7).frame(height: 13)
                    .foregroundStyle(away ? Color.core(.orange) : Color.faint)
            }
            HStack(spacing: 6) {
                Button { choosing.toggle() } label: { KeyWord("CHATS").padding(.trailing, 7) }
                    .buttonStyle(BoardButtonStyle(role: .neutral, lit: false, line: away ? .bead(.orange) : telling != nil ? .bead(.white) : .bead(.green)))
                    .help(chat.rooms.map { "\(ChatPlaces.title($0.place)): \($0.channel)" }.joined(separator: "\n") + "\nPress to choose whose chat is read")
                    .popover(isPresented: $choosing, arrowEdge: .trailing) {
                        ChatFields(model: model, chat: chat).padding(14).frame(width: 340, alignment: .leading)
                    }
                keys()
                TimedKey()
            }
            .frame(height: 28)
        }
    }
}

/// Whose chat is read, for each place. A key that was given is never shown.
struct ChatFields: View {
    @ObservedObject var model: ShellModel
    @ObservedObject var chat: ChatLog

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            ForEach(ChatPlaces.all, id: \.self) { place in
                Row(model: model, place: place, room: chat.rooms.first { $0.place == place }, keyed: chat.keyed)
            }
        }
    }

    private struct Row: View {
        @ObservedObject var model: ShellModel
        let place: String
        let room: ChatFrame.Room?
        let keyed: Bool
        @State private var channel = ""
        @State private var key = ""
        @State private var refused: String?

        var body: some View {
            let youtube = place == "youtube"
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 6) {
                    Text(ChatPlaces.title(place)).font(.system(size: 12, weight: .bold))
                    if let room { Text(room.channel).font(.system(size: 11)).foregroundStyle(Color.faint).lineLimit(1) }
                    Spacer(minLength: 0)
                    if room != nil {
                        plain("Leave", .chatSet(place: place, channel: ""), "Its chat is read no more")
                    } else if youtube, keyed {
                        plain("Forget the key", .chatSet(place: place, channel: "", key: ""), "Take it off this Mac")
                    }
                }
                HStack(spacing: 4) {
                    TextField(room != nil ? "Another channel" : youtube ? "@channel, or the stream's address" : "Channel", text: $channel)
                        .font(.system(size: 12)).lineLimit(1).glassField().onSubmit(save)
                    if !youtube { saves }
                }
                if youtube {
                    HStack(spacing: 4) {
                        SecureField(keyed ? "Paste a new key" : "Paste your key from Google", text: $key)
                            .font(.system(size: 12)).lineLimit(1).glassField().onSubmit(save)
                        saves
                    }
                }
                if let words = refused ?? ChatPlaces.words(room) {
                    Text(words).font(.system(size: 10.5, weight: .medium)).fixedSize(horizontal: false, vertical: true)
                        .foregroundStyle(refused != nil || room?.state == "away" ? Color.core(.orange) : Color.faint)
                }
                if room == nil, !(youtube && keyed) {
                    Text(ChatPlaces.help(place)).font(.system(size: 10)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
                }
            }
            .onChange(of: channel) { _, new in if !new.isEmpty { refused = nil } }
            .onChange(of: key) { _, new in if !new.isEmpty { refused = nil } }
        }

        private var command: ShellCommand? { ChatPlaces.save(place, typed: channel, key: key, room: room) }

        private var saves: some View {
            Button(action: save) { KeyWord("SAVE") }
                .buttonStyle(BoardButtonStyle(role: .next, lit: false)).disabled(command.map { !model.may($0) } ?? true)
        }

        private func plain(_ words: String, _ c: ShellCommand, _ help: String) -> some View {
            Button { give(c) } label: { Text(words).font(.system(size: 11)) }
                .buttonStyle(.plain).foregroundStyle(Color.etched).disabled(!model.may(c)).help(help)
        }

        private func save() {
            guard let command, model.may(command) else { return }
            give(command)
        }

        private func give(_ command: ShellCommand) {
            if case .fixture = model.connection { return model.run(command) }
            let withKey = keyed || !key.isEmpty
            Task {
                guard let r = await model.request(command) else { return }
                refused = r.ok ? nil : ChatPlaces.refused(place, r.error, keyed: withKey)
                // What was typed stays to be put right, but for the key's sake not the key.
                key = ""
                if r.ok { channel = "" }
            }
        }
    }
}
