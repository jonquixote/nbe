import Foundation
import NBEProtocol

// Which of this Mac's cameras and microphones each input has (v0.4.46 row 39;
// sheet 1 A2: "Camera element: choose device", A3: "choose device incl.
// virtual"). Each camera's and the microphone's row in the IN column names its
// device, and a click on that name has the others. What is on stays on until
// the chosen one is there, so it can be changed during a show. The views only
// draw it.

public typealias Devices = ShowStateView.Devices

public enum InputDevices {
    /// A line of the menu: what a click does, and whether it is so now.
    public struct Choice: Equatable, Sendable, Identifiable {
        public let title: String
        public let on: Bool
        public let command: ShellCommand
        public var id: String { title + command.name + String(describing: command) }
    }

    static func isMic(_ input: Devices.Input) -> Bool { input.input == "mic" }

    /// What there is to choose, a section at a time. The mark is at the device
    /// it has or waits for, or at Automatic when that was the choice.
    public static func menu(_ input: Devices.Input, _ all: Devices) -> [[Choice]] {
        let choose = { (title: String, device: String, on: Bool) in
            Choice(title: title, on: on, command: .inputSet(input: input.input, device: device))
        }
        let automatic = input.asked == "auto"
        let devices = (isMic(input) ? all.microphones : all.cameras).map { choose($0.name, $0.id, !automatic && $0.id == input.device) }
        let last = isMic(input)
            ? choose("No Microphone", "none", input.state == "off")
            : Choice(title: "Mirror the Picture", on: input.mirror, command: .inputSet(input: input.input, mirror: !input.mirror))
        return [[choose("Automatic", "auto", automatic)], devices, [last]].filter { !$0.isEmpty }
    }

    /// One thing about how the microphone sounds, and what it can be.
    public struct Sound: Equatable, Sendable, Identifiable {
        public let title: String
        public let choices: [Choice]
        public var id: String { title }
    }

    /// How the microphone sounds (row 56): the hiss, its tone, and how even it
    /// is. Each with the mark at what is so now.
    public static func sound(_ input: Devices.Input) -> [Sound] {
        guard isMic(input), let now = input.sound, input.state != "off" else { return [] }
        let tones: [(String, ShellCommand.MicSound.Tone)] = [("As It Is", .natural), ("Clear", .clear), ("Warm", .warm)]
        let evens: [(String, ShellCommand.MicSound.Even)] = [("As You Speak", .off), ("Evened a Little", .gentle), ("Evened a Lot", .firm)]
        return [
            Sound(title: "HISS", choices: [("Left In", false), ("Taken Out", true)].map { Choice(title: $0.0, on: now.hissOff == $0.1, command: .micSound(.hissOff($0.1))) }),
            Sound(title: "TONE", choices: tones.map { Choice(title: $0.0, on: now.tone == $0.1.rawValue, command: .micSound(.tone($0.1))) }),
            Sound(title: "LEVEL", choices: evens.map { Choice(title: $0.0, on: now.even == $0.1.rawValue, command: .micSound(.even($0.1))) }),
        ]
    }

    /// The device on the row.
    public static func label(_ input: Devices.Input) -> String {
        if input.state == "off" { return "None" }
        return input.name ?? input.device ?? (input.state == "unplugged" ? "None" : "Automatic")
    }

    /// Under the row, while its device is not simply on: what it does, and
    /// what the operator can do. The second is whether it is trouble.
    public static func note(_ input: Devices.Input) -> (String, Bool)? {
        let what = input.name ?? (isMic(input) ? "The microphone" : "The camera")
        switch input.state {
        case "opening": return ("Starting \(input.name ?? (isMic(input) ? "the microphone" : "the camera"))…", false)
        case "unplugged":
            guard input.device != nil else { return ("No \(isMic(input) ? "microphone" : "camera") is connected", true) }
            return ("\(what) is not connected. It comes back when it is plugged in", true)
        case "failed": return ("\(what) did not start. \(input.reason ?? "")".trimmingCharacters(in: .whitespaces), true)
        default: return nil
        }
    }

    /// The microphone's word and colour when no device gives it a sound; nil
    /// when one does, or from a control plane that does not say.
    static func silent(_ mic: Devices.Input?) -> (String, BoardRole)? {
        guard let mic, !mic.runs else { return nil }
        switch mic.state {
        case "off": return ("none", .done)
        case "opening": return ("starting", .preparing)
        case "unplugged": return ("not connected", .warning)
        default: return ("did not start", .warning)
        }
    }
}
