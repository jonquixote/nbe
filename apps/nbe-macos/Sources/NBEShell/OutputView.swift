import Foundation

/// What the operator is shown for a state the engine moves without a
/// stateChange frame (2026-12-01): LOADING -> LOADED (the engine applied the
/// load), STARTING -> LIVE / RECORDING / FAILED (the engine reported the
/// output). The control plane bumps no version for those, so `status` (fed by
/// stateChange frames) keeps the old word until the next command; the
/// telemetry tick carries the current one. The tick wins; `status` is the
/// fallback before the first tick.
public enum OperatorView {
    public static func pick(telemetry: String?, status: String?) -> String? {
        telemetry ?? status
    }
}

/// The output state's tint (record and stream), always shown with the state
/// word. STARTING is grey, as LOADING is; live and recording red; FAILED red
/// with its reason; RECONNECTING yellow (the user's rulings of 2026-12-01 and
/// 2026-12-02). No orange: amber is the deck's CONFIRM and nothing else's.
public enum OutputTint: Equatable, Sendable {
    case red, gray, yellow

    public static func of(_ state: String?) -> OutputTint {
        switch state {
        case "live", "recording": .red
        case "starting": .gray
        case "reconnecting", "stopping", "held": .yellow
        case "error", "failed": .red
        default: .gray
        }
    }
}
