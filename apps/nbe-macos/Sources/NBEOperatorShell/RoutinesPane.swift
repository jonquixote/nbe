import NBEProtocol
import NBEShell
import SwiftUI

/// Routines (v0.4.46 row 72; sheet 3 C1, C3, C4): one key that does several
/// things. A press runs it, a press stops it where it is; the pencil opens it.
/// WATCH ME makes one of what the hand does next.
struct RoutinesPane: View {
    @ObservedObject var model: ShellModel
    let inputs: [InputRow]
    /// The one that is open to be made.
    @Binding var open: String?
    @State private var first = 0

    /// Two lines, and under them the light of the steps.
    static let keyHeight = 43.0

    var body: some View {
        if let routines = model.show?.routines {
            if let one = routines.list.first(where: { $0.id == open }) {
                RoutineMaker(model: model, routine: one, watching: routines.watching != nil, inputs: inputs) { open = nil }.id(one.id)
            } else {
                keys(routines)
            }
        } else {
            Text("Open a show to give it routines").font(.system(size: 13)).foregroundStyle(Color.faint)
        }
    }

    private func keys(_ routines: ShowStateView.Routines) -> some View {
        VStack(alignment: .leading, spacing: 9) {
            HStack(spacing: 6) {
                WatchKey(model: model, routine: nil, watching: routines.watching != nil)
                let new = ShellCommand.routineSet()
                Button { Task { if let made = await RoutineMaking.send(new, model) { open = made } } } label: { KeyWord("NEW") }
                    .buttonStyle(BoardButtonStyle(role: .next, lit: false)).disabled(!model.may(new) || routines.list.count >= RoutineDesk.routines)
                    .help("A routine with nothing in it yet: put its steps in one by one")
                Spacer(minLength: 0)
            }
            if routines.list.isEmpty {
                Text("One key that does several things. Press WATCH ME, do them once as you would in the show, and press DONE.")
                    .font(.system(size: 12)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
            }
            GeometryReader { g in grid(routines.list, g.size) }
        }
    }

    @ViewBuilder private func grid(_ list: [ShowStateView.Routine], _ size: CGSize) -> some View {
        let across = size.width < 290 ? 1 : 2, lines = max(1, Int(size.height / Self.keyHeight))
        // The keys that turn it take the place of a line.
        let turns = list.count > lines * across
        let shown = TickerDesk.shown(list.count, fit: (turns ? max(1, lines - 1) : lines) * across, from: first)
        VStack(alignment: .leading, spacing: 0) {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 0), count: across), spacing: 0) {
                ForEach(list[shown]) { r in RoutineKey(model: model, routine: r, inputs: inputs) { open = r.id } }
            }
            if turns { Turner(count: list.count, shown: shown, first: $first, height: Self.keyHeight) }
        }
    }
}

/// Earlier and later, where a list has more lines than there is room for.
private struct Turner: View {
    let count: Int
    let shown: Range<Int>
    @Binding var first: Int
    let height: Double

    var body: some View {
        HStack(spacing: 6) {
            key("chevron.up", "Earlier", shown.lowerBound > 0) { first = max(0, shown.lowerBound - shown.count) }
            key("chevron.down", "Later", shown.upperBound < count) { first = shown.upperBound }
            Text("\(shown.lowerBound + 1) to \(shown.upperBound) of \(count)").font(.system(size: 10.5)).foregroundStyle(Color.faint)
        }
        .frame(height: height)
    }

    private func key(_ symbol: String, _ words: String, _ may: Bool, _ go: @escaping () -> Void) -> some View {
        Button(action: go) { Image(systemName: symbol).font(.system(size: 11)).frame(width: 14, height: 25).contentShape(Rectangle()) }
            .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).disabled(!may).help(words).accessibilityLabel(words)
    }
}

enum RoutineMaking {
    /// Sends it; the routine it was of, where the answer names one.
    @MainActor static func send(_ command: ShellCommand, _ model: ShellModel) async -> String? {
        if case .fixture = model.connection {
            model.run(command)
            return nil
        }
        guard let r = await model.request(command), r.ok else { return nil }
        return r.data?["routineId"]?.string
    }
}

