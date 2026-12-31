//! Engine-side state (Prompt 03): the render node's own record — clock,
//! fallback residency, the last applied directive boundary, and the resync
//! holding pen.

use crate::clock::{ClockState, MasterClock};
use crate::lock::LockExt;
use nbe_protocol::EngineFrame;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::Notify;

/// [`EngineState::view_item_has_audio`]'s values: nothing on the View.
pub const VIEW_AUDIO_NONE: u8 = 0;
/// The View's item has no audio of its own (a still, a card).
pub const VIEW_AUDIO_NO: u8 = 1;
/// The View's item plays audio of its own (a track, a camera's mic, a guest).
pub const VIEW_AUDIO_YES: u8 = 2;

/// The identity of a package load that worked (SPEC v0.4.8 row 5): what was
/// loaded, at which control-plane load generation. A failed load records
/// nothing, so a resync naming that identity retries it (the retry rule, the
/// user's word of 2026-10-09).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedPackage {
    pub path: String,
    pub load_state_version: u64,
}

/// The engine's shared mutable state. All writes go through handlers; readers
/// (telemetry, watchdog) see a coherent snapshot via atomics.
/// The View's fade to black (SPEC §7.16, v0.4.20 row 1): the black's level
/// ramps linearly from `from` to `to` over `frames` master frames from
/// `start`. 0 is clear and 1 is black. A ramp starts at the level the last one
/// had reached, so reversing a fade midway is continuous.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FtbRamp {
    pub from: f32,
    pub to: f32,
    pub start: u64,
    pub frames: u64,
}

impl FtbRamp {
    pub const CLEAR: Self = FtbRamp {
        from: 0.0,
        to: 0.0,
        start: 0,
        frames: 1,
    };

    /// The black's level at master `frame`: `from` until `start`, `to` from
    /// `start + frames` on, linear between.
    pub fn level(&self, frame: u64) -> f32 {
        if frame <= self.start {
            return self.from;
        }
        let t = ((frame - self.start) as f32 / self.frames.max(1) as f32).min(1.0);
        self.from + (self.to - self.from) * t
    }
}

#[cfg(test)]
mod ftb_tests {
    use super::FtbRamp;

    #[test]
    fn a_fade_ramps_linearly_and_a_reversal_starts_where_it_was() {
        let down = FtbRamp {
            from: 0.0,
            to: 1.0,
            start: 100,
            frames: 30,
        };
        assert_eq!(down.level(100), 0.0);
        assert!((down.level(115) - 0.5).abs() < 1e-6);
        assert_eq!(down.level(130), 1.0);
        assert_eq!(down.level(500), 1.0);
        // Reversed at frame 115: back up from the half it had reached, not
        // from black.
        let from = down.level(115);
        let up = FtbRamp {
            from,
            to: 0.0,
            start: 115,
            frames: 10,
        };
        assert!(
            (up.level(115) - 0.5).abs() < 1e-6,
            "no jump at the reversal"
        );
        assert_eq!(up.level(125), 0.0);
    }
}

