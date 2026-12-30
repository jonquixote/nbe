import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

// A picture under the hand, on the monitor it is on (v0.4.46 row 33). Drag it
// to move it, drag a corner to size it, an edge to crop it, click it for its row in the Scene
// list, double-click it for the way the show has it, Escape puts back the one
// in the hand. `NBEShell/ElementHands.swift` decides, this draws.

/// What the Scene list and the monitors share: the element picked, and the
/// one the pointer is on or the hand has.
@MainActor
final class ElementHands: ObservableObject {
    @Published var place = InspectedScene.Place.next
    /// What the scene on the air is made of is locked (row 78).
    @Published var lock = LiveLock()
    @Published var picked: PickedElement? { didSet { if picked != oldValue { dial = nil } } }
    /// What the fader of its row is on (row 66).
    @Published var dial: RowDial?
    /// A row of the Scene list in the hand, and files over the list (v0.4.46
    /// row 37).
    let lifting = RowDragFeed()
    let filing = FileDragFeed()
    /// What is being put in frames, and their words (row 69).
    let frames = FrameHands()
    /// A picture of a slideshow in the hand, along the others (row 62).
    let sliding = SlideDragFeed()
    /// The Scene list while it is open: where it is, in the board's own
    /// coordinates, and the scene it has (row 64); locked, it takes nothing.
    var list: (frame: CGRect, scene: InspectedScene, locked: Bool)?
    /// The element whose row in the Scene list the pointer is on.
    @Published var pointed: PickedElement?
    @Published fileprivate(set) var drag: ElementDrag?
    /// Where the hand put the picture, until the control plane says so too.
    @Published fileprivate(set) var put: (element: String, box: ShowStateView.Box, crop: ShowStateView.Crop, guides: [ElementDrag.Guide])?
    /// Escape was pressed, or the press was on no picture: the rest of this
    /// press means nothing.
    fileprivate var over = false
    fileprivate var send: ((ShowStateView.Box, ShowStateView.Crop) -> Void)?
    fileprivate var clicked: (element: String, at: Date)?

    init() {
        // A snapshot opens it as asked: `-fixture.place onAir -fixture.open SCN_TWO_SHOT/cam`.
        guard boardFixture else { return }
        place = UserDefaults.standard.string(forKey: "fixture.place").flatMap(InspectedScene.Place.init) ?? .next
        if UserDefaults.standard.bool(forKey: "fixture.unlocked") { lock.turn(viewItem: "B2") }
        let open = UserDefaults.standard.string(forKey: "fixture.open")?.split(separator: "/").map(String.init) ?? []
        if open.count == 2 { picked = PickedElement(scene: open[0], element: open[1]) }
        let on = UserDefaults.standard.string(forKey: "fixture.dial")
        dial = on.flatMap(ShowStateView.Effect.init).map(RowDial.effect) ?? on.flatMap(FramePart.init).map(RowDial.frame)
    }

    /// Escape: the picture in the hand goes back to where it was. True when
    /// there was one.
    func cancel() -> Bool {
        if lifting.cancel() || sliding.cancel() { return true }
        guard let drag else { return false }
        self.drag = nil
        over = true
        if put != nil {
            send?(drag.from, drag.shown)
            put = (drag.grip.element, drag.from, drag.shown, [])
            letGo()
        }
        return true
    }

    /// Show the place let go of for a moment, then the control plane's.
    fileprivate func letGo() {
        let (box, crop) = (put?.box, put?.crop)
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            if drag == nil, put?.box == box, put?.crop == crop { put = nil }
        }
    }
}

struct ElementHandsView: View {
    @ObservedObject var model: ShellModel
    @ObservedObject var hands: ElementHands
    let place: InspectedScene.Place
    let scene: InspectedScene
    let size: CGSize
    @AppStorage(InputNames.storageKey) private var namesJSON = "{}"
    @State private var hover: ElementGrip?

