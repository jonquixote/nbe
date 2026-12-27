import Foundation

/// The board's program picture (GUI PR 2, Johnny's ruling 2026-12-04): the
/// engine's stream, published to the local MediaMTX, played back over WHEP
/// from MediaMTX's reader page. Only while the stream is live, and only from
/// this machine: the ruling binds WebRTC to 127.0.0.1, and a reader page off
/// the machine is refused here too.
public enum ProgramMonitor: Equatable, Sendable {
    /// Play this reader page.
    case playing(URL)
    /// No picture, and why, in the operator's words.
    case off(String)

    /// The default reader page: the first show's stream path on the local
    /// MediaMTX (`scripts/mediamtx-first-show.yml`). `NBE_MONITOR_URL`
    /// overrides it.
    public static let defaultURL = "http://127.0.0.1:8889/live/first-show/"

    public static func decide(streamState: String?, url: String?) -> ProgramMonitor {
        let text = url ?? defaultURL
        guard let u = URL(string: text), let host = u.host, ["http", "https"].contains(u.scheme ?? "") else {
            return .off("no picture of the View: \(text) is not a reader page URL")
        }
        guard ["127.0.0.1", "localhost", "::1"].contains(host) else {
            return .off("no picture of the View: \(host) is not this machine (loopback only)")
        }
        switch streamState {
        case "live":
            return .playing(u)
        case "starting":
            return .off("the View's picture: waiting for the stream to go live")
        case "reconnecting":
            return .off("the View's picture: the stream is reconnecting")
        case "failed":
            return .off("no picture of the View: the stream FAILED")
        default:
            return .off("no picture of the View: STREAM is off (the picture is the local stream)")
        }
    }
}