private struct RoutineKey: View {
    @ObservedObject var model: ShellModel
    let routine: ShowStateView.Routine
    let inputs: [InputRow]
    let edit: () -> Void

    var body: some View {
        let press = RoutineDesk.press(routine), runs = routine.now != nil
        let empty = routine.steps.isEmpty && !runs
        ZStack(alignment: .trailing) {
            // With nothing in it there is nothing to run: the press opens it.
            Button { if empty { edit() } else { model.run(press) } } label: {
                HStack(spacing: 7) {
                    Text(routine.id).font(.system(size: 13, weight: .bold, design: .rounded)).foregroundStyle(.secondary).frame(minWidth: 14)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(routine.name).font(.system(size: 12, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.75)
                        TimelineView(.beat(runs ? 0.5 : 60)) { t in
                            Text(RoutineDesk.line(routine, show: model.show, inputs: inputs, now: t.date)).font(.system(size: 9.5, weight: .medium))
                                .foregroundStyle(tone).lineLimit(1).minimumScaleFactor(0.8)
                        }
                    }
                    Spacer(minLength: 20)
                }
                .padding(.horizontal, 2).padding(.bottom, 5).frame(maxWidth: .infinity, minHeight: RoutinesPane.keyHeight).contentShape(Rectangle())
            }
            .buttonStyle(BoardButtonStyle(role: runs ? .onAir : .neutral, lit: runs, line: line))
            .disabled(!empty && !model.may(press))
            .help(help(runs))
            .modifier(SlotCarried(kept: .routine(routine.id), name: routine.name) { if empty { edit() } else if model.may(press) { model.run(press) } })
            Button(action: edit) { Image(systemName: "pencil").font(.system(size: 11, weight: .semibold)).frame(width: 26, height: RoutinesPane.keyHeight).contentShape(Rectangle()) }
                .buttonStyle(.plain).foregroundStyle(runs ? Color(GlassLight.full(.gold).ink).opacity(0.7) : Color.etched)
                .help("What \(routine.name) does, and when").accessibilityLabel("Change \(routine.name)")
        }
        .contextMenu {
            Button("Change It", action: edit)
            SlotLines(kept: .routine(routine.id))
            let out = ShellCommand.routineRemove(id: routine.id)
            Button("Remove") { model.run(out) }.disabled(!model.may(out))
        }
    }

    /// A light for each step, lit as far as it is.
    private var line: LampLine {
        guard let now = routine.now else { return .dark }
        let steps = max(1, routine.steps.count)
        return .along(.gold, Double(now.step + 1) / Double(steps), of: steps)
    }

    /// Orange where it stopped short of its end, gold where it begins by itself.
    private var tone: AnyShapeStyle {
        if routine.now != nil { return AnyShapeStyle(.secondary) }
        if routine.stopped != nil { return AnyShapeStyle(Color.core(.orange)) }
        return routine.when != nil && routine.when?.off != true ? AnyShapeStyle(Color.core(.gold).opacity(0.85)) : AnyShapeStyle(.secondary)
    }

    private func help(_ runs: Bool) -> String {
        if let s = routine.stopped { return "It stopped at step \(s.step + 1): \(s.why). Press to run it from the start" }
        if runs { return "Press to stop it where it is" }
        let steps = routine.steps.enumerated().map { "\($0 + 1). \(RoutineDesk.words($1, show: model.show, inputs: inputs))" + (RoutineDesk.short($1.afterMs).map { ", after \($0)" } ?? "") }
        return steps.isEmpty ? "Nothing in it yet: press to put its steps in" : steps.joined(separator: "\n")
    }
}

/// WATCH ME, and DONE while it does.
struct WatchKey: View {
    @ObservedObject var model: ShellModel
    /// The one that is added to; nil for a new one.
    let routine: String?
    let watching: Bool

