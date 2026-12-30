import NBEProtocol
import NBEShell
import SwiftUI

// Where a whole story is put together (v0.4.46 row 68): in the place of the
// scene in hand, so that the scenes and the library, whose videos and pictures
// go into it, stay in sight (row 76). Its parts stand one under the other in
// the order viewers see them. `NBEShell/Story.swift` decides.

struct StoryDesk: View {
    @ObservedObject var model: ShellModel
    @Binding var story: Story
    /// Files of the Mac for a part, picked in its own window.
    let pick: (Int) -> Void
    let add: (_ next: Bool) -> Void
    let close: () -> Void
    private enum Line: Hashable { case headline, name(Int) }
    @FocusState private var typing: Line?

    var body: some View {
        let inputs = model.namedInputs
        let ready = story.missing == nil && model.may(.rundownAdd(.scene(""), before: nil))
        GeometryReader { g in
            let desk = CGRect(origin: .zero, size: g.size)
            let plan = StoryDeskPlan.parts(story.shape, in: desk)
            let low = StoryDeskPlan.isLow(desk)
            ZStack(alignment: .topLeading) {
                GlassTile(light: .within(.gold))
                let head = low ? AnyLayout(HStackLayout(spacing: 8)) : AnyLayout(VStackLayout(spacing: 8))
                head {
                    HStack(spacing: 6) {
                        kinds
                        Button(action: close) {
                            Image(systemName: "xmark").font(.system(size: 11, weight: .bold)).foregroundStyle(Color.faint).frame(width: 26, height: StoryDeskPlan.line).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain).help("Back to the scene in hand; what is put together here stays. Escape").accessibilityLabel("Close the story")
                    }
                    .frame(maxWidth: low ? 150 : .infinity)
                    TextField("Headline", text: $story.headline)
                        .glassField().font(.system(size: 13, weight: .semibold)).focused($typing, equals: .headline)
                        .frame(height: StoryDeskPlan.line)
                }
                .frame(height: StoryDeskPlan.head(desk) - 2 * StoryDeskPlan.edge)
                .padding(.horizontal, StoryDeskPlan.edge).padding(.top, StoryDeskPlan.edge)
                ForEach(Array(story.parts.enumerated()), id: \.offset) { i, part in
                    let at = plan.parts[i]
                    if i > 0 { then(before: at, after: plan.parts[i - 1]) }
                    self.part(i, part, inputs, StoryDeskPlan.most(in: desk)).frame(width: at.width, height: at.height).offset(x: at.minX, y: at.minY)
                    if let at = plan.names[i] {
                        TextField("Name, role", text: Binding { story.parts.indices.contains(i) ? story.parts[i].name : "" } set: { if story.parts.indices.contains(i) { story.parts[i].name = $0 } })
                            .glassField().font(.system(size: 12)).focused($typing, equals: .name(i))
                            .frame(width: at.width, height: at.height).offset(x: at.minX, y: at.minY)
                            .help("Shown under them: their name, and after a comma what they do")
                    }
                }
                ForEach([true, false], id: \.self) { next in
                    let at = StoryDeskPlan.key(next: next, in: desk)
                    key(next ? "NEXT" : "AT END", ready: ready, role: next ? .next : .onAir,
                        help: next ? "Every scene of it, straight after the one on the air" : "Every scene of it, at the end of the show. Return") { add(next) }
                        .frame(width: at.width, height: at.height).offset(x: at.minX, y: at.minY)
                }
            }
        }
        .onSubmit { add(false) }
        .onExitCommand(perform: close)
        .onAppear { typing = .headline }
    }

    /// Which kind of story, by what viewers see.
    private var kinds: some View {
        Menu {
            ForEach(Story.Kind.allCases) { kind in
                Button { story.begin(kind) } label: { Label(kind.title, systemImage: kind.symbol) }.help(kind.words)
            }
        } label: {
            HStack(spacing: 6) {
                Image(systemName: story.kind.symbol).font(.system(size: 11))
                Text(story.title).font(.system(size: 11, weight: .semibold)).lineLimit(1)
                Spacer(minLength: 0)
                Image(systemName: "chevron.down").font(.system(size: 8, weight: .bold)).foregroundStyle(.secondary)
            }
            .frame(maxHeight: .infinity).contentShape(Rectangle())
        }
        .menuStyle(.button).menuIndicator(.hidden)
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
        .frame(height: StoryDeskPlan.line)
        .help(story.kind.words)
    }

    /// One part comes after the other.
    @ViewBuilder private func then(before at: CGRect, after last: CGRect) -> some View {
        let beside = at.minY == last.minY, gap = StoryDeskPlan.gap
        Image(systemName: beside ? "chevron.compact.right" : "chevron.compact.down").font(.system(size: 9, weight: .bold)).foregroundStyle(Color.faint)
            .frame(width: beside ? gap : 24, height: beside ? at.height : gap)
            .offset(x: beside ? at.minX - gap : at.minX + 14, y: beside ? at.minY : at.minY - gap)
            .allowsHitTesting(false)
    }

