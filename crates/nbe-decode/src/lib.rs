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
pub mod handover;
#[cfg(feature = "gpu-tap")]
pub mod surface;

/// The show as a camera of this Mac (v0.4.46 row 51): CoreMediaIO is a C API,
/// so it sits under this crate's exception.
#[cfg(feature = "webcam")]
pub mod webcam;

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

/// The power assertion that keeps the Mac awake while a show runs (v0.4.46
/// row 47): IOKit is FFI, so it sits under this crate's exception.
pub mod awake;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::AnyThread;
use objc2_av_foundation::{
    AVAsset, AVAssetReader, AVAssetReaderOutput, AVAssetReaderTrackOutput,
    AVAssetReaderVideoCompositionOutput, AVAssetTrack, AVMediaTypeAudio, AVMediaTypeVideo,
    AVMutableVideoComposition, AVMutableVideoCompositionInstruction,
    AVMutableVideoCompositionLayerInstruction, AVURLAsset, AVVideoColorPrimaries_ITU_R_709_2,
    AVVideoTransferFunction_ITU_R_709_2, AVVideoYCbCrMatrix_ITU_R_709_2,
};
use objc2_core_foundation::{CFBoolean, CFString, CGAffineTransform, CGSize};
use objc2_core_graphics::CGColor;
use objc2_core_media::{
    kCMFormatDescriptionAlphaChannelMode_PremultipliedAlpha,
    kCMFormatDescriptionExtension_AlphaChannelMode,
    kCMFormatDescriptionExtension_ContainsAlphaChannel, kCMTimePositiveInfinity, kCMTimeZero,
    CMFormatDescription, CMTime, CMTimeRange,
};
use objc2_core_video::{
    kCVPixelBufferPixelFormatTypeKey, kCVReturnSuccess, CVPixelBufferGetBaseAddress,
    CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetDataSize, CVPixelBufferGetHeight,
    CVPixelBufferGetHeightOfPlane, CVPixelBufferGetPixelFormatType, CVPixelBufferGetPlaneCount,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL};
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
const PIXEL_FORMAT_420V: u32 = 0x34323076; // '420v': two planes, video range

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

/// [`rgba_byte_len`] for a 4:2:0 frame, whose chroma has no half pixels.
fn nv12_byte_len(width: u32, height: u32) -> Option<usize> {
    if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return None;
    }
    Some(rgba_byte_len(width, height)? / 8 * 3)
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

/// How a frame's bytes lie in [`DecodedFrame::pixels`], always tightly packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Four bytes a pixel. A pixel's colour has its transparency in it
    /// already (it is premultiplied): of half a yellow, half the light.
    Rgba8,
    /// 4:2:0 in BT.709, video range: a byte of luma a pixel, then the chroma
    /// of each two by two of them, `Cb` and `Cr` side by side. One and a half
    /// bytes a pixel, both sides even. As one single-byte image it is `width`
    /// across and `height * 3 / 2` down.
    Nv12,
}

impl Layout {
    /// The bytes one row of [`Self::rows`] takes.
    pub fn row_bytes(self, width: u32) -> u32 {
        match self {
            Layout::Rgba8 => width * 4,
            Layout::Nv12 => width,
        }
    }

    /// The rows of bytes a picture `height` tall takes.
    pub fn rows(self, height: u32) -> u32 {
        match self {
            Layout::Rgba8 => height,
            Layout::Nv12 => height + height / 2,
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
    pub layout: Layout,
    /// The picture, as [`Self::layout`] says.
    pub pixels: Vec<u8>,
    /// Presentation timestamp in seconds.
    pub pts_seconds: f64,
}

/// A decoded frame's metadata, without its pixels.
///
/// Returned by [`DecodeSession::next_frame_meta`] for callers that need timing
/// and geometry only. Carries no pixels, which is the point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameMeta {
    pub index: u64,
    pub width: u32,
    pub height: u32,
    pub pts_seconds: f64,
}

/// How the pictures of a track are see-through, as its file says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeeThrough {
    /// Nothing is seen through them.
    No,
    /// Their colours are as if there were no transparency (ProRes 4444).
    Straight,
    /// Their colours have it in them (HEVC as Apple's tools write it).
    Premultiplied,
}

