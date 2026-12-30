import NBEProtocol
import NBEShell
import SwiftUI

// A slideshow in the Scene list (v0.4.46 row 62). Its row takes it one picture
// on or back; open, it has its pictures in a line, to press, drag and take
// out, and under them how it goes. `Slideshow` decides, this draws.

/// "‹ 2 of 7 ›" on a slideshow's row, while it is on a monitor.
struct SlideStepper: View {
    @ObservedObject var model: ShellModel
    let row: ElementRow
    let words: String
    let scene: InspectedScene

    var body: some View {
        HStack(spacing: 2) {
            step(-1, "chevron.left", "Back to the picture before")
            Text(words).font(.system(size: 11, weight: .semibold)).monospacedDigit().foregroundStyle(Color.etched).lineLimit(1).fixedSize()
            step(1, "chevron.right", "On to the next picture")
        }
    }

    private func step(_ by: Int, _ symbol: String, _ help: String) -> some View {
        let command = Slideshow.step(by, row, in: scene)
        return Button { model.run(command) } label: {
            Image(systemName: symbol).font(.system(size: 11, weight: .bold)).frame(width: 24, height: 24).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: scene.live ? .onAir : .next, lit: false, acts: true, inset: 0))
        .disabled(!model.may(command)).help(help).accessibilityLabel(help)
    }
}

/// A picture of a slideshow in the hand.
struct SlideDrag: Equatable {
    let picture: String
    var at: CGPoint
}

extension SlideDrag: HeldInHand { var what: String { picture } }
typealias SlideDragFeed = DragFeed<SlideDrag>

/// Its pictures in their order, as many as there is room for, and the key that
/// adds more.
struct SlideStrip: View {
    @ObservedObject var model: ShellModel
    @ObservedObject var feed: SlideDragFeed
    let row: ElementRow
    let slides: ShowStateView.Slides
    let now: Slideshow.Now
    let scene: InspectedScene
    let rows: [ElementRow]
    let add: () -> Void
    /// Pages on from the one the picture that is up is on.
    @State private var turned = 0
    /// Where the pictures begin, in the board's own coordinates.
    @State private var left = 0.0

    private var at: Int? { if case .picture(let i) = now { i } else { nil } }

    var body: some View {
        GeometryReader { g in
            let p = Slideshow.page(count: slides.pictures.count, at: at, width: g.size.width - Self.add, turned: turned)
            HStack(spacing: 0) {
                if p.of > 1 { turn(-1, "chevron.left", "The pictures before", p.number > 0) }
                HStack(spacing: 0) {
                    ForEach(p.range, id: \.self) { i in picture(i, on: p.range) }
                }
                .onGeometryChange(for: Double.self) { $0.frame(in: .named(BoardSpace.name)).minX } action: { left = $0 }
                .overlay(alignment: .topLeading) { light(p.range) }
                if p.of > 1 { turn(1, "chevron.right", "The pictures after", p.number + 1 < p.of) }
                Button(action: add) {
                    Image(systemName: "plus").font(.system(size: 11)).frame(width: Self.add - 2, height: Slideshow.pictureHeight).contentShape(Rectangle())
                }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: false, inset: 0))
                .disabled(!model.may(.sceneSet(sceneId: scene.id, elements: [])))
                .help("Add pictures. They can be dropped on \(row.name) too").accessibilityLabel("Add pictures")
                Spacer(minLength: 0)
            }
        }
        .frame(height: Slideshow.pictureHeight)
        .onChange(of: at) { turned = 0 }
    }

    /// Room for the key that adds.
    private static let add = 28.0

    private func picture(_ i: Int, on page: Range<Int>) -> some View {
        let p = slides.pictures[i]
        let go = Slideshow.go(to: p.id, row, in: scene)
        // On no monitor it cannot be shown; it can be dragged all the same.
        let may = now != .away && model.may(go)
        return Button { if may { model.run(go) } } label: {
            SlidePicture(picture: p, number: i + 1, lamp: at == i ? (scene.live ? .gold : .green) : nil)
                .frame(width: Slideshow.pictureWidth, height: Slideshow.pictureHeight).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .opacity(feed.drag?.picture == p.id ? 0.35 : 1)
        .modifier(Draggable(feed: feed, held: { SlideDrag(picture: p.id, at: $0) }, click: { if may { model.run(go) } }) { drag in
            guard let command = Slideshow.move(p.id, to: gap(drag, page), row, rows: rows, in: scene), model.may(command) else { return }
            model.run(command)
        })
        .contextMenu {
            Button("Show It Now") { model.run(go) }.disabled(!may)
            Divider()
            ForEach(Slideshow.menu(p.id, row, rows: rows, in: scene)) { c in
                Button(c.not.map { "\(c.title) (\($0))" } ?? c.title) { model.run(c.command) }.disabled(c.not != nil || !model.may(c.command))
            }
        }
        .help(Self.words(p, i + 1, may))
        .accessibilityLabel("Picture \(i + 1), \(p.name)")
    }

    private static func words(_ p: ShowStateView.Slides.Picture, _ number: Int, _ may: Bool) -> String {
        let what = switch p.state {
        case "loading": "\(p.name) is still getting ready"
        case "failed": "\(p.name) cannot be shown"
        case "missing": "\(p.name) is missing"
        default: "\(number). \(p.name)"
        }
        return what + (may ? ". Press to show it, drag it to another place, or right-click for more" : ". Drag it to another place, or right-click for more")
    }

    private func gap(_ drag: SlideDrag, _ page: Range<Int>) -> Int {
        min(page.upperBound, max(page.lowerBound, page.lowerBound + Int(((drag.at.x - left) / Slideshow.pictureWidth).rounded())))
    }

    /// Where the picture in the hand would go.
    @ViewBuilder private func light(_ page: Range<Int>) -> some View {
        if let drag = feed.drag, case let gap = gap(drag, page), Slideshow.move(drag.picture, to: gap, row, rows: rows, in: scene) != nil {
            Rectangle().fill(.white).frame(width: 3, height: Slideshow.pictureHeight).shadow(color: .white.opacity(0.9), radius: 5)
                .offset(x: Double(gap - page.lowerBound) * Slideshow.pictureWidth - 1.5).allowsHitTesting(false)
        }
    }

    private func turn(_ by: Int, _ symbol: String, _ words: String, _ may: Bool) -> some View {
        Button { turned += by } label: {
            Image(systemName: symbol).font(.system(size: 9, weight: .bold)).foregroundStyle(Color.faint)
                .frame(width: Slideshow.turnWidth, height: Slideshow.pictureHeight).contentShape(Rectangle())
        }
        .buttonStyle(.plain).disabled(!may).opacity(may ? 1 : 0.3).help(words).accessibilityLabel(words)
    }
}

