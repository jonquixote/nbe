import Foundation

/// What each control-plane alert means to the operator, and what to do
/// (Tier 3, the user's ruling of 2026-11-18 04:55). Keyed by the alert ids the
/// control plane raises (packages/control-plane/src/alerts.ts); a test reads
/// that file so a new id without a meaning here fails. An id this table does
/// not know is shown as it came, never hidden.
public enum AlertMeaning {
    public struct Entry: Equatable, Sendable {
        public let title: String
        public let meaning: String
        public let action: String
    }

    public static let table: [String: Entry] = [
        "engine.notReporting": Entry(
            title: "ENGINE NOT REPORTING",
            meaning: "The render engine has stopped reporting; what is on air cannot be confirmed.",
            action: "Look at the View; be ready to put the fallback slate up."),
        "command.unacknowledged.stream": Entry(
            title: "STREAM COMMAND NOT ACKNOWLEDGED",
            meaning: "A stream start or stop went to the engine and was not acknowledged in time.",
            action: "Check the stream's state before sending it again."),
        "command.unacknowledged.record": Entry(
            title: "RECORD COMMAND NOT ACKNOWLEDGED",
            meaning: "A record start or stop went to the engine and was not acknowledged in time.",
            action: "Check the record's state before sending it again."),
        "stream.divergence": Entry(
            title: "STREAM STATE DISAGREES",
            meaning: "The control plane and the engine disagree on whether the stream is live.",
            action: "Trust the engine's report; stop and restart the stream if it should be live."),
        "outputs.held": Entry(
            title: "SHOW STOP HELD",
            meaning: "show.stop was held because an output (record or stream) is still active.",
            action: "Stop the record and the stream first, or stop the show with force."),
        "audit.sinkFailed": Entry(
            title: "AUDIT LOG FAILING",
            meaning: "The audit log cannot be written: commands are not being recorded.",
            action: "Free disk space or fix the audit path; tell the engineer."),
        "audio.underrun": Entry(
            title: "AUDIO UNDERRUN",
            meaning: "The show's sound ran short: a gap was heard.",
            action: "Watch the audio meters; tell the engineer if it repeats."),
        "audio.device": Entry(
            title: "AUDIO DEVICE",
            meaning: "The audio output device was lost or changed.",
            action: "Check the audio output device and its cable."),
        "audio.loudness": Entry(
            title: "THE SHOW IS TOO LOUD",
            meaning: "The show's sound has sat more than 3 LU over its loudness target for about 10 s; the auto-level is at its limit or off.",
            action: "Bring the loud source's fader down; the alert clears once the show is back near the target, or falls silent."),
        "audio.quiet": Entry(
            title: "THE SHOW IS TOO QUIET",
            meaning: "The show's sound has sat more than 6 LU under its loudness target for about 30 s (silence does not count); the auto-level is at its limit or off.",
            action: "Bring the quiet source's fader up; the alert clears once the show is back near the target."),
        "audio.silent": Entry(
            title: "THE SHOW IS SILENT",
            meaning: "The show is running and has been silent for about 15 s, while the item on air carries audio of its own (a clip's track, a camera's mic, a guest).",
            action: "Check that source: its mic, its mute and its fader; the alert clears on the first sound, or when an item with no audio of its own is taken."),
        "audio.settingsReset": Entry(
            title: "AUDIO SETTINGS RESET",
            meaning: "The engine restarted and came back with the show's audio settings: the operator's ducking, compressor and auto-level changes since the load were not re-applied. The mutes and the faders were.",
            action: "Set the listed audio changes again; the note clears once each is re-sent, or at the next show load."),
        "item.failed": Entry(
            title: "ITEM FAILED",
            meaning: "A clip on air stopped decoding; the View holds its last frame.",
            action: "Take the next item or the fallback slate."),
        "ticker.notOnAir": Entry(
            title: "TICKER ITEM COUNT MISMATCH",
            meaning: "After the settling period, the engine reports a different ticker override item count from the control plane.",
            action: "Check the View and the engine log before changing or clearing the override."),
        "controlPlane.restarted": Entry(
            title: "CONTROL PLANE RESTARTED",
            meaning: "The control plane restarted mid-show and took over the show the engine was running; the picture never stopped. The note says what was kept and what was dropped.",
            action: "Check the dropped automation and the rundown; nothing else is needed. It clears when this show ends."),
        "engine.unidentified": Entry(
            title: "ENGINE SHOW NOT IDENTIFIED",
            meaning: "After a restart, the control plane cannot identify the show the engine is running; it has not touched it, and the picture stays.",
            action: "An admin can adopt it as it runs (show.adopt, force). Loading a show or unloading ends what is on air: wait for a break if you can."),
        "record.lowSpace": Entry(
            title: "RECORD VOLUME LOW",
            meaning: "Under 1 GiB is free where the take is written; the engine stops and finalises the take itself under 256 MiB.",
            action: "Free space on the record volume, or plan to stop the take; the file is kept either way."),
        "record.guest": Entry(
            title: "A GUEST HAS NO FILE OF THEIR OWN",
            meaning: "The show's recording goes on, with the guest's voice on a track of its own; the extra file with their picture is not being written.",
            action: "Nothing now. For the next recording, free space on the record disk."),
        "record.failed": Entry(
            title: "RECORDING STOPPED",
            meaning: "The take stopped recording on its own; the file keeps what was written before it stopped.",
            action: "Stop the take, check the record disk, then start a new take."),
        "render.directiveDropped": Entry(
            title: "ENGINE MISSED A COMMAND",
            meaning: "A command did not reach the render engine; what is on air may differ from the control plane until it resyncs the engine.",
            action: "Look at the View. The alert clears when the engine has resynced; if it stays, tell the engineer."),
    ]

    /// The entry for `id`, or one that names an id this shell does not know.
    public static func of(_ id: String) -> Entry {
        table[id] ?? Entry(
            title: id,
            meaning: "An alert this shell does not know yet.",
            action: "Read its reason.")
    }
}