    var body: some View {
        let on = ShellCommand.routineWatch(on: true, id: routine)
        Button { model.run(on) } label: { KeyWord("WATCH ME") }
            .buttonStyle(BoardButtonStyle(role: .next, lit: watching)).disabled(watching || !model.may(on))
            .help(routine == nil ? "Do it once, as you would in the show: every press is a step. DONE, below, makes a routine of them"
                  : "Do what comes after its last step: every press is a step. DONE, below, puts them in")
    }
}

/// One routine, opened: its name, its steps, and when it begins.
struct RoutineMaker: View {
    @ObservedObject var model: ShellModel
    let routine: ShowStateView.Routine
    let watching: Bool
    let inputs: [InputRow]
    let back: () -> Void
    @State private var name: String
    @State private var first = 0
    @FocusState private var naming: Bool
    @AppStorage(InputNames.storageKey) private var namesJSON = "{}"

    static let rowHeight = 27.0

    init(model: ShellModel, routine: ShowStateView.Routine, watching: Bool, inputs: [InputRow], back: @escaping () -> Void) {
        self.model = model
        self.routine = routine
        self.watching = watching
        self.inputs = inputs
        self.back = back
        _name = State(initialValue: routine.name)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 6) {
                Button(action: back) { glyph("chevron.left") }.buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).help("All the routines").accessibilityLabel("Back")
                TextField("Name", text: $name).font(.system(size: 13, weight: .semibold)).lineLimit(1).glassField().focused($naming).onSubmit(rename)
                    .onChange(of: naming) { was, now in if was, !now { rename() } }
                    .onChange(of: routine.name) { _, now in if !naming { name = now } }
                let press = RoutineDesk.press(routine), runs = routine.now != nil
                Button { model.run(press) } label: { glyph(runs ? "stop.fill" : "play.fill") }
                    .buttonStyle(BoardButtonStyle(role: .onAir, lit: runs)).disabled(!model.may(press) || (routine.steps.isEmpty && !runs))
                    .help(runs ? "Stop it where it is" : "Run it").accessibilityLabel(runs ? "Stop" : "Run")
            }
            if routine.steps.isEmpty {
                Text("Nothing in it yet. ADD a step, or press WATCH ME and do it once.").font(.system(size: 12)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
            }
            GeometryReader { g in steps(g.size.height) }
            if let s = routine.stopped {
                Text("Step \(s.step + 1): \(s.why)").font(.system(size: 10.5, weight: .medium)).foregroundStyle(Color.core(.orange)).lineLimit(2)
            }
            // Where there is no room for it, a right-click on the routine's own key removes it.
            ViewThatFits(in: .horizontal) {
                foot(whole: true)
                foot(whole: false)
            }
        }
    }

    private func foot(whole: Bool) -> some View {
        HStack(spacing: 6) {
            add
            WatchKey(model: model, routine: routine.id, watching: watching).fixedSize()
            WhenKey(model: model, routine: routine, inputs: inputs)
            Spacer(minLength: 0)
            if whole {
                let out = ShellCommand.routineRemove(id: routine.id)
                Button {
                    model.run(out)
                    back()
                } label: { Text("Remove").font(.system(size: 11)).lineLimit(1).fixedSize().frame(minHeight: 27).contentShape(Rectangle()) }
                    .buttonStyle(.plain).foregroundStyle(Color.etched).disabled(!model.may(out)).help("Take \(routine.name) out of the show. Undo brings it back")
            }
        }
    }

    private func rename() {
        let typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !typed.isEmpty else { return name = routine.name }
        if typed != routine.name { model.run(.routineSet(id: routine.id, name: String(typed.prefix(40)))) }
    }

    // MARK: The steps

    @ViewBuilder private func steps(_ height: Double) -> some View {
        let fit = Int(height / Self.rowHeight), turns = routine.steps.count > fit
        let shown = TickerDesk.shown(routine.steps.count, fit: turns ? fit - 1 : fit, from: first)
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(shown), id: \.self) { row($0) }
            if turns { Turner(count: routine.steps.count, shown: shown, first: $first, height: Self.rowHeight) }
        }
        // What was put in last is in sight.
        .onChange(of: routine.steps.count) { was, now in if now > was { first = now } }
    }

    private func row(_ i: Int) -> some View {
        let s = routine.steps[i], words = RoutineDesk.words(s, show: model.show, inputs: inputs, names: InputNames.decode(namesJSON), package: model.status.package?.path)
        let lamp: Color = routine.now?.step == i ? .core(.gold) : routine.stopped?.step == i ? .core(.orange) : .white.opacity(0.14)
        return HStack(spacing: 6) {
            RoundedRectangle(cornerRadius: 1).fill(lamp).frame(width: 2.5, height: 13)
            Text("\(i + 1)").font(.system(size: 10.5, weight: .bold, design: .rounded)).foregroundStyle(Color.faint).frame(minWidth: 12, alignment: .trailing)
            Text(words).font(.system(size: 12, weight: .medium)).lineLimit(1)
            Spacer(minLength: 0)
            Menu { menu(i) } label: {
                HStack(spacing: 3) {
                    Image(systemName: "clock").font(.system(size: 9.5))
                    if let wait = RoutineDesk.short(s.afterMs) { Text(wait).font(.system(size: 10.5, weight: .semibold)).lineLimit(1).fixedSize() }
                }
                .foregroundStyle(s.afterMs == nil ? Color.etched : Color.core(.gold)).frame(minWidth: 20, minHeight: Self.rowHeight).contentShape(Rectangle())
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize().accessibilityLabel("When step \(i + 1) goes")
            let out = RoutineDesk.out(i, of: routine)
            Button { model.run(out) } label: { Image(systemName: "xmark").font(.system(size: 10, weight: .semibold)).frame(width: 20, height: Self.rowHeight).contentShape(Rectangle()) }
                .buttonStyle(.plain).foregroundStyle(Color.etched).disabled(!model.may(out)).accessibilityLabel("Take out: \(words)")
        }
        .frame(height: Self.rowHeight).contentShape(Rectangle())
        .help("\(words), \(RoutineDesk.wait(s.afterMs))\(i == 0 ? "" : " after the step before it"). Right-click for its place and its time")
        .contextMenu { menu(i) }
    }

    @ViewBuilder private func menu(_ i: Int) -> some View {
        ForEach([-1, 1], id: \.self) { by in
            let go = RoutineDesk.move(i, by: by, of: routine)
            Button(by < 0 ? "Earlier" : "Later") { if let go { model.run(go) } }.disabled(go.map { !model.may($0) } ?? true)
        }
        Divider()
        Menu("It Goes") {
            ForEach(RoutineDesk.waits, id: \.self) { ms in
                let go = RoutineDesk.wait(ms, i, of: routine)
                Toggle(RoutineDesk.wait(ms).capitalizedFirst, isOn: Binding(get: { (routine.steps[i].afterMs ?? 0) == ms }, set: { _ in model.run(go) })).disabled(!model.may(go))
            }
        }
    }

    // MARK: ADD

    private var add: some View {
        Menu { choices } label: { KeyWord("ADD") }
            .menuStyle(.button).menuIndicator(.hidden).buttonStyle(BoardButtonStyle(role: .next, lit: false))
            .fixedSize().help("A step after the last. What needs words of yours comes by WATCH ME")
            .contextMenu { choices }
    }

    @ViewBuilder private var choices: some View {
        ForEach(RoutineDesk.choices(show: model.show, pages: model.graphicPages, inputs: inputs, bySelf: routine.when != nil)) { group in
            Menu(group.title) {
                ForEach(group.choices) { c in
                    let go = RoutineDesk.add(c.step, to: routine)
                    Button(c.words) { if let go { model.run(go) } }.disabled(go.map { !model.may($0) } ?? true)
                }
            }
        }
    }

    private func glyph(_ symbol: String) -> some View {
        Image(systemName: symbol).font(.system(size: 11)).frame(width: 14, height: 27).contentShape(Rectangle())
    }
}

