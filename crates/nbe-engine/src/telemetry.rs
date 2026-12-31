//! Telemetry (Prompt 03 Step 5, SPEC §10.1.1 [ownership]): the engine is
//! authoritative for clock/perf fields only; the show-state fields are the
//! control plane's. Emit an `engineTelemetry` frame at the cadence Step 5
//! sets.

use crate::lock::LockExt;
use crate::state::EngineState;
use nbe_protocol::{EngineFrame, EngineTelemetry};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

/// Free space on the record target's volume, in MiB (SPEC §10.1).
///
/// Computed on the telemetry tick (or lazily by the caller holding the record
/// directory) — never in the frame path, so the render loop keeps its
/// deadline behavior unchanged. Unwritable/missing targets degrade to `0.0`
/// here; the loud `E_DISK` refusal lives in
/// [`crate::record::available_space_mib`], which this wraps.
pub fn record_space_mib_for(dir: Option<&Path>) -> f64 {
    dir.and_then(|d| crate::record::available_space_mib(d).ok())
        .unwrap_or(0.0)
}

/// How often [`RecordSpace`] measures the record target: the TTL
/// `available_space_mib` already caches a measurement for.
const SPACE_REFRESH: Duration = Duration::from_secs(5);

/// `recordSpaceMib`, measured off the async runtime (R36, 2026-10-28).
///
/// The telemetry tick runs on a tokio worker, and measuring free space forked
/// `df`. While a take recorded, that fork blocked the worker for one to two
/// seconds, and the render loop's sleep — a tokio timer the workers service —
/// ended that late: 28–63 master frames never drawn, about once per ten
/// seconds, on both GPUs (R33's measurement session; the fork removed, the
/// stalls went with it). A dedicated thread now measures the target the tick
/// last asked about, at once when the target changes and every
/// [`SPACE_REFRESH`] after; the tick reads its latest result and never waits
/// on a measurement. The measurement itself is now one statvfs-style call, no
/// process (`record::available_space_mib`); the thread stays, so the tick
/// never waits on any filesystem query.
pub struct RecordSpace {
    shared: Arc<(Mutex<SpaceSlot>, Condvar)>,
    probe: fn(&Path) -> f64,
}

#[derive(Default)]
struct SpaceSlot {
    /// The target the tick last asked about.
    want: Option<PathBuf>,
    /// The latest measurement, and the target it measured.
    have: Option<(PathBuf, f64)>,
    running: bool,
}

impl Default for RecordSpace {
    fn default() -> Self {
        Self::with_probe(|dir| record_space_mib_for(Some(dir)))
    }
}

impl RecordSpace {
    /// A measurer whose measurement is `probe` (the test seam: a slow volume).
    pub fn with_probe(probe: fn(&Path) -> f64) -> Self {
        Self {
            shared: Arc::new((Mutex::new(SpaceSlot::default()), Condvar::new())),
            probe,
        }
    }

    /// The latest free space measured on `dir`'s volume: `0.0` with no target,
    /// and until the first measurement of a new target lands.
    pub fn read(&self, dir: Option<&Path>) -> f64 {
        let Some(dir) = dir else { return 0.0 };
        let (slot, wake) = &*self.shared;
        let mut s = slot.locked();
        if s.want.as_deref() != Some(dir) {
            s.want = Some(dir.to_path_buf());
            wake.notify_one();
        }
        if !s.running {
            s.running = true;
            let shared = Arc::downgrade(&self.shared);
            let probe = self.probe;
            std::thread::Builder::new()
                .name("nbe-record-space".into())
                .spawn(move || measure(shared, probe))
                .expect("spawn the record-space thread");
        }
        match &s.have {
            Some((measured, mib)) if measured == dir => *mib,
            _ => 0.0,
        }
    }
}

