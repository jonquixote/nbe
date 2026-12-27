import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

/// nbe.app's window until the board is in it (v0.4.46 row 49): what is being
/// done, a line with a part for each step, and what to do when it fails.
struct StartView: View {
    @ObservedObject var starter: Starter

    var body: some View {
        ZStack {
            Ground().ignoresSafeArea()
            VStack(spacing: 22) {
                AppIcon(size: 96)
                switch starter.state {
                case .working(let log): working(log)
                case .failed(let why, let turnOff): failed(why, turnOff)
                case .ready: EmptyView()
                }
            }
            .frame(width: 520)
        }
    }

    @ViewBuilder private func working(_ log: StartLog) -> some View {
        VStack(spacing: 14) {
            Text(log.asking.map { "macOS asks whether nbe may use your \($0). Allow it, and it does not ask again" } ?? log.step?.words ?? "Starting")
                .font(.system(size: 17, weight: .medium)).foregroundStyle(log.asking == nil ? Color.white.opacity(0.92) : Color.core(.orange))
                .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
            GlassTile(line: log.line, cut: Cut(rise: 10, thickness: 4)).frame(width: 360, height: 26)
            ForEach(log.warnings, id: \.self) { w in
                Text(w).font(.system(size: 13)).foregroundStyle(Color.core(.orange)).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    @ViewBuilder private func failed(_ why: [String], _ turnOff: Bool) -> some View {
        VStack(spacing: 14) {
            Text("nbe did not start").font(.system(size: 17, weight: .semibold)).foregroundStyle(Color.core(.orange))
            ForEach(why, id: \.self) { w in
                Text(w).font(.system(size: 14)).foregroundStyle(Color.white.opacity(0.92)).multilineTextAlignment(.center).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 2) {
                Button { Task { await starter.begin() } } label: { KeyWord("TRY AGAIN").frame(width: 130, height: 34) }
                    .buttonStyle(BoardButtonStyle(role: .neutral, lit: !turnOff)).keyboardShortcut(turnOff ? nil : .defaultAction)
                if turnOff {
                    Button { Task { await starter.clearAndBegin() } } label: { KeyWord("TURN IT OFF AND START").frame(width: 190, height: 34) }
                        .buttonStyle(BoardButtonStyle(role: .neutral, lit: true)).keyboardShortcut(.defaultAction)
                        .help("Stops the nbe that was running before, then starts")
                }
                Button { NSWorkspace.shared.open(starter.run) } label: { KeyWord("SHOW THE LOGS").frame(width: 130, height: 34) }
                    .buttonStyle(BoardButtonStyle(role: .neutral, lit: false)).help("What each part wrote while it started")
            }
            .padding(.top, 6)
        }
    }
}