impl SeeThrough {
    /// What a file that says it is see-through, and not how, is: straight, as
    /// ProRes 4444 is by its own definition.
    fn of(track: &AVAssetTrack) -> Self {
        // SAFETY: the format descriptions of a video track are
        // CMFormatDescriptions (AVAssetTrack.h), `first` outlives `format`,
        // and what an extension holds is asked before it is read.
        unsafe {
            let Some(first) = track.formatDescriptions().firstObject() else {
                return Self::No;
            };
            let format = &*Retained::as_ptr(&first).cast::<CMFormatDescription>();
            let says = |key: &CFString| format.extension(key);
            let clear = says(kCMFormatDescriptionExtension_ContainsAlphaChannel)
                .is_some_and(|v| v.downcast_ref::<CFBoolean>().is_some_and(|b| b.as_bool()));
            let how = says(kCMFormatDescriptionExtension_AlphaChannelMode);
            let within = how.is_some_and(|v| {
                v.downcast_ref::<CFString>()
                    .is_some_and(|s| s == kCMFormatDescriptionAlphaChannelMode_PremultipliedAlpha)
            });
            match (clear, within) {
                (false, _) => Self::No,
                (true, false) => Self::Straight,
                (true, true) => Self::Premultiplied,
            }
        }
    }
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

/// What [`DecodeSession::open_normalized`] turns a file into: the house rate,
/// and the View's size, which its pictures are never larger than.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Normalized {
    pub rate: u32,
    pub width: u32,
    pub height: u32,
}

fn seconds(t: CMTime) -> f64 {
    if t.timescale > 0 {
        t.value as f64 / f64::from(t.timescale)
    } else {
        0.0
    }
}

/// The size a picture of `natural` size is shown at, once turned the way its
/// file says, and the transform that takes it there: never larger than `most`,
/// its shape kept, both sides even. `None` for a picture with no area.
fn upright(
    natural: (f64, f64),
    turn: CGAffineTransform,
    most: (u32, u32),
) -> Option<((u32, u32), CGAffineTransform)> {
    let (w, h) = natural;
    let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|(x, y)| {
        (
            turn.a * x + turn.c * y + turn.tx,
            turn.b * x + turn.d * y + turn.ty,
        )
    });
    let least = |of: fn(&(f64, f64)) -> f64| corners.iter().map(of).fold(f64::INFINITY, f64::min);
    let greatest =
        |of: fn(&(f64, f64)) -> f64| corners.iter().map(of).fold(f64::NEG_INFINITY, f64::max);
    let (left, top) = (least(|c| c.0), least(|c| c.1));
    let (across, down) = (greatest(|c| c.0) - left, greatest(|c| c.1) - top);
    if !(across.is_finite() && down.is_finite() && across >= 1.0 && down >= 1.0) {
        return None;
    }
    let fit = (f64::from(most.0) / across)
        .min(f64::from(most.1) / down)
        .min(1.0);
    let even = |side: f64| ((side * fit / 2.0).round().max(1.0) as u32) * 2;
    let size = (even(across), even(down));
    let (sx, sy) = (f64::from(size.0) / across, f64::from(size.1) / down);
    Some((
        size,
        CGAffineTransform {
            a: turn.a * sx,
            b: turn.b * sy,
            c: turn.c * sx,
            d: turn.d * sy,
            tx: (turn.tx - left) * sx,
            ty: (turn.ty - top) * sy,
        },
    ))
}

/// A decode session over one asset.
///
/// Sessions are a bounded resource: VideoToolbox limits how many can be
/// active at once, which SPEC §24 names as a high-severity risk. The pool in
/// `nbe-engine/src/video.rs` owns the cap; this type owns one session.
pub struct DecodeSession {
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderOutput>,
    path: String,
    nominal_frame_rate: f32,
    /// The track's length in frames from the container's metadata (SPEC
    /// §12.8.1 rule 5), or `None` when the container does not say.
    length_frames: Option<u64>,
    next_index: u64,
    started: bool,
    /// What the reader was asked for, and the only thing it may hand back.
    layout: Layout,
    /// Whether the colours it hands back have yet to be given their
    /// transparency ([`premultiply`]).
    straight: bool,
    /// Set by [`Self::open_normalized`]: the clip on the house's grid.
    grid: Option<Grid>,
}