/// When it begins by itself: lit where it does.
struct WhenKey: View {
    @ObservedObject var model: ShellModel
    let routine: ShowStateView.Routine
    let inputs: [InputRow]
    @State private var open = false

    var body: some View {
        let on = routine.when != nil && routine.when?.off != true
        Button { open.toggle() } label: { KeyWord("WHEN") }
            .buttonStyle(BoardButtonStyle(role: .onAir, lit: false, light: on ? .within(.gold) : nil))
            .help(routine.when.map { RoutineDesk.when($0, show: model.show, inputs: inputs) } ?? "It begins when you press it. It can begin by itself too")
            .popover(isPresented: $open, arrowEdge: .trailing) {
                WhenFields(model: model, routineId: routine.id, inputs: inputs).padding(14).frame(width: 340, alignment: .leading)
            }
    }
}

struct WhenFields: View {
    typealias When = ShowStateView.Routine.When
    @ObservedObject var model: ShellModel
    let routineId: String
    let inputs: [InputRow]
    @State private var at = ""
    @State private var after = ""
    @State private var wrong: String?

    var body: some View {
        let now = model.show?.routines?.list.first { $0.id == routineId }?.when
        VStack(alignment: .leading, spacing: 9) {
            line("BY HAND ONLY", lit: now == nil, press: .byHand) { EmptyView() }
            line("AT", lit: now?.kind == .clock, press: RoutineDesk.clock(at).map { .itself(When(.clock, at: $0)) }) {
                TextField("20:00", text: $at).font(.system(size: 12)).glassField().frame(width: 84).onSubmit(setClock)
                if let t = RoutineDesk.clock(at), RoutineDesk.time(t) != at { Text(RoutineDesk.time(t)).font(.system(size: 10.5)).foregroundStyle(Color.faint) }
            }
            line("AFTER START", lit: now?.kind == .started, press: RoutineDesk.after(after).map { .itself(When(.started, afterMs: $0)) }) {
                TextField("5", text: $after).font(.system(size: 12)).glassField().frame(width: 56).onSubmit(setAfter)
                Text("minutes into the show").font(.system(size: 10.5)).foregroundStyle(Color.faint)
            }
            let items = model.show?.rundown?.items ?? []
            pick("WITH A SCENE", .onAir, now, items.map { ($0.id, RunningOrder.name($0.id, show: model.show) ?? $0.id) }) { When(.onAir, itemRef: $0) }
            pick("AFTER A VIDEO", .ended, now, items.filter { $0.clip == true }.map { ($0.id, RunningOrder.name($0.id, show: model.show) ?? $0.id) }) { When(.ended, itemRef: $0) }
            pick("A GUEST JOINS", .guest, now, [("", "Any guest")] + (model.show?.guestIds ?? []).map { g in (g, inputs.first { $0.id == "guest:\(g)" }?.name ?? "Guest") }) {
                When(.guest, guestId: $0.isEmpty ? nil : $0)
            }
            if let now {
                Divider().opacity(0.4)
                line("NOT NOW", lit: now.off == true, press: .itself(RoutineDesk.notNow(now))) {
                    Text(now.off == true ? "It is kept, and does not begin by itself" : RoutineDesk.when(now, show: model.show, inputs: inputs))
                        .font(.system(size: 10.5)).foregroundStyle(Color.faint)
                }
            }
            if let wrong { Text(wrong).font(.system(size: 10.5, weight: .medium)).foregroundStyle(Color.core(.orange)) }
        }
        .onAppear {
            at = now?.at.map { RoutineDesk.time($0) } ?? ""
            after = now?.afterMs.map { $0 % 60_000 == 0 ? "\($0 / 60_000)" : BoardTime.clock($0 / 1000) } ?? ""
        }
        .onChange(of: at + after) { wrong = nil }
    }

