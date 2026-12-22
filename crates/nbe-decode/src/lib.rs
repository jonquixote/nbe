//! nbe-decode: hardware video decode (Prompt 05 Step 2).
//!
//! Decode runs through AVFoundation's `AVAssetReader`, which is VideoToolbox
//! backed: H.264 and ProRes are decoded by the hardware decoder, not in
//! software. Frames arrive as `CVPixelBuffer`s carrying a presentation time,
//! which this module turns into a **presentation index** — the compositor
//! selects frames by index, never by wall time (SPEC §12.1).
//!
//! Where this runs matters more than how fast it is: every function here is
//! called at load, arm, or read-ahead time, on a decode thread. The render
//! loop never calls into this module (SPEC §7.13).

#![allow(unsafe_code)]
// The workspace denies `unsafe` (see the root Cargo.toml). This module is the
// single exception: every Objective-C message send into AVFoundation,
// CoreMedia, and CoreVideo is `unsafe` by construction, and hardware decode is
// not reachable from Rust without it. The unsafety is confined here — the
// types this module hands out (`DecodedFrame`, `AssetProbe`) are plain data.
// Hardware encode (`encode`) lives under the same exception: every
// VideoToolbox session call is `unsafe` by construction.

/// Hardware H.264 encode (Prompt 09 WU2, SPEC §9.2).
#[cfg(feature = "gpu-tap")]
pub mod zerocopy;

#[cfg(feature = "gpu-tap")]
pub mod surface;

pub mod encode;

#[cfg(feature = "capture")]
pub mod capture;
/// CoreAudio HAL property reads for the device sink (the device-audio design
/// record, D1): the nominal rate and the output stream's latency. The same
/// exception covers it: every HAL property call is `unsafe` by construction.
#[cfg(feature = "device-audio")]
pub mod hal;

/// AAC-LC audio encode for recording (Prompt 09 WU34, SPEC §9.3).
///
/// Same exception as `encode`: AudioToolbox is `unsafe` by construction, so
/// the converter lives here and hands out plain data (`AacFrame`) plus one
/// owned encoder handle. See the module docs for why this is not in
/// `nbe-engine` (that crate denies `unsafe_code`).
pub mod aac;

/// The calling thread's own CPU time (R21's diagnostic): `clock_gettime` is
/// FFI, so it sits under this crate's exception and hands out a `Duration`.
pub mod thread_time;

/// The host's offset from UTC (the wall clock on air, v0.4.45 row 2):
/// `localtime_r` is FFI, so it sits under this crate's exception.
pub mod local_time;

use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_av_foundation::{
    AVAsset, AVAssetReader, AVAssetReaderTrackOutput, AVAssetTrack, AVMediaTypeAudio,
    AVMediaTypeVideo, AVURLAsset,
};
use objc2_core_video::{
    kCVPixelBufferPixelFormatTypeKey, kCVReturnSuccess, CVPixelBufferGetBaseAddress,
    CVPixelBufferGetBytesPerRow, CVPixelBufferGetDataSize, CVPixelBufferGetHeight,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString, NSURL};
use std::path::Path;
use thiserror::Error;

/// An NSError as a reason that keeps its codes: the localized description,
/// then "(<domain> <code>)" and each underlying error's. AVFoundation's
/// "Cannot Decode" (-11821) covers both a corrupt file and a starved
/// decoder; only the underlying code tells them apart (determinism item 12).
pub fn describe_ns_error(e: &NSError) -> String {
    let mut out = format!("{} ({} {}", e.localizedDescription(), e.domain(), e.code());
    for u in e.underlyingErrors().iter() {
        out.push_str(&format!("; underlying {} {}", u.domain(), u.code()));
    }
    out.push(')');
    out
}

/// Determinism item 12, step 2: the underlying codes a platform decoder
/// returns when it was starved (memory, a reset, an interruption), not when
/// the file is bad. A decode that failed with one of these is worth one retry.
pub const TRANSIENT_DECODE_CODES: [i64; 6] = [
    -12904, // kVTAllocationFailedErr
    -12911, // kVTVideoDecoderMalfunctionErr
    -11819, // AVErrorMediaServicesWereReset
    -11847, // AVErrorOperationInterrupted
    -11839, // AVErrorDecoderTemporarilyUnavailable
    // Undocumented (no public definition found, 2026-11-24). It is the
    // black-clip class's cause on CI [CI-read, PR #225's run 45543686890]:
    // prompt04's fixture A1.mp4 failed its load decode with "Cannot Decode
    // (AVFoundationErrorDomain -11821; underlying NSOSStatusErrorDomain
    // -12137)", the clip left the video library, and the View drew black.
    // The same file decodes in nearly every run, and other clips decoded in
    // the same job, so the decoder failed, not the file: the class this list
    // is for. PR #223's a1 job saw it for a whole job (15 times, preflight's
    // separate process included), which one retry does not cover; that
    // failure stays loud.
    -12137,
];

impl DecodeError {
    /// The negative codes named in this error's reason, as
    /// [`describe_ns_error`] writes them ("(<domain> <code>" and each
    /// "underlying <domain> <code>").
    pub fn codes(&self) -> Vec<i64> {
        let reason = match self {
            DecodeError::Open { reason, .. } | DecodeError::Failed { reason, .. } => reason,
            DecodeError::NoVideoTrack(_) => return Vec::new(),
        };
        reason
            .split(|c: char| c.is_whitespace() || c == ';' || c == '(' || c == ')')
            .filter(|t| t.starts_with('-'))
            .filter_map(|t| t.parse::<i64>().ok())
            .collect()
    }

