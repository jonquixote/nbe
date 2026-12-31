//! Crash-safe recording file output (Prompt 09 WU34, SPEC §9.3).
//!
//! The record thread owns a [`RecordingWriter`]: it drains the [`AudioTap`]
//! ring (fed by the real-time audio thread, which never touches the
//! filesystem) and the video access units (WU2 `EncodedUnit`), and appends
//! fragmented-MP4 fragments. See `writer.rs` for the crash-safety shape and
//! `audio_tap.rs` for the tap contract.
//!
//! ```text
//! audio thread: master mix PCM ──push──▶ AudioTap (ring, no I/O)
//! record thread: tap.drain() + video units ──▶ RecordingWriter ──▶ file
//! ```
//!
//! In-scope for this work unit (reviewer scope note): the `EncodeSession`
//! SPS/PPS capture in `nbe-decode/src/encode.rs`
//! (`EncodeSession::parameter_sets` from the first keyframe's format
//! description) → [`RecordParams::sps`]/[`RecordParams::pps`] → the file's
//! `avcC` box in `writer.rs`. VideoToolbox emits no parameter sets in-band,
//! so the file has no other source for them.
//!
//! [`write_recording`] is the one-shot form (the whole take is in memory);
//! [`RecordingWriter`] is the streaming form (fragments flush as they
//! complete, so a kill retains them).

pub mod aac;
pub mod align;
pub mod audio_tap;
pub mod captions;
pub mod cea608;
pub mod delay;
pub mod feed;
pub mod markers;
pub mod own;
pub mod places;
pub mod pool;
pub mod preview_publish;
pub mod rtmp;
pub mod session;
pub mod skip;
pub mod stream;
pub mod tap_path;
pub mod thread;
pub mod writer;

pub use audio_tap::{AudioTap, Part, PartOf, DEFAULT_CAPACITY_SAMPLES};
pub use feed::{
    begin_tap_frame, encode_after_draw, end_take_on_chain_loss, end_tap_frame,
    handoff_record_frame, handoff_record_surface, restore_view, should_skip_record_frame,
    AwaitDraw, DrawDone, DrawDoneFlag, HandoffOutcome, PollSync, TapLoan, DRAW_POLL, DRAW_WAIT,
    RENDER_POLL_STALE,
};
pub use skip::{CountSkip, SkipCount, SkipPath};

