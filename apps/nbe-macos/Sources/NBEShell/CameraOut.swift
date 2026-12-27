import Foundation
import NBEProtocol

// The show as a camera in Zoom, Meet and any other program that takes one
// (v0.4.46 row 51; sheet 4 A5). macOS lets only a camera that Apple has
// approved into those programs, and the one this Mac has is OBS's, so that is
// the name to choose there. The views only draw it.

public enum CameraOut {
    public struct Line: Equatable, Sendable {
        /// What the operator chose.
        public let on: Bool
        public let words: String
        public let light: LampLine
        public let trouble: Bool
    }

    public static let name = "OBS Virtual Camera"

    public static let help = "The show, as it is on the air, as a camera in other programs. Choose \"\(name)\" there. The sound does not go with it: choose your microphone there"

    /// Nil from a control plane that does not know of it, and for a role that
    /// is not told of this Mac's devices.
    public static func line(_ w: Devices.Webcam?) -> Line? {
        guard let w else { return nil }
        guard w.on else { return Line(on: false, words: "Nothing is sent", light: .dark, trouble: false) }
        switch w.state {
        case "on": return Line(on: true, words: "Choose \(name) there", light: .on(.blue), trouble: false)
        case "missing":
            return Line(on: true, words: "OBS's camera is not on this Mac. In OBS, press Start Virtual Camera once", light: .on(.orange), trouble: true)
        case "failed":
            let why = (w.reason ?? "").prefix(1).uppercased() + (w.reason ?? "").dropFirst()
            return Line(on: true, words: "Not sent. \(why)".trimmingCharacters(in: .whitespaces), light: .on(.orange), trouble: true)
        default: return Line(on: true, words: "Starting…", light: .bead(.white), trouble: false)
        }
    }

    /// Among the notices, since nobody looks here while a call goes on.
    static func notices(_ w: Devices.Webcam?) -> [BoardBanner] {
        guard let line = line(w), line.trouble else { return [] }
        return [BoardBanner(id: "webcam", role: .warning, title: "NO CAMERA IN ZOOM, MEET", detail: line.words)]
    }
}