    /// A part: raised with what it shows on it, or a place cut into the glass
    /// for what is to be put there.
    private func part(_ i: Int, _ part: Story.Part, _ inputs: [InputRow], _ most: Int) -> some View {
        let words = story.words(part, show: model.show, last: model.readingScene, inputs: inputs)
        let whole = Story.isWhole(part)
        return Menu { choices(i, part, inputs, most)
        } label: {
            HStack(spacing: 5) {
                Image(systemName: part.shows.symbol).font(.system(size: 10))
                Text(words).font(.system(size: 11, weight: whole ? .semibold : .regular)).lineLimit(1)
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
        }
        .menuStyle(.button).menuIndicator(.hidden)
        .buttonStyle(PartStyle(filled: whole))
        .contextMenu { choices(i, part, inputs, most) }
        .help(Self.help(part.shows, words, whole))
    }

    /// What can be done with a part, by a click or a right-click: what it
    /// shows, what comes after it, and that it goes.
    @ViewBuilder private func choices(_ i: Int, _ part: Story.Part, _ inputs: [InputRow], _ most: Int) -> some View {
        switch part.shows {
        case .you:
            Section("Read it from") {
                ForEach(model.show?.scenes ?? []) { s in Button(s.name ?? SoundName.of(s.id)) { story.scene = s.id } }
            }
        case .over, .speaks, .report:
            Button { pick(i) } label: { Label(part.shows.takesPictures ? "Video or Picture…" : "Video…", systemImage: "photo.on.rectangle") }
            Section("In the show") {
                ForEach(story.choices(at: i, show: model.show)) { s in
                    Button(s.title) { story = story.with(s, at: i, show: model.show) ?? story }
                }
            }
        case .both, .guest:
            ForEach(Story.guests(show: model.show, inputs: inputs)) { s in Button(s.title) { story.guest = s.source } }
        }
        Divider()
        Menu("Then") {
            ForEach(Story.Shows.allCases) { shows in
                Button { story.add(shows, after: i) } label: { Label(shows.title, systemImage: shows.symbol) }.disabled(!story.hasRoom(of: most))
            }
        }
        Button("Take Out of the Story") { story.takeOut(i) }.disabled(story.parts.count < 2)
    }

    private struct PartStyle: ButtonStyle {
        let filled: Bool

        func makeBody(configuration: Configuration) -> some View {
            if filled {
                BoardButtonStyle(role: .neutral, lit: false, light: .within(.gold), inset: 7).makeBody(configuration: configuration)
            } else {
                configuration.label.padding(.horizontal, 7).foregroundStyle(Color.faint, Color.faint).background(Slot())
            }
        }
    }

    private static func help(_ shows: Story.Shows, _ words: String, _ whole: Bool) -> String {
        switch shows {
        case .you: "You, in \(words): the scene you read from"
        case .over: whole ? "\(words), while you go on talking: its sound is off" : "A video or a picture while you go on talking: choose it, or drop it here"
        case .speaks: whole ? "\(words), with its sound" : "The video they speak in: choose it, or drop it here"
        case .report: whole ? "\(words), with its sound" : "The finished report: choose it, or drop it here"
        case .both: "\(words), side by side"
        case .guest: "\(words), alone"
        }
    }

    private func key(_ word: String, ready: Bool, role: BoardRole, help: String, _ press: @escaping () -> Void) -> some View {
        let count = story.parts.count
        return Button(action: press) {
            HStack(spacing: 8) {
                KeyWord(word)
                KeyNote(count == 1 ? "1 scene" : "\(count) scenes")
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: role, lit: false, acts: ready && role == .onAir, light: ready && role == .next ? .within(.green) : nil, cut: .tile, inset: 0))
        .disabled(!ready)
        .help(story.missing ?? help)
    }
}

/// The light on the part of the story that what is in the hand would be.
struct StoryPartLight: View {
    let part: Int
    let shape: [Story.Shows]
    let desk: CGRect

    var body: some View {
        let parts = StoryDeskPlan.parts(shape, in: desk).parts
        if parts.indices.contains(part) {
            let at = parts[part].insetBy(dx: -2, dy: -2)
            LampFrame(lamp: .green, width: 2, radius: 8).frame(width: at.width, height: at.height).offset(x: at.minX, y: at.minY)
        }
    }
}

extension ShellModel {
    /// The inputs' rows, by the operator's own names for them.
    var namedInputs: [InputRow] {
        Inputs.rows(status: status, telemetry: telemetry, show: show,
                    names: InputNames.decode(UserDefaults.standard.string(forKey: InputNames.storageKey) ?? "{}"))
    }

    /// What one of them is called, there or not.
    func inputName(_ source: String) -> String {
        namedInputs.first { $0.id == source }?.name ?? (source.hasPrefix("guest:") ? "The guest" : "The camera")
    }
}
