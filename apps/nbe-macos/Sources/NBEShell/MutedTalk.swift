import Foundation
import NBEProtocol

/// Somebody talks into a muted microphone, and the show is silent (v0.4.46
/// row 53): the board says so, at the top and among the notices, until the
/// microphone is open or they stop. Not over a clip, a guest or music, when
/// the microphone hears the room and is muted on purpose, and not while it
/// talks to a guest off the air.
public struct MutedTalk: Equatable, Sendable {
    /// A voice near its microphone peaks well over this; a room does not.
    static let voiceDb = -35.0
    /// Under this the viewers hear nothing.
    static let silenceDb = -45.0
    /// Seconds of it that are talk and not a cough, and of quiet that are its
    /// end and not a breath.
    static let begins = 2, ends = 3

    private var talked = 0
    private var quiet = 0
    public private(set) var isOn = false

    public init() {}

    /// A tick, once a second.
    public mutating func hear(_ t: Telemetry, talkback: Bool) {
        let level = { (bus: String) in (t.busPeakDbfs?[bus] ?? nil) ?? -120 }
        guard t.showState == "RUNNING", !talkback, t.busPeakDbfs?["micIn"] != nil, level("master") < Self.silenceDb else {
            self = MutedTalk()
            return
        }
        let talks = level("micIn") >= Self.voiceDb
        talked = talks ? talked + 1 : 0
        quiet = talks ? 0 : quiet + 1
        if talked >= Self.begins { isOn = true }
        if quiet >= Self.ends { isOn = false }
    }

    static let words = "muted, and you are talking"

    static let notice = BoardBanner(id: "mic.muted", role: .warning, title: "NOBODY HEARS YOU",
                                    detail: "Your microphone is muted. Press its MUTE key, or M, to open it.")
}