/// One of them, small: its number until it is read, and a line under the one
/// that is up.
private struct SlidePicture: View {
    let picture: ShowStateView.Slides.Picture
    let number: Int
    let lamp: Lamp?
    @State private var image: CGImage?

    var body: some View {
        ZStack {
            Color.black.opacity(0.45)
            if let image {
                Image(decorative: image, scale: 1).resizable().interpolation(.medium).aspectRatio(contentMode: .fill)
                    .frame(width: Slideshow.pictureWidth - 2, height: Slideshow.pictureHeight).clipped()
            } else {
                Text("\(number)").font(.system(size: 11, weight: .semibold)).monospacedDigit().foregroundStyle(Color.faint)
            }
            if picture.state == "failed" || picture.state == "missing" {
                Color.black.opacity(0.5)
                Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 11)).foregroundStyle(Color.core(.orange))
            }
        }
        .opacity(lamp != nil ? 1 : 0.72)
        .overlay(alignment: .bottom) {
            if let lamp { Rectangle().fill(Color.core(lamp)).frame(height: 3).shadow(color: Color.core(lamp), radius: 3) }
        }
        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous)).padding(.horizontal, 1.5)
        .task(id: "\(picture.path ?? "")\(picture.state)") {
            guard let path = picture.path else { return }
            image = await SmallPictures.of(path)
        }
    }
}

/// How it goes: a key for each thing about it, and what it can be instead.
struct SlideSettings: View {
    @ObservedObject var model: ShellModel
    let settings: [Slideshow.Setting]
    let height: Double

    var body: some View {
        HStack(spacing: 0) {
            ForEach(settings) { s in
                Menu {
                    Section(s.title) {
                        ForEach(s.choices) { c in
                            Toggle(c.title, isOn: Binding(get: { c.on }, set: { _ in if !c.on { model.run(c.command) } }))
                        }
                    }
                } label: {
                    Text(s.word).font(.system(size: 10.5, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.65)
                        .padding(.horizontal, 5)
                        .frame(maxWidth: .infinity).frame(height: height).contentShape(Rectangle())
                }
                .menuStyle(.button).menuIndicator(.hidden)
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: false, inset: 0))
                .disabled(!(s.choices.first.map { model.may($0.command) } ?? false))
                .help(help(s))
                .accessibilityLabel("\(s.title): \(s.word)")
            }
        }
    }

    private func help(_ s: Slideshow.Setting) -> String {
        s.choices.first(where: \.on).map { "\(s.title): \($0.title)" } ?? s.title
    }
}

/// Files over a slideshow's row: their pictures go into it.
struct FileOverSlides: View {
    @ObservedObject var feed: FileDragFeed
    let live: Bool

    var body: some View {
        if let drag = feed.drag {
            let lamp: Lamp = !drag.hasPictures ? .orange : live ? .red : .green
            Text(drag.hasPictures ? "Let go: into the slideshow" : "A slideshow shows pictures").font(.system(size: 12, weight: .bold)).foregroundStyle(Color.core(lamp))
                .lineLimit(1).minimumScaleFactor(0.7).padding(.horizontal, 8)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(GlassTile(light: .within(lamp), cut: .row))
                .allowsHitTesting(false)
        }
    }
}
