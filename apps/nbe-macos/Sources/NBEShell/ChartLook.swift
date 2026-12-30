import Foundation
import NBEProtocol

// A chart in a scene (v0.4.46 row 70; sheet 3 B7): numbers of a file, drawn by
// the show itself in its own letters and colours. Its row says how it is shown,
// each line in a panel of its own or all of them together, and a press on a
// line takes it out or brings it back, on the air too. The view only draws it.

public enum ChartLook {
    public static let symbol = "chart.xyaxis.line"

    public struct Line: Equatable, Sendable, Identifiable {
        public let id: String
        public let name: String
        public let on: Bool
    }

    static func count(_ lines: Int) -> String { lines == 1 ? "1 line" : "\(lines) lines" }

    /// Its lines in their order, those that are seen on. One that none of its
    /// lines are picked of any more (its file is another by now) shows all.
    public static func lines(_ row: ElementRow) -> [Line] {
        let all = row.facts?.lines ?? []
        let picked = Set(row.chart?.lines ?? [])
        let some = all.contains { picked.contains($0.id) }
        return all.map { .init(id: $0.id, name: $0.name, on: !some || picked.contains($0.id)) }
    }

    public static func title(_ look: ShowStateView.Chart.Look) -> String {
        switch look {
        case .panels: "PANELS"
        case .combined: "TOGETHER"
        }
    }

    public static func help(_ look: ShowStateView.Chart.Look, _ name: String) -> String {
        switch look {
        case .panels: "Each line of \(name) in a panel of its own, with its own numbers"
        case .combined: "Every line of \(name) in one chart. Lines that count different things are each shown as a part of their own highest"
        }
    }

    // MARK: What a press sends

    public static func show(_ look: ShowStateView.Chart.Look, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        set(.init(look: look), row, scene, everyScene)
    }

    /// A press on one of its lines; nil for the last one, which stays.
    public static func press(_ line: String, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand? {
        let now = lines(row)
        let next = now.filter { $0.id == line ? !$0.on : $0.on }.map(\.id)
        return next.isEmpty ? nil : set(.init(lines: next.count == now.count ? .all : .only(next)), row, scene, everyScene)
    }

    public static func only(_ line: String, _ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        set(.init(lines: .only([line])), row, scene, everyScene)
    }

    public static func all(_ row: ElementRow, in scene: InspectedScene, everyScene: Bool) -> ShellCommand {
        set(.init(lines: .all), row, scene, everyScene)
    }

    /// It goes from the one to the other as a box does, not from a frame to the next.
    private static func set(_ change: ChartChange, _ row: ElementRow, _ scene: InspectedScene, _ everyScene: Bool) -> ShellCommand {
        .elementSet(elementId: row.id, scope: ElementInspector.scope(scene, everyScene), chart: change, over: ElementInspector.boxGlide)
    }

    // MARK: The room its lines have

    /// Beside one another, so that a name can be told.
    public static let across = 4
    public static let lineHeight = 28.0
    static let gap = 8.0

    static func height(_ row: ElementRow) -> Double {
        let count = row.facts?.lines.count ?? 0
        guard row.chart != nil, count > 1 else { return 0 }
        return Double((count + across - 1) / across) * lineHeight + gap
    }
}