pub struct EngineState {
    /// The clock is locked because Rust's ownership doesn't allow &mut behind
    /// Arc; lock order is: clock before everything else.
    pub clock: Mutex<MasterClock>,
    /// Ends the render loop's stopped sleep when the clock starts (R41).
    pub clock_started: Notify,
    /// last applied stateVersion (what the control plane is signaling about)
    pub last_applied_state_version: AtomicU64,
    /// package path loaded by show.load (used by fallback residency check)
    pub package_path: Mutex<Option<String>>,
    /// resident fallback slate (path + loaded bytes), loaded at show.load
    pub fallback: Mutex<Option<FallbackSlate>>,
    /// Who holds the fallback slate on the View, as [`FallbackSource`] bits.
    /// The slate is on air while ANY source holds it
    /// ([`EngineState::fallback_active`]). Split by source (Prompt 11 WU8) so
    /// the watchdog's recovery releases only the slate the watchdog raised —
    /// never an operator's `view.fallback`. Bits are set and cleared with
    /// `fetch_or` / `fetch_and`, so the directive thread engaging and the
    /// render thread releasing cannot lose each other's write.
    pub fallback_sources: AtomicU8,
    /// The live sources on the View that are lost, while they hold the slate
    /// (v0.4.46 row 73): `camera:<id>`, `guest:<id>`.
    pub live_away: Mutex<Vec<String>>,
    /// SPEC §10.3's fault counter: watchdog trips (Prompt 11 WU8). On the
    /// §10.1 tick as `watchdogTripsTotal`.
    pub watchdog_trips_total: AtomicU64,
    /// Each frame's timed work since the last telemetry tick (SPEC v0.4.26
    /// row 1): sum and max in microseconds, and the count. The render thread
    /// adds with plain atomics (it never waits on the tick); the tick takes
    /// them with `swap(0)`. A frame landing between the three swaps skews one
    /// window's mean by one frame, never loses the frame from the max.
    pub frame_work_sum_us: AtomicU64,
    pub frame_work_max_us: AtomicU64,
    pub frame_work_count: AtomicU64,
    /// The process CPU clock and the wall clock at the last tick, for
    /// `engineCpuPercent`'s window. Only the tick touches it.
    pub cpu_sample: Mutex<Option<(std::time::Instant, std::time::Duration)>>,
    /// Watchdog recoveries — a tripped slate cleared after the on-time run
    /// (WU8). On the tick as `watchdogClearsTotal`; trips − clears is 1 while
    /// the watchdog holds the slate.
    pub watchdog_clears_total: AtomicU64,
    /// SPEC §12.8.1 rule 4 (v0.4.8 row 12): clip frames the View drew held,
    /// because the read-ahead had not made them resident. On the tick as
    /// `readAheadMissesTotal`. A run with misses is a degraded run.
    pub read_ahead_misses_total: AtomicU64,
    /// engine start time (telemetry)
    pub started_at: Instant,
    /// Review4 step 7a: this process's identity for `engineHello`, fixed for
    /// its life (start time in nanoseconds and pid, so two engines never
    /// share one), and its start in Unix milliseconds.
    pub instance_id: String,
    pub started_at_unix_ms: f64,
    /// The effective quality profile: probe capped by request. Written only
    /// by `publish_quality_profile`.
    pub quality_profile: std::sync::Mutex<Option<nbe_protocol::QualityProfile>>,
    /// What the hardware probe found (SPEC §10.5).
    pub probed_quality: std::sync::Mutex<Option<nbe_protocol::QualityProfile>>,
    /// The wgpu device `RenderLoop::new` opened, published so the directive
    /// path can probe the zero-copy chain with **the device wgpu selected**.
    ///
    /// ZERO-COPY Phase 3b, step 2. Same shape as `probed_quality` directly
    /// above, and for the same reason §10.1.1 gives for that one: a hardware
    /// capability is probed by the render node, published into `EngineState`,
    /// and read back out by whoever needs it. `record.start` runs on the
    /// directive path and holds no wgpu handles of its own; a handshake-time
    /// answer would have to guess the take's geometry and would go stale
    /// silently on device loss, which is the moment it matters
    /// (`docs/zero-copy-p3-design.md`, Q1).
    ///
    /// `None` on every headless test and until the render loop has run. A
    /// `None` here is not an error — it is the machine saying it has no device,
    /// and the selection table's answer for that is `CpuReadback` /
    /// `ProbeUnavailable`.
    pub render_device: std::sync::Mutex<Option<std::sync::Arc<wgpu::Device>>>,
    /// What the manifest asked for (SPEC §10.1.1).
    pub requested_quality: std::sync::Mutex<Option<nbe_protocol::QualityProfile>>,
    /// What the engine is showing on its view bus: the taken item's reference.
    /// Directive handlers update it; the render loop reads it.
    pub view_item: std::sync::Mutex<Option<String>>,
    /// The master frame `preview_item` was armed — the Preview bus's `t0`.
    /// Without it an armed clip previews as black once the master clock passes
    /// the clip's own length.
    pub preview_item_start_frame: AtomicU64,
    /// Whether a plain clip on the Preview runs or waits (v0.4.46 row 4):
    /// `preview.set` cues it paused on its first frame, `preview.play` runs
    /// and pauses it.
    pub preview_cue: Mutex<PreviewCue>,
    /// The master frame `view_item` went on air — SPEC §12.1's `t0`.
    ///
    /// Without this the compositor reads every clip at `frame` rather than
    /// `frame - t0`, so a take at master frame N starts the clip N frames in.
    pub view_item_start_frame: AtomicU64,
    /// The armed preview item, for the preview bus.
    pub preview_item: std::sync::Mutex<Option<String>>,
    /// The indexed package: scenes, items, decoded images (Prompt 04).
    pub package: Mutex<Option<crate::scene::PackageIndex>>,
    /// Bumped on every successful `show.load` so the renderer knows to
    /// re-upload its texture cache at a load boundary, never per frame.
    pub package_generation: AtomicU64,
    /// The package generation the render loop has synced: its images, clip
    /// and loop rings and slate resident (`RenderLoop::sync_package`). A
    /// resync waits for it before it is applied (2026-11-29).
    pub synced_generation: AtomicU64,
    /// Set by `tick::run_loop`: a render loop is drawing, so a resync can wait
    /// for its package sync. Tests that drive `render_frame` by hand leave it
    /// unset and never wait.
    pub run_loop_active: std::sync::atomic::AtomicBool,
    /// The package the engine holds: its path and the control plane's load
    /// generation for it (SPEC v0.4.8 row 5). A `show.load` that worked
    /// records its own `stateVersion`; a resync that reloaded records the
    /// snapshot's. A resync whose pair equals this loads nothing. A failed
    /// reconciliation clears it (`forget_package`), so the next resync retries.
    pub loaded_package: Mutex<Option<LoadedPackage>>,
    /// Every package load attempted, by `show.load` or by a resync's
    /// reconciliation. The instrumentation point that proves a load did, or
    /// did not, run (v0.4.8 row 5's guards).
    pub package_load_attempts: AtomicU64,
    /// The running View transition, if any (Prompt 04 Step 2).
    pub transition: Mutex<Option<crate::scene::Transition>>,
    /// The sting playing over the View, if any (v0.4.43 row 2). A one-shot:
    /// a later take leaves it playing; another sting replaces it; a load, a
    /// stop or a resync clears it.
    pub sting: Mutex<Option<crate::scene::StingPlay>>,
    /// Where each slideshow is (v0.4.46 row 62). The render loop asks once a
    /// frame for each one it draws; a `slides.step` takes one on.
    pub slides: Mutex<crate::slides::Walks>,
    /// Which clips are on the View, and since when (v0.4.46 row 84).
    pub clips: Mutex<crate::clips::OnAir>,
    /// Decoded video assets for the loaded package (Prompt 05).
    pub video: Mutex<crate::video::VideoLibrary>,
    /// The decode-session pool; its counts are what telemetry reports.
    pub sessions: crate::video::SessionPool,
    /// View frames not submitted by their deadline (SPEC §10.2).
    pub dropped_frames_total: AtomicU64,
    /// R33: running ticks that drew the master frame the tick before them
    /// drew. Internal and logged, never on the wire: a §10.1 field is a spec
    /// change (the user's ruling of 2026-10-28).
    pub repeated_master_frames: AtomicU64,
    /// `recordSpaceMib`, measured off the async runtime (R36).
    pub record_space: crate::telemetry::RecordSpace,
    /// R33: master frames no running tick drew (a jump from 630 to 633
    /// counts 2). Internal and logged, like `repeated_master_frames`.
    pub skipped_master_frames: AtomicU64,
    /// Preview misses: logged, never counted as dropped frames.
    pub preview_missed: AtomicU64,
    /// Audio callbacks the graph could not fill in time (SPEC §8.10).
    pub audio_underruns_total: AtomicU64,
    /// Every decode failure seen at `show.load` (SPEC §5.9.3).
    ///
    /// `VideoLibrary::failures` recorded them and nothing read it — F2. A
    /// failure the manifest can attribute to a rundown Item becomes an
    /// `itemEvent: decodeError`; one it cannot had no destination at all and
    /// left only a `warn!` behind, which is the single place "logged, therefore
    /// not swallowed" rested on an ungated line — F1.
    pub decode_failures_total: AtomicU64,
    /// The subset of the above that no rundown Item references.
    ///
    /// Counted separately because it is the operator-visible gap: nothing on
    /// the §17.3 state machine will ever turn red for these, so the count is
    /// the only evidence they happened.
    pub unattributable_decode_failures_total: AtomicU64,
    /// Audio-to-master drift (SPEC §8.9), as `f64::to_bits` so the audio
    /// thread can publish it without a lock.
    pub audio_drift_ms_bits: AtomicU64,
    /// Per-bus peak levels (SPEC §10.1): the latest closed meter window.
    pub bus_peaks: Mutex<std::collections::BTreeMap<String, f64>>,
    /// Every meter window closed since the telemetry tick last read, merged
    /// by max. The tick takes it (`telemetry::bus_peaks_for_tick`), so a
    /// window that closes and is replaced between two ticks still reaches the
    /// operator: the windows close on the audio-block count, the ticks on the
    /// wall clock, and under load (CI's null sink catching up) two windows
    /// could close between ticks and the first, a 0.4 s soundboard stab, was
    /// never read.
    pub bus_peaks_unread: Mutex<std::collections::BTreeMap<String, f64>>,
    /// Every block's peaks since the last `audioLevels` frame, merged by max
    /// (v0.4.46 row 26). The channel takes it ten times a second.
    pub levels_unread: Mutex<std::collections::BTreeMap<String, f64>>,
    /// The tick's device line (the device-audio design record, D5 and D6),
    /// written by the audio driver: open, null, absent or lost.
    pub audio_device: Mutex<nbe_protocol::AudioDeviceLine>,
    /// The soundboard voices playing now, as the audio driver last published
    /// them (the tick's `soundboardVoices`).
    pub soundboard_voices: Mutex<Vec<nbe_protocol::SoundboardVoiceLine>>,
    /// The GPU the render loop opened (SPEC v0.4.27 row 1); its setting
    /// alone until then.
    pub gpu_line: Mutex<nbe_protocol::GpuLine>,
    /// The master limiter's ceiling in force, value and source (D5's
    /// amendment), written by the audio driver when `show.load`'s ceiling
    /// reaches the graph.
    pub audio_limiter_ceiling: Mutex<nbe_protocol::LimiterCeilingLine>,
    /// The program's loudness as the audio driver last published it (U7's
    /// meter; the tick's `program*Lufs`).
    pub program_loudness: Mutex<crate::loudness::LoudnessReading>,
    /// The program's true peak, dBTP: the highest since the tick last read
    /// it (taken, `bus_peaks_unread`'s pattern), and the last value the tick
    /// sent, held when no block has rendered since.
    pub program_true_peak: Mutex<(Option<f64>, f64)>,
    /// The master compressor in force, written by the audio driver when
    /// `show.load`'s settings reach the graph (the tick's `audioCompressor`).
    pub audio_compressor: Mutex<nbe_protocol::CompressorLine>,
    /// The master auto-level in force and its gain, written by the audio
    /// driver after every block (the tick's `audioAutoLevel`).
    pub audio_auto_level: Mutex<nbe_protocol::AutoLevelLine>,
    /// How far down music goes under a voice, and is now, written by the audio
    /// driver after every block (the tick's `audioUnderVoice`).
    pub audio_under_voice: Mutex<nbe_protocol::UnderVoiceLine>,
    /// The compressor's most gain reduction, dB: since the tick last read it,
    /// and the last value sent (`program_true_peak`'s pattern).
    pub compressor_reduction: Mutex<(Option<f64>, f64)>,
    /// The master spectrum analyzer (v0.4.35): off by default; the operator
    /// switches it (`audio.analyzer.set`). While off the audio driver only
    /// reads this flag.
    pub analyzer_on: std::sync::atomic::AtomicBool,
    /// The master bus's last samples, mono, for the analyzer: written by the
    /// audio driver after each block while it is on, read by the tick.
    pub analyzer_ring: Mutex<crate::analyzer::AnalyzerRing>,
    /// The loaded package's `audioLevel` watches (SPEC v0.4.7 candidate B1),
    /// installed by `show.load` from the manifest's automation rules. The
    /// audio driver swaps them in by pointer on its next block and reports a
    /// crossing of any of them as an `audioLevelCrossing` frame.
    pub audio_level_watches: Mutex<Arc<Vec<nbe_core::automation::AudioLevelWatch>>>,
    /// Audio intents published by the directive path and drained by whoever
    /// owns the graph. The directive thread never touches the graph itself.
    pub audio_commands: Mutex<Vec<crate::audio_control::AudioCommand>>,
    /// H2: pushes refused because `audio_commands` was at
    /// [`AUDIO_COMMANDS_CAP`]. Nonzero only when the audio thread stopped
    /// draining (it drains 64 a cycle, so a live thread never nears the cap).
    pub audio_commands_refused_total: AtomicU64,
    /// H2: the audio driver's cycles, one per `cycle` or `cycle_device` call:
    /// a count that stops moving is an audio thread that stopped.
    pub audio_cycles_total: AtomicU64,
    /// Item events observed off the directive path (a clip that failed mid-
    /// play, review4 step 8), drained by the outbound pump onto the wire.
    pub item_events: Mutex<Vec<(String, nbe_protocol::ItemEvent, Option<String>)>>,
    /// Items whose clip failed while on the View: no `itemEvent end` is sent
    /// for them until they are taken again (the dead clip's end timer).
    pub failed_items: Mutex<std::collections::HashSet<String>>,
    /// Read-ahead decoders respawned after a clip stopped decoding early.
    pub clip_retries_total: AtomicU64,
    /// Clips given up on after their retries (each reported once).
    pub clip_failures_total: AtomicU64,
    /// Soundboard samples, resident from `show.load` (SPEC §8.4). RAM-resident
    /// is the requirement: a trigger that reads disk cannot meet AC-13.
    pub audio_assets: Mutex<std::collections::BTreeMap<String, Arc<Vec<f32>>>>,
    /// The files put into the show while it runs (v0.4.46 row 36).
    pub media: crate::media::Media,
    /// Item ref → what a take of that item plays, one source per audible
    /// element (SPEC §7.1 scenes, §8.7.3 takes; the device-audio design
    /// record, D4). Built once at `show.load` by walking item → scene →
    /// elements → asset, so a take is a map lookup and never a graph walk.
    pub item_audio: Mutex<std::collections::BTreeMap<String, Vec<crate::scene::ElementAudio>>>,
    /// The items whose take plays audio of their own (v0.4.39 row 4): built
    /// at `show.load` with `item_audio`. Written only through
    /// [`EngineState::set_items_with_own_audio`]; never read by the tick or
    /// the render thread.
    pub items_with_own_audio: Mutex<std::collections::BTreeSet<String>>,
    /// v0.4.39 row 4, `viewItemHasAudio`, published for the tick:
    /// [`VIEW_AUDIO_NONE`] (nothing on the View), [`VIEW_AUDIO_NO`] or
    /// [`VIEW_AUDIO_YES`]. The tick reads this atomic and takes no lock:
    /// `view_item` is taken by the render loop every frame
    /// (`frame_snapshot`), so a tick that locked it could make a frame wait.
    /// Kept equal to what `view_item` and `items_with_own_audio` give by
    /// [`EngineState::set_view_item`] and
    /// [`EngineState::set_items_with_own_audio`], the only writers.
    pub view_item_has_audio: AtomicU8,
    /// The items that have the show's microphone off (v0.4.46 row 38).
    items_without_mic: Mutex<std::collections::BTreeSet<String>>,
    /// Whether the item on the air has it off, as the audio graph was last
    /// told: the tick says what the audio does, not what it should.
    mic_closed: AtomicBool,
    /// Serializes the two writers above so a set and a take racing cannot
    /// publish a value from a stale pair. Taken only by those writers (the
    /// directive path), never by the tick, the render loop or the audio
    /// callback.
    view_item_audio_writer: Mutex<()>,
    /// One overlay's on-air state (SPEC §7.10). Timelines key off the master
    /// clock: `anim_start` is the master frame the animation begins — the frame
    /// after the command lands, the same boundary discipline AC-17 imposes on a
    /// take — never a transition frame.
    pub overlays: Mutex<std::collections::BTreeMap<String, OverlayRuntime>>,
    /// What `graphic.*`, `breaking.*`, `ticker.*` and `clock.configure` put on
    /// air (SPEC §16.5, §16.7, §16.13); see [`crate::graphics`].
    pub graphics: Mutex<crate::graphics::GraphicsRuntime>,
    /// `item.stop` on the item the View shows: `(item, master frame)`. The View
    /// holds that item's picture as it was at that frame — a stopped clip
    /// freezes, it does not vanish — until a take or cut puts another item up.
    pub view_hold: Mutex<Option<(String, u64)>>,
    /// SPEC §7.16 (v0.4.20 row 1): the View's fade to black, `view.ftb`.
    pub ftb: Mutex<FtbRamp>,
    /// Running live sources (cameras), started at `show.load` for the
    /// package's `cameraId`s; see [`crate::live`].
    pub live: crate::live::LiveInputs,
    /// The off-render-thread text worker, published by the render loop when it
    /// opens its device. Absent in a test that drives directives with no
    /// render loop; a command's text is then shaped by the render loop's own
    /// path on first draw, as before.
    pub text_prep: Mutex<Option<Arc<crate::text_prep::TextPrep>>>,
    /// Engine recording state (SPEC §16.14). WU8 flips `Idle -> Recording` on
    /// `record.start` once the [`RecordSession`](crate::record::RecordSession)
    /// opens, and back on `record.stop` / `show.stop` quiescence after the
    /// session finishes.
    pub record_state: Mutex<RecordState>,
    /// The open recording, if any. `Some` exactly while `record_state` is
    /// `Recording` via the directive path (tests may arm the pair directly,
    /// the WU2 seam). `record.stop` takes + finishes it (bounded wait for the
    /// record thread) before the ack; `show.stop` quiesces it the same way.
    pub record_session: Mutex<Option<crate::record::RecordSession>>,
    /// The take's shared audio tap (WU-pipe): published by `record.start`,
    /// attached to the live graph by the audio driver, drained by the record
    /// thread. `None` while Idle. Cleared on every stop path so the driver
    /// detaches; the thread keeps its own `Arc` for the tail drain.
    pub record_tap: Mutex<Option<Arc<crate::record::AudioTap>>>,
    /// The live stream's audio tap: published by `stream.start`, attached to
    /// the live graph by the audio driver beside the record tap, drained by
    /// the stream thread. `None` while Idle; cleared on every stop path.
    pub stream_tap: Mutex<Option<Arc<crate::record::AudioTap>>>,
    /// What writes down what is said (v0.4.46 row 85), and where the
    /// microphone goes for it: attached by the audio driver as the two above.
    pub hearing: Mutex<crate::hear::Desk>,
    pub voice_tap: Mutex<Option<Arc<crate::record::AudioTap>>>,
    /// Accumulated record-feed cost in milliseconds (loop-updated, off the
    /// render budget by construction; observable to tests, no wire/telemetry
    /// change).
    pub record_tap_ms: Mutex<f64>,
    /// The frame path the record tap selected, and why (ZERO-COPY Phase 2).
    /// `None` until a take has selected one — which is what the telemetry
    /// field's absence means on the wire, rather than a defaulted guess.
    pub record_tap_selection: Mutex<Option<crate::record::tap_path::Selection>>,
    /// SPEC §9.6 (v0.4.22 row 1): the take records the clean feed
    /// (`outputs.record.source: "clean"`), read at `record.start`.
    pub record_clean: std::sync::atomic::AtomicBool,
    /// Record frames skipped over budget or on a saturated handoff
    /// (loop-updated, observable to tests). `Arc` so the record thread can
    /// count its own sheds into the same counter — no skip is invisible.
    /// Each skip is counted under the path that took it (R46).
    pub skipped_record_frames: Arc<crate::record::SkipCount>,
    /// The loaded package's record target (`show.outputs.record.directory`,
    /// resolved against the package root). The channel telemetry pump reads
    /// this to measure `recordSpaceMib`; `None` when no package is loaded or
    /// the package declares no record target.
    pub record_dir: Mutex<Option<std::path::PathBuf>>,
    /// Engine streaming state (SPEC §16.14). WU4 flips `Idle -> Live` on
    /// `stream.start` once the [`StreamSession`](crate::record::stream::StreamSession)
    /// opens, and back on `stream.stop` / `show.stop` quiescence after the
    /// session closes.
    pub stream_state: Mutex<StreamState>,
    /// The live stream, if any. `Some` exactly while `stream_state` is `Live`
    /// via the directive path. `stream.stop` closes it before the ack;
    /// `show.stop` quiesces it the same way.
    pub stream_session: Mutex<Option<crate::record::stream::StreamSession>>,
    /// v0.4.46 row 15: while a stopped delayed stream is still sending its
    /// audience the seconds they had not seen, when that ends. `None` when
    /// no drain runs. A start waits for it (one stream to the destination).
    pub stream_drain_until: Mutex<Option<std::time::Instant>>,
    /// v0.4.46 row 17: the library's own level in each item that sets one
    /// (`audio.sceneLevel.set`), item id to dB; an item not here plays the
    /// library at the operator's level. Cleared by `show.load`.
    pub library_levels: Mutex<std::collections::HashMap<String, f32>>,
    /// The frame path the live stream selected, and why (ZERO-COPY Phase 2
    /// shape, record-mirrored). `None` until a stream has selected one.
    /// ~~Not cleared at stop: the field reads as the path the LAST stream
    /// used.~~ Cleared on every stop path (`on_stream_stop`, both `show.stop`
    /// quiescence arms) — the comment contradicted the code; corrected in
    /// v0.4.6's row 2, which needed a stream-lifetime fact this field does not
    /// carry and found it here.
    pub stream_tap_selection: Mutex<Option<crate::record::tap_path::Selection>>,
    /// True once any stream session has opened in this engine's lifetime.
    /// It is what lets `streamTransportState` (§10.1, v0.4.6) say `"closed"`
    /// after a stream stops rather than falling back to the `"none"` stub,
    /// which means "no stream has started". Set where the session is stored;
    /// never cleared — the `record_tap_selection` lifetime.
    pub stream_transport_opened: AtomicBool,
    /// Stream frames dropped because no surface could be taken (G1
    /// drop-Arc discipline): the View drew regardless, the stream took the
    /// drawn surface or dropped it. Never moves `skipped_record_frames` nor
    /// `droppedFramesTotal` (AC-10 item 4). `Arc` so the loop hook counts
    /// without holding state locks across GPU work. Each skip is counted
    /// under the path that took it (R46).
    pub skipped_stream_frames: Arc<crate::record::SkipCount>,
    /// SPEC §9.6.4 (v0.4.42 row 6): the Preview publish, a video-only
    /// session the engine opens at start when `NBE_PREVIEW_PUBLISH` names a
    /// local RTMP target, and holds for its lifetime. Untouched by
    /// `stream.start`/`stream.stop` and by `show.stop`.
    pub preview_publish: Mutex<Option<crate::record::stream::StreamSession>>,
    /// Preview publish frames not handed on, by path: no surface, no Preview
    /// draw this frame (rung >= 1 draws it every other frame), a full queue.
    /// Never moves `droppedFramesTotal`.
    pub skipped_preview_frames: Arc<crate::record::SkipCount>,
    /// The show as a camera of this Mac, while it is on (v0.4.46 row 51), and
    /// what opens that camera.
    pub webcam: Mutex<Option<crate::webcam::Webcam>>,
    pub webcam_open: Mutex<crate::webcam::Open>,
    /// Accumulated stream-feed cost in milliseconds (loop-updated, off the
    /// render budget by construction; observable to tests, no wire change
    /// beyond `streamBufferMs` which reads the transport counter).
    pub stream_tap_ms: Mutex<f64>,
    /// Current degradation rung (SPEC §10.5), as `Rung as u64`.
    degradation_rung: AtomicU64,
    /// Loop caches ladder rung 2 shed (off-air only), and loop caches
    /// re-acquired after a shed — the rung's effect, counted (WU6).
    pub loops_shed_total: AtomicU64,
    pub loops_reacquired_total: AtomicU64,
}