    private func set(_ when: RoutineWhen) { model.run(.routineSet(id: routineId, when: when)) }

    private func setClock() {
        guard let t = RoutineDesk.clock(at) else { return wrong = "A time of day, as 20:00 or 8:00 pm" }
        set(.itself(When(.clock, at: t)))
    }

    private func setAfter() {
        guard let ms = RoutineDesk.after(after) else { return wrong = "So many minutes, as 5 or 1:30" }
        set(.itself(When(.started, afterMs: ms)))
    }

    private func line(_ word: String, lit: Bool, press: RoutineWhen?, @ViewBuilder _ more: () -> some View) -> some View {
        HStack(spacing: 8) {
            key(word, lit: lit, press: press)
            more()
            Spacer(minLength: 0)
        }
    }

    private func key(_ word: String, lit: Bool, press: RoutineWhen?) -> some View {
        Button { if let press { set(press) } } label: { KeyWord(word).frame(width: 104) }
            .buttonStyle(BoardButtonStyle(role: .onAir, lit: lit)).disabled(press.map { !model.may(.routineSet(id: routineId, when: $0)) } ?? true)
    }

    /// Whose: the one it has, else the first there is.
    @ViewBuilder private func pick(_ word: String, _ kind: When.Kind, _ now: When?, _ of: [(id: String, name: String)], _ make: @escaping (String) -> When) -> some View {
        let has = now?.kind == kind ? now?.itemRef ?? now?.guestId ?? "" : nil
        let chosen = has ?? of.first?.id
        line(word, lit: has != nil, press: chosen.map { .itself(make($0)) }) {
            Menu {
                ForEach(of, id: \.id) { one in Toggle(one.name, isOn: Binding(get: { has == one.id }, set: { _ in set(.itself(make(one.id))) })) }
            } label: {
                HStack(spacing: 4) {
                    Text(of.first { $0.id == chosen }?.name ?? (has == nil ? "None in this show" : "One that is gone")).font(.system(size: 12, weight: .medium)).lineLimit(1)
                    Image(systemName: "chevron.down").font(.system(size: 7, weight: .bold))
                }
                .foregroundStyle(has == nil ? Color.faint : .white).padding(.vertical, 6).padding(.trailing, 8).contentShape(Rectangle())
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize().disabled(of.isEmpty)
        }
    }
}

/// The row under the library, whatever it shows (`RoutineDesk.foot`): one press
/// stops everything that begins by itself.
struct RoutineFoot: View {
    @ObservedObject var model: ShellModel
    let foot: RoutineDesk.Foot
    /// What was watched is a routine now.
    let made: (String?) -> Void