/// A clip on the house's grid. The composer gives a frame only where the file
/// has a new picture by then, so between two of them the first one stands.
struct Grid {
    rate: u32,
    length: u64,
    /// The picture standing at the next frame.
    standing: Option<DecodedFrame>,
    /// The one after it, numbered by its time.
    coming: Option<DecodedFrame>,
    ended: bool,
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
                output: output.into_super(),
                path: path_str,
                nominal_frame_rate,
                length_frames,
                next_index: 0,
                started: false,
                layout: Layout::Rgba8,
                straight: SeeThrough::of(&track) == SeeThrough::Straight,
                grid: None,
            })
        }
    }

    /// Open any file as the show would have it (SPEC §18's rule that show
    /// media is normalized to the house rate before it airs, met at decode for
    /// a file that was not): frame `n` is the picture at `n / rate` seconds,
    /// whatever cadence it was shot at, upright, no larger than the View, in
    /// BT.709 4:2:0 ([`Layout::Nv12`]: a clip dropped into a running show
    /// shares the graphics card with the show's own, and RGBA is 2.7 times
    /// the memory and the upload). One that is see-through has to be RGBA to
    /// stay so (v0.4.46 row 87). `from` is the first frame that will be
    /// read, found by time, so starting far into a clip does not decode what
    /// comes before.
    ///
    /// A phone's video is a sensor's frame with a rotation beside it, at a
    /// rate that wanders, often 4K and often HDR. [`Self::open`] reads the
    /// frames as stored, which is right for a package's normalized media and
    /// is a picture on its side, out of step with its sound, for this.
    pub fn open_normalized(path: &Path, to: Normalized, from: u64) -> Result<Self, DecodeError> {
        let path_str = path.display().to_string();
        let refused = |reason: String| DecodeError::Open {
            path: path_str.clone(),
            reason,
        };
        let rate = to.rate.max(1);
        // SAFETY: AVFoundation's documented calls on objects made here and
        // used on this thread only; every time given is numeric.
        unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path_str));
            let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
            let asset_ref: &AVAsset = &asset;
            #[allow(deprecated)]
            let tracks = asset_ref.tracksWithMediaType(AVMediaTypeVideo.expect("AVMediaTypeVideo"));
            let track: Retained<AVAssetTrack> = tracks
                .firstObject()
                .ok_or_else(|| DecodeError::NoVideoTrack(path_str.clone()))?;

            let range = track.timeRange();
            let end = seconds(range.start) + seconds(range.duration);
            // Never more than there is: the last frame wholly inside the clip.
            // A frame promised and not delivered reads as a broken decoder.
            let length = (end * f64::from(rate) + 1e-3).floor();
            if !length.is_finite() || length < 1.0 {
                return Err(refused(format!("it is {end:.3} s long: nothing to show")));
            }

            let natural = track.naturalSize();
            let (size, transform) = upright(
                (natural.width, natural.height),
                track.preferredTransform(),
                (to.width, to.height),
            )
            .ok_or_else(|| refused(format!("a picture of {natural:?} cannot be shown")))?;

            let through = SeeThrough::of(&track);
            let (layout, format) = match through {
                SeeThrough::No => (Layout::Nv12, PIXEL_FORMAT_420V),
                _ => (Layout::Rgba8, PIXEL_FORMAT_32BGRA),
            };

            let layer = AVMutableVideoCompositionLayerInstruction::videoCompositionLayerInstructionWithAssetTrack(&track);
            layer.setTransform_atTime(transform, kCMTimeZero);
            let instruction = AVMutableVideoCompositionInstruction::videoCompositionInstruction();
            instruction.setTimeRange(CMTimeRange {
                start: kCMTimeZero,
                duration: CMTime::with_seconds(end + 1.0, 600),
            });
            instruction.setLayerInstructions(&NSArray::from_retained_slice(&[layer.into_super()]));
            if through != SeeThrough::No {
                // Black, unless it is told otherwise. On nothing at all the
                // colours come out as the file has them, of either kind. A
                // colour that is not red, green and blue is passed over.
                instruction.setBackgroundColor(Some(&CGColor::new_srgb(0.0, 0.0, 0.0, 0.0)));
            }

            let composition = AVMutableVideoComposition::videoComposition();
            composition.setFrameDuration(CMTime::new(1, rate as i32));
            composition.setRenderSize(CGSize {
                width: f64::from(size.0),
                height: f64::from(size.1),
            });
            composition.setColorPrimaries(AVVideoColorPrimaries_ITU_R_709_2);
            composition.setColorTransferFunction(AVVideoTransferFunction_ITU_R_709_2);
            composition.setColorYCbCrMatrix(AVVideoYCbCrMatrix_ITU_R_709_2);
            composition.setInstructions(&NSArray::from_retained_slice(&[
                ProtocolObject::from_retained(instruction.into_super()),
            ]));

            let reader = AVAssetReader::assetReaderWithAsset_error(asset_ref)
                .map_err(|e| refused(describe_ns_error(&e)))?;
            let key: &NSString =
                &*(kCVPixelBufferPixelFormatTypeKey as *const _ as *const NSString);
            let value = NSNumber::new_u32(format);
            let settings = NSDictionary::from_slices::<NSString>(&[key], &[&*value as &_]);
            let output = AVAssetReaderVideoCompositionOutput::initWithVideoTracks_videoSettings(
                AVAssetReaderVideoCompositionOutput::alloc(),
                &NSArray::from_retained_slice(&[track]),
                Some(&settings),
            );
            output.setAlwaysCopiesSampleData(false);
            output.setVideoComposition(Some(&composition));
            if !reader.canAddOutput(&output) {
                return Err(refused("reader rejected the composed output".into()));
            }
            reader.addOutput(&output);
            if from > 0 {
                reader.setTimeRange(CMTimeRange {
                    start: CMTime::new(from as i64, rate as i32),
                    duration: kCMTimePositiveInfinity,
                });
            }

            Ok(Self {
                reader,
                output: output.into_super(),
                path: path_str,
                nominal_frame_rate: rate as f32,
                length_frames: Some(length as u64),
                next_index: from,
                started: false,
                layout,
                straight: through == SeeThrough::Straight,
                grid: Some(Grid {
                    rate,
                    length: length as u64,
                    standing: None,
                    coming: None,
                    ended: false,
                }),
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

    fn next_inner(&mut self, want_pixels: bool) -> Result<Option<DecodedFrame>, DecodeError> {
        let Some(mut grid) = self.grid.take() else {
            let frame = self.read(want_pixels)?;
            self.next_index += u64::from(frame.is_some());
            return Ok(frame);
        };
        let frame = self.next_on(&mut grid);
        self.grid = Some(grid);
        frame
    }

    /// The picture standing at the next frame of the house's grid, `None` past
    /// the clip's length. A picture may be asked for again after the file has
    /// moved on, so its pixels are always read.
    fn next_on(&mut self, grid: &mut Grid) -> Result<Option<DecodedFrame>, DecodeError> {
        let n = self.next_index;
        if n >= grid.length {
            return Ok(None);
        }
        loop {
            if grid.coming.is_none() && !grid.ended {
                grid.coming = self.read(true)?.map(|mut f| {
                    f.index = (f.pts_seconds * f64::from(grid.rate)).round().max(0.0) as u64;
                    f
                });
                grid.ended = grid.coming.is_none();
            }
            match &grid.coming {
                Some(f) if f.index <= n => grid.standing = grid.coming.take(),
                _ => break,
            }
        }
        // Moved out, not copied, when the next frame has a picture of its own.
        let last_of_it = grid.coming.as_ref().is_some_and(|f| f.index == n + 1);
        let standing = if last_of_it && grid.standing.is_some() {
            grid.standing.take()
        } else {
            grid.standing.clone().or_else(|| grid.coming.clone())
        };
        let Some(mut frame) = standing else {
            return Ok(None);
        };
        frame.index = n;
        frame.pts_seconds = n as f64 / f64::from(grid.rate);
        self.next_index += 1;
        Ok(Some(frame))
    }

    /// The reader's next picture, numbered as the next frame. `want_pixels`
    /// decides only whether the final copy runs; every check before it is
    /// unconditional.
    fn read(&mut self, want_pixels: bool) -> Result<Option<DecodedFrame>, DecodeError> {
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

            // 1. The format must be what we asked for. A different layout has
            //    a different meaning for "bytes per pixel", and reading planar
            //    YUV as BGRA would walk off the plane.
            let wanted = match self.layout {
                Layout::Rgba8 => PIXEL_FORMAT_32BGRA,
                Layout::Nv12 => PIXEL_FORMAT_420V,
            };
            let format = CVPixelBufferGetPixelFormatType(&image);
            if format != wanted {
                return Err(DecodeError::Failed {
                    path: self.path.clone(),
                    reason: format!(
                        "expected {wanted:#010x} pixel buffers, got format {format:#010x}"
                    ),
                });
            }

            // 2. The dimensions must be plausible and the allocation must not
            //    overflow.
            let len = match self.layout {
                Layout::Rgba8 => rgba_byte_len(width, height),
                Layout::Nv12 => nv12_byte_len(width, height),
            };
            let Some(len) = len else {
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

            // 4. The buffer must actually contain the bytes the copy will
            //    read: a full row per row, and the last row must fit. A plane
            //    says its own stride and rows, and not its own size, so its
            //    rows are checked against what it says it has.
            let short = |what: &str| DecodeError::Failed {
                path: self.path.clone(),
                reason: format!("pixel buffer too small for {width}x{height}: {what}"),
            };
            // Each part of the picture: where it starts, its stride, the bytes
            // of it in a row, and its rows.
            let mut parts: [(*const u8, usize, usize, usize); 2] = [(std::ptr::null(), 0, 0, 0); 2];
            match self.layout {
                Layout::Rgba8 => {
                    let base = CVPixelBufferGetBaseAddress(&image);
                    let stride = CVPixelBufferGetBytesPerRow(&image);
                    let data_size = CVPixelBufferGetDataSize(&image);
                    let row_bytes = width as usize * 4;
                    let last_byte = stride
                        .checked_mul(height.saturating_sub(1) as usize)
                        .and_then(|off| off.checked_add(row_bytes));
                    let readable = !base.is_null()
                        && stride >= row_bytes
                        && matches!(last_byte, Some(needed) if needed <= data_size);
                    if !readable {
                        return Err(short(&format!("stride {stride}, data size {data_size}")));
                    }
                    parts[0] = (base as *const u8, stride, row_bytes, height as usize);
                }
                Layout::Nv12 => {
                    if CVPixelBufferGetPlaneCount(&image) != 2 {
                        return Err(short("it has not two planes"));
                    }
                    let rows = [height as usize, height as usize / 2];
                    for (plane, part) in parts.iter_mut().enumerate() {
                        let base = CVPixelBufferGetBaseAddressOfPlane(&image, plane);
                        let stride = CVPixelBufferGetBytesPerRowOfPlane(&image, plane);
                        let has = CVPixelBufferGetHeightOfPlane(&image, plane);
                        if base.is_null() || stride < width as usize || has < rows[plane] {
                            return Err(short(&format!(
                                "plane {plane}: stride {stride}, {has} rows"
                            )));
                        }
                        *part = (base as *const u8, stride, width as usize, rows[plane]);
                    }
                }
            }

            // The checks above are what make this copy sound, and they have all
            // run by now regardless of `want_pixels`. Only the copy itself is
            // optional: a caller that never reads the bytes should not pay for
            // them, and empty `pixels` is the honest representation of "not
            // requested" rather than a frame of black.
            let mut pixels = Vec::new();
            if want_pixels {
                pixels = vec![0u8; len];
                let mut rest = pixels.as_mut_slice();
                for (base, stride, row_bytes, rows) in parts {
                    for row in 0..rows {
                        // In range by the checks above: row < rows, and
                        // stride * (rows - 1) + row_bytes is in the buffer.
                        let line = std::slice::from_raw_parts(base.add(row * stride), row_bytes);
                        let (into, after) = rest.split_at_mut(row_bytes);
                        rest = after;
                        match self.layout {
                            Layout::Nv12 => into.copy_from_slice(line),
                            // BGRA (what we asked the reader for) → RGBA.
                            Layout::Rgba8 => {
                                let line = line.as_chunks::<4>().0;
                                let into = into.as_chunks_mut::<4>().0;
                                for (to, &[b, g, r, a]) in into.iter_mut().zip(line) {
                                    *to = [r, g, b, a];
                                }
                                if self.straight {
                                    premultiply(into);
                                }
                            }
                        }
                    }
                }
            }
            drop(_unlock);

            Ok(Some(DecodedFrame {
                index: self.next_index,
                width,
                height,
                layout: self.layout,
                pixels,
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
    if first.pixels.len() > MAX_RETAINED_FRAME_BYTES {
        return Err(DecodeError::Failed {
            path: path.display().to_string(),
            reason: format!(
                "frame is {} bytes ({}x{} RGBA), past the {} byte probe ceiling",
                first.pixels.len(),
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
    let has_alpha = first
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|px| px[3] != 255);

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

/// Puts the transparency of each pixel into its colour ([`Layout::Rgba8`]).
pub fn premultiply(pixels: &mut [[u8; 4]]) {
    for [r, g, b, a] in pixels {
        for c in [r, g, b] {
            *c = ((u32::from(*c) * u32::from(*a) + 127) / 255) as u8;
        }
    }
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
        assert_eq!(nv12_byte_len(1920, 1080), Some(1920 * 1080 * 3 / 2));
        assert_eq!(nv12_byte_len(2, 2), Some(6));
        assert_eq!(nv12_byte_len(1919, 1080), None, "half a chroma sample");
        assert_eq!(nv12_byte_len(MAX_FRAME_DIMENSION + 2, 8), None);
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
