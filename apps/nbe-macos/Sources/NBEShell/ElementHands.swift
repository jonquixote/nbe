import CoreGraphics
import Foundation
import NBEProtocol

// A picture moved where it is (v0.4.46 row 33; sheet 1 A6: "drag/resize on
// the monitor"). A press on a picture in the monitor takes hold of it; a drag
// moves it, and from a corner sizes it. This decides what a hand has hold of
// and where the picture goes; the views draw it. Every place here is in parts
// of the frame, 0 to 1 from its top left corner, as an element's box is.

/// What a hand has hold of.
public struct ElementGrip: Equatable, Sendable {
    public enum Part: Equatable, Sendable, CaseIterable {
        case body, topLeft, topRight, bottomLeft, bottomRight

        /// Which way the corner lies from the box's middle; the body, nowhere.
        var side: (x: Double, y: Double) {
            switch self {
            case .body: (0, 0)
            case .topLeft: (-1, -1)
            case .topRight: (1, -1)
            case .bottomLeft: (-1, 1)
            case .bottomRight: (1, 1)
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
    /// topmost one there. `reach` is how near a corner counts.
    ///
    /// A picture that fills the frame has nowhere to go, so only its corners
    /// take hold; one behind other pictures is the scene's background, and is
    /// left alone unless it was picked in the Scene list.
    public static func at(_ p: CGPoint, rows: [ElementRow], picked: String?, reach: CGSize) -> ElementGrip? {
        let there = rows.filter { $0.movable && $0.visible && $0.opacity > 0 }
        let free = there.enumerated().filter { i, row in i == 0 || !isFull(row.box) || row.id == picked }.map(\.element)
        for row in free.filter({ $0.id == picked }) + free.filter({ $0.id != picked }) {
            let b = row.box
            for part in Part.allCases where part != .body {
                let corner = CGPoint(x: b.x + b.w * (1 + part.side.x) / 2, y: b.y + b.h * (1 + part.side.y) / 2)
                if abs(p.x - corner.x) <= reach.width, abs(p.y - corner.y) <= reach.height { return ElementGrip(element: row.id, part: part) }
            }
            if !isFull(b), p.x >= b.x, p.x <= b.x + b.w, p.y >= b.y, p.y <= b.y + b.h { return ElementGrip(element: row.id, part: .body) }
        }
        return nil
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
    let start: CGPoint
    /// The lines it comes to rest on: the frame's edges, its margins (those
    /// of `BoxPreset`) and middle, and the other pictures' edges and middles.
    let xs: [Double]
    let ys: [Double]

    public init?(grip: ElementGrip, rows: [ElementRow], start: CGPoint) {
        guard let row = rows.first(where: { $0.id == grip.element }) else { return nil }
        self.grip = grip
        from = row.box
        self.start = start
        let others = rows.filter { $0.id != row.id && $0.visible && $0.movable && !ElementGrip.isFull($0.box) }.map(\.box)
        xs = [0, 0.03, 0.5, 0.97, 1] + others.flatMap { [$0.x, $0.x + $0.w / 2, $0.x + $0.w] }
        ys = [0, 0.04, 0.5, 0.96, 1] + others.flatMap { [$0.y, $0.y + $0.h / 2, $0.y + $0.h] }
    }

    /// The smallest a picture gets, as a part of the frame.
    static let least = 0.08

    /// Where the picture is with the hand at `p`: always whole inside the
    /// frame, so none is ever lost. Within `reach` of a line it rests on it,
    /// unless `free`.
    public func box(at p: CGPoint, reach: CGSize, free: Bool = false) -> (box: ShowStateView.Box, guides: [Guide]) {
        let dx = p.x - start.x, dy = p.y - start.y
        return grip.part == .body ? moved(dx, dy, free ? .zero : reach) : sized(dx, dy, free ? .zero : reach)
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