/// Build a take's surface pool at this geometry.
///
/// The size is `RECORD_CHANNEL_BOUND + 1`: one surface in flight per channel
/// slot, plus the one the compositor is drawing into. Decided in one place so
/// the pool cannot drift from the channel it feeds — a pool smaller than the
/// channel would shed frames the channel had room for, and a larger one would
/// hold VRAM that can never be in flight.
pub fn zerocopy_pool(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> Result<nbe_decode::zerocopy::SurfacePool, nbe_decode::zerocopy::ZeroCopyError> {
    nbe_decode::zerocopy::SurfacePool::new(device, width, height, thread::RECORD_CHANNEL_BOUND + 1)
}

/// Build a take's SHARED surface pool at View geometry (Gate G1).
///
/// Sized [`pool::shared_pool_size`]: each consumer's queue plus the surface
/// its thread is encoding, plus the drawn one. Used by `record.start`; a
/// stream that starts while a take is live shares the take's pool.
pub fn shared_zerocopy_pool(
    device: &wgpu::Device,
) -> Result<nbe_decode::zerocopy::SurfacePool, nbe_decode::zerocopy::ZeroCopyError> {
    nbe_decode::zerocopy::SurfacePool::new(
        device,
        crate::render::VIEW_W,
        crate::render::VIEW_H,
        pool::shared_pool_size(thread::RECORD_CHANNEL_BOUND, stream::STREAM_CHANNEL_BOUND),
    )
}

/// Build the stream's own surface pool at View geometry, sized
/// [`pool::stream_pool_size`]. Built by `stream.start` (the chain probe IS
/// this build) and owned by the session — never by the render loop.
pub fn stream_zerocopy_pool(
    device: &wgpu::Device,
) -> Result<nbe_decode::zerocopy::SurfacePool, nbe_decode::zerocopy::ZeroCopyError> {
    nbe_decode::zerocopy::SurfacePool::new(
        device,
        crate::render::VIEW_W,
        crate::render::VIEW_H,
        pool::stream_pool_size(stream::STREAM_CHANNEL_BOUND),
    )
}
/// The Preview publish's surfaces (v0.4.42 row 6): the Preview's size, the
/// stream's pool depth.
pub fn preview_zerocopy_pool(
    device: &wgpu::Device,
) -> Result<nbe_decode::zerocopy::SurfacePool, nbe_decode::zerocopy::ZeroCopyError> {
    nbe_decode::zerocopy::SurfacePool::new(
        device,
        crate::render::PREVIEW_W,
        crate::render::PREVIEW_H,
        pool::stream_pool_size(stream::STREAM_CHANNEL_BOUND),
    )
}
pub use session::{encoder_available, set_force_no_encoder, RecordSession, SessionError};
pub use thread::{
    await_done, ControlMsg, RecordMsg, SessionResult, ThreadArgs, RECORD_CHANNEL_BOUND,
    RECORD_STOP_TIMEOUT,
};
pub use writer::{
    write_recording, RecordingWriter, AUDIO_TIMESCALE, AUDIO_TRACK_ID, VIDEO_TIMESCALE,
    VIDEO_TRACK_ID,
};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use thiserror::Error;

/// Recording failure. thiserror, with stable `E_` tokens for operator-facing
/// state; `anyhow` appears in no library path (binaries only, of which this
/// work unit has none).
#[derive(Debug, Error)]
pub enum RecordError {
    /// The target volume refused the write (permission, missing component,
    /// full disk — any `io::Error` on create/write/flush/seek).
    #[error("E_DISK: {0}")]
    Disk(String),
    /// AudioToolbox AAC refused (probe, open, or mid-stream). Fails loudly
    /// by design: there is no PCM-substitution path.
    #[error("E_AAC_UNAVAILABLE: {0}")]
    Aac(String),
    /// The inputs cannot become a recording (no units, no IDR, odd audio,
    /// absurd geometry).
    #[error("E_RECORD_INPUT: {0}")]
    Input(String),
}

impl RecordError {
    /// Stable token for operator-facing state.
    pub fn kind_token(&self) -> &'static str {
        match self {
            RecordError::Disk(_) => "E_DISK",
            RecordError::Aac(_) => "E_AAC_UNAVAILABLE",
            RecordError::Input(_) => "E_RECORD_INPUT",
        }
    }
}

/// Parameters for one recording file.
#[derive(Debug, Clone)]
pub struct RecordParams {
    /// `outputs.record.directory`: the file lands directly inside.
    pub directory: PathBuf,
    /// Show name — sanitized into the filename.
    pub show: String,
    /// Episode name — sanitized into the filename.
    pub episode: String,
    /// Recording-start timestamp (e.g. `20260914T120000Z`) — verbatim into
    /// the filename after sanitizing.
    pub start_timestamp: String,
    /// Program video geometry, for the `avc1` sample entry.
    pub width: u32,
    pub height: u32,
    /// Nominal frame rate (tail-sample duration + fragment sanity only;
    /// per-sample durations come from unit PTS).
    pub fps: u32,
    /// SPS + PPS from the stream's first keyframe
    /// (`EncodeSession::parameter_sets`), for the file's `avcC` box.
    /// VideoToolbox emits no parameter sets in-band — proven by dumping a
    /// keyframe (SEI + IDR only) — so they ride here rather than being
    /// parsed out of the units. Empty or mistyped sets are refused loudly.
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
}

/// The least free space a take may start with, in MiB (the user's ruling of
/// 2026-12-01: "refuse below a minimum free-space threshold"). About ten
/// minutes of a 1080p take at the encoder's rates; a take that starts with
/// less is refused at `record.start`, before any file exists.
pub const MIN_RECORD_FREE_MIB: f64 = 2048.0;

