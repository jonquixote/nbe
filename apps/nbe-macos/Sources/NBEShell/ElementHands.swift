import CoreGraphics
import Foundation
import NBEProtocol

// A picture moved where it is (v0.4.46 row 33; sheet 1 A6: "drag/resize on
// the monitor"). A press on a picture in the monitor takes hold of it; a drag
// moves it, from a corner sizes it, and from an edge crops it (row 58). This
// decides what a hand has hold of
// and where the picture goes; the views draw it. Every place here is in parts
// of the frame, 0 to 1 from its top left corner, as an element's box is.

/// What a hand has hold of.
public struct ElementGrip: Equatable, Sendable {
    public enum Part: Equatable, Sendable, CaseIterable {
        case body, topLeft, topRight, bottomLeft, bottomRight, left, right, top, bottom

        public static let corners: [Part] = [.topLeft, .topRight, .bottomLeft, .bottomRight]
        public static let edges: [Part] = [.left, .right, .top, .bottom]

        /// Which way it lies from the box's middle; the body, nowhere.
        var side: (x: Double, y: Double) {
            switch self {
            case .body: (0, 0)
            case .topLeft: (-1, -1)
            case .topRight: (1, -1)
            case .bottomLeft: (-1, 1)
            case .bottomRight: (1, 1)
            case .left: (-1, 0)
            case .right: (1, 0)
            case .top: (0, -1)
            case .bottom: (0, 1)
            }
        }
    }

    public let element: String
    public let part: Part

    public init(element: String, part: Part) {
        self.element = element
        self.part = part
    }

    /// What a press at `p` takes hold of: the picked picture first, else the
    /// topmost one there. `reach` is how near a corner counts; an edge counts
    /// from half as near, so that a small picture can still be moved.
    ///
    /// What is in a group goes with it: a press on it takes the group, unless
    /// it was picked in the Scene list itself (row 60). A group is taken by
    /// the things in it, not by the room between them, and by its corners.
    ///
    /// A picture that fills the frame has nowhere to go, so only its corners
    /// and edges take hold; one behind other pictures is the scene's background, and is
    /// left alone unless it was picked in the Scene list.
    public static func at(_ p: CGPoint, rows: [ElementRow], picked: String?, reach: CGSize) -> ElementGrip? {
        let there = rows.filter { $0.movable && $0.visible && $0.opacity > 0 && ($0.group == nil || $0.id == picked) }
        let free = there.enumerated().filter { i, row in i == 0 || !isFull(row.box) || row.id == picked }.map(\.element)
        for row in free.filter({ $0.id == picked }) + free.filter({ $0.id != picked }) {
            let b = row.box
            for part in Part.corners {
                let corner = CGPoint(x: b.x + b.w * (1 + part.side.x) / 2, y: b.y + b.h * (1 + part.side.y) / 2)
                if abs(p.x - corner.x) <= reach.width, abs(p.y - corner.y) <= reach.height { return ElementGrip(element: row.id, part: part) }
            }
            for part in row.isGroup ? [] : Part.edges {
                let (x, y) = (b.x + b.w * (1 + part.side.x) / 2, b.y + b.h * (1 + part.side.y) / 2)
                let on = part.side.y == 0 ? abs(p.x - x) <= reach.width / 2 && p.y >= b.y && p.y <= b.y + b.h
                    : abs(p.y - y) <= reach.height / 2 && p.x >= b.x && p.x <= b.x + b.w
                if on { return ElementGrip(element: row.id, part: part) }
            }
            if !isFull(b), pictures(of: row, rows).contains(where: { p.x >= $0.x && p.x <= $0.x + $0.w && p.y >= $0.y && p.y <= $0.y + $0.h }) {
                return ElementGrip(element: row.id, part: .body)
            }
        }
        return nil
    }

    /// Where a row is seen: a group, wherever something in it is.
    private static func pictures(of row: ElementRow, _ rows: [ElementRow]) -> [ShowStateView.Box] {
        let inside = row.isGroup ? rows.filter { $0.group == row.id && $0.movable && $0.visible } : []
        return inside.isEmpty ? [row.box] : inside.flatMap { pictures(of: $0, rows) }
    }

    static func isFull(_ b: ShowStateView.Box) -> Bool { b.w >= 0.99 && b.h >= 0.99 }
}

/// A picture under the hand: from where, and where to.
public struct ElementDrag: Equatable, Sendable {
    /// A line the picture came to rest on, across the whole frame.
    public enum Guide: Equatable, Hashable, Sendable {
        case x(Double), y(Double)
    }