/// [`RecordSpace`]'s thread: measure the wanted target without holding the
/// slot, publish, then wait for the refresh or a new target. It ends with its
/// `RecordSpace`.
fn measure(shared: Weak<(Mutex<SpaceSlot>, Condvar)>, probe: fn(&Path) -> f64) {
    loop {
        let Some(want) = shared.upgrade().map(|s| s.0.locked().want.clone()) else {
            return;
        };
        let measured = want.as_deref().map(probe);
        let Some(strong) = shared.upgrade() else {
            return;
        };
        let (slot, wake) = &*strong;
        let mut s = slot.locked();
        if let (Some(dir), Some(mib)) = (&want, measured) {
            s.have = Some((dir.clone(), mib));
        }
        let _unchanged = wake
            .wait_timeout_while(s, SPACE_REFRESH, |s| s.want == want)
            .unwrap();
    }
}

/// `busPeakDbfs` for one tick: the loudest of every meter window that closed
/// since the previous tick, so no window is lost when two close between ticks
/// (SPEC §10.1's note: "a transient shorter than a telemetry interval still
/// reaches the operator"). With none closed since, the latest window again,
/// so a meter holds rather than blanks while the audio thread is behind.
/// Takes what it reads: the tick is the one consumer of the unread windows.
pub fn bus_peaks_for_tick(state: &EngineState) -> std::collections::BTreeMap<String, f64> {
    let unread = std::mem::take(&mut *state.bus_peaks_unread.locked());
    if unread.is_empty() {
        state.bus_peaks.locked().clone()
    } else {
        unread
    }
}

/// `programTruePeakDbtp` for one tick (U7's meter): the highest true peak
/// of every block since the previous tick, taken; with no block since, the
/// last value again, so the reading holds rather than blanks while the audio
/// thread is behind (`bus_peaks_for_tick`'s rule).
pub fn program_true_peak_for_tick(state: &EngineState) -> f64 {
    let mut slot = state.program_true_peak.locked();
    if let Some(peak) = slot.0.take() {
        slot.1 = peak;
    }
    slot.1
}

/// `masterCompressorGrDb` for one tick (U6): the most gain reduction of
/// every block since the previous tick, taken; held with no block since.
/// The master spectrum for one tick (v0.4.35): `None` while the analyzer is
/// off; else the last second's third-octave bands. The ring's lock is held
/// only for the copy; the FFT runs after it is released.
pub fn master_spectrum_for_tick(state: &EngineState) -> Option<Vec<f64>> {
    // The audio sample rate (one second of it), not the house rate.
    master_spectrum(state, crate::audio::SAMPLE_RATE as usize)
}

/// The master spectrum for one `audioLevels` frame (v0.4.46 row 26): the
/// newest single FFT's worth, so it moves with the sound.
pub fn master_spectrum_for_levels(state: &EngineState) -> Option<Vec<f64>> {
    master_spectrum(state, crate::analyzer::FFT_N)
}

fn master_spectrum(state: &EngineState, newest: usize) -> Option<Vec<f64>> {
    if !state.analyzer_on.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let samples = state.analyzer_ring.locked().latest(newest);
    Some(crate::analyzer::third_octave_dbfs(
        &samples,
        crate::audio::SAMPLE_RATE,
    ))
}

pub fn compressor_reduction_for_tick(state: &EngineState) -> f64 {
    let mut slot = state.compressor_reduction.locked();
    if let Some(gr) = slot.0.take() {
        slot.1 = gr;
    }
    slot.1
}

/// `frameWorkMsMax` and `frameWorkMsMean` for one tick (SPEC v0.4.26 row 1):
/// the frames' work since the previous tick, taken (the tick is the one
/// consumer, as for `bus_peaks_for_tick`). No frame since: -1 for both.
pub fn frame_work_for_tick(state: &EngineState) -> (f64, f64) {
    use std::sync::atomic::Ordering::Relaxed;
    let count = state.frame_work_count.swap(0, Relaxed);
    let sum = state.frame_work_sum_us.swap(0, Relaxed);
    let max = state.frame_work_max_us.swap(0, Relaxed);
    if count == 0 {
        return (nbe_protocol::NO_MEASUREMENT, nbe_protocol::NO_MEASUREMENT);
    }
    (max as f64 / 1000.0, sum as f64 / count as f64 / 1000.0)
}