    /// The decoder was starved, not the file bad: one of its codes is in
    /// [`TRANSIENT_DECODE_CODES`].
    pub fn is_transient(&self) -> bool {
        self.codes()
            .iter()
            .any(|c| TRANSIENT_DECODE_CODES.contains(c))
    }
}

/// Run `attempt`; if it fails transiently ([`DecodeError::is_transient`]),
/// wait `delay` and run it once more. Any other failure, or a success,
/// returns at once: a corrupt file is never retried.
pub fn retry_transient<T>(
    mut attempt: impl FnMut() -> Result<T, DecodeError>,
    delay: std::time::Duration,
) -> Result<T, DecodeError> {
    match attempt() {
        Err(e) if e.is_transient() => {
            std::thread::sleep(delay);
            attempt()
        }
        other => other,
    }
}

/// `kCVPixelFormatType_32BGRA`, the format the reader is asked for.
const PIXEL_FORMAT_32BGRA: u32 = 0x42475241; // 'BGRA'

/// The largest frame this decoder will accept, per side.
///
/// Show media is attacker-influenced input (SPEC §10.7 assumes hostile
/// attention), and the pixel loop below reads through a raw pointer. A frame
/// larger than this is refused rather than trusted: it is far beyond any
/// house format, and the ceiling keeps the byte arithmetic provably in range.
const MAX_FRAME_DIMENSION: u32 = 16384;

/// Bytes one RGBA frame needs, or `None` if the dimensions are implausible or
/// the arithmetic would overflow.
///
/// Split out so the bound is testable without a decoder.
fn rgba_byte_len(width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 || width > MAX_FRAME_DIMENSION || height > MAX_FRAME_DIMENSION {
        return None;
    }
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

#[derive(Debug, Error)]
pub enum DecodeError {
    #[error("no video track in {0}")]
    NoVideoTrack(String),
    #[error("cannot open {path}: {reason}")]
    Open { path: String, reason: String },
    #[error("decode failed for {path}: {reason}")]
    Failed { path: String, reason: String },
}

impl DecodeError {
    /// A stable, path-free token for this failure.
    ///
    /// The full message names a filesystem path and a platform error, which
    /// belong in the engine's own log. What crosses the render channel and
    /// ends up in operator-facing state is this token: enough to tell the
    /// classes of failure apart, without leaking the render node's layout.
    pub fn kind_token(&self) -> &'static str {
        match self {
            DecodeError::NoVideoTrack(_) => "noVideoTrack",
            DecodeError::Open { .. } => "openFailed",
            DecodeError::Failed { .. } => "decodeFailed",
        }
    }
}

/// One decoded frame, addressed by its presentation index.
#[derive(Debug, Clone)]
pub struct DecodedFrame {
    /// Index in presentation order, from the source's own frame rate.
    pub index: u64,
    pub width: u32,
    pub height: u32,
    /// RGBA8, tightly packed.
    pub rgba: Vec<u8>,
    /// Presentation timestamp in seconds.
    pub pts_seconds: f64,
}

/// A decoded frame's metadata, without its pixels.
///
/// Returned by [`DecodeSession::next_frame_meta`] for callers that need timing
/// and geometry only. Carries no `rgba`, which is the point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameMeta {
    pub index: u64,
    pub width: u32,
    pub height: u32,
    pub pts_seconds: f64,
}

/// What a decode pass learned about an asset. Preflight consumes this
/// (SPEC §19.2); the engine uses the frame count and rate.
#[derive(Debug, Clone, PartialEq)]
pub struct AssetProbe {
    pub width: u32,
    pub height: u32,
    /// Nominal frame rate as declared by the track.
    pub nominal_frame_rate: f32,
    /// Frames actually decoded.
    pub frame_count: u64,
    /// True when every inter-frame delta matched within tolerance (AC-3).
    pub cfr: bool,
    /// The measured frame rate from the presentation timestamps.
    pub measured_frame_rate: f64,
    pub has_alpha: bool,
}

/// A decode session over one asset.
///
/// Sessions are a bounded resource: VideoToolbox limits how many can be
/// active at once, which SPEC §24 names as a high-severity risk. The pool in
/// `nbe-engine/src/video.rs` owns the cap; this type owns one session.
pub struct DecodeSession {
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
    path: String,
    nominal_frame_rate: f32,
    /// The track's length in frames from the container's metadata (SPEC
    /// §12.8.1 rule 5), or `None` when the container does not say.
    length_frames: Option<u64>,
    next_index: u64,
    started: bool,
}