pub struct FallbackSlate {
    pub path: std::path::PathBuf,
    pub bytes: Vec<u8>,
}

/// H2: the most audio intents `audio_commands` holds. The audio thread is its
/// only drain; if that thread stops, a push past this is refused and counted
/// rather than growing the list for the rest of the show.
pub const AUDIO_COMMANDS_CAP: usize = 1024;

impl EngineState {
    /// The library's own level in `item` (v0.4.46 row 17), if it sets one.
    pub fn library_level(&self, item: &str) -> Option<f32> {
        self.library_levels.locked().get(item).copied()
    }

    /// The library's own level in the item on the View, if it sets one: what
    /// a take that re-issues the View's audio keeps.
    pub fn library_level_on_view(&self) -> Option<f32> {
        let view = self.view_item.locked().clone();
        view.and_then(|v| self.library_level(&v))
    }

    /// The take is over: neither the show's sound nor what a guest gives goes
    /// to its files any more (v0.4.46 row 94).
    pub fn detach_take(&self) {
        *self.record_tap.locked() = None;
        self.push_audio_command(crate::audio_control::AudioCommand::UntapGuests);
        self.live.end_copies();
    }

    /// Publish an audio intent for the audio thread (H2). Under
    /// [`AUDIO_COMMANDS_CAP`] it is queued and this returns true; at the cap it
    /// is refused, counted in `audio_commands_refused_total`, logged on the
    /// first refusal, and this returns false.
    pub fn push_audio_command(&self, cmd: crate::audio_control::AudioCommand) -> bool {
        let mut pending = self.audio_commands.locked();
        if pending.len() >= AUDIO_COMMANDS_CAP {
            drop(pending);
            if self
                .audio_commands_refused_total
                .fetch_add(1, Ordering::Relaxed)
                == 0
            {
                tracing::error!(
                    cap = AUDIO_COMMANDS_CAP,
                    "audio intents refused: the queue is full, so the audio thread has stopped draining it"
                );
            }
            return false;
        }
        use crate::audio_control::AudioCommand;
        if let AudioCommand::TakeItem { mic_closed, .. } | AudioCommand::MicClosed(mic_closed) =
            &cmd
        {
            self.mic_closed.store(*mic_closed, Ordering::SeqCst);
        }
        pending.push(cmd);
        true
    }