/// `engineCpuPercent` for one tick: the process CPU clock's advance over the
/// wall clock's since the previous tick, as percent of one core. The first
/// tick only takes the sample: -1. Takes `now` and the CPU clock as
/// arguments so a test can drive the window.
pub fn engine_cpu_percent(
    state: &EngineState,
    now: std::time::Instant,
    cpu: std::time::Duration,
) -> f64 {
    let mut sample = state.cpu_sample.locked();
    let prev = sample.replace((now, cpu));
    match prev {
        Some((t0, c0)) if now > t0 => {
            let wall = (now - t0).as_secs_f64();
            (cpu.saturating_sub(c0).as_secs_f64() / wall * 100.0 * 10.0).round() / 10.0
        }
        _ => nbe_protocol::NO_MEASUREMENT,
    }
}

/// The take's line: `"none"` with no take running, `"failed"` with the reason
/// once its record thread has ended without a stop, else `"recording"`.
///
/// The state is read first and released; the session is then only tried, so
/// the tick never waits behind a `record.start` or `record.stop` holding it
/// (both hold it briefly, and a stop takes the session out before it waits).
/// A contended session reads `"recording"`: the state says a take is on, and
/// the next tick reads it again.
pub fn record_take_line(state: &EngineState) -> nbe_protocol::RecordTakeLine {
    let recording = *state.record_state.locked() == crate::state::RecordState::Recording;
    if !recording {
        return nbe_protocol::RecordTakeLine::none();
    }
    let (ended, guests) = match state.record_session.try_lock() {
        Ok(session) => session
            .as_ref()
            .map(|s| (s.ended_on_its_own(), s.guests.lines())),
        Err(_) => None,
    }
    .unwrap_or_default();
    let line = match ended {
        Some(reason) => nbe_protocol::RecordTakeLine::failed(&reason),
        None => nbe_protocol::RecordTakeLine::recording(),
    };
    nbe_protocol::RecordTakeLine { guests, ..line }
}

/// Build one engine-owned telemetry frame, reading `recordSpaceMib` for the
/// target volume when `record_dir` is `Some` (measured off the runtime by
/// [`RecordSpace`]; the tick never waits on it).
/// `streamTransportState`'s token from the publisher's state, shared by the
/// tick and `engineHello` (review4 step 7a) so the two never disagree.
pub(crate) fn transport_token(
    state: &EngineState,
    transport: Option<crate::record::rtmp::PublisherState>,
) -> String {
    match transport {
        Some(p) => p.as_str().to_string(),
        None if state
            .stream_transport_opened
            .load(std::sync::atomic::Ordering::SeqCst) =>
        {
            crate::record::rtmp::PublisherState::Closed
                .as_str()
                .to_string()
        }
        None => nbe_protocol::tap_none(),
    }
}

/// v0.4.46 row 42: each place that was given by its id, as its own publisher
/// has it.
fn stream_places(
    session: &crate::record::stream::StreamSession,
) -> Vec<nbe_protocol::StreamPlaceLine> {
    let places = session.places();
    places
        .iter()
        .filter(|p| p.id != crate::record::places::OF_THE_COMMAND)
        .map(|p| nbe_protocol::StreamPlaceLine {
            id: p.id.clone(),
            state: p.publisher().publisher_state().as_str().to_string(),
            trouble: p.publisher().trouble().map(|t| t.as_str().to_string()),
            dropped: p.missed(),
        })
        .collect()
}

