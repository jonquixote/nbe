import NBEProtocol
import NBEShell
import SwiftUI

/// The ticker (v0.4.46 row 71; sheet 3 B6): whose lines go by, a line of one's
/// own, the list of what goes in its order, and how it goes. What is typed goes
/// on with Return, or alone and red with the bolt.
struct TickerPane: View {
    @ObservedObject var model: ShellModel
    let ticker: ShowStateView.Ticker
    let visible: Set<String>
    @State private var text = ""
    @State private var refused: String?
    /// The first line the list shows.
    @State private var first = 0

    static let rowHeight = 27.0

    var body: some View {
        let rows = TickerDesk.rows(ticker)
        VStack(alignment: .leading, spacing: 6) {
            whose
            entry
            if let words = refused ?? TickerDesk.problem(text, ticker) ?? TickerDesk.words(ticker, visible: visible, feeds: model.show?.feeds) {
                let wrong = refused != nil || TickerDesk.problem(text, ticker) != nil
                Text(words).font(.system(size: 10.5, weight: .medium)).lineLimit(1).minimumScaleFactor(0.75).frame(height: 13)
                    .foregroundStyle(wrong ? Color.core(.orange) : Color.faint)
            }
            GeometryReader { g in list(rows, height: g.size.height) }
            foot
        }
        .onChange(of: text) { _, new in if !new.isEmpty { refused = nil } }
        .onChange(of: ticker.source) { first = 0 }
    }

    // MARK: Whose lines

