import NBEProtocol
import NBEShell
import SwiftUI

// A chart in the Scene list (v0.4.46 row 70). `ChartLook` decides, this draws.

/// Its lines, a key each: lit, it is seen.
struct ChartLines: View {
    @ObservedObject var model: ShellModel
    let row: ElementRow
    let scene: InspectedScene
    let everyScene: Bool

    var body: some View {
        let lines = ChartLook.lines(row)
        VStack(spacing: 0) {
            ForEach(Array(stride(from: 0, to: lines.count, by: ChartLook.across)), id: \.self) { at in
                HStack(spacing: 0) {
                    ForEach(lines[at..<min(at + ChartLook.across, lines.count)]) { line in key(line, of: lines) }
                }
                .frame(height: ChartLook.lineHeight)
            }
        }
    }

    private func key(_ line: ChartLook.Line, of lines: [ChartLook.Line]) -> some View {
        let press = ChartLook.press(line.id, row, in: scene, everyScene: everyScene)
        return Button { if let press { model.setElement(press) } } label: {
            Text(line.name).font(.system(size: 9.5, weight: .semibold)).multilineTextAlignment(.center)
                .lineLimit(2).minimumScaleFactor(0.85).padding(.horizontal, 4)
                .frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: line.on, inset: 2))
        .disabled(press.map { !model.may($0) } ?? false)
        .contextMenu {
            let only = ChartLook.only(line.id, row, in: scene, everyScene: everyScene), all = ChartLook.all(row, in: scene, everyScene: everyScene)
            Button("Show Only \(line.name)") { model.setElement(only) }.disabled(!model.may(only) || lines.filter(\.on).map(\.id) == [line.id])
            Button("Show All of Them") { model.setElement(all) }.disabled(!model.may(all) || lines.allSatisfy(\.on))
        }
        .help(press == nil ? "\(line.name) is the last one: a chart shows one line at least"
              : "\(line.on ? "Take \(line.name) out of" : "Bring \(line.name) back into") the chart. Right-click for this one alone")
        .accessibilityLabel(line.name)
        .accessibilityValue(line.on ? "on" : "off")
    }
}

/// PANELS or TOGETHER.
struct ChartLooks: View {
    @ObservedObject var model: ShellModel
    let row: ElementRow
    let scene: InspectedScene
    let everyScene: Bool
    let height: Double

    var body: some View {
        HStack(spacing: 0) {
            ForEach(ShowStateView.Chart.Look.allCases, id: \.self) { look in
                let command = ChartLook.show(look, row, in: scene, everyScene: everyScene)
                Button { model.setElement(command) } label: {
                    HStack(spacing: 5) {
                        Image(systemName: look == .panels ? "square.grid.2x2" : ChartLook.symbol).font(.system(size: 10, weight: .semibold))
                        KeyWord(ChartLook.title(look))
                    }
                    .frame(maxWidth: .infinity).frame(height: height).contentShape(Rectangle())
                }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: row.chart?.look == look, inset: 2))
                .disabled(!model.may(command))
                .help(ChartLook.help(look, row.name))
            }
        }
    }
}