pub fn build_tick_for_dir(state: &EngineState, record_dir: Option<&Path>) -> EngineFrame {
    // Read the tap selection ONCE, before the struct literal. Locking twice
    // inside it deadlocks: struct-literal temporaries live until the end of the
    // enclosing statement, so the first `MutexGuard` is still held when the
    // second `lock()` runs, on a non-reentrant `Mutex`. Found by
    // `pump_tick_wires_the_loaded_record_dir` hanging rather than failing.
    let tap = *state.record_tap_selection.locked();
    // The spectrum (v0.4.35), computed HERE, before the struct literal: inside
    // it, the guards of the literal's earlier `lock().unwrap().clone()` fields
    // would be held through the FFT, and the audio driver takes those locks
    // every block.
    let spectrum = master_spectrum_for_tick(state);
    // streamBufferMs (§10.1): the live session's admitted-but-unwritten bytes
    // through the stream's envelope bitrate (channel backlog INCLUDED — see
    // the rtmp module docs). With no session: -1.0, the NO-SESSION sentinel
    // (`nbe_protocol::STREAM_BUFFER_NO_SESSION_MS`), **ratified in v0.4.6** —
    // "no measurement exists", distinguishable from a live session's honest
    // 0.0, "the buffer is empty". `streamState` on the same tick carries idle
    // vs live, but it is commanded, not measured; the sentinel lets this
    // field be read alone.
    //
    // History kept per §2c. PR #30 first shipped -1.0 inside the feature PR;
    // the repair round reverted it (`f8ff895`) because changing a ratified
    // field's meaning is the user's change, not a feature PR's:
    //
    // > With no session the buffer holds nothing, and 0.0 says exactly that —
    // > a measurement of an absent buffer, not a stub standing in for one.
    // > Whether the stream is idle or drained-live is `streamState`'s job (the
    // > control plane's, "as commanded"), already on the same tick.
    //
    // The user made that change in v0.4.6, so this reverts the revert.
    //
    // Read under one short lock; the counter itself is atomic, so the tick
    // never waits on the socket. `streamTransportState` (§10.1, v0.4.6) is
    // read in the same scope: the publisher's own view of the socket, which
    // `streamState` ("as commanded") deliberately does not follow (§9.5).
    let (stream_buffer_ms, transport, stream_base_frame, stream_delay, stream_places) = {
        let session = state.stream_session.locked();
        (
            session
                .as_ref()
                .map(|s| s.stream_buffer_ms())
                .unwrap_or(nbe_protocol::STREAM_BUFFER_NO_SESSION_MS),
            session.as_ref().map(|s| s.publisher_state()),
            session.as_ref().and_then(|s| s.base_frame()),
            // v0.4.46 row 14: the live stream's delay and its dumps, while
            // it runs delayed.
            session
                .as_ref()
                .filter(|s| s.params().delay_ms > 0)
                .map(|s| {
                    (
                        s.params().delay_ms as u64,
                        s.stats().dumps.load(std::sync::atomic::Ordering::SeqCst),
                    )
                }),
            session.as_ref().map(stream_places).unwrap_or_default(),
        )
    };
    // No session: `"closed"` once any stream has opened (the socket is gone),
    // the `"none"` stub before one ever has — §10.1.1, the `recordTapPath`
    // precedent. `"none"` is not a transport state, so never-streamed stays
    // distinguishable from closed.
    let stream_transport_state = transport_token(state, transport);
    let record_take = record_take_line(state);
    let (frame_work_ms_max, frame_work_ms_mean) = frame_work_for_tick(state);
    let loudness = *state.program_loudness.locked();
    // Every lock the audio thread also takes is read HERE, one at a time,
    // each guard dropped at its own statement's end. Inside the literal
    // below, a `lock().unwrap().clone()` guard would live to the end of the
    // whole literal: held through every later field (a CPU-time syscall
    // among them) while the audio driver waits for it on its next block.
    let quality_profile = *state.quality_profile.locked();
    let audio_device = state.audio_device.locked().clone();
    let audio_limiter_ceiling = state.audio_limiter_ceiling.locked().clone();
    let soundboard_voices = state.soundboard_voices.locked().clone();
    let gpu = state.gpu_line.locked().clone();
    let audio_compressor = state.audio_compressor.locked().clone();
    let audio_auto_level = state.audio_auto_level.locked().clone();
    let audio_under_voice = *state.audio_under_voice.locked();
    // v0.4.39: one decision on this report's reading, sent as both answers,
    // so the alerts and the auto-level cannot disagree on what counts.
    let reading_gate =
        crate::autolevel::gate(loudness.short_term_lufs, audio_auto_level.target_lufs);
    // v0.4.39 row 4: whether the View's item plays audio of its own, so
    // `audio.silent` stays quiet on a still. An atomic, published by every
    // change of the View's item: the tick takes no lock here, because the
    // render loop takes `view_item` on every frame.
    let view_item_has_audio = state.view_item_has_audio();
    let frame = EngineTelemetry {
        master_clock_frame: state.master_frame().unwrap_or(0),
        // SPEC §11.4, §10.1 (v0.4.15 row 1): the clock's own state, so a
        // STOPPED clock is not read as frame 0 of a running one.
        master_clock_state: Some(if state.is_running() {
            nbe_protocol::MasterClockState::Running
        } else {
            nbe_protocol::MasterClockState::Stopped
        }),
        dropped_frames_total: state
            .dropped_frames_total
            .load(std::sync::atomic::Ordering::SeqCst),
        render_gpu_time_ms: 0.0,
        decode_sessions: state.sessions.active(),
        vram_used_mib: 0.0,
        texture_cache_used_mib: 0.0,
        stream_buffer_ms,
        stream_base_frame,
        stream_delay_ms: stream_delay.map(|d| d.0),
        stream_dumps: stream_delay.map(|d| d.1),
        // v0.4.46 row 15: a stopped delayed stream still sending the end.
        stream_drain_left_ms: state.stream_drain_until.locked().map(|until| {
            until
                .saturating_duration_since(std::time::Instant::now())
                .as_millis() as u64
        }),
        stream_places,
        record_space_mib: state.record_space.read(record_dir),
        master_clock_drift_ms: 0.0,
        fallback_active: state.fallback_active(),
        fallback_by: state.fallback_by(),
        degradation_rung: state.degradation_rung(),
        // SPEC §10.3 (v0.4.7): the watchdog's fault counter, and its
        // recoveries — on the tick beside `degradationRung`, §10.5's
        // reporting shape for the ladder (Prompt 11 WU8).
        watchdog_trips_total: state
            .watchdog_trips_total
            .load(std::sync::atomic::Ordering::SeqCst),
        watchdog_clears_total: state
            .watchdog_clears_total
            .load(std::sync::atomic::Ordering::SeqCst),
        // SPEC §12.8.1 rule 4, §10.1 (v0.4.8 row 12): the View's clip frames
        // held because the read-ahead had not made them resident.
        read_ahead_misses_total: state
            .read_ahead_misses_total
            .load(std::sync::atomic::Ordering::SeqCst),
        // SPEC §10.1 (v0.4.14 row 1): video assets that failed to decode at
        // `show.load`, and the subset no rundown Item uses (F1/F2: counted
        // since Prompt 07, published from v0.4.14).
        decode_failures_total: state
            .decode_failures_total
            .load(std::sync::atomic::Ordering::Relaxed),
        unattributable_decode_failures_total: state
            .unattributable_decode_failures_total
            .load(std::sync::atomic::Ordering::Relaxed),
        // Effective probe result from GPU init, capped by the manifest's
        // requested profile. The engine is the engine — it is authoritative.
        quality_profile,
        // SPEC §8.10 / §8.9 / §10.1: measured by the audio graph, published
        // here. Zero means "no audio engine running", not "no problem".
        audio_underruns_total: state
            .audio_underruns_total
            .load(std::sync::atomic::Ordering::SeqCst),
        audio_drift_ms: f64::from_bits(
            state
                .audio_drift_ms_bits
                .load(std::sync::atomic::Ordering::SeqCst),
        ),
        // Every window closed since the last tick, merged by max; the latest
        // window again when none has closed since (`bus_peaks_for_tick`).
        bus_peak_dbfs: bus_peaks_for_tick(state),
        // ZERO-COPY Phase 2: which path the record tap took, and why. Absent
        // until a take selects one — an operator reading this can tell a
        // machine that chose zero-copy from one that fell back to the §0.1
        // assumption 24 allowance, which is the whole reason it is reported.
        // §10.1.1: always emitted. `"none"` before a take selects — a stub, not
        // an omission, because an absent field and a stubbed field are
        // different failures and only one of them is diagnosable.
        record_tap_path: tap
            .map(|s| s.path.as_str().to_string())
            .unwrap_or_else(nbe_protocol::tap_none),
        record_tap_reason: tap
            .map(|s| format!("{:?}", s.reason))
            .unwrap_or_else(nbe_protocol::tap_none),
        stream_transport_state,
        record_take,
        // The device-audio design record's D5 and D6: which device carries
        // program audio, and the limiter's ceiling in force (D5's amendment).
        audio_device,
        audio_limiter_ceiling,
        overlay_state: overlay_state(state),
        live_inputs: state.live.lines(),
        browsers: state.live.page_lines(),
        soundboard_voices,
        engine_cpu_percent: engine_cpu_percent(
            state,
            std::time::Instant::now(),
            nbe_decode::thread_time::process_cpu_time(),
        ),
        frame_work_ms_max,
        frame_work_ms_mean,
        gpu: Some(gpu),
        program_momentary_lufs: loudness.momentary_lufs,
        program_short_term_lufs: loudness.short_term_lufs,
        program_integrated_lufs: loudness.integrated_lufs,
        program_true_peak_dbtp: program_true_peak_for_tick(state),
        audio_compressor,
        master_compressor_gr_db: compressor_reduction_for_tick(state),
        master_spectrum_db: spectrum,
        audio_auto_level,
        audio_under_voice,
        alert_counts_reading: reading_gate.alert_counts_reading,
        autolevel_may_act: reading_gate.autolevel_may_act,
        view_item_has_audio,
        mic_closed: state.mic_closed().then_some(true),
    };
    EngineFrame::EngineTelemetry {
        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
        ts: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.0),
        fields: Box::new(frame),
    }
}