impl DecodeSession {
    /// Open an asset and prepare to read its video track from the start.
    pub fn open(path: &Path) -> Result<Self, DecodeError> {
        let path_str = path.display().to_string();
        unsafe {
            let ns_path = NSString::from_str(&path_str);
            let url = NSURL::fileURLWithPath(&ns_path);
            let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
            let asset_ref: &AVAsset = &asset;

            // `loadTracksWithMediaType:completionHandler:` is the modern
            // form, but it is asynchronous and needs a run loop; preflight and
            // arm-time preload are synchronous by design. The deprecated
            // synchronous accessor is the right tool here.
            #[allow(deprecated)]
            let tracks = asset_ref.tracksWithMediaType(AVMediaTypeVideo.expect("AVMediaTypeVideo"));
            let track: Retained<AVAssetTrack> = tracks
                .firstObject()
                .ok_or_else(|| DecodeError::NoVideoTrack(path_str.clone()))?;
            let nominal_frame_rate = track.nominalFrameRate();
            // SPEC §12.8.1 rule 5: a clip's end is its track's duration times
            // its nominal rate, from the metadata, not the count of frames a
            // caller happened to decode.
            let range = track.timeRange();
            let length_frames =
                (range.duration.timescale > 0 && nominal_frame_rate > 0.0).then(|| {
                    let seconds = range.duration.value as f64 / range.duration.timescale as f64;
                    (seconds * nominal_frame_rate as f64).round().max(0.0) as u64
                });

            let reader = AVAssetReader::assetReaderWithAsset_error(asset_ref).map_err(|e| {
                DecodeError::Open {
                    path: path_str.clone(),
                    reason: describe_ns_error(&e),
                }
            })?;

            // Ask the reader for BGRA: the conversion happens in the decode
            // pipeline, not in our code.
            // CFString and NSString are toll-free bridged; the pixel-format
            // key is published as a CFString.
            let key: &NSString =
                &*(kCVPixelBufferPixelFormatTypeKey as *const _ as *const NSString);
            let value = NSNumber::new_u32(PIXEL_FORMAT_32BGRA);
            let settings = NSDictionary::from_slices::<NSString>(&[key], &[&*value as &_]);
            let output = AVAssetReaderTrackOutput::initWithTrack_outputSettings(
                AVAssetReaderTrackOutput::alloc(),
                &track,
                Some(&settings),
            );
            output.setAlwaysCopiesSampleData(false);

            if !reader.canAddOutput(&output) {
                return Err(DecodeError::Open {
                    path: path_str,
                    reason: "reader rejected the track output".into(),
                });
            }
            reader.addOutput(&output);

            Ok(Self {
                reader,
                output,
                path: path_str,
                nominal_frame_rate,
                length_frames,
                next_index: 0,
                started: false,
            })
        }
    }

    pub fn nominal_frame_rate(&self) -> f32 {
        self.nominal_frame_rate
    }

    /// The video track's length in frames, from the container's metadata
    /// (SPEC §12.8.1 rule 5). `None` when the container gives no duration.
    pub fn length_frames(&self) -> Option<u64> {
        self.length_frames
    }

    /// Decode the next frame in presentation order, or `None` at end of
    /// stream. The index is assigned in decode order, which for these assets
    /// is presentation order.
    pub fn next_frame(&mut self) -> Result<Option<DecodedFrame>, DecodeError> {
        self.next_inner(true)
    }

    /// Decode the next frame but return only its metadata, skipping the pixel
    /// copy.
    ///
    /// For a caller that needs timing and geometry but not colour — preflight's
    /// CFR test is the case this exists for — copying the pixels is the whole
    /// cost. A 1080p frame is a 8.29 MB allocation plus 2,073,600 iterations of
    /// the BGRA→RGBA swizzle; across a 900-frame asset that is 6.95 GiB retained
    /// and 1.87 billion iterations, to compute a timestamp series.
    ///
    /// **Every validation `next_frame` performs still runs here.** The format
    /// check, the dimension/overflow check, the lock, and the buffer-size check
    /// are refusal paths: an asset that changes pixel format mid-stream, or hands
    /// back a buffer too small for its own geometry, must fail identically
    /// whether or not this caller wanted the bytes. Only the copy is skipped.
    pub fn next_frame_meta(&mut self) -> Result<Option<FrameMeta>, DecodeError> {
        Ok(self.next_inner(false)?.map(|f| FrameMeta {
            index: f.index,
            width: f.width,
            height: f.height,
            pts_seconds: f.pts_seconds,
        }))
    }