    pub fn new(house_rate: u32) -> Self {
        let webcam_open = match crate::devices::started_with_test_devices() {
            true => crate::webcam::of_the_tests(),
            false => crate::webcam::of_this_mac(),
        };
        Self {
            clock: Mutex::new(MasterClock::new(house_rate)),
            clock_started: Notify::new(),
            last_applied_state_version: AtomicU64::new(0),
            package_path: Mutex::new(None),
            fallback: Mutex::new(None),
            fallback_sources: AtomicU8::new(0),
            live_away: Mutex::default(),
            watchdog_trips_total: AtomicU64::new(0),
            frame_work_sum_us: AtomicU64::new(0),
            frame_work_max_us: AtomicU64::new(0),
            frame_work_count: AtomicU64::new(0),
            cpu_sample: Mutex::new(None),
            watchdog_clears_total: AtomicU64::new(0),
            read_ahead_misses_total: AtomicU64::new(0),
            started_at: Instant::now(),
            instance_id: {
                let since = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default();
                format!("{:x}-{:x}", since.as_nanos(), std::process::id())
            },
            started_at_unix_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64()
                * 1000.0,
            quality_profile: std::sync::Mutex::new(None),
            probed_quality: std::sync::Mutex::new(None),
            render_device: std::sync::Mutex::new(None),
            requested_quality: std::sync::Mutex::new(None),
            view_item: std::sync::Mutex::new(None),
            view_item_start_frame: AtomicU64::new(0),
            preview_item_start_frame: AtomicU64::new(0),
            preview_cue: Mutex::new(PreviewCue::default()),
            preview_item: std::sync::Mutex::new(None),
            package: Mutex::new(None),
            package_generation: AtomicU64::new(0),
            synced_generation: AtomicU64::new(0),
            run_loop_active: std::sync::atomic::AtomicBool::new(false),
            loaded_package: Mutex::new(None),
            package_load_attempts: AtomicU64::new(0),
            transition: Mutex::new(None),
            sting: Mutex::new(None),
            slides: Mutex::default(),
            clips: Mutex::default(),
            video: Mutex::new(crate::video::VideoLibrary::default()),
            sessions: crate::video::SessionPool::new(),
            dropped_frames_total: AtomicU64::new(0),
            repeated_master_frames: AtomicU64::new(0),
            skipped_master_frames: AtomicU64::new(0),
            record_space: Default::default(),
            preview_missed: AtomicU64::new(0),
            audio_underruns_total: AtomicU64::new(0),
            decode_failures_total: AtomicU64::new(0),
            unattributable_decode_failures_total: AtomicU64::new(0),
            audio_drift_ms_bits: AtomicU64::new(0),
            bus_peaks: Mutex::new(std::collections::BTreeMap::new()),
            bus_peaks_unread: Mutex::new(std::collections::BTreeMap::new()),
            levels_unread: Mutex::new(std::collections::BTreeMap::new()),
            audio_device: Mutex::new(nbe_protocol::AudioDeviceLine::none()),
            soundboard_voices: Mutex::new(Vec::new()),
            gpu_line: Mutex::new({
                let (s, src) = crate::gpu::GpuSetting::from_env();
                nbe_protocol::GpuLine::none(s.as_str(), src)
            }),
            audio_limiter_ceiling: Mutex::new(nbe_protocol::LimiterCeilingLine {
                dbtp: crate::limiter::DEFAULT_CEILING_DBTP,
                source: "default".into(),
            }),
            program_loudness: Mutex::new(crate::loudness::LoudnessReading::NONE),
            program_true_peak: Mutex::new((None, crate::loudness::NO_MEASUREMENT)),
            audio_compressor: Mutex::new(nbe_protocol::CompressorLine::none()),
            audio_auto_level: Mutex::new(nbe_protocol::AutoLevelLine::none()),
            audio_under_voice: Mutex::default(),
            compressor_reduction: Mutex::new((None, 0.0)),
            analyzer_on: std::sync::atomic::AtomicBool::new(false),
            analyzer_ring: Mutex::new(crate::analyzer::AnalyzerRing::default()),
            audio_level_watches: Mutex::new(Arc::new(Vec::new())),
            audio_commands: Mutex::new(Vec::new()),
            audio_commands_refused_total: AtomicU64::new(0),
            audio_cycles_total: AtomicU64::new(0),
            item_events: Mutex::new(Vec::new()),
            failed_items: Mutex::new(std::collections::HashSet::new()),
            clip_retries_total: AtomicU64::new(0),
            clip_failures_total: AtomicU64::new(0),
            audio_assets: Mutex::new(std::collections::BTreeMap::new()),
            media: crate::media::Media::default(),
            item_audio: Mutex::new(std::collections::BTreeMap::new()),
            items_with_own_audio: Mutex::new(std::collections::BTreeSet::new()),
            view_item_has_audio: AtomicU8::new(VIEW_AUDIO_NONE),
            items_without_mic: Mutex::default(),
            mic_closed: AtomicBool::new(false),
            view_item_audio_writer: Mutex::new(()),
            overlays: Mutex::new(std::collections::BTreeMap::new()),
            graphics: Mutex::new(crate::graphics::GraphicsRuntime::default()),
            view_hold: Mutex::new(None),
            ftb: Mutex::new(FtbRamp::CLEAR),
            live: crate::live::LiveInputs::default(),
            text_prep: Mutex::new(None),
            record_state: Mutex::new(RecordState::Idle),
            record_session: Mutex::new(None),
            record_tap: Mutex::new(None),
            stream_tap: Mutex::new(None),
            hearing: Mutex::default(),
            voice_tap: Mutex::new(None),
            record_tap_ms: Mutex::new(0.0),
            record_tap_selection: Mutex::new(None),
            record_clean: std::sync::atomic::AtomicBool::new(false),
            skipped_record_frames: Arc::default(),
            record_dir: Mutex::new(None),
            stream_state: Mutex::new(StreamState::Idle),
            stream_session: Mutex::new(None),
            stream_drain_until: Mutex::new(None),
            library_levels: Mutex::new(std::collections::HashMap::new()),
            stream_tap_selection: Mutex::new(None),
            stream_transport_opened: AtomicBool::new(false),
            skipped_stream_frames: Arc::default(),
            preview_publish: Mutex::new(None),
            skipped_preview_frames: Arc::default(),
            webcam: Mutex::new(None),
            webcam_open: Mutex::new(webcam_open),
            stream_tap_ms: Mutex::new(0.0),
            degradation_rung: AtomicU64::new(0),
            loops_shed_total: AtomicU64::new(0),
            loops_reacquired_total: AtomicU64::new(0),
        }
    }