/// Make the record directory ready for a take, or refuse loudly (the user's
/// ruling of 2026-12-01): create the final directory only, never its parents;
/// refuse when the parent is missing or the volume it names is not mounted;
/// refuse below [`MIN_RECORD_FREE_MIB`]. Returns the free space it measured.
///
/// Why never the parents: a path whose parent is missing is a typo or a
/// volume that is not there, and `create_dir_all` would quietly build it on
/// the startup disk, where the take fills the system volume instead of the
/// one the operator meant.
pub fn prepare_record_dir(dir: &Path) -> Result<f64, RecordError> {
    prepare_record_dir_in(dir, Path::new("/Volumes"), MIN_RECORD_FREE_MIB)
}

/// [`prepare_record_dir`] with its volumes root and threshold given (tests).
pub fn prepare_record_dir_in(
    dir: &Path,
    volumes_root: &Path,
    min_free_mib: f64,
) -> Result<f64, RecordError> {
    if let Some(volume) = unmounted_volume(dir, volumes_root) {
        return Err(RecordError::Disk(format!(
            "record volume {} is not mounted (it is a plain folder on the startup disk): mount it before recording to {}",
            volume.display(),
            dir.display()
        )));
    }
    let parent = dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| {
            RecordError::Disk(format!(
                "record directory {} has no parent directory",
                dir.display()
            ))
        })?;
    match std::fs::metadata(parent) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            return Err(RecordError::Disk(format!(
                "record directory's parent {} is not a directory",
                parent.display()
            )))
        }
        Err(_) => {
            return Err(RecordError::Disk(format!(
                "record directory's parent {} does not exist: create it, or mount its volume (the engine creates only the final directory, {})",
                parent.display(),
                dir.display()
            )))
        }
    }
    ensure_final_dir(dir)?;
    let free = available_space_mib(dir)?;
    if free < min_free_mib {
        return Err(RecordError::Disk(format!(
            "only {free:.0} MiB free for the record directory {}; a take needs at least {min_free_mib:.0} MiB",
            dir.display()
        )));
    }
    Ok(free)
}

/// Create `dir` itself when it is missing, never a parent (`create_dir`, not
/// `create_dir_all`): a missing parent is a refusal, not something to build.
pub fn ensure_final_dir(dir: &Path) -> Result<(), RecordError> {
    match std::fs::metadata(dir) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(RecordError::Disk(format!(
            "record target is not a directory: {}",
            dir.display()
        ))),
        Err(_) => std::fs::create_dir(dir).map_err(|e| {
            RecordError::Disk(format!(
                "could not create the record directory {}: {e}",
                dir.display()
            ))
        }),
    }
}

/// The volume `dir` names under `volumes_root` (`/Volumes/<name>` on macOS)
/// when that entry exists but is not a mount: a plain folder on the same
/// device as `volumes_root` itself, left behind by an unmounted disk. `None`
/// for a path outside `volumes_root`, a volume entry that does not exist (the
/// parent check reports that), or a mounted one.
fn unmounted_volume(dir: &Path, volumes_root: &Path) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let rest = dir.strip_prefix(volumes_root).ok()?;
    let name = rest.components().next()?;
    let volume = volumes_root.join(name);
    let v = std::fs::metadata(&volume).ok()?;
    let root = std::fs::metadata(volumes_root).ok()?;
    (v.dev() == root.dev()).then_some(volume)
}