    /// The one decode path. `want_pixels` decides only whether the final copy
    /// runs; every check before it is unconditional.
    fn next_inner(&mut self, want_pixels: bool) -> Result<Option<DecodedFrame>, DecodeError> {
        unsafe {
            if !self.started {
                if !self.reader.startReading() {
                    return Err(DecodeError::Failed {
                        path: self.path.clone(),
                        reason: self
                            .reader
                            .error()
                            .map(|e| describe_ns_error(&e))
                            .unwrap_or_else(|| "startReading refused".into()),
                    });
                }
                self.started = true;
            }

            let Some(sample) = self.output.copyNextSampleBuffer() else {
                // End of stream, or a failure the reader recorded.
                if let Some(err) = self.reader.error() {
                    return Err(DecodeError::Failed {
                        path: self.path.clone(),
                        reason: describe_ns_error(&err),
                    });
                }
                return Ok(None);
            };

            let pts = sample.presentation_time_stamp();
            let pts_seconds = if pts.timescale != 0 {
                pts.value as f64 / pts.timescale as f64
            } else {
                0.0
            };

            let Some(image) = sample.image_buffer() else {
                return Err(DecodeError::Failed {
                    path: self.path.clone(),
                    reason: "sample buffer carried no image".into(),
                });
            };

            let width = CVPixelBufferGetWidth(&image) as u32;
            let height = CVPixelBufferGetHeight(&image) as u32;

            // Everything below reads through a raw pointer, so every
            // assumption the loop depends on is checked first rather than
            // trusted from the media.

            // 1. The format must be what we asked for. A different layout
            //    (planar YUV, say) has a different meaning for "4 bytes per
            //    pixel", and reading it as BGRA would walk off the plane.
            let format = CVPixelBufferGetPixelFormatType(&image);
            if format != PIXEL_FORMAT_32BGRA {
                return Err(DecodeError::Failed {
                    path: self.path.clone(),
                    reason: format!("expected 32BGRA pixel buffers, got format {format:#010x}"),
                });
            }

            // 2. The dimensions must be plausible and the allocation must not
            //    overflow.
            let Some(len) = rgba_byte_len(width, height) else {
                return Err(DecodeError::Failed {
                    path: self.path.clone(),
                    reason: format!("implausible frame dimensions {width}x{height}"),
                });
            };

            // 3. The lock must succeed. Reading the base address of a buffer
            //    that failed to lock is undefined behaviour, not an empty
            //    frame.
            let lock = CVPixelBufferLockBaseAddress(&image, CVPixelBufferLockFlags::ReadOnly);
            if lock != kCVReturnSuccess {
                return Err(DecodeError::Failed {
                    path: self.path.clone(),
                    reason: format!("could not lock pixel buffer (CVReturn {lock})"),
                });
            }
            // From here to the unlock, every exit must unlock: the guard does
            // it on drop so an early return or a panic cannot leak the lock.
            let _unlock = PixelBufferLock { buffer: &image };

            let base = CVPixelBufferGetBaseAddress(&image);
            let stride = CVPixelBufferGetBytesPerRow(&image);
            let data_size = CVPixelBufferGetDataSize(&image);
            let row_bytes = width as usize * 4;

            // 4. The buffer must actually contain the bytes the loop will
            //    read: a full row per row, and the last row must fit.
            let last_byte = stride
                .checked_mul(height.saturating_sub(1) as usize)
                .and_then(|off| off.checked_add(row_bytes));
            let readable = !base.is_null()
                && stride >= row_bytes
                && matches!(last_byte, Some(needed) if needed <= data_size);
            if !readable {
                return Err(DecodeError::Failed {
                    path: self.path.clone(),
                    reason: format!(
                        "pixel buffer too small for {width}x{height}: stride {stride}, data size {data_size}"
                    ),
                });
            }

            // The checks above are what make this copy sound, and they have all
            // run by now regardless of `want_pixels`. Only the copy itself is
            // optional: a caller that never reads the bytes should not pay for
            // them, and an empty `rgba` is the honest representation of "not
            // requested" rather than a frame of black.
            let rgba = if want_pixels {
                let mut rgba = vec![0u8; len];
                let src = base as *const u8;
                for row in 0..height as usize {
                    for col in 0..width as usize {
                        // In range by the checks above: row < height, col < width,
                        // stride >= width*4, and stride*(height-1)+width*4 fits
                        // inside the buffer's data size.
                        let s = src.add(row * stride + col * 4);
                        let d = (row * width as usize + col) * 4;
                        // BGRA (what we asked the reader for) → RGBA.
                        rgba[d] = *s.add(2);
                        rgba[d + 1] = *s.add(1);
                        rgba[d + 2] = *s;
                        rgba[d + 3] = *s.add(3);
                    }
                }
                rgba
            } else {
                Vec::new()
            };
            drop(_unlock);

            let index = self.next_index;
            self.next_index += 1;
            Ok(Some(DecodedFrame {
                index,
                width,
                height,
                rgba,
                pts_seconds,
            }))
        }
    }

    /// Decode every frame, returning them in presentation order.
    ///
    /// **Nothing calls this today, and it is retained deliberately.** It is the
    /// full-decode API: every frame, pixels included. Preflight used to be its
    /// caller and no longer is — it retains one frame and takes the rest through
    /// [`Self::next_frame_meta`] — and the engine never was one, streaming via
    /// [`Self::next_frame`] against its own cache budget (`video.rs`). Long
    /// assets stream rather than decode whole (SPEC §12.8).
    ///
    /// Kept because the work order that removed its last caller said not to
    /// weaken its contract, and because "decode all of it" is the honest
    /// primitive for a caller that genuinely wants every frame's pixels. A
    /// future caller should reach for it knowingly, having read what it costs:
    /// `frames × width × height × 4` bytes resident, which for a 900-frame
    /// 1080p asset is 6.95 GiB. That arithmetic is why preflight stopped using
    /// it (`docs/preflight-bound-memo.md`).
    pub fn decode_all(&mut self, limit: usize) -> Result<Vec<DecodedFrame>, DecodeError> {
        let mut out = Vec::new();
        while out.len() < limit {
            match self.next_frame()? {
                Some(f) => out.push(f),
                None => break,
            }
        }
        Ok(out)
    }
}