    /// Low, for what is over it to keep its room.
    static let height = 35.0

    var body: some View {
        HStack(spacing: 7) {
            if let itself = foot.itself {
                let press = ShellCommand.automationHold(itself)
                Button { model.run(press) } label: { KeyWord("BY THEMSELVES") }
                    .buttonStyle(BoardButtonStyle(role: .onAir, lit: itself)).disabled(!model.may(press))
                    .help(itself ? "These routines may begin by themselves. One press, and nothing does: what began by itself stops where it is"
                          : "Nothing begins by itself. Press, and it may again")
            }
            Text(foot.words).font(.system(size: 11, weight: .medium)).foregroundStyle(foot.itself == false ? Color.core(.orange) : Color.faint).lineLimit(1).truncationMode(.tail)
            Spacer(minLength: 0)
            switch foot.end {
            case .stop(let press):
                Button { model.run(press) } label: { KeyWord("STOP") }.buttonStyle(BoardButtonStyle(role: .live, lit: false, acts: true)).disabled(!model.may(press))
                    .help("Stop it where it is: what it did stays")
            case .done:
                let press = ShellCommand.routineWatch(on: false)
                Button { Task { made(await RoutineMaking.send(press, model)) } } label: { KeyWord("DONE") }
                    .buttonStyle(BoardButtonStyle(role: .next, lit: true)).disabled(!model.may(press)).help("That was it: keep it as a routine")
            case nil: EmptyView()
            }
        }
        .padding(.horizontal, 10).frame(height: Self.height)
        .overlay(alignment: .top) { Color.white.opacity(0.06).frame(height: 1).padding(.horizontal, 10) }
    }
}