    private var whose: some View {
        HStack(spacing: 6) {
            ForEach(ShowStateView.Ticker.Source.allCases, id: \.self) { s in
                let (word, help) = switch s {
                case .manual: ("MY LINES", "Your own lines go by; with none, what the show gives it")
                case .rss: ("NEWS", "The headlines of your feeds go by")
                case .mixed: ("BOTH", "Your own lines, then the headlines")
                }
                Button { model.run(.tickerSource(s)) } label: { KeyWord(word) }
                    .buttonStyle(BoardButtonStyle(role: .onAir, lit: ticker.source == s)).disabled(!model.may(.tickerSource(s))).help(help)
            }
            Spacer(minLength: 0)
            let pause = ShellCommand.tickerSet(.paused(!ticker.paused))
            Button { model.run(pause) } label: { glyph(ticker.paused ? "play.fill" : "pause.fill") }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: ticker.paused)).disabled(!model.may(pause))
                .help(ticker.paused ? "It stands still. Press, and it goes on" : "Press, and it stands still")
                .accessibilityLabel(ticker.paused ? "Let the ticker go on" : "Stop the ticker")
        }
    }

    // MARK: A line of one's own

    private var entry: some View {
        HStack(spacing: 4) {
            TextField("Say something on the ticker", text: $text).font(.system(size: 12)).lineLimit(1).glassField().onSubmit { say(breaking: false) }
            key("plus", "Put it on, after the lines there are", .next, breaking: false)
            key("bolt.fill", "BREAKING: it goes alone, a red word before it, until you take it off", .live, breaking: true)
        }
    }

    private func key(_ symbol: String, _ help: String, _ role: BoardRole, breaking: Bool) -> some View {
        Button { say(breaking: breaking) } label: { glyph(symbol) }
            .buttonStyle(BoardButtonStyle(role: role, lit: false)).disabled(TickerDesk.say(text, breaking: breaking, ticker).map { !model.may($0) } ?? true)
            .help(help).accessibilityLabel(breaking ? "Breaking" : "Put it on")
    }

    private func say(breaking: Bool) {
        guard let command = TickerDesk.say(text, breaking: breaking, ticker), model.may(command) else { return }
        if case .fixture = model.connection {
            text = ""
            return model.run(command)
        }
        Task {
            guard let r = await model.request(command) else { return }
            refused = r.ok ? nil : r.error?.message ?? "It could not be put on"
            if r.ok { text = "" }
        }
    }

    // MARK: The list

    @ViewBuilder private func list(_ rows: [TickerDesk.Row], height: Double) -> some View {
        let all = Int(height / Self.rowHeight)
        // The keys that turn it take the place of a line.
        let turns = rows.count > all
        let shown = TickerDesk.shown(rows.count, fit: turns ? all - 1 : all, from: first)
        if turns, all <= 1 {
            // Room for one line: they stand at its end.
            HStack(spacing: 0) {
                ForEach(rows[shown]) { row($0) }
                small("chevron.up", "Earlier lines", shown.lowerBound > 0) { first = shown.lowerBound - shown.count }
                small("chevron.down", "Later lines: \(rows.count) in all", shown.upperBound < rows.count) { first = shown.upperBound }
            }
        } else {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(rows[shown]) { row($0) }
                if turns {
                    HStack(spacing: 6) {
                        turn("chevron.up", "Earlier lines", shown.lowerBound > 0) { first = shown.lowerBound - shown.count }
                        turn("chevron.down", "Later lines", shown.upperBound < rows.count) { first = shown.upperBound }
                        Text("\(shown.lowerBound + 1) to \(shown.upperBound) of \(rows.count)").font(.system(size: 10.5)).foregroundStyle(Color.faint)
                    }
                    .frame(height: Self.rowHeight)
                }
            }
        }
    }

    private func small(_ symbol: String, _ words: String, _ may: Bool, _ go: @escaping () -> Void) -> some View {
        Button(action: go) { Image(systemName: symbol).font(.system(size: 10, weight: .semibold)).frame(width: 24, height: Self.rowHeight).contentShape(Rectangle()) }
            .buttonStyle(.plain).foregroundStyle(may ? Color.etched : Color.faint.opacity(0.4)).disabled(!may).help(words).accessibilityLabel(words)
    }

    private func turn(_ symbol: String, _ words: String, _ may: Bool, _ go: @escaping () -> Void) -> some View {
        Button(action: go) { glyph(symbol) }.buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).disabled(!may).help(words).accessibilityLabel(words)
    }

    private func row(_ r: TickerDesk.Row) -> some View {
        let command = TickerDesk.press(r, ticker)
        let help = switch (r.what, r.state) {
        case (.news, .out): "You left it out. Press + to put it back"
        case (.news, .waits): "It waits: \(ticker.breaking ? "what is breaking goes alone" : "enough headlines go already"). \u{2715} leaves it out"
        case (.news, _): "\u{2715} leaves it out"
        case (.mine, _): r.breaking ? "\u{2715} takes it off, and the rest is back" : "\u{2715} takes it out; its words are in the field above, to be changed"
        }
        return HStack(spacing: 6) {
            RoundedRectangle(cornerRadius: 1).fill(r.breaking ? Color.core(.red) : r.state == .goes ? Color.core(.gold) : Color.white.opacity(0.14)).frame(width: 2.5, height: 13)
            (Text(r.breaking ? "BREAKING  " : r.from.map { $0 + "  " } ?? "").font(.system(size: 10.5, weight: .bold)).foregroundStyle(r.breaking ? Color.core(.red) : Color.faint)
                + Text(r.text).font(.system(size: 12, weight: .medium)).strikethrough(r.state == .out, color: Color.faint))
                .lineLimit(1).opacity(r.state == .goes ? 1 : 0.55)
            Spacer(minLength: 0)
            Button {
                if case .mine = r.what, !r.breaking, text.isEmpty { text = r.text }
                model.run(command)
            } label: { Image(systemName: r.state == .out ? "plus" : "xmark").font(.system(size: 10, weight: .semibold)).frame(width: 22, height: Self.rowHeight).contentShape(Rectangle()) }
                .buttonStyle(.plain).foregroundStyle(Color.etched).disabled(!model.may(command))
                .accessibilityLabel(r.state == .out ? "Put back: \(r.text)" : "Take out: \(r.text)")
        }
        .frame(height: Self.rowHeight).contentShape(Rectangle()).help(r.text + "\n" + help)
    }

    // MARK: How it goes

    private var foot: some View {
        HStack(spacing: 6) {
            if let feeds = model.show?.feeds { FeedsKey(model: model, feeds: feeds) }
            TickerSpeed(model: model, ticker: ticker).disabled(ticker.way == .flip).opacity(ticker.way == .flip ? 0.5 : 1)
            HStack(spacing: 0) {
                way(.scroll, "arrow.left", "All in a row, going by")
                way(.flip, "arrow.up", "One at a time, each pushed up by the next")
            }
        }
        .frame(height: 28)
    }

    private func way(_ to: ShowStateView.Ticker.Way, _ symbol: String, _ words: String) -> some View {
        let command = ShellCommand.tickerSet(.way(to))
        return Button { model.run(command) } label: { glyph(symbol) }
            .buttonStyle(BoardButtonStyle(role: .neutral, lit: ticker.way == to)).disabled(!model.may(command)).help(words).accessibilityLabel(words)
    }

    private func glyph(_ symbol: String) -> some View {
        Image(systemName: symbol).font(.system(size: 11)).frame(width: 14, height: 27).contentShape(Rectangle())
    }
}

/// How fast it goes: a drag moves the knob from where it is, a double click
/// gives it the show's own speed.
struct TickerSpeed: View {
    @ObservedObject var model: ShellModel
    let ticker: ShowStateView.Ticker
    /// The speed under the hand, until the control plane's state carries it back.
    @State private var held: Double?
    @State private var start: Double?