/// Free space on the record target's volume, in MiB (SPEC §10.1:
/// `recordSpaceMib` reports free space; `E_DISK` on an unwritable target).
///
/// Space-check helper ONLY — the writer is untouched. Reads the real target
/// volume with one statvfs-style call (`fs4::available_space`; no process
/// spawned, no `unsafe` here, so the workspace `unsafe_code = "deny"` lint
/// stays green). It forked `df -k <dir>` until R36's follow-up measured a
/// spawn from inside the engine at 1.9-3.1 s. A file where the directory
/// should be, a missing path, an unwritable directory, or a failed query all
/// refuse as [`RecordError::Disk`] (`E_DISK`), never panic.
///
/// Writability is a real probe, not permission bits: a zero-byte file is
/// created inside the directory and removed again. Bits lie — root bypasses
/// them, ACLs and read-only mounts ignore them — while a failed create is
/// the same refusal the recording itself would hit.
///
/// Cost control: successes are cached per directory for [`SPACE_CACHE_TTL`],
/// so the 1 Hz telemetry tick does not query every second; failures of the
/// query itself are cached for [`SPACE_CACHE_NEG_TTL`] (a sick disk must not
/// cost a query per tick either); the probe still runs on every call (one
/// file create+remove). Both caches are bounded to
/// [`SPACE_CACHE_MAX_ENTRIES`] entries (oldest evicted), so a control plane
/// cycling directories cannot grow them without limit. Telemetry degrades any
/// refusal to `0.0` via [`crate::telemetry::record_space_mib_for`].
pub fn available_space_mib(dir: &Path) -> Result<f64, RecordError> {
    let meta = std::fs::metadata(dir)
        .map_err(|e| RecordError::Disk(format!("record target unreadable: {e}")))?;
    if !meta.is_dir() {
        return Err(RecordError::Disk(format!(
            "record target is not a directory: {}",
            dir.display()
        )));
    }
    probe_writable(dir)?;
    if let Some(cached) = space_cache_get(dir) {
        return Ok(cached);
    }
    if let Some(err) = space_neg_cache_get(dir) {
        return Err(RecordError::Disk(err));
    }
    match query_available_mib(dir) {
        Ok(mib) => {
            space_cache_put(dir, mib);
            Ok(mib)
        }
        Err(e) => {
            // Cache the query's failure itself (backoff): the message is the
            // refusal a tick would otherwise re-query to rediscover.
            space_neg_cache_put(dir, e.to_string());
            Err(e)
        }
    }
}

/// TTL for the [`available_space_mib`] success cache: long enough that the
/// telemetry tick never queries more than ~once per interval, short enough
/// that a filling disk shows up while it still matters.
const SPACE_CACHE_TTL: Duration = Duration::from_secs(5);

/// TTL for the query-failure backoff: a sick disk reports its cached refusal
/// instead of paying a query per tick. Same order as the success TTL so a
/// recovered disk shows up just as fast.
const SPACE_CACHE_NEG_TTL: Duration = Duration::from_secs(5);

/// Bound on each space-cache map: oldest entry evicted past it.
const SPACE_CACHE_MAX_ENTRIES: usize = 64;

fn space_cache() -> &'static Mutex<HashMap<PathBuf, (Instant, f64)>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (Instant, f64)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn space_neg_cache() -> &'static Mutex<HashMap<PathBuf, (Instant, String)>> {
    static NEG_CACHE: OnceLock<Mutex<HashMap<PathBuf, (Instant, String)>>> = OnceLock::new();
    NEG_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Evict the oldest entry when a cache map would grow past its bound.
fn evict_oldest<K: Clone + Eq + std::hash::Hash, V>(map: &mut HashMap<K, (Instant, V)>) {
    if map.len() < SPACE_CACHE_MAX_ENTRIES {
        return;
    }
    let oldest = map
        .iter()
        .min_by_key(|(_, (at, _))| *at)
        .map(|(k, _)| k.clone());
    if let Some(k) = oldest {
        map.remove(&k);
    }
}

fn space_cache_get(dir: &Path) -> Option<f64> {
    let guard = space_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get(dir)
        .filter(|(at, _)| at.elapsed() < SPACE_CACHE_TTL)
        .map(|(_, mib)| *mib)
}

fn space_cache_put(dir: &Path, mib: f64) {
    let mut guard = space_cache().lock().unwrap_or_else(|e| e.into_inner());
    evict_oldest(&mut guard);
    guard.insert(dir.to_path_buf(), (Instant::now(), mib));
}

fn space_neg_cache_get(dir: &Path) -> Option<String> {
    let guard = space_neg_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get(dir)
        .filter(|(at, _)| at.elapsed() < SPACE_CACHE_NEG_TTL)
        .map(|(_, msg)| msg.clone())
}

fn space_neg_cache_put(dir: &Path, msg: String) {
    let mut guard = space_neg_cache().lock().unwrap_or_else(|e| e.into_inner());
    evict_oldest(&mut guard);
    guard.insert(dir.to_path_buf(), (Instant::now(), msg));
}

/// Create-and-remove a zero-byte probe file: the only honest writability
/// check. Removal failures are ignored (a leftover probe does not block the
/// next call, which opens with `create(true)`).
fn probe_writable(dir: &Path) -> Result<(), RecordError> {
    let probe = dir.join(format!(".nbe-write-probe-{}", std::process::id()));
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe)
        .map_err(|e| {
            RecordError::Disk(format!(
                "record target is not writable: {}: {e}",
                dir.display()
            ))
        })?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

/// The space available to this user on `dir`'s volume, in MiB: one
/// statvfs-style call (`fs4::available_space`: statvfs's `f_bavail x f_frsize`
/// on Unix, the `Available` column `df` printed; `GetDiskFreeSpaceExW` on
/// Windows). No process is spawned: forking `df` from inside the engine took
/// 1.9-3.1 s (R36's follow-up), and `df` does not exist on Windows.
fn query_available_mib(dir: &Path) -> Result<f64, RecordError> {
    let bytes = fs4::available_space(dir)
        .map_err(|e| RecordError::Disk(format!("free-space query failed: {e}")))?;
    Ok(bytes as f64 / (1024.0 * 1024.0))
}

/// Keep `[A-Za-z0-9._-]`; everything else becomes `_`, so a show title can
/// never escape the directory or break the extension.
pub fn sanitize_component(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        "unnamed".into()
    } else {
        out
    }
}