/// Build one engine-owned telemetry frame from the current state. The shape
/// must be complete even when values are stubs — a consumer should never see
/// a missing field (§5.9.1 + §10.1.1).
///
/// Render-loop path: unchanged. No record target is known here, so
/// `recordSpaceMib` reports `0.0`; callers holding the record directory use
/// [`build_tick_for_dir`]. The channel pump reads the loaded package's record
/// directory out of engine state and calls [`build_tick_for_dir`] with it.
/// The on-air line: what the engine itself is drawing above the program.
fn overlay_state(state: &EngineState) -> nbe_protocol::OverlayStateLine {
    let overlays = state.overlays.locked().keys().cloned().collect();
    let g = state.graphics.locked().clone();
    let frame = state.master_frame().unwrap_or(0);
    nbe_protocol::OverlayStateLine {
        overlays,
        graphics: g.on_air_ids(frame),
        breaking: g.breaking_at(frame),
        ticker_override_items: g.ticker.items.len() as u32,
        ticker_source: g.ticker.source.clone(),
        clocks_configured: g.clock_overrides.keys().cloned().collect(),
        preview_item: state.preview_item.locked().clone(),
        text_prep_misses_total: state
            .text_prep()
            .map(|p| p.misses_total.load(std::sync::atomic::Ordering::SeqCst))
            .unwrap_or(0),
    }
}