    var body: some View {
        let speed = held ?? ticker.speed ?? ticker.showSpeed
        HStack(spacing: 6) {
            GeometryReader { g in
                let w = g.size.width, x = w * TickerDesk.place(speed)
                ZStack(alignment: .leading) {
                    FaderGroove(to: x)
                    Knob().frame(width: 9, height: 15).offset(x: x - 4.5)
                }
                .frame(width: w, height: g.size.height).contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 1)
                        .onChanged { v in
                            let from = start ?? TickerDesk.place(speed)
                            start = from
                            let next = TickerDesk.speed(at: from + v.translation.width / max(1, w))
                            if Double(next) != held {
                                held = Double(next)
                                model.setTickerSpeed(next)
                            }
                        }
                        .onEnded { _ in
                            start = nil
                            letGo()
                        }
                )
                .simultaneousGesture(TapGesture(count: 2).onEnded {
                    held = ticker.showSpeed
                    model.setTickerSpeed(nil)
                    letGo()
                })
            }
            .frame(height: 16)
            Image(systemName: "hare.fill").font(.system(size: 10)).foregroundStyle(Color.faint)
        }
        .help("How fast it goes. Drag to change it; double-click for the show's own speed")
        .accessibilityLabel("Speed of the ticker")
    }

    /// Show the speed let go of for a moment, then the control plane's.
    private func letGo() {
        let value = held
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            if held == value { held = nil }
        }
    }
}

/// The feeds the news is of, each on or off, and room for another.
struct FeedsKey: View {
    @ObservedObject var model: ShellModel
    let feeds: [ShowStateView.Feed]
    @State private var open = false

    var body: some View {
        Button { open.toggle() } label: { KeyWord("FEEDS").padding(.trailing, 7) }
            .buttonStyle(BoardButtonStyle(role: .neutral, lit: false, line: TickerDesk.light(feeds)))
            .help(feeds.isEmpty ? "Give the address of a news feed" : feeds.map { "\($0.name): \(TickerDesk.words($0))" }.joined(separator: "\n"))
            .popover(isPresented: $open, arrowEdge: .trailing) {
                FeedFields(model: model).padding(14).frame(width: 340, alignment: .leading)
            }
    }
}

struct FeedFields: View {
    @ObservedObject var model: ShellModel
    @State private var address = ""
    @State private var refused: String?

    var body: some View {
        let feeds = model.show?.feeds ?? []
        VStack(alignment: .leading, spacing: 12) {
            ForEach(feeds) { f in
                let press = ShellCommand.tickerFeedSet(url: f.url, on: !f.on)
                HStack(alignment: .top, spacing: 8) {
                    Button { give(press) } label: { KeyWord(f.on ? "ON" : "OFF") }
                        .buttonStyle(BoardButtonStyle(role: .onAir, lit: f.on)).disabled(!model.may(press))
                        .help(f.on ? "Its headlines go by with the news. Press, and they do not" : "Press, and its headlines go by with the news")
                    VStack(alignment: .leading, spacing: 2) {
                        Text(f.name).font(.system(size: 12, weight: .bold)).lineLimit(1)
                        Text(TickerDesk.words(f)).font(.system(size: 10.5, weight: .medium)).fixedSize(horizontal: false, vertical: true)
                            .foregroundStyle(f.on && f.state == "away" ? Color.core(.orange) : Color.faint)
                    }
                    .help(f.url)
                    Spacer(minLength: 0)
                    let out = ShellCommand.tickerFeedRemove(url: f.url)
                    Button { give(out) } label: { Text("Take out").font(.system(size: 11)) }
                        .buttonStyle(.plain).foregroundStyle(Color.etched).disabled(!model.may(out))
                }
            }
            HStack(spacing: 4) {
                TextField(feeds.isEmpty ? "The address of a news feed" : "Another feed", text: $address)
                    .font(.system(size: 12)).lineLimit(1).glassField().onSubmit(add)
                Button(action: add) { KeyWord("ADD") }.buttonStyle(BoardButtonStyle(role: .next, lit: false)).disabled(new.map { !model.may($0) } ?? true)
            }
            if let refused {
                Text(refused).font(.system(size: 10.5, weight: .medium)).foregroundStyle(Color.core(.orange)).fixedSize(horizontal: false, vertical: true)
            } else if feeds.isEmpty {
                Text("News sites call it RSS. Paste its address here; its headlines are read again every two minutes").font(.system(size: 10)).foregroundStyle(Color.faint)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if feeds.contains(where: \.on) {
                Button { model.run(.tickerRefresh) } label: { KeyWord("READ THEM NOW") }
                    .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).disabled(!model.may(.tickerRefresh))
            }
        }
        .onChange(of: address) { _, typed in if !typed.isEmpty { refused = nil } }
    }

    private var new: ShellCommand? {
        let typed = address.trimmingCharacters(in: .whitespacesAndNewlines)
        return typed.isEmpty ? nil : .tickerFeedSet(url: typed)
    }

    private func add() {
        guard let new, model.may(new) else { return }
        give(new)
    }

    private func give(_ command: ShellCommand) {
        if case .fixture = model.connection { return model.run(command) }
        Task {
            guard let r = await model.request(command) else { return }
            refused = r.ok ? nil : TickerDesk.refused(r.error)
            if r.ok, case .tickerFeedSet(_, .none) = command { address = "" }
        }
    }
}
