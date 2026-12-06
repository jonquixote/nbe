import Foundation

/// Board v2 PR 6: the board's panels on a 12-column grid (the plan's answer
/// to "movable and resizable, with snap", approved 2026-12-05). Panels move
/// and resize by whole cells, so every edge snaps to its neighbors; a move
/// that lands on another panel pushes it down, and the grid then packs the
/// gaps upward (the "fluid" part). Nothing moves unless the layout is
/// unlocked and in edit mode.
public struct BoardGrid: Codable, Equatable, Sendable {
    public struct Cell: Codable, Equatable, Sendable, Identifiable {
        public let id: String
        public var col: Int
        public var row: Int
        public var w: Int
        public var h: Int

        public init(id: String, col: Int, row: Int, w: Int, h: Int) {
            self.id = id
            self.col = col
            self.row = row
            self.w = w
            self.h = h
        }

        func overlaps(_ o: Cell) -> Bool {
            id != o.id && col < o.col + o.w && o.col < col + w && row < o.row + o.h && o.row < row + h
        }
    }

    public static let columns = 12
    /// The rows the window's height is divided into; a layout may run
    /// longer (the board then scrolls).
    public static let rows = 12

    /// The board's panels, by id.
    public static let panels = ["view", "preview", "rundown", "outputs", "sounds", "health"]

    /// The smallest a panel can be, in cells: a picture keeps room for its
    /// label and a readable 16:9; a list keeps room for a few rows.
    public static func minimum(_ id: String) -> (w: Int, h: Int) {
        switch id {
        case "view": (4, 3)
        case "preview": (3, 2)
        case "health": (3, 3)
        case "rundown": (2, 3)
        default: (2, 2)
        }
    }

    public var cells: [Cell]

    public init(cells: [Cell]) {
        self.cells = cells
    }

    /// The standard grid: the automatic layout's arrangement, the View
    /// leading, the Preview under it, the rail to the right.
    public static let standard = BoardGrid(cells: [
        Cell(id: "view", col: 0, row: 0, w: 6, h: 7),
        Cell(id: "preview", col: 0, row: 7, w: 5, h: 5),
        Cell(id: "rundown", col: 6, row: 0, w: 3, h: 8),
        Cell(id: "outputs", col: 6, row: 8, w: 3, h: 4),
        Cell(id: "sounds", col: 9, row: 0, w: 3, h: 2),
        Cell(id: "health", col: 9, row: 2, w: 3, h: 10),
    ])

    public func cell(_ id: String) -> Cell? { cells.first { $0.id == id } }

    /// How many rows the layout uses.
    public var height: Int { cells.map { $0.row + $0.h }.max() ?? 0 }

    /// Move a panel to a cell (clamped inside the columns) and pack the
    /// gaps. Moving up pushes what it lands on down; moving down, what it
    /// lands on takes its old row (a swap: otherwise the packing would lift
    /// the moved panel straight back).
    public mutating func move(_ id: String, col: Int, row: Int) {
        guard let i = cells.firstIndex(where: { $0.id == id }) else { return }
        let oldRow = cells[i].row
        cells[i].col = min(max(0, col), Self.columns - cells[i].w)
        cells[i].row = max(0, row)
        if cells[i].row > oldRow {
            for j in cells.indices where cells[j].overlaps(cells[i]) {
                cells[j].row = oldRow
            }
        }
        settle(around: id)
    }

    /// Resize a panel (clamped to its minimum and the columns), push what
    /// it now covers down, and pack the gaps.
    public mutating func resize(_ id: String, w: Int, h: Int) {
        guard let i = cells.firstIndex(where: { $0.id == id }) else { return }
        let m = Self.minimum(id)
        cells[i].w = min(max(m.w, w), Self.columns - cells[i].col)
        cells[i].h = max(m.h, h)
        settle(around: id)
    }

    /// Push every panel the fixed one overlaps down below it, cascading,
    /// then pack. The fixed panel keeps the place it was given.
    mutating func settle(around fixed: String) {
        var changed = true
        while changed {
            changed = false
            let order = cells.indices.sorted { (cells[$0].row, cells[$0].col) < (cells[$1].row, cells[$1].col) }
            for a in order {
                for b in order where cells[a].overlaps(cells[b]) {
                    // The one that is not fixed, or the lower one, goes down.
                    let (stay, go) = cells[b].id == fixed || (cells[a].id != fixed && cells[a].row > cells[b].row) ? (b, a) : (a, b)
                    cells[go].row = cells[stay].row + cells[stay].h
                    changed = true
                }
            }
        }
        compact()
    }

    /// Pack the gaps: each panel rises while nothing is above it, top rows
    /// first.
    public mutating func compact() {
        let order = cells.indices.sorted { (cells[$0].row, cells[$0].col) < (cells[$1].row, cells[$1].col) }
        for i in order {
            while cells[i].row > 0 {
                var up = cells[i]
                up.row -= 1
                if cells.contains(where: { up.overlaps($0) }) { break }
                cells[i] = up
            }
        }
    }

    /// No two panels overlap and every panel is inside the columns.
    public var isValid: Bool {
        cells.allSatisfy { c in
            c.col >= 0 && c.row >= 0 && c.col + c.w <= Self.columns
                && c.w >= Self.minimum(c.id).w && c.h >= Self.minimum(c.id).h
                && !cells.contains { c.overlaps($0) }
        }
    }

    /// A panel's frame in a container, with `gap` between cells. The cell
    /// height is the container's height over `rows`.
    public func frame(_ id: String, width: Double, height: Double, gap: Double) -> (x: Double, y: Double, w: Double, h: Double)? {
        guard let c = cell(id) else { return nil }
        let cw = (width + gap) / Double(Self.columns)
        let ch = (height + gap) / Double(Self.rows)
        return (Double(c.col) * cw, Double(c.row) * ch, Double(c.w) * cw - gap, Double(c.h) * ch - gap)
    }

    /// A drag in points, as whole cells (the snap).
    public static func cells(dx: Double, dy: Double, width: Double, height: Double, gap: Double) -> (dc: Int, dr: Int) {
        let cw = (width + gap) / Double(columns)
        let ch = (height + gap) / Double(rows)
        return (Int((dx / cw).rounded()), Int((dy / ch).rounded()))
    }
}

/// Whether the layout may be edited now (board v2 PR 6): it is locked by
/// default; while the show is RUNNING, editing needs an explicit unlock.
public enum LayoutLock {
    public static func canEdit(locked: Bool) -> Bool {
        !locked
    }

    /// Unlocking during a RUNNING show asks first; otherwise it just unlocks.
    public static func unlockNeedsConfirmation(showState: String?) -> Bool {
        showState == "RUNNING"
    }
}
