import Foundation
import NBEClient
import NBEProtocol

/// What the operating board has to say, in one place: the foot of the OUT
/// column. A notice never moves a control: until v0.4.46 row 24 each alert
/// was a bar under the top strip that pushed the whole board down, so SLATE
/// went out from under a hand already on its way to it.
public enum Notices {
    /// The refusal's id: the one notice a click clears.
    public static let refusal = "refusal"

    /// Most urgent first: a stop armed on the deck, the slate, what is
    /// broken, the last press that was refused, then warnings and news.
    public static func of(status: StatusSnapshot, telemetry: Telemetry, slate: Bool, armed: [ArmedKey], problem: String?,
                          webcam: Devices.Webcam? = nil, mutedTalk: Bool = false) -> [BoardBanner] {
        var out = BoardBanners.of(status: status, telemetry: telemetry, fallback: false, armed: armed)
        // After the alerts that are critical: the other places go on.
        let places = (mutedTalk ? [MutedTalk.notice] : []) + StreamPlaces.notices(telemetry.streamPlaces) + CameraOut.notices(webcam)
        out.insert(contentsOf: places, at: out.firstIndex { ![.armed, .fallback, .fault].contains($0.role) } ?? out.count)
        if slate {
            // This board's key says SLATE, and any scene leaves it.
            out.insert(BoardBanner(id: "fallback", role: .fallback, title: "SLATE ON AIR", detail: "Put any scene on air to leave it."),
                       at: armed.count)
        }
        if let problem {
            let urgent: Set<BoardRole> = [.armed, .fallback, .fault]
            let at = (out.lastIndex { urgent.contains($0.role) } ?? -1) + 1
            out.insert(BoardBanner(id: refusal, role: .warning, title: "NOT DONE", detail: words(problem)), at: at)
        }
        return out
    }

    /// A refusal without its machine words: "take: E_INVALID_STATE nothing
    /// is staged" reads "Nothing is staged".
    public static func words(_ problem: String) -> String {
        let parts = problem.split(separator: " ", maxSplits: 2).map(String.init)
        guard parts.count == 3, parts[0].hasSuffix(":"), parts[1].hasPrefix("E_") else { return problem }
        return parts[2].prefix(1).uppercased() + parts[2].dropFirst()
    }

    /// How many are shown, most first: every one, else as many as fit with a
    /// line for the rest.
    public static func rest(_ hidden: Int) -> String? { hidden > 0 ? "and \(hidden) more" : nil }
}