/// `{show}_{episode}_{start-timestamp}.mp4`, sanitized.
pub fn recording_filename(params: &RecordParams) -> String {
    format!(
        "{}_{}_{}.mp4",
        sanitize_component(&params.show),
        sanitize_component(&params.episode),
        sanitize_component(&params.start_timestamp)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // The record directory's rules (the user's ruling of 2026-12-01).

    #[test]
    fn record_dir_creates_the_final_directory_only() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("rec");
        let free = prepare_record_dir_in(&dir, Path::new("/Volumes"), 0.0)
            .expect("parent exists: the final directory is made");
        assert!(dir.is_dir(), "the final directory exists");
        assert!(free > 0.0);
        // Again, existing: fine.
        prepare_record_dir_in(&dir, Path::new("/Volumes"), 0.0).unwrap();
    }

    #[test]
    fn record_dir_refuses_a_missing_parent_and_builds_nothing() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("typo").join("rec");
        let err = prepare_record_dir_in(&dir, Path::new("/Volumes"), 0.0)
            .unwrap_err()
            .to_string();
        assert!(
            err.starts_with("E_DISK: record directory's parent "),
            "{err}"
        );
        assert!(
            err.contains("does not exist: create it, or mount its volume"),
            "{err}"
        );
        assert!(!t.path().join("typo").exists(), "no parent is ever created");
        // The session's own creation is final-only too.
        assert!(ensure_final_dir(&dir).is_err());
        assert!(!t.path().join("typo").exists());
    }

    #[test]
    fn record_dir_refuses_a_volume_that_is_a_plain_folder() {
        // A stale /Volumes/<name>: a folder on the same device as the volumes
        // root, which is what an unmounted disk leaves behind.
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("ShowDisk")).unwrap();
        let dir = root.path().join("ShowDisk").join("rec");
        let err = prepare_record_dir_in(&dir, root.path(), 0.0)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("ShowDisk is not mounted (it is a plain folder on the startup disk)"),
            "{err}"
        );
        assert!(!dir.exists(), "nothing written to the startup disk");
        // A volume entry that does not exist is the parent check's to report.
        let gone = root.path().join("Gone").join("rec");
        let err = prepare_record_dir_in(&gone, root.path(), 0.0)
            .unwrap_err()
            .to_string();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn record_dir_refuses_below_the_free_space_threshold() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("rec");
        let err = prepare_record_dir_in(&dir, Path::new("/Volumes"), f64::MAX)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("MiB free for the record directory")
                && err.contains("a take needs at least"),
            "{err}"
        );
        assert_eq!(MIN_RECORD_FREE_MIB, 2048.0, "the ruled threshold");
    }

    #[test]
    fn record_dir_refuses_a_file_where_the_directory_should_be() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("rec");
        std::fs::write(&dir, b"x").unwrap();
        let err = prepare_record_dir_in(&dir, Path::new("/Volumes"), 0.0)
            .unwrap_err()
            .to_string();
        assert!(err.contains("not a directory"), "{err}");
    }

    #[test]
    fn filename_sanitizes_path_escapes() {
        let p = RecordParams {
            directory: PathBuf::from("/tmp"),
            show: "../evil show!".into(),
            episode: "ep/01".into(),
            start_timestamp: "2026-09-14T12:00:00Z".into(),
            width: 640,
            height: 360,
            fps: 30,
            sps: vec![0x67],
            pps: vec![0x68],
        };
        let name = recording_filename(&p);
        assert!(!name.contains('/'));
        assert!(name.ends_with(".mp4"));
        assert_eq!(name, ".._evil_show__ep_01_2026-09-14T12_00_00Z.mp4");
    }

    #[test]
    fn error_tokens_are_stable() {
        assert_eq!(RecordError::Disk("x".into()).kind_token(), "E_DISK");
        assert_eq!(
            RecordError::Aac("x".into()).kind_token(),
            "E_AAC_UNAVAILABLE"
        );
        assert_eq!(
            RecordError::Input("x".into()).kind_token(),
            "E_RECORD_INPUT"
        );
    }

    #[test]
    fn space_caches_evict_oldest_past_the_bound() {
        // Direct cache-behavior pin: filling past the bound keeps the maps at
        // the bound and drops the oldest entry (no unbounded growth when the
        // control plane cycles directories).
        {
            let mut guard = space_cache().lock().unwrap_or_else(|e| e.into_inner());
            guard.clear();
            for n in 0..(SPACE_CACHE_MAX_ENTRIES + 10) {
                evict_oldest(&mut guard);
                guard.insert(
                    PathBuf::from(format!("/tmp/nbe-cache-{n}")),
                    (Instant::now(), 1.0),
                );
            }
            assert_eq!(guard.len(), SPACE_CACHE_MAX_ENTRIES);
            assert!(
                guard.get(&PathBuf::from("/tmp/nbe-cache-0")).is_none(),
                "oldest entry must evict first"
            );
            guard.clear();
        }
        {
            let mut guard = space_neg_cache().lock().unwrap_or_else(|e| e.into_inner());
            guard.clear();
            for n in 0..(SPACE_CACHE_MAX_ENTRIES + 10) {
                evict_oldest(&mut guard);
                guard.insert(
                    PathBuf::from(format!("/tmp/nbe-neg-{n}")),
                    (Instant::now(), "sick".into()),
                );
            }
            assert_eq!(guard.len(), SPACE_CACHE_MAX_ENTRIES);
            assert!(
                guard.get(&PathBuf::from("/tmp/nbe-neg-0")).is_none(),
                "oldest negative entry must evict first"
            );
            guard.clear();
        }
    }

    #[test]
    fn negative_cache_backs_off_within_ttl_and_expires_after() {
        // A cached df failure serves the refusal without a new fork while
        // fresh, and stops serving once stale (recovery is observable).
        let dir = PathBuf::from("/tmp/nbe-neg-backoff-probe");
        space_neg_cache_put(&dir, "sick disk".into());
        assert_eq!(
            space_neg_cache_get(&dir).as_deref(),
            Some("sick disk"),
            "fresh failure must back off"
        );
        {
            let mut guard = space_neg_cache().lock().unwrap_or_else(|e| e.into_inner());
            guard.insert(
                dir.clone(),
                (
                    Instant::now() - SPACE_CACHE_NEG_TTL - Duration::from_secs(1),
                    "sick disk".into(),
                ),
            );
        }
        assert!(
            space_neg_cache_get(&dir).is_none(),
            "stale failure must expire so a recovered disk is re-probed"
        );
        space_neg_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}
