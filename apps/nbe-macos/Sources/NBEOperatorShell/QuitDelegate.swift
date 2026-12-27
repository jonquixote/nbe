import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

/// Quitting the board turns the session off (the operator's word of
/// 2026-12-21; `QuitGuard` has the rules). `scripts/nbe up` hands the board
/// `NBE_DOWN_ON_QUIT`, the script's own path: a board started any other way
/// (`--fixture`, a snapshot, `swift run`) turns nothing off.
final class QuitDelegate: NSObject, NSApplicationDelegate {
    @MainActor static weak var model: ShellModel?
    /// What `nbe up` this app is waiting for (row 49): quitting stops it, and
    /// it takes down what it had started.
    @MainActor static var starting: (() -> Int32?)?

    @MainActor private static var live: Bool {
        guard let t = model?.telemetry else { return false }
        return QuitGuard.isLive(streamState: t.streamState, recordState: t.recordState)
    }

    /// Off the air, closing the window quits (and turns the session off). On
    /// the air the app stays, and the show with it: a window closed by
    /// mistake must not end a show.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        MainActor.assumeIsolated { !Self.live }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        MainActor.assumeIsolated {
            guard let model = Self.model else { return .terminateNow }
            switch QuitGuard.decide(live: Self.live, armedUntil: model.quitArmedUntil, now: Date()) {
            case .quit:
                return .terminateNow
            case .arm:
                let until = Date().addingTimeInterval(QuitGuard.armSeconds)
                model.quitArmedUntil = until
                DispatchQueue.main.asyncAfter(deadline: .now() + QuitGuard.armSeconds) {
                    if model.quitArmedUntil == until { model.quitArmedUntil = nil }
                }
                return .terminateCancel
            case .stopThenQuit:
                // The turn-off (`scripts/nbe down`) stops a running show first,
                // as STOP SHOW does: the stream and the recording end cleanly
                // and the record closes, before anything is stopped.
                model.quitArmedUntil = nil
                return .terminateNow
            }
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        if let up = MainActor.assumeIsolated({ Self.model == nil ? Self.starting?() : nil }) { kill(up, SIGTERM) }
        if case .failed(let why) = DownOnQuit.run(environment: ProcessInfo.processInfo.environment) {
            NSLog("nbe: could not turn the session off on quit: \(why)")
        }
    }
}

/// What the board says while a quit is armed (`QuitGuard.warning`).
struct QuitBanner: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        if model.quitArmedUntil != nil {
            Text(QuitGuard.warning)
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 20).padding(.top, 12).padding(.bottom, 18)
                .background(GlassTile(line: .on(.red), foot: .panel, flood: 1))
                .shadow(color: .black.opacity(0.8), radius: 14, y: 6)
                .padding(.top, OperateLayout.strip + 8)
                .accessibilityAddTraits(.isStaticText)
        }
    }
}