    /// A corner counts from this near, and a line holds from this near.
    private var corner: CGSize { CGSize(width: 11 / size.width, height: 11 / size.height) }
    private var hold: CGSize { CGSize(width: 7 / size.width, height: 7 / size.height) }

    var body: some View {
        let names = InputNames.decode(namesJSON)
        let inputs = Inputs.rows(status: model.status, telemetry: model.telemetry, show: model.show, names: names)
        let stated = ElementInspector.rows(show: model.show, scene: scene.id, inputs: inputs, names: names, package: model.status.package?.path)
        let rows = stated.map { row in hands.put.flatMap { $0.element == row.id ? row.at($0.box, $0.crop) : nil } ?? row }
        ZStack(alignment: .topLeading) {
            Color.clear
            if let id = shown, let row = rows.first(where: { $0.id == id }), row.movable { outline(row) }
            if hands.drag != nil { ForEach(hands.put?.guides ?? [], id: \.self, content: line) }
        }
        .frame(width: size.width, height: size.height)
        .contentShape(Rectangle())
        .gesture(DragGesture(minimumDistance: 0).onChanged { moved($0, rows) }.onEnded { ended($0, rows) })
        .onContinuousHover { phase in
            if case .active(let p) = phase {
                hover = grip(at: p, rows)
                if hands.drag == nil { cursor(hover).set() }
            } else {
                hover = nil
                NSCursor.arrow.set()
            }
        }
        .onChange(of: stated) { _, now in
            // The control plane says so too: its word again from here.
            if hands.drag == nil, let put = hands.put, let row = now.first(where: { $0.id == put.element }), row.box.isAbout(put.box), row.crop == put.crop { hands.put = nil }
        }
        .onDisappear { hands.drag = nil }
        .help(hover == nil ? "" : "Drag to move it, a corner to size it, an edge to crop it. Double-click puts it back the way the show has it")
    }

    // MARK: The hand

    private func part(_ p: CGPoint) -> CGPoint { CGPoint(x: p.x / size.width, y: p.y / size.height) }

    private func grip(at p: CGPoint, _ rows: [ElementRow]) -> ElementGrip? {
        ElementGrip.at(part(p), rows: rows, picked: hands.picked.flatMap { $0.scene == scene.id ? $0.element : nil }, reach: corner)
    }

    private func moved(_ v: DragGesture.Value, _ rows: [ElementRow]) {
        guard !hands.over else { return }
        if hands.drag == nil {
            guard let grip = grip(at: v.startLocation, rows), let row = rows.first(where: { $0.id == grip.element }),
                  let drag = ElementDrag(grip: grip, rows: rows, start: part(v.startLocation)) else {
                hands.over = true
                return
            }
            hands.drag = drag
            hands.put = nil
            // On a monitor it is this scene's picture that moves, and no other's.
            let crops = ElementGrip.Part.edges.contains(grip.part) && !row.fills
            hands.send = { model.setElement(ElementInspector.put($0, crop: crops ? $1 : nil, row, in: scene, everyScene: false)) }
        }
        // A press that has not gone anywhere is a click.
        guard let drag = hands.drag, hands.put != nil || hypot(v.translation.width, v.translation.height) >= 3 else { return }
        if drag.grip.part == .body { NSCursor.closedHand.set() }
        let (box, crop, guides) = drag.box(at: part(v.location), reach: hold, free: NSEvent.modifierFlags.contains(.command))
        let same = hands.put?.box == box && hands.put?.crop == crop
        hands.put = (drag.grip.element, box, crop, guides)
        if !same { hands.send?(box, crop) }
    }

    private func ended(_ v: DragGesture.Value, _ rows: [ElementRow]) {
        defer {
            hands.drag = nil
            hands.over = false
        }
        guard let drag = hands.drag else { return }
        let picked = PickedElement(scene: scene.id, element: drag.grip.element)
        hands.place = place
        hands.picked = picked
        if hands.put != nil {
            hands.letGo()
        } else if let last = hands.clicked, last.element == picked.element, Date().timeIntervalSince(last.at) < NSEvent.doubleClickInterval {
            hands.clicked = nil
            if let back = rows.first(where: { $0.id == picked.element }).flatMap({ ElementInspector.asPlanned($0, in: scene) }) { model.setElement(back) }
        } else {
            hands.clicked = (picked.element, Date())
        }
    }