    public let grip: ElementGrip
    public let from: ShowStateView.Box
    /// The part of the picture that was shown.
    public let shown: ShowStateView.Crop
    let start: CGPoint
    /// It is in a frame (row 69), or a chart (row 70): its box has any shape,
    /// and an edge moves a side of the box, for it fills the place it is given.
    let anyShape: Bool
    /// The lines it comes to rest on: the frame's edges, its margins (those
    /// of `BoxPreset`) and middle, and the other pictures' edges and middles.
    let xs: [Double]
    let ys: [Double]

    public init?(grip: ElementGrip, rows: [ElementRow], start: CGPoint) {
        guard let row = rows.first(where: { $0.id == grip.element }) else { return nil }
        self.grip = grip
        from = row.box
        shown = row.crop
        anyShape = row.fills
        self.start = start
        // What goes along with it is no line to rest on: what is in it, and
        // the groups it is in.
        let along = Set(Layers.block(of: row.id, rows).map(\.id) + Layers.groups(of: row.id, rows))
        let others = rows.filter { !along.contains($0.id) && $0.visible && $0.movable && !ElementGrip.isFull($0.box) }.map(\.box)
        xs = [0, 0.03, 0.5, 0.97, 1] + others.flatMap { [$0.x, $0.x + $0.w / 2, $0.x + $0.w] }
        ys = [0, 0.04, 0.5, 0.96, 1] + others.flatMap { [$0.y, $0.y + $0.h / 2, $0.y + $0.h] }
    }

    /// The smallest a picture gets, as a part of the frame.
    static let least = 0.08

    /// Where the picture is with the hand at `p`, and the part of it that is
    /// shown: always whole inside the frame, so none is ever lost. Within
    /// `reach` of a line it rests on it, unless `free`.
    public func box(at p: CGPoint, reach: CGSize, free: Bool = false) -> (box: ShowStateView.Box, crop: ShowStateView.Crop, guides: [Guide]) {
        let dx = p.x - start.x, dy = p.y - start.y, reach = free ? .zero : reach
        if anyShape, grip.part != .body {
            let (box, guides) = stretched(dx, dy, reach)
            return (box, shown, guides)
        }
        if ElementGrip.Part.edges.contains(grip.part) { return cropped(dx, dy, reach) }
        let (box, guides) = grip.part == .body ? moved(dx, dy, reach) : sized(dx, dy, reach)
        return (box, shown, guides)
    }

    /// The sides under the hand go with it, each by itself, and the others
    /// stay where they are.
    private func stretched(_ dx: Double, _ dy: Double, _ reach: CGSize) -> (ShowStateView.Box, [Guide]) {
        func side(_ way: Double, _ by: Double, _ start: Double, _ length: Double, _ lines: [Double], _ reach: Double) -> (Double, Double, Double?) {
            guard way != 0 else { return (start, length, nil) }
            let end = start + length
            // One that is smaller already does not jump.
            let least = min(length, Self.least)
            let range = way < 0 ? min(0, start)...(end - least) : (start + least)...max(1, end)
            let wanted = min(range.upperBound, max(range.lowerBound, (way < 0 ? start : end) + by))
            let near = lines.filter { range.contains($0) && abs($0 - wanted) < reach }.min { abs($0 - wanted) < abs($1 - wanted) }
            let at = near ?? wanted
            return way < 0 ? (at, end - at, near) : (start, at - start, near)
        }
        let (x, w, gx) = side(grip.part.side.x, dx, from.x, from.w, xs, reach.width)
        let (y, h, gy) = side(grip.part.side.y, dy, from.y, from.h, ys, reach.height)
        return (Self.kept(x, y, w, h), [gx.map(Guide.x), gy.map(Guide.y)].compactMap { $0 })
    }

    /// From an edge: it goes over the picture, which stays where it is and as
    /// large as it is, as far as there is picture.
    private func cropped(_ dx: Double, _ dy: Double, _ reach: CGSize) -> (ShowStateView.Box, ShowStateView.Crop, [Guide]) {
        let side = grip.part.side
        var (box, crop) = (from, shown)
        let line: Double?
        if side.x != 0 {
            (box.x, box.w, crop.u, crop.w, line) = Self.edge(side.x, dx, (from.x, from.w), (shown.u, shown.w), lines: xs, reach: reach.width)
        } else {
            (box.y, box.h, crop.v, crop.h, line) = Self.edge(side.y, dy, (from.y, from.h), (shown.v, shown.h), lines: ys, reach: reach.height)
        }
        return (box, crop, [line.map(side.x != 0 ? Guide.x : Guide.y)].compactMap { $0 })
    }