    /// Publish the effective quality profile: the probe result capped by the
    /// manifest's request (SPEC §10.1.1).
    ///
    /// Both inputs live here, and the cap is applied at publish time rather
    /// than at load time, so a later GPU re-init (device loss) that re-probes
    /// cannot silently drop the cap.
    pub fn publish_quality_profile(&self) {
        let probed = *self.probed_quality.locked();
        let requested = *self.requested_quality.locked();
        let effective = match (probed, requested) {
            (Some(p), Some(r)) => Some(p.capped_by(r)),
            (Some(p), None) => Some(p),
            _ => None,
        };
        *self.quality_profile.locked() = effective;
    }

    /// Record what the hardware probe found, then republish.
    pub fn set_probed_quality(&self, probed: nbe_protocol::QualityProfile) {
        *self.probed_quality.locked() = Some(probed);
        self.publish_quality_profile();
    }

    /// Publish the device the render loop opened.
    ///
    /// Publishing, not assigning: a re-init after device loss replaces the
    /// handle at the same point the quality probe is re-applied, so the two
    /// GPU-derived facts cannot drift apart.
    pub fn set_render_device(&self, device: std::sync::Arc<wgpu::Device>) {
        *self.render_device.locked() = Some(device);
    }

    /// The device the render loop opened, if one has been published.
    ///
    /// Returns a clone of the `Arc` rather than lending the guard: the probe
    /// this feeds builds an IOSurface and a Metal texture, and holding a
    /// `MutexGuard` across that would put GPU work inside a lock the render
    /// loop also takes.
    pub fn render_device(&self) -> Option<std::sync::Arc<wgpu::Device>> {
        self.render_device.locked().clone()
    }

