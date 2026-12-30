import NBEProtocol
import NBEShell
import SwiftUI

// The recall strip (v0.4.46 row 77): the eight slots with G and C between
// them, at the board's very foot, under the scenes, as Q W E R, G, C and
// U I O P lie under the numbers on the keyboard. `NBEShell/Slots.swift` decides.

/// Something of the library on its way into a slot, or out of one into another.
struct SlotDrag: Equatable, HeldInHand {
    let kept: Kept
    let name: String
    /// The slot it was picked up from.
    var from: Int?
    var at: CGPoint
    var what: String { "\(kept)\(from ?? -1)" }
}

typealias SlotDragFeed = DragFeed<SlotDrag>

/// The way into the slots, for whatever in the library can go in one.
struct IntoSlots {
    let feed: SlotDragFeed
    let drop: @MainActor (SlotDrag) -> Void
    let put: @MainActor (Kept?, Int) -> Void
    /// By its name (v0.4.46 row 82).
    let find: @MainActor (Int) -> Void
}

extension EnvironmentValues {
    private struct IntoSlotsKey: EnvironmentKey { static let defaultValue: IntoSlots? = nil }
    var intoSlots: IntoSlots? {
        get { self[IntoSlotsKey.self] }
        set { self[IntoSlotsKey.self] = newValue }
    }
}

/// "Put in Slot ▸ Q … P", in the right-click menu of what can go in one.
struct SlotLines: View {
    let kept: Kept
    @Environment(\.intoSlots) private var into

    var body: some View {
        if let into {
            Menu("Put in Slot") {
                ForEach(RecallSlot.keys.indices, id: \.self) { i in Button(RecallSlot.keys[i]) { into.put(kept, i) } }
            }
        }
    }
}

/// Can be dragged to a slot; a click of it is a click still.
struct SlotCarried: ViewModifier {
    let kept: Kept
    let name: String
    let click: () -> Void
    @Environment(\.intoSlots) private var into

    func body(content: Content) -> some View {
        if let into {
            content.modifier(Draggable(feed: into.feed, held: { SlotDrag(kept: kept, name: name, at: $0) }, click: click, drop: into.drop))
        } else {
            content
        }
    }
}

struct SlotRow: View {
    @ObservedObject var model: ShellModel
    let slots: [RecallSlot]
    let graphic: SceneGraphic
    /// A graphic is up by hand: C has something to do.
    let clears: Bool
    /// A field has the keyboard.
    let typing: Bool
    let press: (BoardKey) -> Void
    @Environment(\.intoSlots) private var into
    @AppStorage("operate.previewOn") private var previewOn = true

    var body: some View {
        GeometryReader { g in
            let at = SlotStrip.frames(in: CGRect(origin: .zero, size: g.size))
            ZStack(alignment: .topLeading) {
                ForEach(slots) { s in key(s, at.slots[s.id].size).placed(at.slots[s.id]) }
                graphicKey.placed(at.graphic)
                clearKey.placed(at.clear)
            }
        }
    }

    /// Its letter, as on the keyboard; faint while the keyboard types.
    private func letter(_ l: String) -> some View {
        Text(l).font(.system(size: 13, weight: .bold, design: .rounded)).foregroundStyle(.secondary).opacity(typing ? 0.25 : 1)
    }