/// Probe an asset: resolution, frame count, CFR, measured rate, alpha.
///
/// This is the decode-based half of preflight (SPEC §19, AC-3). It decodes
/// every frame — every frame is still *decoded*, because the CFR test needs the
/// whole timestamp series and a truncated series would let a VFR tail through —
/// but it **retains** only the frames whose pixels a check actually reads.
///
/// Exactly one check reads pixels: `has_alpha`, on the first frame. So one frame
/// is kept and the rest are decoded for their timestamps alone
/// (`next_frame_meta`). Retaining them was the dominant cost of preflight:
/// measured on the §0.3 reference target against `valid_show_v0.3` (1920x1080,
/// 900 frames, an 85 KiB file), the retaining path held 6.95 GiB of RGBA, peaked
/// at 3.5-4.7 GiB resident, and took 23-67 s of which roughly half was
/// memory-pressure stall rather than work. See `docs/preflight-bound-memo.md`.
pub fn probe_asset(path: &Path, limit: usize) -> Result<AssetProbe, DecodeError> {
    let mut session = DecodeSession::open(path)?;
    let nominal_frame_rate = session.nominal_frame_rate();

    // The first frame is the only one whose pixels any check reads, so it is the
    // only one kept.
    let Some(first) = session.next_frame()? else {
        return Err(DecodeError::Failed {
            path: path.display().to_string(),
            reason: "no frames decoded".into(),
        });
    };

    // The retention guard, in bytes rather than frames.
    //
    // `limit` bounds the frame *count* and says nothing about the resource that
    // actually runs out. At the caller's 100,000-frame cap the retaining path
    // attempted 100,000 x 1920 x 1080 x 4 = 829 GB; the cap engaged and changed
    // nothing that mattered. Streaming reduces retention to one frame, so the
    // guard sizes that one frame: a plausible ceiling is 8K RGBA
    // (7680 x 4320 x 4 = 132.7 MB), and anything past it is a geometry the
    // engine could not composite anyway. `rgba_byte_len` has already rejected
    // arithmetic overflow; this rejects the merely absurd, by name, before the
    // allocation rather than after it.
    const MAX_RETAINED_FRAME_BYTES: usize = 7680 * 4320 * 4;
    if first.rgba.len() > MAX_RETAINED_FRAME_BYTES {
        return Err(DecodeError::Failed {
            path: path.display().to_string(),
            reason: format!(
                "frame is {} bytes ({}x{} RGBA), past the {} byte probe ceiling",
                first.rgba.len(),
                first.width,
                first.height,
                MAX_RETAINED_FRAME_BYTES
            ),
        });
    }

    // Every remaining frame is decoded and validated, but not copied. The
    // timestamp series has to be complete for the CFR test to mean anything.
    let mut pts_series: Vec<f64> = vec![first.pts_seconds];
    let mut frame_count: u64 = 1;
    while (frame_count as usize) < limit {
        match session.next_frame_meta()? {
            Some(m) => {
                pts_series.push(m.pts_seconds);
                frame_count += 1;
            }
            None => break,
        }
    }

    let first = &first;
    let width = first.width;
    let height = first.height;

    // CFR: every inter-frame delta equal within a tolerance well under half a
    // frame. A VFR source fails this (AC-3).
    let mut deltas: Vec<f64> = pts_series
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| *d > 0.0)
        .collect();
    let (cfr, measured_frame_rate) = if deltas.is_empty() {
        (true, nominal_frame_rate as f64)
    } else {
        deltas.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let min = deltas[0];
        let max = deltas[deltas.len() - 1];
        let mean = deltas.iter().sum::<f64>() / deltas.len() as f64;
        // Tolerance: a twentieth of a frame interval. Encoder rounding passes;
        // a genuinely variable cadence does not.
        let cfr = (max - min) <= mean / 20.0;
        (cfr, if mean > 0.0 { 1.0 / mean } else { 0.0 })
    };

    // Alpha: any pixel not fully opaque in the first frame.
    let has_alpha = first.rgba.as_chunks::<4>().0.iter().any(|px| px[3] != 255);

    Ok(AssetProbe {
        width,
        height,
        nominal_frame_rate,
        frame_count,
        cfr,
        measured_frame_rate,
        has_alpha,
    })
}

/// Unlocks a pixel buffer when dropped, so no path between lock and unlock
/// can leak the lock — including an early return or a panic.
struct PixelBufferLock<'a> {
    buffer: &'a objc2_core_video::CVPixelBuffer,
}

impl Drop for PixelBufferLock<'_> {
    fn drop(&mut self) {
        unsafe {
            CVPixelBufferUnlockBaseAddress(self.buffer, CVPixelBufferLockFlags::ReadOnly);
        }
    }
}

/// Decoded audio: interleaved stereo float32 at the engine's rate.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioTrack {
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved samples, `channels` per frame.
    pub samples: Vec<f32>,
}

impl AudioTrack {
    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / self.channels as usize
        }
    }
}

/// The engine's internal audio format (SPEC §8.1).
pub const ENGINE_SAMPLE_RATE: u32 = 48_000;
pub const ENGINE_CHANNELS: u16 = 2;

/// Ceiling on decoded audio, so a malformed or hostile asset cannot exhaust
/// memory: 30 minutes of stereo float32 at 48 kHz is about 690 MiB, and no
/// show item is longer than that.
const MAX_AUDIO_SAMPLES: usize = ENGINE_SAMPLE_RATE as usize * 60 * 30 * 2;