    /// The text worker, if the render loop has published one.
    pub fn text_prep(&self) -> Option<Arc<crate::text_prep::TextPrep>> {
        self.text_prep.locked().clone()
    }

    /// Record what the manifest asked for, then republish.
    pub fn set_requested_quality(&self, requested: Option<nbe_protocol::QualityProfile>) {
        *self.requested_quality.locked() = requested;
        self.publish_quality_profile();
    }

    /// Put `item` on the View (or clear it) and publish whether it carries
    /// audio of its own (v0.4.39 row 4). Every change of the View's item goes
    /// through here. `view_item` is held only for the assignment, as before;
    /// the lookup runs on `items_with_own_audio`, which the render loop never
    /// takes.
    pub fn set_view_item(&self, item: Option<String>) {
        let _writer = self.view_item_audio_writer.locked();
        let published = self.view_audio_for(item.as_deref());
        *self.view_item.locked() = item;
        self.view_item_has_audio.store(published, Ordering::SeqCst);
    }

    /// Replace the set of items with audio of their own (`show.load`, and
    /// cleared when a package is forgotten), and republish the View's answer
    /// against it.
    pub fn set_items_with_own_audio(&self, items: std::collections::BTreeSet<String>) {
        let _writer = self.view_item_audio_writer.locked();
        *self.items_with_own_audio.locked() = items;
        let view = self.view_item.locked().clone();
        let published = self.view_audio_for(view.as_deref());
        self.view_item_has_audio.store(published, Ordering::SeqCst);
    }

    /// Replace the set of items that have the microphone off.
    pub fn set_items_without_mic(&self, items: std::collections::BTreeSet<String>) {
        *self.items_without_mic.locked() = items;
    }

    /// Whether `item` has the show's microphone off.
    pub fn closes_mic(&self, item: &str) -> bool {
        self.items_without_mic.locked().contains(item)
    }

    /// Whether the item on the View does.
    pub fn view_closes_mic(&self) -> bool {
        let view = self.view_item.locked().clone();
        view.is_some_and(|v| self.closes_mic(&v))
    }

    /// Whether an item has it off now: no lock taken.
    pub fn mic_closed(&self) -> bool {
        self.mic_closed.load(Ordering::SeqCst)
    }

    fn view_audio_for(&self, item: Option<&str>) -> u8 {
        match item {
            None => VIEW_AUDIO_NONE,
            Some(item) if self.items_with_own_audio.locked().contains(item) => VIEW_AUDIO_YES,
            Some(_) => VIEW_AUDIO_NO,
        }
    }

    /// `viewItemHasAudio` for the tick: no lock taken.
    pub fn view_item_has_audio(&self) -> Option<bool> {
        match self.view_item_has_audio.load(Ordering::SeqCst) {
            VIEW_AUDIO_YES => Some(true),
            VIEW_AUDIO_NO => Some(false),
            _ => None,
        }
    }

    /// One consistent read of everything the renderer needs for a frame.
    ///
    /// Taken in one place so the View and Preview cannot disagree about which
    /// item is on air, and so decode threads writing to this state cannot be
    /// observed halfway.
    pub fn frame_snapshot(&self) -> FrameSnapshot {
        FrameSnapshot {
            view_item: self.view_item.locked().clone(),
            view_item_start_frame: self.view_item_start_frame.load(Ordering::SeqCst),
            preview_item_start_frame: self.preview_item_start_frame.load(Ordering::SeqCst),
            preview_cue: *self.preview_cue.locked(),
            preview_item: self.preview_item.locked().clone(),
            transition: self.transition.locked().clone(),
            fallback_active: self.fallback_active(),
        }
    }

