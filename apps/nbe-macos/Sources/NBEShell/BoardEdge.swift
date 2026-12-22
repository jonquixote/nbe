import Foundation
import NBEProtocol

/// The window's edge (board v2 PR 4): two rings, so two states never hide
/// each other.
///
/// - The **outer** ring is the window's state: the fallback (the deck's
///   FALLBACK blue, solid), or a fault (red, dashed: a critical alert, a
///   lost audio device, a failed output).
/// - The **inner** ring is the outputs': on air (red, solid) while REC or
///   STREAM is on; preparing (dashed, marching unless Reduce Motion) while
///   one starts; ready (green) only when an output can really start.
///
/// Streaming in the fallback shows blue outside and red inside. Where only
/// one ring can be shown (`single`), the order is fallback > fault > on air
/// > preparing > ready.
public struct EdgeRings: Equatable, Sendable {
    public let outer: BoardRole?
    public let inner: BoardRole?

    public init(outer: BoardRole?, inner: BoardRole?) {
        self.outer = outer
        self.inner = inner
    }

    /// The priority order where one ring is all there is room for.
    public static let priority: [BoardRole] = [.fallback, .fault, .onAir, .preparing, .ready]

    /// The one ring to show when only one fits.
    public var single: BoardRole? {
        Self.priority.first { $0 == outer || $0 == inner }
    }
}

public enum BoardEdge {
    /// The rings for the board's state.
    ///
    /// `canStart` says an idle output has been proven able to start. Nothing
    /// proves it yet (the encoder probe does not exist; the operator's ruling
    /// of 2026-12-05: never READY unless it can really start), so the board
    /// passes `false` and no green ring shows; the parameter is where the
    /// probe's answer goes.
    public static func rings(status: StatusSnapshot, telemetry t: Telemetry, fallback: Bool, canStart: Bool = false) -> EdgeRings {
        let show = OperatorView.pick(telemetry: t.showState, status: status.showState)
        let outputs = [
            BoardSignals.output(OperatorView.pick(telemetry: t.recordState, status: status.recordState), showState: show, engineConnected: t.engineConnected),
            BoardSignals.output(OperatorView.pick(telemetry: t.streamState, status: status.streamState), showState: show, engineConnected: t.engineConnected),
        ]
        let roles = outputs.map(\.0)
        let faulted = roles.contains(.fault)
            || BoardBanners.of(status: status, telemetry: t).contains { $0.role == .fault }
        let outer: BoardRole? = fallback ? .fallback : faulted ? .fault : nil
        let inner: BoardRole?
        if roles.contains(.onAir) {
            inner = .onAir
        } else if roles.contains(.preparing) {
            inner = .preparing
        } else if canStart, outputs.contains(where: { $0.1 == BoardSignals.configured }) {
            inner = .ready
        } else {
            inner = nil
        }
        return EdgeRings(outer: outer, inner: inner)
    }
}