    private func cursor(_ grip: ElementGrip?) -> NSCursor {
        guard let grip else { return .arrow }
        if grip.part == .body { return .openHand }
        guard #available(macOS 15, *) else {
            return switch grip.part {
            case .left, .right: .resizeLeftRight
            case .top, .bottom: .resizeUpDown
            default: .crosshair
            }
        }
        return switch grip.part {
        case .topLeft: .frameResize(position: .topLeft, directions: .all)
        case .topRight: .frameResize(position: .topRight, directions: .all)
        case .bottomLeft: .frameResize(position: .bottomLeft, directions: .all)
        case .left: .frameResize(position: .left, directions: .all)
        case .right: .frameResize(position: .right, directions: .all)
        case .top: .frameResize(position: .top, directions: .all)
        case .bottom: .frameResize(position: .bottom, directions: .all)
        default: .frameResize(position: .bottomRight, directions: .all)
        }
    }

    // MARK: The light round it

    /// Only what is in the hand, under the pointer, or pointed at in the list:
    /// the picture is otherwise as the viewers see it.
    private var shown: String? {
        hands.drag?.grip.element ?? hover?.element ?? hands.pointed.flatMap { $0.scene == scene.id ? $0.element : nil }
    }

    private func outline(_ row: ElementRow) -> some View {
        let light = Color.core(scene.live ? Lamp.gold : Lamp.green)
        let w = row.box.w * size.width, h = row.box.h * size.height
        let sized = hands.put != nil && hands.drag.map { ElementGrip.Part.corners.contains($0.grip.part) } == true
        let words = sized ? "\(row.name) \(Int((row.box.w * 100).rounded()))%" : row.crop == .all ? row.name : "\(row.name), cropped"
        return ZStack(alignment: .topLeading) {
            Rectangle().strokeBorder(.black.opacity(0.55), lineWidth: 3)
            Rectangle().strokeBorder(light, lineWidth: 1.5)
            ForEach(ElementGrip.Part.corners, id: \.self) { part in
                Rectangle().fill(light).frame(width: 7, height: 7).frame(width: w, height: h, alignment: Self.alignment(part))
            }
            ForEach(row.isGroup ? [] : ElementGrip.Part.edges, id: \.self) { part in
                let lies = part == .top || part == .bottom
                Rectangle().fill(light).frame(width: lies ? 16 : 4, height: lies ? 4 : 16).frame(width: w, height: h, alignment: Self.alignment(part))
            }
            Text(words).font(.system(size: 11, weight: .semibold)).monospacedDigit().foregroundStyle(.white).lineLimit(1).fixedSize()
                .padding(.horizontal, 6).padding(.vertical, 3).background(.black.opacity(0.7)).padding(9)
        }
        .frame(width: w, height: h)
        .offset(x: row.box.x * size.width, y: row.box.y * size.height)
        .allowsHitTesting(false)
    }

    private func line(_ guide: ElementDrag.Guide) -> some View {
        let (at, across): (Double, Bool) = switch guide {
        case .x(let x): (x * size.width, false)
        case .y(let y): (y * size.height, true)
        }
        return Rectangle().fill(.white.opacity(0.85))
            .frame(width: across ? size.width : 1, height: across ? 1 : size.height)
            .offset(x: across ? 0 : min(at, size.width - 1), y: across ? min(at, size.height - 1) : 0)
            .allowsHitTesting(false)
    }

    private static func alignment(_ part: ElementGrip.Part) -> Alignment {
        switch part {
        case .body: .center
        case .topLeft: .topLeading
        case .topRight: .topTrailing
        case .bottomLeft: .bottomLeading
        case .bottomRight: .bottomTrailing
        case .left: .leading
        case .right: .trailing
        case .top: .top
        case .bottom: .bottom
        }
    }
}
