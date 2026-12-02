import Foundation

/// The header's show-state tint (§10.8 / §17.1). Here, not in the executable,
/// so a test can hold it.
///
/// LOADING is grey (the user's ruling of 2026-12-01): the control plane says
/// LOADING while a connected engine has not yet applied the show's load and
/// refuses a start meanwhile (#262). Amber is the deck's CONFIRM and blue its
/// fallback, so neither may mean "loading".
public enum ShowStateTint: Equatable, Sendable {
    case red
    case gray
    /// No state, or one the shell does not know: the default text colour.
    case neutral

    public static func of(_ showState: String?) -> ShowStateTint {
        switch showState {
        case "RUNNING", "ERROR": .red
        case "READY", "LOADED", "LOADING": .gray
        default: .neutral
        }
    }
}