pub fn build_tick(state: &EngineState) -> EngineFrame {
    build_tick_for_dir(state, None)
}

#[cfg(test)]
mod load_tests {
    //! SPEC v0.4.26 row 1: the health panel's load fields.
    use super::{engine_cpu_percent, frame_work_for_tick};
    use crate::lock::LockExt;
    use crate::state::EngineState;
    use std::time::{Duration, Instant};

    #[test]
    fn frame_work_is_the_window_since_the_last_tick_then_empty() {
        let s = EngineState::new(30);
        assert_eq!(
            frame_work_for_tick(&s),
            (-1.0, -1.0),
            "no frame yet: no measurement"
        );
        for ms in [4, 6, 20, 2] {
            s.note_frame_work(Duration::from_millis(ms));
        }
        assert_eq!(
            frame_work_for_tick(&s),
            (20.0, 8.0),
            "max 20 ms, mean (4+6+20+2)/4"
        );
        assert_eq!(
            frame_work_for_tick(&s),
            (-1.0, -1.0),
            "the tick took the window"
        );
        s.note_frame_work(Duration::from_micros(3_500));
        assert_eq!(
            frame_work_for_tick(&s),
            (3.5, 3.5),
            "a new window starts from zero, max included"
        );
    }

    /// SPEC v0.4.27 row 1: the GPU line is on every tick; before the render
    /// loop opens a device it carries the setting alone.
    #[test]
    fn the_gpu_line_is_on_every_tick() {
        let s = EngineState::new(30);
        let nbe_protocol::EngineFrame::EngineTelemetry { fields, .. } = super::build_tick(&s)
        else {
            panic!("a tick")
        };
        let gpu = fields.gpu.expect("always emitted");
        assert_eq!((gpu.adapter.as_str(), gpu.kind.as_str()), ("none", "none"));
        *s.gpu_line.locked() = nbe_protocol::GpuLine {
            setting: "integrated".into(),
            source: "NBE_GPU".into(),
            adapter: "Intel(R) UHD Graphics 630".into(),
            kind: "integrated".into(),
        };
        let nbe_protocol::EngineFrame::EngineTelemetry { fields, .. } = super::build_tick(&s)
        else {
            panic!("a tick")
        };
        assert_eq!(fields.gpu.unwrap().adapter, "Intel(R) UHD Graphics 630");
    }