/// Decode an asset's audio track to 48 kHz interleaved stereo float32.
///
/// Called at load/arm time, never at take time (SPEC §8.9). Returns `Ok(None)`
/// when the asset simply has no audio track — a silent clip is not a fault.
pub fn decode_audio(path: &Path) -> Result<Option<AudioTrack>, DecodeError> {
    let path_str = path.display().to_string();
    unsafe {
        let ns_path = NSString::from_str(&path_str);
        let url = NSURL::fileURLWithPath(&ns_path);
        let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
        let asset_ref: &AVAsset = &asset;

        #[allow(deprecated)]
        let tracks = asset_ref.tracksWithMediaType(AVMediaTypeAudio.expect("AVMediaTypeAudio"));
        let Some(track) = tracks.firstObject() else {
            return Ok(None);
        };

        let reader = AVAssetReader::assetReaderWithAsset_error(asset_ref).map_err(|e| {
            DecodeError::Open {
                path: path_str.clone(),
                reason: describe_ns_error(&e),
            }
        })?;

        // Ask for exactly the engine's format: the conversion runs in the
        // decode pipeline, not in our code, and not on the audio thread.
        let settings = audio_output_settings();
        let output = AVAssetReaderTrackOutput::initWithTrack_outputSettings(
            AVAssetReaderTrackOutput::alloc(),
            &track,
            Some(&settings),
        );
        if !reader.canAddOutput(&output) {
            return Err(DecodeError::Open {
                path: path_str,
                reason: "reader rejected the audio output".into(),
            });
        }
        reader.addOutput(&output);
        if !reader.startReading() {
            return Err(DecodeError::Failed {
                path: path_str.clone(),
                reason: reader
                    .error()
                    .map(|e| describe_ns_error(&e))
                    .unwrap_or_else(|| "startReading refused".into()),
            });
        }

        let mut samples: Vec<f32> = Vec::new();
        while let Some(sample) = output.copyNextSampleBuffer() {
            let Some(block) = sample.data_buffer() else {
                continue;
            };
            let len = block.data_length();
            if len == 0 {
                continue;
            }
            // Bound the total before reserving: an asset reporting an absurd
            // length must be refused, not allocated for.
            if samples.len() + len / 4 > MAX_AUDIO_SAMPLES {
                return Err(DecodeError::Failed {
                    path: path_str,
                    reason: format!("audio track exceeds the {MAX_AUDIO_SAMPLES}-sample ceiling"),
                });
            }
            let mut bytes = vec![0u8; len];
            let dst = std::ptr::NonNull::new(bytes.as_mut_ptr().cast::<std::ffi::c_void>())
                .expect("a freshly allocated buffer is non-null");
            let rc = block.copy_data_bytes(0, len, dst);
            if rc != 0 {
                return Err(DecodeError::Failed {
                    path: path_str,
                    reason: format!("could not copy audio block bytes (OSStatus {rc})"),
                });
            }
            // The reader was asked for float32; a partial trailing sample is
            // dropped rather than read past the buffer.
            for chunk in bytes.as_chunks::<4>().0 {
                samples.push(f32::from_le_bytes(*chunk));
            }
        }

        if let Some(err) = reader.error() {
            return Err(DecodeError::Failed {
                path: path_str,
                reason: describe_ns_error(&err),
            });
        }

        Ok(Some(AudioTrack {
            sample_rate: ENGINE_SAMPLE_RATE,
            channels: ENGINE_CHANNELS,
            samples,
        }))
    }
}

/// Output settings asking for 48 kHz stereo float32 linear PCM.
unsafe fn audio_output_settings() -> Retained<NSDictionary<NSString, objc2::runtime::AnyObject>> {
    {
        let key = |s: &str| NSString::from_str(s);
        let fmt_key = key("AVFormatIDKey");
        let rate_key = key("AVSampleRateKey");
        let chan_key = key("AVNumberOfChannelsKey");
        let float_key = key("AVLinearPCMIsFloatKey");
        let depth_key = key("AVLinearPCMBitDepthKey");
        let big_endian_key = key("AVLinearPCMIsBigEndianKey");
        let non_interleaved_key = key("AVLinearPCMIsNonInterleaved");

        // kAudioFormatLinearPCM
        let fmt = NSNumber::new_u32(0x6C70_636D); // 'lpcm'
        let rate = NSNumber::new_f64(ENGINE_SAMPLE_RATE as f64);
        let chans = NSNumber::new_u32(ENGINE_CHANNELS as u32);
        let yes = NSNumber::new_bool(true);
        let no = NSNumber::new_bool(false);
        let depth = NSNumber::new_u32(32);

        NSDictionary::from_slices::<NSString>(
            &[
                &fmt_key,
                &rate_key,
                &chan_key,
                &float_key,
                &depth_key,
                &big_endian_key,
                &non_interleaved_key,
            ],
            &[
                &*fmt as &_,
                &*rate as &_,
                &*chans as &_,
                &*yes as &_,
                &*depth as &_,
                &*no as &_,
                &*no as &_,
            ],
        )
    }
}

/// Master-clock frame selection (SPEC §12.1, Prompt 05 Step 3).
///
/// A clip does not run on its own clock: the frame shown at master frame `f`
/// is a pure function of the show clock, which is what makes the compositor's
/// determinism property hold with video in the picture.
/// Source index for a house-frame offset, honouring cadence (SPEC §18, AC-4).
///
/// This is THE mapping from show time to source time. A 12 fps source at a
/// 30 fps house rate advances two source frames every five house frames —
/// the 2,3,2,3 hold pattern, seen from the other side.
///
/// It used to be absent. `draw_for` mapped house frames onto source indices
/// 1:1 and never read `source_frame_rate`, so a 12 fps asset played at 2.5x
/// and exhausted in 12 house frames instead of 30. AC-4 was reported as
/// delivered on the strength of a test exercising `cadence_pattern`, which had
/// no production caller.
///
/// Signed, because a loop's pre-roll offset is legitimately negative.
pub fn source_index_at(elapsed_house: i128, source_rate: u32, house_rate: u32) -> i128 {
    if house_rate == 0 || source_rate == 0 || source_rate == house_rate {
        return elapsed_house;
    }
    // div_euclid, not `/`: truncation toward zero makes pre-roll asymmetric
    // around t0, and a loop's wrap point would land a frame off.
    (elapsed_house * source_rate as i128).div_euclid(house_rate as i128)
}