    /// The fallback slate is on the View: some source holds it.
    /// One frame's timed work (the render loop, every tick it runs).
    pub fn note_frame_work(&self, work: std::time::Duration) {
        let us = u64::try_from(work.as_micros()).unwrap_or(u64::MAX);
        self.frame_work_sum_us.fetch_add(us, Ordering::Relaxed);
        self.frame_work_max_us.fetch_max(us, Ordering::Relaxed);
        self.frame_work_count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn fallback_active(&self) -> bool {
        self.fallback_sources.load(Ordering::SeqCst) != 0
    }

    /// Whether `source` is one of those holding the slate.
    pub fn fallback_held_by(&self, source: FallbackSource) -> bool {
        self.fallback_sources.load(Ordering::SeqCst) & source as u8 != 0
    }

    /// `source` puts the slate on the View (idempotent).
    pub fn engage_fallback(&self, source: FallbackSource) {
        self.fallback_sources
            .fetch_or(source as u8, Ordering::SeqCst);
    }

    /// New content on the View, or the operator's own word: the slates that are
    /// about what was there go. Never the watchdog's or a lost source's, which
    /// go when their cause does.
    pub fn release_operators_fallback(&self) {
        self.release_fallback(FallbackSource::Held);
        self.release_fallback(FallbackSource::Draw);
    }

    /// Who holds the slate, for the §10.1 tick (v0.4.46 row 73): `"held"`,
    /// `"late"`, `"draw"`, and `"live:<source>"` for each source on the View
    /// that is away.
    pub fn fallback_by(&self) -> Vec<String> {
        let named = [
            (FallbackSource::Held, "held"),
            (FallbackSource::Watchdog, "late"),
            (FallbackSource::Draw, "draw"),
        ];
        let mut by: Vec<String> = named
            .into_iter()
            .filter(|(source, _)| self.fallback_held_by(*source))
            .map(|(_, name)| name.to_string())
            .collect();
        if self.fallback_held_by(FallbackSource::LiveLoss) {
            let away = self.live_away.locked();
            by.extend(away.iter().map(|id| format!("live:{id}")));
        }
        by
    }

    /// `source` lets go of the slate. It stays on air while another source
    /// holds it.
    pub fn release_fallback(&self, source: FallbackSource) {
        self.fallback_sources
            .fetch_and(!(source as u8), Ordering::SeqCst);
    }

    pub fn rung(&self) -> crate::render::Rung {
        match self.degradation_rung.load(Ordering::SeqCst) {
            0 => crate::render::Rung::Nominal,
            1 => crate::render::Rung::PreviewHalfRate,
            _ => crate::render::Rung::LoopsShed,
        }
    }

    pub fn set_rung(&self, rung: crate::render::Rung) {
        self.degradation_rung.store(rung as u64, Ordering::SeqCst);
    }

    pub fn degradation_rung(&self) -> u32 {
        self.degradation_rung.load(Ordering::SeqCst) as u32
    }

    /// The slate the View shows when the fallback engages. Decoded from the
    /// resident bytes Prompt 03 loaded; an asset that will not decode yields a
    /// generated slate, because "no picture" is not an option on air
    /// (SPEC §7.14).
    pub fn fallback_image(&self) -> crate::scene::DecodedImage {
        let guard = self.fallback.locked();
        let decoded = guard
            .as_ref()
            .and_then(|f| crate::scene::DecodedImage::decode(&f.bytes));
        match decoded {
            Some(img) => img,
            None => {
                if guard.is_some() {
                    tracing::warn!(
                        "fallback asset is not a decodable image; using a generated slate"
                    );
                }
                crate::scene::DecodedImage::generated_slate(
                    crate::render::VIEW_W,
                    crate::render::VIEW_H,
                    [191, 89, 13, 255],
                )
            }
        }
    }

    /// The house rate this show runs at. The renderer needs it to map show
    /// time onto source time for non-house-rate assets (SPEC §18).
    pub fn house_rate(&self) -> u32 {
        self.clock.locked().house_rate()
    }

    pub fn clock_state(&self) -> ClockState {
        self.clock.locked().state()
    }

    pub fn is_running(&self) -> bool {
        self.clock.locked().state() == ClockState::Running
    }

    pub fn master_frame(&self) -> Option<u64> {
        self.clock.locked().frame()
    }

    /// Start the master clock and end the render loop's stopped sleep, so the
    /// run's first tick is drawn at its start and not at the next tick of the
    /// stopped grid (R41). `Notify::notify_one` stores one permit: a start that
    /// lands outside that sleep costs one early stopped tick, which counts
    /// nothing.
    /// SPEC §7.16: the View's black level at `frame` (0 clear, 1 black).
    pub fn ftb_level(&self, frame: u64) -> f32 {
        self.ftb.locked().level(frame)
    }

    /// `view.ftb`: ramp to black (`on`) or back over `frames`, from the level
    /// the View shows at `now`.
    pub fn fade_to_black(&self, on: bool, frames: u64, now: u64) {
        let mut ftb = self.ftb.locked();
        let from = ftb.level(now);
        *ftb = FtbRamp {
            from,
            to: if on { 1.0 } else { 0.0 },
            start: now,
            frames: frames.max(1),
        };
    }

    /// A resync's `ftbActive`, or a load: the level at once, with no ramp.
    pub fn set_ftb(&self, on: bool) {
        let level = if on { 1.0 } else { 0.0 };
        *self.ftb.locked() = FtbRamp {
            from: level,
            to: level,
            start: 0,
            frames: 1,
        };
    }

    pub fn start_clock(&self) {
        self.clock.locked().start();
        self.clock_started.notify_one();
    }

    /// Start a stopped clock so that it read `frame` at `at`, as if it had
    /// been running (SPEC §5.9.4, v0.4.16 row 1); a running clock is left as
    /// it is.
    pub fn start_clock_at(&self, frame: u64, at: std::time::Instant) {
        self.clock.locked().start_at(frame, at);
        self.clock_started.notify_one();
    }

    /// The running clock's epoch and current master frame, read under one
    /// lock so they belong to the same run; None while STOPPED (R33).
    pub fn clock_reading(&self) -> Option<(std::time::Instant, u64)> {
        let clock = self.clock.locked();
        Some((clock.epoch()?, clock.frame()?))
    }

    /// The master frame at instant `t`; None while STOPPED. The null sink
    /// renders each block at the frame due at its own deadline.
    pub fn master_frame_at(&self, t: std::time::Instant) -> Option<u64> {
        self.clock.locked().frame_at(t)
    }

    /// [`master_frame_at`](Self::master_frame_at), signed: negative before the
    /// clock's epoch ([`MasterClock::frame_at_signed`](crate::clock::MasterClock::frame_at_signed)).
    pub fn master_frame_signed_at(&self, t: std::time::Instant) -> Option<i64> {
        self.clock.locked().frame_at_signed(t)
    }

    /// The run that last stopped: its epoch and the master frame it read at
    /// its stop (R33's run edge).
    pub fn last_stopped_run(&self) -> Option<(std::time::Instant, u64)> {
        self.clock.locked().last_run()
    }

    /// The instant master frame `frame` begins on the running clock; None
    /// while STOPPED (R33).
    pub fn frame_boundary(&self, frame: u64) -> Option<std::time::Instant> {
        self.clock.locked().boundary(frame)
    }

    /// Seconds since engine boot — used by telemetry so a control plane can
    /// detect an engine that stopped reporting (engineConnected staleness).
    pub fn uptime_secs(&self) -> f64 {
        self.started_at.elapsed().as_secs_f64()
    }

    pub fn set_last_applied(&self, v: u64) {
        self.last_applied_state_version.store(v, Ordering::SeqCst);
    }

    pub fn last_applied(&self) -> u64 {
        self.last_applied_state_version.load(Ordering::SeqCst)
    }
}

/// How a plain clip on the Preview runs (v0.4.46 row 4, the operator's
/// principle 8). `preview.set` cues the clip paused on its first frame, so
/// what the Preview shows is what a take starts with; `preview.play` runs it
/// from where it waits and pauses it again. Live inputs and looping clips are
/// not cued: only a plain clip's frame index reads this. The default (no
/// `preview.set` yet) runs, as the Preview always did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PreviewCue {
    /// Paused since this master frame; `None` while the clip runs.
    pub paused_at: Option<u64>,
    /// The frames the clip spent paused before `paused_at`. A plain clip
    /// reads its index from the Preview's `t0` moved on by these.
    pub shift: u64,
}

impl PreviewCue {
    /// A clip staged at master frame `start`: it waits on its first frame.
    pub fn cued(start: u64) -> Self {
        Self {
            paused_at: Some(start),
            shift: 0,
        }
    }

    /// A plain clip's `t0` on the Preview at `frame`, for the Preview's `t0`.
    /// While paused the `t0` moves with the clock, so the index stands still.
    pub fn clip_t0(self, t0: u64, frame: u64) -> u64 {
        let paused = self.paused_at.map_or(0, |at| frame.saturating_sub(at));
        t0 + self.shift + paused
    }

    /// Run from master frame `now`, from the frame it waits on.
    pub fn play(&mut self, now: u64) {
        if let Some(at) = self.paused_at.take() {
            self.shift += now.saturating_sub(at);
        }
    }