    @ViewBuilder private func key(_ s: RecallSlot, _ size: CGSize) -> some View {
        if s.holds == nil {
            Menu { choices(s.id) } label: {
                HStack(spacing: 6) {
                    letter(s.key)
                    Image(systemName: s.symbol).font(.system(size: 10, weight: .semibold)).foregroundStyle(Color.faint)
                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
            }
            .menuStyle(.button).menuIndicator(.hidden)
            .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
            .help(s.help).accessibilityLabel("Slot \(s.key), empty")
        } else {
            Button { press(.slot(s.id)) } label: {
                HStack(spacing: 6) {
                    letter(s.key)
                    if case .media(let id) = s.holds, size.width > 128, let tile = MediaLibrary.tiles(model.show, rate: boardRate).first(where: { $0.id == id }) {
                        MediaPicture(tile: tile, inset: 0).frame(width: (size.height - 14) * 16 / 9, height: size.height - 14)
                    } else {
                        Image(systemName: s.symbol).font(.system(size: 10)).foregroundStyle(.secondary)
                    }
                    Text(s.name).font(.system(size: 11.5, weight: .semibold)).lineLimit(size.height > 40 ? 2 : 1).minimumScaleFactor(0.75)
                        .multilineTextAlignment(.leading)
                    Spacer(minLength: 0)
                }
                .opacity(s.role == .done ? 0.45 : 1)
                .frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
            }
            .buttonStyle(BoardButtonStyle(role: s.isLit ? s.role : .neutral, lit: s.isLit, airs: model.monitors.view != nil && s.airs(previewOn: previewOn)))
            .help(s.help).accessibilityLabel("Slot \(s.key), \(s.name)")
            .contextMenu {
                Menu("Change To") { choices(s.id) }
                Button("Empty Slot \(s.key)") { into?.put(nil, s.id) }
            }
            .modifier(SlotMoved(slot: s) { press(.slot(s.id)) })
            .modifier(Dots {
                Menu("Change To") { choices(s.id) }
                Button("Empty Slot \(s.key)") { into?.put(nil, s.id) }
            })
        }
    }

    @ViewBuilder private func choices(_ slot: Int) -> some View {
        let groups = RecallSlot.choices(show: model.show, pages: model.graphicPages, rate: boardRate)
        if groups.isEmpty { Text("Open a show first") } else {
            Button("Find by Name\u{2026}") { into?.find(slot) }
            Divider()
        }
        ForEach(groups) { g in
            Menu {
                ForEach(g.choices) { c in Button(c.name) { into?.put(c.holds, slot) } }
            } label: { Label(g.title, systemImage: g.symbol) }
        }
    }

    private var graphicKey: some View {
        Button { press(.graphic) } label: {
            HStack(spacing: 8) {
                letter("G")
                VStack(alignment: .leading, spacing: 1) {
                    Text(graphic.title ?? "No graphic here").font(.system(size: 11.5, weight: .semibold)).lineLimit(1).minimumScaleFactor(0.7)
                        .opacity(graphic.title == nil ? 0.45 : 1)
                    // Said where the letters are, for as long as it is so.
                    if typing {
                        // On its own dark plate: the key under it may be gold.
                        Text("KEYS ARE TYPING").font(.system(size: 9, weight: .bold)).tracking(0.6).foregroundStyle(Color.core(.orange)).lineLimit(1)
                            .padding(.horizontal, 5).padding(.vertical, 1).background(RoundedRectangle(cornerRadius: 3).fill(.black.opacity(0.85))).padding(.leading, -5)
                    } else {
                        KeyNote("THIS SCENE")
                    }
                }
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: graphic.isUp ? .onAir : .neutral, lit: graphic.isUp, airs: graphic.title != nil && !graphic.isUp))
        .help(graphic.title.map { graphic.isUp ? "Take \($0) down (G)" : "Put \($0) up (G); it goes with its scene, and G takes it down" } ?? graphic.why)
    }

    private var clearKey: some View {
        Button { press(.clear) } label: {
            HStack(spacing: 6) {
                letter("C")
                Text("CLEAR").font(.system(size: 11, weight: .semibold)).tracking(0.3).lineLimit(1).minimumScaleFactor(0.7).opacity(clears ? 1 : 0.45)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: clears))
        .help("Every graphic put up by hand comes down (C). The logo, the clock and what came with the scene stay")
    }
}

/// What is in a slot can be carried to another; the two change places.
private struct SlotMoved: ViewModifier {
    let slot: RecallSlot
    let click: () -> Void
    @Environment(\.intoSlots) private var into

    func body(content: Content) -> some View {
        if let into, let kept = slot.holds {
            content.modifier(Draggable(feed: into.feed, held: { SlotDrag(kept: kept, name: slot.name, from: slot.id, at: $0) }, click: click, drop: into.drop))
        } else {
            content
        }
    }
}

private extension View {
    func placed(_ r: CGRect) -> some View { frame(width: r.width, height: r.height).offset(x: r.minX, y: r.minY) }
}

/// The slot under what is in the hand, whatever it is.
struct SlotLight: View {
    let name: String
    let at: CGPoint
    let layout: OperateLayout
    /// Why it cannot go in one.
    var cannot: String?

    var body: some View {
        let strip = layout.slots
        if let i = strip.slot(at: at) {
            let r = strip.slots[i], lamp: Lamp = cannot == nil ? .white : .orange
            LampFrame(lamp: lamp, width: 3).frame(width: r.width, height: r.height).offset(x: r.minX, y: r.minY)
            OverTile(name: name, words: cannot ?? "Let go: on the \(RecallSlot.keys[i]) key", lamp: lamp, tile: r, row: layout.slotsFrame)
        }
    }
}

struct SlotDragView: View {
    @ObservedObject var feed: SlotDragFeed
    let layout: OperateLayout

    var body: some View {
        ZStack(alignment: .topLeading) {
            if let drag = feed.drag {
                if layout.slots.slot(at: drag.at) == nil {
                    InHand(name: drag.name, width: 170, lamp: .white, at: drag.at)
                } else {
                    SlotLight(name: drag.name, at: drag.at, layout: layout)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .allowsHitTesting(false)
    }
}