pub fn clip_source_index(
    master_frame: u64,
    item_start_frame: u64,
    frame_count: u64,
    source_rate: u32,
    house_rate: u32,
) -> Option<u64> {
    if frame_count == 0 || master_frame < item_start_frame {
        return None;
    }
    let elapsed = (master_frame - item_start_frame) as i128;
    let index = source_index_at(elapsed, source_rate, house_rate);
    (index >= 0 && (index as u64) < frame_count).then_some(index as u64)
}

/// Loop frame selection: `sourceIndex = (F - t0) mod P` (SPEC §12.1). A loop
/// boundary is computationally indistinguishable from any other frame — there
/// is no restart event, which is what AC-9 measures.
pub fn loop_source_index(
    master_frame: u64,
    t0: u64,
    period_frames: u64,
    source_rate: u32,
    house_rate: u32,
) -> Option<u64> {
    if period_frames == 0 {
        return None;
    }
    // Mathematical modulo, not a saturating subtraction: SPEC §12.1 defines
    // `frame(t) = (F - t0) mod P` over the whole timeline, so a loop armed at
    // a future t0 pre-rolls into its own cycle rather than pinning to frame 0.
    // Saturating here would silently freeze every pre-roll frame on frame 0.
    let elapsed = (master_frame as i128) - (t0 as i128);
    let elapsed = source_index_at(elapsed, source_rate, house_rate);
    Some(elapsed.rem_euclid(period_frames as i128) as u64)
}

/// Cadence hold pattern for a source slower than the house rate (SPEC §18,
/// AC-4). A 12 fps source at 30 fps house rate holds 2,3,2,3…
///
/// Returns the source index for each house frame across one full source
/// cycle, so a caller can assert the hold pattern exactly.
pub fn cadence_pattern(source_rate: u32, house_rate: u32, house_frames: u64) -> Vec<u64> {
    if source_rate == 0 || house_rate == 0 {
        return Vec::new();
    }
    // Derived from the production mapping rather than duplicating its
    // arithmetic, so this helper cannot drift from what the renderer does.
    (0..house_frames)
        .map(|f| source_index_at(f as i128, source_rate, house_rate).max(0) as u64)
        .collect()
}

/// The run lengths of a cadence pattern: `[2, 3, 2, 3]` for 12→30.
pub fn cadence_holds(pattern: &[u64]) -> Vec<u64> {
    let mut holds = Vec::new();
    let mut current = None;
    let mut run = 0u64;
    for idx in pattern {
        match current {
            Some(c) if c == *idx => run += 1,
            Some(_) => {
                holds.push(run);
                run = 1;
                current = Some(*idx);
            }
            None => {
                run = 1;
                current = Some(*idx);
            }
        }
    }
    if run > 0 {
        holds.push(run);
    }
    holds
}

#[cfg(test)]
mod tests {

    /// Determinism item 12: an NSError's reason keeps its domain and code.
    fn failed(reason: &str) -> DecodeError {
        DecodeError::Failed {
            path: "/p".into(),
            reason: reason.into(),
        }
    }

    /// Item 12 step 2, R1: a starved decoder's code is transient; bad data
    /// and a bare "Cannot Decode" are not.
    #[test]
    fn a_starved_decoder_is_transient_and_bad_data_is_not() {
        let starved = failed("Cannot Decode (AVFoundationErrorDomain -11821; underlying NSOSStatusErrorDomain -12904)");
        assert_eq!(starved.codes(), vec![-11821, -12904]);
        assert!(starved.is_transient());
        assert!(!failed("Cannot Decode (AVFoundationErrorDomain -11821; underlying NSOSStatusErrorDomain -12909)").is_transient());
        assert!(!failed("Cannot Decode (AVFoundationErrorDomain -11821)").is_transient());
    }

    /// The black-clip class (2026-11-24): CI's VideoToolbox failed a valid
    /// fixture's load decode with this reason, verbatim, and the clip was
    /// dropped without a retry. It is the decoder's failure, so it is retried.
    #[test]
    fn the_ci_black_clip_decode_failure_is_transient_and_retried() {
        let ci = || {
            failed(
                "decode failed for ../../tests/fixtures/valid_show_v0.3/media/A1.mp4: Cannot Decode \
                 (AVFoundationErrorDomain -11821; underlying NSOSStatusErrorDomain -12137)",
            )
        };
        assert_eq!(ci().codes(), vec![-11821, -12137]);
        assert!(ci().is_transient());
        let mut n = 0;
        let r = retry_transient(
            || {
                n += 1;
                if n == 1 {
                    Err(ci())
                } else {
                    Ok(())
                }
            },
            std::time::Duration::from_millis(1),
        );
        assert_eq!(
            (r.is_ok(), n),
            (true, 2),
            "retried once, and the second decode loads"
        );
    }