    /// Wait from master frame `now` on the frame it shows then.
    pub fn pause(&mut self, now: u64) {
        if self.paused_at.is_none() {
            self.paused_at = Some(now);
        }
    }

    pub fn playing(self) -> bool {
        self.paused_at.is_none()
    }
}

/// One frame's worth of show state, read once (Prompt 05 Step 8).
#[derive(Debug, Clone)]
pub struct FrameSnapshot {
    pub view_item: Option<String>,
    /// SPEC §12.1's `t0` for the View bus item.
    pub view_item_start_frame: u64,
    /// The Preview bus's `t0`.
    pub preview_item_start_frame: u64,
    /// How a plain clip on the Preview runs (`PreviewCue`).
    pub preview_cue: PreviewCue,
    pub preview_item: Option<String>,
    pub transition: Option<crate::scene::Transition>,
    pub fallback_active: bool,
}

/// Who put the fallback slate on the View (SPEC §10.3; Prompt 11 WU8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FallbackSource {
    /// The operator's `view.fallback`, a resync snapshot that says so, or the
    /// file of the item on air gone. Released exactly where the control plane
    /// clears `fallbackActive`: `view.fallback` with `on: false` (v0.4.46 row
    /// 73), a take or cut (`on_take`), a `show.load` (`on_show_load`), and a
    /// resync that reports `false` (`on_resync`) — PR #34's fix round.
    Held = 0b01,
    /// The frame watchdog: engaged on a trip, released by its recovery
    /// (`watchdog.rs`, `WATCHDOG_CLEAR_AFTER_ON_TIME`).
    Watchdog = 0b10,
    /// A live camera on the View stopped delivering frames (SPEC §10.3
    /// trigger 3; `live.rs`): engaged after `LIVE_LOSS_MS` without a frame,
    /// released after `LIVE_RECOVER_MS` of fresh ones, or when no live source
    /// is on the View any more.
    LiveLoss = 0b100,
    /// The View could not be drawn. Released with `Held`, or by itself a while
    /// after, to draw it again (v0.4.46 row 73): one that still cannot be is
    /// under the slate again with the next frame.
    Draw = 0b1000,
}

/// What the directive handler needs to emit back to the control plane.
#[derive(Default)]
pub struct OutgoingQueue {
    inner: Mutex<VecDeque<EngineFrame>>,
    /// Wakes the outbound pump the moment a frame is queued.
    ///
    /// Without it the pump only looked at this queue once per
    /// `telemetry_interval_ms`, so every engine frame — including §5.9.5's
    /// `appliedStateVersion` acknowledgements — was quantised to 1 Hz. The
    /// acks were never missing; they were up to a second late, and a
    /// `stateChange` frame snapshots `renderNode` at command-accept time, which
    /// is always before a second has passed. That is the whole of "R6:
    /// appliedStateVersion freezes after resync".
    ready: Notify,
}

impl OutgoingQueue {
    pub fn push(&self, frame: EngineFrame) {
        self.inner.locked().push_back(frame);
        self.ready.notify_one();
    }

    pub fn drain(&self) -> Vec<EngineFrame> {
        let mut q = self.inner.locked();
        q.drain(..).collect()
    }

    /// Drop queued `audioLevelCrossing` frames (B1); keep everything else.
    /// Returns how many were dropped.
    ///
    /// Called when a new control-plane connection starts. A crossing is a
    /// moment, not a state: one that could not be delivered while it was true
    /// must not fire a rule seconds later, after an outage, on a level that
    /// may long since have fallen back. §5.9.4's rule for directives, applied
    /// to this event in the other direction: the backlog is not replayed.
    /// Acks and `itemEvent`s are kept — they report states (`DONE`, applied),
    /// which are still true on reconnect.
    pub fn discard_stale_crossings(&self) -> usize {
        let mut q = self.inner.locked();
        let before = q.len();
        q.retain(|f| !matches!(f, EngineFrame::AudioLevelCrossing { .. }));
        before - q.len()
    }

    /// Resolves when a frame has been queued since the last drain.
    ///
    /// `Notify::notify_one` stores one permit, so a push that happens between
    /// a drain and this await still wakes it — no frame waits for the next one.
    pub async fn ready(&self) {
        self.ready.notified().await;
    }
}

pub type SharedEngineState = Arc<EngineState>;
pub type SharedOutgoing = Arc<OutgoingQueue>;

/// One overlay's on-air state (SPEC §7.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayRuntime {
    pub on_air: bool,
    /// Master frame the current animation began on (the frame after the show/
    /// hide command landed).
    pub anim_start: u64,
    /// Length of the current animation in frames.
    pub duration_frames: u64,
    /// Which direction the current animation travels.
    pub phase: OverlayPhase,
}

/// What the overlay's current animation is doing, as a master-clock function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayPhase {
    /// animating in (opacity 0 → 1).
    Enter,
    /// fully on air (opacity 1).
    Steady,
    /// animating out (opacity 1 → 0); the overlay drops when it completes.
    Exit,
}

/// Engine recording state (SPEC §16.14): `Idle → Recording → (stop) Idle`.
/// WU8 enters `Recording` on `record.start` (encoder available + record target
/// configured); `record.stop` and `show.stop` quiescence return it to `Idle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RecordState {
    #[default]
    Idle,
    Recording,
}

/// Engine streaming state (SPEC §16.14): `Idle → Live → (stop) Idle`.
/// WU4 enters `Live` on `stream.start` (show running + encoder available +
/// zero-copy chain available + endpoint resolved); `stream.stop` and
/// `show.stop` quiescence return it to `Idle`. Exactly one live stream exists
/// at a time (§9.1 ceiling — a second start while `Live` is refused).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StreamState {
    #[default]
    Idle,
    Live,
}

#[cfg(test)]
mod preview_cue_tests {
    use super::PreviewCue;

    /// The index a plain clip shows at `frame` on a Preview armed at `t0`.
    fn index(cue: PreviewCue, t0: u64, frame: u64) -> u64 {
        frame - cue.clip_t0(t0, frame)
    }

    #[test]
    fn a_cued_clip_waits_on_its_first_frame() {
        let cue = PreviewCue::cued(10);
        for frame in [10, 11, 500] {
            assert_eq!(index(cue, 10, frame), 0, "frame {frame}");
        }
        assert!(!cue.playing());
    }

    #[test]
    fn play_runs_from_the_waiting_frame_and_pause_holds_where_it_is() {
        let mut cue = PreviewCue::cued(10);
        cue.play(40);
        assert!(cue.playing());
        assert_eq!(
            index(cue, 10, 40),
            0,
            "it starts from the frame it waited on"
        );
        assert_eq!(index(cue, 10, 55), 15);
        cue.pause(55);
        assert_eq!(
            index(cue, 10, 90),
            15,
            "paused, it holds the frame it showed"
        );
        cue.play(100);
        assert_eq!(index(cue, 10, 105), 20, "and runs on from there");
    }

    #[test]
    fn repeats_change_nothing_and_the_default_runs() {
        let mut cue = PreviewCue::cued(0);
        cue.pause(30);
        assert_eq!(
            cue,
            PreviewCue::cued(0),
            "a pause while paused keeps the first pause"
        );
        cue.play(20);
        cue.play(60);
        assert_eq!(index(cue, 0, 70), 50, "a play while running moves nothing");
        assert_eq!(
            index(PreviewCue::default(), 5, 50),
            45,
            "with no cue the Preview runs from its t0"
        );
    }
}