    /// One way across: the box's start and length, and the shown part's.
    private static func edge(_ side: Double, _ by: Double, _ box: (Double, Double), _ part: (Double, Double), lines: [Double], reach: Double)
        -> (Double, Double, Double, Double, Double?) {
        let whole = box.1 / part.1, end = box.0 + box.1
        // Not too thin to take hold of again, nor less of the picture than
        // the engine shows (a hundredth); one that is thinner stays as it is.
        let least = min(box.1, max(least, whole / 100))
        // A show may have it as thin as nothing: there is no edge to pull.
        guard whole.isFinite, whole > 0 else { return (box.0, box.1, part.0, part.1, nil) }
        let was = side < 0 ? box.0 : end
        // As far out as the picture and the frame go, and as far in as leaves
        // something of it; where it is now is always between them.
        let range = side < 0 ? min(was, max(0, box.0 - part.0 * whole))...max(was, end - least)
            : min(was, box.0 + least)...max(was, min(1, end + (1 - part.0 - part.1) * whole))
        let wanted = min(range.upperBound, max(range.lowerBound, was + by))
        let near = lines.filter { range.contains($0) && abs($0 - wanted) < reach }.min { abs($0 - wanted) < abs($1 - wanted) }
        let to = { (v: Double) in (v * 10_000).rounded() / 10_000 }
        let at = near ?? wanted
        let start = side < 0 ? to(at) : box.0
        let length = to(side < 0 ? end - start : at - start)
        let from = side < 0 ? max(0, to(part.0 + (start - box.0) / whole)) : part.0
        return (start, length, from, min(1 - from, max(0.01, to(length / whole))), near)
    }

    private func moved(_ dx: Double, _ dy: Double, _ reach: CGSize) -> (ShowStateView.Box, [Guide]) {
        let (x, gx) = Self.rest(from.x + dx, length: from.w, lines: xs, reach: reach.width)
        let (y, gy) = Self.rest(from.y + dy, length: from.h, lines: ys, reach: reach.height)
        return (Self.kept(x, y, from.w, from.h), [gx.map(Guide.x), gy.map(Guide.y)].compactMap { $0 })
    }

    /// One way across the frame: a start kept inside, on the nearest line that
    /// one of its two ends or its middle is within reach of.
    private static func rest(_ start: Double, length: Double, lines: [Double], reach: Double) -> (Double, Double?) {
        let last = max(0, 1 - length)
        let inside = min(max(0, start), last)
        var near: (start: Double, line: Double)?
        for line in lines {
            for part in [0, length / 2, length] {
                let to = line - part
                guard to >= -1e-9, to <= last + 1e-9, abs(to - inside) < reach else { continue }
                if near.map({ abs(to - inside) < abs($0.start - inside) }) ?? true { near = (to, line) }
            }
        }
        return near.map { ($0.start, $0.line) } ?? (inside, nil)
    }

    /// From a corner: the corner across stays where it is, and the picture
    /// keeps its shape.
    private func sized(_ dx: Double, _ dy: Double, _ reach: CGSize) -> (ShowStateView.Box, [Guide]) {
        let side = grip.part.side
        let shape = from.h / from.w
        let still = CGPoint(x: side.x > 0 ? from.x : from.x + from.w, y: side.y > 0 ? from.y : from.y + from.h)
        let across = side.x > 0 ? 1 - still.x : still.x
        let down = side.y > 0 ? 1 - still.y : still.y
        let room = min(across, down / shape)
        let least = min(room, max(Self.least, Self.least / shape))
        let pulled = max(from.w + side.x * dx, (from.h + side.y * dy) / shape)
        let wanted = min(room, max(least, pulled))
        var near: (w: Double, guide: Guide)?
        func rest(on w: Double, _ guide: Guide, within reach: Double) {
            guard w >= least - 1e-9, w <= room + 1e-9, abs(w - wanted) < reach else { return }
            if near.map({ abs(w - wanted) < abs($0.w - wanted) }) ?? true { near = (w, guide) }
        }
        for x in xs { rest(on: side.x * (x - still.x), .x(x), within: reach.width) }
        for y in ys { rest(on: side.y * (y - still.y) / shape, .y(y), within: reach.height / shape) }
        let w = near?.w ?? wanted
        let h = w * shape
        let box = Self.kept(side.x > 0 ? still.x : still.x - w, side.y > 0 ? still.y : still.y - h, w, h)
        return (box, near.map { [$0.guide] } ?? [])
    }

    /// To a ten-thousandth of the frame, and never past its edge.
    private static func kept(_ x: Double, _ y: Double, _ w: Double, _ h: Double) -> ShowStateView.Box {
        let to = { (v: Double) in (v * 10_000).rounded() / 10_000 }
        let (left, top) = (max(0, to(x)), max(0, to(y)))
        return .init(x: left, y: top, w: to(min(w, 1 - left)), h: to(min(h, 1 - top)))
    }
}

/// The element the operator picked, in the scene it was picked in: by its row
/// in the Scene list or by its picture on a monitor, the one or the other.
public struct PickedElement: Equatable, Sendable {
    public let scene: String
    public let element: String

    public init(scene: String, element: String) {
        self.scene = scene
        self.element = element
    }
}