    /// R2-R4: one retry for a transient failure, none for any other.
    #[test]
    fn a_transient_failure_is_retried_once_and_a_corrupt_file_never() {
        let delay = std::time::Duration::from_millis(1);
        let transient = || {
            failed("x (AVFoundationErrorDomain -11821; underlying NSOSStatusErrorDomain -12904)")
        };
        let mut n = 0;
        let r = retry_transient(
            || {
                n += 1;
                if n == 1 {
                    Err(transient())
                } else {
                    Ok(7)
                }
            },
            delay,
        );
        assert_eq!((r.ok(), n), (Some(7), 2), "R2: transient, then ok");
        let mut n = 0;
        let r: Result<u8, _> = retry_transient(
            || {
                n += 1;
                Err(failed(
                    "x (AVFoundationErrorDomain -11821; underlying NSOSStatusErrorDomain -12909)",
                ))
            },
            delay,
        );
        assert!(r.is_err());
        assert_eq!(n, 1, "R3: a corrupt file is tried once");
        let mut n = 0;
        let r: Result<u8, _> = retry_transient(
            || {
                n += 1;
                Err(transient())
            },
            delay,
        );
        assert!(r.is_err());
        assert_eq!(n, 2, "R4: transient twice is two attempts, then the error");
    }

    #[test]
    fn an_ns_error_reason_keeps_its_domain_and_code() {
        let e = unsafe {
            NSError::errorWithDomain_code_userInfo(
                &NSString::from_str("AVFoundationErrorDomain"),
                -11821,
                None,
            )
        };
        let reason = describe_ns_error(&e);
        assert!(
            reason.ends_with("(AVFoundationErrorDomain -11821)"),
            "the reason names the domain and the code: {reason}"
        );
    }

    use super::*;

    #[test]
    fn a_12_fps_source_spans_30_house_frames() {
        // AC-4, measured through the function the RENDERER calls. The old
        // AC-4 test asserted a hold pattern against `cadence_pattern`, which
        // nothing called.
        let count = 12; // one second of a 12 fps source
        let spanned = (0..60)
            .filter(|f| clip_source_index(*f, 0, count, 12, 30).is_some())
            .count();
        assert_eq!(
            spanned, 30,
            "a 12 fps source of {count} frames must span 30 house frames at 30 fps"
        );
        assert_eq!(clip_source_index(0, 0, count, 12, 30), Some(0));
        assert_eq!(clip_source_index(2, 0, count, 12, 30), Some(0));
        assert_eq!(clip_source_index(3, 0, count, 12, 30), Some(1));
        assert_eq!(clip_source_index(29, 0, count, 12, 30), Some(11));
        assert_eq!(clip_source_index(30, 0, count, 12, 30), None);
    }

    #[test]
    fn a_loop_at_a_slower_source_rate_wraps_on_source_time() {
        // A 10-frame 12 fps loop is 0.833 s: 25 house frames at 30 fps.
        assert_eq!(loop_source_index(0, 0, 10, 12, 30), Some(0));
        assert_eq!(loop_source_index(24, 0, 10, 12, 30), Some(9));
        assert_eq!(loop_source_index(25, 0, 10, 12, 30), Some(0));
        assert_eq!(loop_source_index(0, 25, 10, 12, 30), Some(0));
    }

    #[test]
    fn rgba_byte_len_refuses_overflow_and_absurd_dimensions() {
        assert_eq!(rgba_byte_len(1920, 1080), Some(1920 * 1080 * 4));
        assert_eq!(rgba_byte_len(0, 1080), None, "zero width");
        assert_eq!(rgba_byte_len(1920, 0), None, "zero height");
        assert_eq!(
            rgba_byte_len(u32::MAX, u32::MAX),
            None,
            "an overflowing product must not become a small allocation"
        );
        assert_eq!(
            rgba_byte_len(MAX_FRAME_DIMENSION + 1, 8),
            None,
            "beyond the accepted ceiling"
        );
        assert!(rgba_byte_len(MAX_FRAME_DIMENSION, MAX_FRAME_DIMENSION).is_some());
    }

    #[test]
    fn clip_and_loop_selection_are_pure() {
        assert_eq!(clip_source_index(10, 10, 5, 30, 30), Some(0));
        assert_eq!(clip_source_index(14, 10, 5, 30, 30), Some(4));
        assert_eq!(clip_source_index(15, 10, 5, 30, 30), None);
        assert_eq!(loop_source_index(15, 10, 5, 30, 30), Some(0));
        assert_eq!(loop_source_index(15, 10, 0, 30, 30), None);
    }

    #[test]
    fn a_loop_pre_rolls_by_mathematical_modulo() {
        // SPEC §12.1 is defined over the whole timeline. Before t0 the loop is
        // mid-cycle, not frozen on frame 0 — which is what a saturating
        // subtraction would produce.
        assert_eq!(
            loop_source_index(8, 10, 5, 30, 30),
            Some(3),
            "2 frames before t0"
        );
        assert_eq!(
            loop_source_index(9, 10, 5, 30, 30),
            Some(4),
            "1 frame before t0"
        );
        assert_eq!(loop_source_index(10, 10, 5, 30, 30), Some(0), "at t0");
        assert_eq!(
            loop_source_index(5, 10, 5, 30, 30),
            Some(0),
            "one full cycle early"
        );
    }
}
