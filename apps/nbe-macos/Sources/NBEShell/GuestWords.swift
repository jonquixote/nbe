import Foundation
import NBEProtocol

/// Words to a guest, which only their own page shows (v0.4.46 row 93): most of
/// what a floor manager's cards say, two presses away.
public enum GuestWords {
    public static let cards = [
        "Stand by, you are next",
        "You are on in one minute",
        "Please come closer to the microphone",
        "Please put your headphones on",
        "Please wrap up",
        "Thank you, that was great",
    ]
    /// As long as is read at a glance on a phone.
    public static let longest = 200

    /// What stands on the guest's page now; nil for nothing.
    public static func now(_ guestId: String, status: StatusSnapshot) -> String? {
        status.guests?.first { $0.guestId == guestId }?.message
    }

    /// Nil for what says nothing.
    public static func send(_ words: String, to guestId: String) -> ShellCommand? {
        let words = String(words.trimmingCharacters(in: .whitespacesAndNewlines).prefix(longest))
        return words.isEmpty ? nil : .guestMessage(guestId: guestId, text: words)
    }

    public static func away(_ guestId: String) -> ShellCommand { .guestMessage(guestId: guestId, text: "") }
}