    #[test]
    fn engine_cpu_is_the_process_clock_over_the_wall_since_the_last_tick() {
        let s = EngineState::new(30);
        let t0 = Instant::now();
        assert_eq!(
            engine_cpu_percent(&s, t0, Duration::from_millis(500)),
            -1.0,
            "the first tick only samples"
        );
        // One second of wall, 250 ms of CPU: a quarter of one core.
        assert_eq!(
            engine_cpu_percent(&s, t0 + Duration::from_secs(1), Duration::from_millis(750)),
            25.0
        );
        // Two cores busy for half a second: 200 %.
        assert_eq!(
            engine_cpu_percent(
                &s,
                t0 + Duration::from_millis(1500),
                Duration::from_millis(1750)
            ),
            200.0
        );
        // A clock read that failed (ZERO) never goes negative.
        assert_eq!(
            engine_cpu_percent(&s, t0 + Duration::from_secs(2), Duration::ZERO),
            0.0
        );
    }
}

#[cfg(test)]
mod program_true_peak_tests {
    use crate::lock::LockExt;
    use crate::state::EngineState;

    /// The tick takes the highest true peak since the last tick, and holds
    /// the last value when no block rendered since; -1 before any block.
    #[test]
    fn the_tick_takes_the_true_peak_and_holds_it() {
        let s = EngineState::new(30);
        assert_eq!(
            super::program_true_peak_for_tick(&s),
            -1.0,
            "before any block"
        );
        *s.program_true_peak.locked() = (Some(-3.5), -1.0);
        assert_eq!(super::program_true_peak_for_tick(&s), -3.5);
        assert_eq!(
            super::program_true_peak_for_tick(&s),
            -3.5,
            "held, not blanked"
        );
        s.program_true_peak.locked().0 = Some(-9.0);
        assert_eq!(
            super::program_true_peak_for_tick(&s),
            -9.0,
            "a quieter window replaces it"
        );
    }

    /// The compressor's reduction: taken by the tick, held with no block
    /// since, 0 before any block (no reduction is a real 0).
    #[test]
    fn the_tick_takes_the_compressor_reduction_and_holds_it() {
        let s = EngineState::new(30);
        assert_eq!(super::compressor_reduction_for_tick(&s), 0.0);
        s.compressor_reduction.locked().0 = Some(4.25);
        assert_eq!(super::compressor_reduction_for_tick(&s), 4.25);
        assert_eq!(
            super::compressor_reduction_for_tick(&s),
            4.25,
            "held, not blanked"
        );
        s.compressor_reduction.locked().0 = Some(0.0);
        assert_eq!(super::compressor_reduction_for_tick(&s), 0.0);
    }
}
