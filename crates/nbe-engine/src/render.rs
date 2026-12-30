//! The render loop (Prompt 04, Steps 2–4, 6–8).
//!
//! Pixels are a function of show state: the loop reads the clock, resolves the
//! View and Preview scenes from the package index, and composites them low-z
//! to high-z through one textured-quad pipeline. Transitions are quantized to
//! master-clock frames. Nothing here touches disk, network, or the control
//! plane channel (SPEC §7.13) — decode and upload happen at `show.load`.

use crate::clips::{house_frames, AtEnd, Play};
use crate::decode::{DecodedFrame, Normalized};
use crate::effects::Effects;
use crate::gpu::Gpu;
use crate::lock::LockExt;
use crate::media::Landing;
use crate::read_ahead::{Delivery, ReadAhead};
use crate::scene::{Layer, LayerSource, ResolvedScene, TextLayer};
use crate::state::EngineState;
use crate::watchdog::Watchdog;
use nbe_decode::thread_time::thread_cpu_time;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const VIEW_W: u32 = 1920;
pub const VIEW_H: u32 = 1080;
pub const PREVIEW_W: u32 = 960;
pub const PREVIEW_H: u32 = 540;

/// Uniform block per drawn layer: colour multiplier and destination rect.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LayerUniform {
    color: [f32; 4],
    rect: [f32; 4],
    /// Which part of the source texture to sample: `(offset_u, offset_v,
    /// scale_u, scale_v)`.
    ///
    /// `(0, 0, 1, 1)` is all of it.
    uv: [f32; 4],
    /// The part of the target the layer may cover, `[x0, y0, x1, y1]` in the
    /// target's normalised coordinates (v0.4.43 row 1: a wipe's incoming
    /// item). A fragment outside it is discarded. Every other layer passes
    /// [`NO_CLIP`], which discards nothing, so this cannot move a pixel of
    /// anything that existed before it.
    clip: [f32; 4],
    /// The size of the picture in a 4:2:0 frame's texture, whose texels are
    /// not its colours ([`crate::gpu::luma_size`]); zero for every other.
    /// Read off the texture where the uniforms are written, so no layer has
    /// to say it. The third is 1 for a picture whose colours have its
    /// transparency in them already ([`COMPOSED`]). The fourth is 1 for a line
    /// of a chart, which `key` says the rest of ([`lined`]).
    luma: [f32; 4],
    /// The wall that is taken out of the picture, how, and the part of the
    /// picture that is kept at all ([`crate::key::Key::told`]). All zero takes
    /// nothing out, and such a layer is drawn as before there was any.
    key: [[f32; 4]; 3],
    /// The opening a wipe's scene is seen through, and the way it runs
    /// ([`crate::scene::Mask::told`]). All zero hides nothing.
    mask: [[f32; 4]; 2],
    /// Its colours and its edges ([`Effects::told`]).
    effects: [[f32; 4]; 2],
    /// Along one line of a small picture ([`SMALL`]) it is blurred: a step of
    /// it in the texture, and how many each way. All zero blurs nothing.
    blur: [f32; 4],
    /// The box it is a part of (§7.19), and what of that is drawn: how round
    /// its corners are, how wide the edge is when that is all of it, how soft
    /// it ends, each in parts of the target's height, and 1. All zero is no
    /// box.
    within: [f32; 4],
    cut: [f32; 4],
}

impl LayerUniform {
    /// All of a picture, in `rect`.
    fn plain(color: [f32; 4], rect: [f32; 4]) -> Self {
        Self {
            color,
            rect,
            uv: UV_FULL,
            clip: NO_CLIP,
            luma: NO_LUMA,
            key: NO_KEY,
            mask: NO_MASK,
            effects: Effects::NONE.told(),
            blur: [0.0; 4],
            within: [0.0; 4],
            cut: [0.0; 4],
        }
    }
}

/// No 4:2:0 frame.
const NO_LUMA: [f32; 4] = [0.0; 4];

/// A picture drawn here first, on nothing (v0.4.46 row 60), or one of a file
/// (row 87), which is so on the card for its edges: half way from a colour to
/// nothing there is half of the colour, and not half way to the black that a
/// file has where nothing is seen. And one of a web page or a window (row 88),
/// which macOS draws so; a camera's or a guest's has nothing see-through in it.
const COMPOSED: [f32; 4] = [0.0, 0.0, 1.0, 0.0];

/// A line of a chart (§7.20): its texture is its numbers
/// ([`crate::chart::Strip`]).
const LINED: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// The most draws a chart is one by one. One with more is drawn together
/// first: a bus has [`MAX_LAYERS`] for everything on it.
const CHART_DRAWS: usize = 40;

/// How long the lines of a chart take to run from its first place to its last
/// when it comes on the View.
const CHART_SECONDS: f32 = 1.6;

/// No wall.
const NO_KEY: [[f32; 4]; 3] = [[0.0; 4]; 3];

/// The kind of opening (`mask`) of a picture that another one comes in the
/// place of: as much of it is left as that one does not take yet.
const LEAVES: f32 = 7.0;

/// How a line of a chart is drawn whose numbers run in `on`, in parts of the
/// target; `by` is a pixel of its plan in parts of the target's height, `come`
/// how far it has come, and `long` how long it is, in the same. The shader's
/// `lined` reads it.
fn lined(
    on: [f32; 4],
    line: &crate::chart::Line,
    by: f32,
    (come, long): (f32, f32),
) -> LayerUniform {
    let half = line.thick * by / 2.0;
    // As far round it as it is wide, and a soft edge.
    let more = half + 2.0 / PREVIEW_H as f32;
    let across = more * VIEW_H as f32 / VIEW_W as f32;
    let [x, y, w, h] = on;
    let round = [x - across, y - more, w + 2.0 * across, h + 2.0 * more];
    let [r, g, b] = line.color;
    let pieces = if line.on < 1.0 && line.every > 0.0 {
        long / (line.every * by)
    } else {
        0.0
    };
    let whole = if pieces > 0.0 { line.on } else { 1.0 };
    LayerUniform {
        luma: LINED,
        key: [on, [half, come, whole, pieces], [long, 0.0, 0.0, 0.0]],
        ..LayerUniform::plain([r, g, b, line.alpha], round)
    }
}

/// The part of the target both let a layer cover.
fn both(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// No opening: all of it is seen.
const NO_MASK: [[f32; 4]; 2] = [[0.0; 4]; 2];

/// The whole-texture window.
const UV_FULL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// No clip: bounds no layer's rect can reach.
const NO_CLIP: [f32; 4] = [-1.0e6, -1.0e6, 1.0e6, 1.0e6];

/// Uniform stride, aligned for per-draw offsets.
const UNIFORM_STRIDE: u64 = 256;
/// Maximum layers composited in one frame: a picture in a frame is up to seven.
const MAX_LAYERS: u64 = 128;
/// The most that is drawn first in one frame, 10 MiB each: two scenes and the
/// overlays with as many scenes and groups in them as one may have
/// ([`nbe_core::scene_graph::MOST`]), and as many blurred pictures in two.
const CANVASES_MAX: usize = (4 + 2 * 3) * nbe_core::scene_graph::MOST;
/// The part of a canvas, each way, that a picture is blurred in: what is lost
/// of it by being so small, no blur would have left.
const SMALL: f32 = 0.25;
/// The most steps each way a blur takes along its line.
const BLUR_STEPS: f32 = 32.0;
/// The frame's layer uniforms laid out at `UNIFORM_STRIDE` (`render_bus`).
const UNIFORM_SCRATCH_BYTES: usize = (UNIFORM_STRIDE * MAX_LAYERS) as usize;

/// A picture, and how it is drawn.
#[derive(Clone)]
struct Draw {
    tex: wgpu::Texture,
    how: LayerUniform,
    /// The show's own picture that an opening is read from (`how.mask`).
    pattern: Option<wgpu::Texture>,
}

impl Draw {
    fn new(tex: wgpu::Texture, how: LayerUniform) -> Self {
        Self {
            tex,
            how,
            pattern: None,
        }
    }

    /// Whether nothing under it is seen: it fills the frame, and what it is
    /// drawn from has no transparency to have.
    fn fills(&self, white: &wgpu::Texture) -> bool {
        let LayerUniform {
            color, rect, key, ..
        } = self.how;
        let no_alpha = crate::gpu::luma_size(&self.tex).is_some() || self.tex == *white;
        let square = self.how.effects[1][3] == 0.0 && self.how.cut == [0.0; 4];
        no_alpha && color[3] >= 1.0 && key == NO_KEY && square && rect == crate::scene::FULL_RECT
    }
}

/// What one bus draws in a frame.
#[derive(Default)]
struct Draws {
    /// The pictures drawn together first, each on a canvas of its own
    /// (v0.4.46 row 60). One that is in another is before it.
    first: Vec<Vec<Draw>>,
    list: Vec<Draw>,
}

/// Where a picture that is made of others is drawn: one for each bus, and its
/// layers' uniform slots.
struct Canvas {
    view: wgpu::Texture,
    preview: wgpu::Texture,
    uniforms: wgpu::Buffer,
}

/// The master frame, and the ones what is drawn reads from: a plain clip's is
/// its cue's ([`BusScene::clip_t0`]).
#[derive(Clone, Copy)]
struct Clock {
    frame: u64,
    t0: u64,
    clip_t0: u64,
    held: u64,
}

/// One bus's contribution to a frame: what to draw, how opaque, and the
/// master frame its item went on air (SPEC §12.1's `t0`).
pub struct BusScene {
    pub scene: ResolvedScene,
    pub alpha: f32,
    pub t0: u64,
    /// The `t0` a plain clip's layer reads: `t0` but on the Preview, where a
    /// clip waits on its cue (`PreviewCue`, v0.4.46 row 4). Live inputs and
    /// looping clips read `t0`.
    pub clip_t0: u64,
    /// For how many frames that clock has stood still: `clip_t0` has gone on
    /// with them.
    pub held: u64,
    /// The part of the frame it covers (a wipe's incoming item, an
    /// interrupted wipe's frozen layer), `[x0, y0, x1, y1]` normalised;
    /// `None` covers the whole frame (v0.4.43 row 1).
    pub clip: Option<[f32; 4]>,
    /// The opening it is seen through (v0.4.46 row 61).
    pub mask: Option<crate::scene::Mask>,
}

impl BusScene {
    fn clock(&self, frame: u64) -> Clock {
        Clock {
            frame,
            t0: self.t0,
            clip_t0: self.clip_t0,
            held: self.held,
        }
    }
}

/// A video in what a bus shows: which, and how it reads its file.
struct ShownVideo {
    bus: Bus,
    asset_id: String,
    /// It begins again after its last picture.
    goes_round: bool,
    since: u64,
    /// Its clock stands.
    held: bool,
    play: Play,
}

impl ShownVideo {
    fn all(scene: &ResolvedScene, bus: Bus, clock: Clock) -> Vec<Self> {
        let of = |(layer, _): (&Layer, _)| match &layer.source {
            LayerSource::Video {
                asset_id,
                looping,
                play,
            } => Some(Self {
                bus,
                asset_id: asset_id.clone(),
                goes_round: *looping || play.at_end == AtEnd::Again,
                since: clock.of(bus, *looping, play),
                held: clock.held > 0,
                play: play.clone(),
            }),
            _ => None,
        };
        scene.pictures().into_iter().filter_map(of).collect()
    }
}

impl Canvas {
    fn new(gpu: &Gpu) -> Self {
        Self {
            view: gpu.make_texture(VIEW_W, VIEW_H, "canvas"),
            preview: gpu.make_texture(PREVIEW_W, PREVIEW_H, "canvas-preview"),
            uniforms: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("layer-uniforms-canvas"),
                size: UNIFORM_STRIDE * MAX_LAYERS,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        }
    }

    fn of(&self, bus: Bus) -> &wgpu::Texture {
        match bus {
            Bus::View => &self.view,
            Bus::Preview => &self.preview,
        }
    }
}

impl Clock {
    /// All of it from `t0` on.
    fn from(frame: u64, t0: u64) -> Self {
        Self {
            frame,
            t0,
            clip_t0: t0,
            held: 0,
        }
    }

    /// The `t0` a video reads, in this showing of it. A loop runs on where a
    /// clip waits on its cue, and stops only where all of its scene does.
    fn of(self, bus: Bus, looping: bool, play: &Play) -> u64 {
        if looping {
            let held = self.held.saturating_sub(self.clip_t0 - self.t0);
            play.since(bus, self.t0, held)
        } else {
            play.since(bus, self.clip_t0, self.held)
        }
    }
}

/// One video asset's resident frames, indexed by ring slot (SPEC §12.7).
struct VideoRing {
    textures: Vec<wgpu::Texture>,
    period_frames: u32,
    /// The source's own rate. Carried here because the renderer maps show time
    /// onto source time (SPEC §18, AC-4); without it a non-house-rate asset
    /// plays at the wrong speed.
    source_frame_rate: u32,
    /// A plain clip's streaming state (SPEC §12.8.1). `None` for a loop.
    clip: Option<ClipRing>,
}

/// Window uploads the read-ahead may spend in one frame, across every clip:
/// a priming burst must not cost the View its deadline. Steady play spends
/// one per playing clip.
const READ_AHEAD_UPLOADS_PER_FRAME: usize = 4;

/// The share of a frame period the read-ahead's staging copies may spend in
/// one frame, beyond each on-air clip's first upload. A count is not a cost:
/// on CI's VM one 1080p frame's copy into its staging buffer takes 7-8 ms,
/// so four uploads filled the whole 33 ms frame and the View dropped (the
/// dress's ENGINE CPU drops of 2026-11-22: 4 uploads, 27.4 ms of copy). Past
/// the share, a clip uploads only a frame its window needs within
/// `READ_AHEAD_URGENT_FRAMES`: a miss holds the picture, which is worse than
/// one late frame, so a window about to run dry still refills.
const READ_AHEAD_STAGE_SHARE: f64 = 0.25;

/// A window whose first missing frame is this close to its base is about to
/// run dry: it refills past `READ_AHEAD_STAGE_SHARE`.
const READ_AHEAD_URGENT_FRAMES: u64 = 2;

/// Test seam: the stage share in force (f64 bits; `u64::MAX` is the default).
static FORCED_STAGE_SHARE: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(u64::MAX);

/// Test seam: override `READ_AHEAD_STAGE_SHARE` process-wide (`None` restores
/// it). Production never calls this.
#[doc(hidden)]
pub fn force_read_ahead_stage_share(share: Option<f64>) {
    FORCED_STAGE_SHARE.store(share.map_or(u64::MAX, f64::to_bits), Ordering::SeqCst);
}

fn read_ahead_stage_share() -> f64 {
    match FORCED_STAGE_SHARE.load(Ordering::SeqCst) {
        u64::MAX => READ_AHEAD_STAGE_SHARE,
        bits => f64::from_bits(bits),
    }
}

/// Staging buffers the read-ahead's uploads go through (one frame's bytes
/// each, created on first use): one frame's upload budget. A tick whose
/// buffers are all still in flight uploads nothing more, and never waits.
const READ_AHEAD_STAGING_BUFFERS: usize = READ_AHEAD_UPLOADS_PER_FRAME;

/// One frame's staging copy, for the copy thread.
struct CopyJob {
    asset: String,
    index: u64,
    slot: usize,
    staging: crate::gpu::Staging,
    frame: DecodedFrame,
}

/// A finished copy: its buffer (view dropped), to record on the render thread.
struct CopyDone {
    asset: String,
    index: u64,
    slot: usize,
    buffer: wgpu::Buffer,
    stride: u32,
    copy: Duration,
}

/// The read-ahead's copy thread: each frame's memcpy into its mapped staging
/// buffer, off the render thread. On CI's VM a copy cost 4-8 ms and once
/// stalled 55.6 ms on the render thread (main a438e6e: 22 drops); here a
/// stalled copy costs that frame's residency (a read-ahead miss at worst, the
/// picture holding, rule 4), never the View's deadline. It never touches the
/// device (R42: two pollers panic wgpu); the render thread records each copy
/// once it is done. In flight it is bounded by the staging pool.
struct Copier {
    jobs: std::sync::mpsc::Sender<CopyJob>,
    done: std::sync::mpsc::Receiver<CopyDone>,
}

impl Copier {
    fn spawn() -> Self {
        let (jobs, job_rx) = std::sync::mpsc::channel::<CopyJob>();
        let (done_tx, done) = std::sync::mpsc::channel::<CopyDone>();
        std::thread::Builder::new()
            .name("nbe-read-ahead-copy".into())
            .spawn(move || {
                for job in job_rx {
                    let CopyJob {
                        asset,
                        index,
                        slot,
                        staging,
                        frame,
                    } = job;
                    let crate::gpu::Staging {
                        buffer,
                        mut view,
                        stride,
                        ..
                    } = staging;
                    let copied = Instant::now();
                    crate::gpu::copy_rows(
                        &mut view,
                        &frame.pixels,
                        crate::gpu::Block::of(&frame),
                        stride,
                    );
                    let copy = copied.elapsed();
                    drop(view);
                    drop(frame);
                    let done = CopyDone {
                        asset,
                        index,
                        slot,
                        buffer,
                        stride,
                        copy,
                    };
                    if done_tx.send(done).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn the read-ahead copy thread");
        Self { jobs, done }
    }
}

/// A plain clip on the GPU (SPEC §12.8.1): its head is `VideoRing::textures`,
/// resident for the load; frames past it live in a K-slot window that the
/// read-ahead refills as the clip plays.
struct ClipRing {
    /// The clip's end, from the container's metadata (rule 5).
    length: u64,
    /// Head frames resident in `VideoRing::textures`.
    head: u64,
    /// The window: frame `j >= head` lives in slot `(j - head) mod W`.
    window: Vec<wgpu::Texture>,
    /// The source index each window slot holds.
    slot_frame: Vec<Option<u64>>,
    /// The source index each slot's copy, in flight on the copy thread, will
    /// hold: not drawable until done, but not missing either (the decoder is
    /// not restarted for it, and it is not asked for again).
    copying: Vec<Option<u64>>,
    /// The lowest source index the window must hold: the frame the draw path
    /// reads now, or the head's end when the clip is not on a bus.
    base: u64,
    path: PathBuf,
    /// How a clip dropped into the show is opened, and that it is one: its
    /// decoder is open only while a bus has it (v0.4.46 row 36).
    normalized: Option<Normalized>,
    worker: Option<ReadAhead>,
    /// A delivered frame past the window, held back until its slot frees
    /// (rule 3: occupancy, never the wall clock).
    pending: Option<DecodedFrame>,
    /// The last source index the View drew: the miss policy's hold (rule 4).
    last_presented: Cell<Option<u64>>,
    /// The missing frame a finished decoder left behind (a failed open or a
    /// short file): retried on `CLIP_RETRY_DELAYS`, then not respawned for
    /// until the window moves, so a broken clip holds and counts misses
    /// instead of spawning a thread a frame.
    stalled_at: Option<u64>,
    /// Retries spent on the current stall (review4 step 8).
    retries: usize,
    /// When the next retry may start.
    retry_at: Option<Instant>,
    /// Given up on: reported once, never respawned at this stall.
    failed: bool,
    /// Whether the current decoder has delivered a frame: an early end after
    /// a delivery is a new stall, retried anew; one before it is the same.
    delivered: bool,
}

/// A clip that stopped decoding before its end is retried this long after
/// each early end; after the last it is given up on and reported (review4
/// step 8, design (c)): 1.3 s of retries in all, with the View holding the
/// last frame throughout.
const CLIP_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(100),
    Duration::from_millis(300),
    Duration::from_millis(900),
];

impl ClipRing {
    /// A clip at rest: its window holds nothing yet.
    fn new(
        length: u64,
        head: u64,
        window: Vec<wgpu::Texture>,
        path: PathBuf,
        normalized: Option<Normalized>,
    ) -> Self {
        Self {
            length,
            head,
            slot_frame: vec![None; window.len()],
            copying: vec![None; window.len()],
            window,
            base: head,
            path,
            normalized,
            worker: None,
            pending: None,
            last_presented: Cell::new(None),
            stalled_at: None,
            retries: 0,
            retry_at: None,
            failed: false,
            delivered: false,
        }
    }

    /// The source frame that shows on `bus` at master frame `at.0`, read from
    /// `at.1`: a plain clip's, or a loop's round and round. `rates`: the
    /// source's, the house's.
    fn index_on(&self, bus: Bus, looping: bool, at: (u64, u64), rates: (u32, u32)) -> Option<u64> {
        if looping {
            crate::decode::loop_source_index(at.0, at.1, self.length, rates.0, rates.1)
        } else {
            clip_index_on(bus, at.0, at.1, self.length, rates.0, rates.1)
        }
    }

    fn slot(&self, j: u64) -> usize {
        ((j - self.head) % self.window.len() as u64) as usize
    }

    fn resident(&self, j: u64) -> bool {
        if j < self.head {
            return true;
        }
        !self.window.is_empty() && self.slot_frame[self.slot(j)] == Some(j)
    }

    /// One past the last frame the window must hold.
    fn window_end(&self) -> u64 {
        (self.base + self.window.len() as u64).min(self.length)
    }

    /// Whether frame `j`'s copy is in flight on the copy thread.
    fn in_flight(&self, j: u64) -> bool {
        j >= self.head && !self.window.is_empty() && self.copying[self.slot(j)] == Some(j)
    }

    /// The first frame the window must hold and does not, nor is copying.
    fn first_missing(&self) -> Option<u64> {
        (self.base..self.window_end()).find(|j| !self.resident(*j) && !self.in_flight(*j))
    }

    /// Rule 4's hold for source frame `i`, which is not resident: the last
    /// frame the View drew, while it is resident and below `i`; otherwise the
    /// highest resident frame below `i`. The head is always resident, so there
    /// is always one.
    fn hold_for(&self, i: u64) -> u64 {
        if let Some(l) = self.last_presented.get() {
            if l < i && self.resident(l) {
                return l;
            }
        }
        self.slot_frame
            .iter()
            .flatten()
            .copied()
            .filter(|j| *j < i)
            .max()
            .unwrap_or_else(|| self.head.saturating_sub(1))
    }

    fn texture<'a>(&'a self, head: &'a [wgpu::Texture], j: u64) -> Option<&'a wgpu::Texture> {
        if j < self.head {
            head.get(j as usize)
        } else {
            self.window.get(self.slot(j))
        }
    }
}

/// One clip's window as [`RenderLoop::clip_window_report`] reads it (R47).
#[derive(Debug, Clone)]
pub struct ClipWindowReport {
    pub asset_id: String,
    /// Head frames resident for the load.
    pub head: u64,
    /// The lowest source index the window must hold.
    pub base: u64,
    pub window_len: usize,
    /// The source frame asked about.
    pub frame: u64,
    /// Whether `frame` is resident (its head, or its window slot holds it).
    pub resident: bool,
    /// The window slot `frame` lives in, past the head.
    pub slot: Option<usize>,
    /// The source index that slot holds.
    pub slot_frame: Option<u64>,
    /// The first frame the window must hold and does not.
    pub first_missing: Option<u64>,
    /// A delivered frame held back past the window.
    pub pending: Option<u64>,
    /// The next frame the read-ahead worker will deliver, while one runs.
    pub worker_next: Option<u64>,
    /// The last source index the View drew.
    pub last_presented: Option<u64>,
    /// The slot's texture, for reading back the slot's own picture.
    pub slot_texture: Option<wgpu::Texture>,
}

pub struct RenderTargets {
    pub view: wgpu::Texture,
    pub preview: wgpu::Texture,
    /// The clean feed's built-in target (SPEC §9.6, v0.4.22 row 1): the View
    /// without its overlays and graphics, drawn only while a clean take runs.
    /// A zero-copy clean take draws into its pool surface instead.
    pub clean: wgpu::Texture,
}

/// Which bus a render call is for. Preview may be skipped or fail without
/// ever affecting the View (SPEC §10.2, §10.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    View,
    Preview,
}

/// Degradation ladder rungs implemented so far (SPEC §10.5). The rungs are
/// cumulative — rung 2 keeps rung 1's half-rate preview — and ordered: rung
/// 2 is only ever reached from rung 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rung {
    /// Healthy: preview renders every frame.
    Nominal = 0,
    /// Under View deadline pressure: preview renders every other frame. The
    /// View is never degraded.
    PreviewHalfRate = 1,
    /// §10.5 rung 2, "loop caches evict to streaming" (Prompt 11 WU6; the
    /// user's word of 2026-09-27): the VRAM ring of every loop NOT feeding
    /// the View is shed. **Never the View's** — §10.5's "the View MUST NOT be
    /// degraded" is the invariant, so no eviction can freeze what is on air.
    /// A shed loop is re-acquired (re-uploaded from its decoded frames) on the
    /// next take that needs it, or on preroll once the pressure has cleared.
    LoopsShed = 2,
}

/// Consecutive late View frames that engage rung 1 (preview half rate).
pub const RUNG1_AFTER_LATE: u32 = 2;
/// Late View frames, counted from the moment rung 1 engaged, that engage rung
/// 2 (off-air loops shed): rung 1 was in force and the View still missed this
/// many more deadlines. Counted since rung 1, NOT consecutively: pressure that
/// lets a frame through now and then is pressure all the same. The slate is
/// not a rung: it waits until the View has all but stopped (§10.3).
pub const RUNG2_AFTER_LATE: u32 = 2;
/// Consecutive on-time frames that restore the ladder to nominal.
pub const RESTORE_AFTER_ON_TIME: u32 = 30;
/// Frames under the slate after which a View that could not be drawn is tried
/// again (v0.4.46 row 73); twice as many each time, up to thirty times these.
pub const DRAW_AGAIN: u32 = 30;

/// A loop cache the ladder shed or re-acquired, for the record (§10.5/AC-27:
/// each rung's effect is observable). Kept on the render loop, counted in
/// engine state (`loops_shed_total`, `loops_reacquired_total`), and logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopCacheEvent {
    /// The ring of an off-air loop was dropped under rung 2.
    Shed { frame: u64, asset_id: String },
    /// A shed ring was re-uploaded: `take` when the View needed it, `preroll`
    /// when the preview did after the pressure cleared.
    Reacquired {
        frame: u64,
        asset_id: String,
        reason: &'static str,
    },
}

/// What one frame did, for the caller's accounting and for tests.
#[derive(Debug, Clone)]
pub struct FrameReport {
    pub frame: u64,
    /// Where the frame's time went (step F, log-only; nothing asserts it).
    pub phases: RenderPhases,
    pub rendered_preview: bool,
    pub view_late_by: Option<Duration>,
    /// Of a late View frame: how long the whole engine stood still in it,
    /// which the watchdog does not count (§10.3; v0.4.46 row 43).
    pub view_stood_still: Duration,
    pub preview_failed: bool,
    /// The read-ahead's share of this frame (SPEC §12.8.1): its window
    /// uploads and their submission. Outside the View's measured draw, so it
    /// never counts as a dropped frame, but inside the record's pre-check.
    pub read_ahead: Duration,
    /// Window frames the read-ahead uploaded this frame.
    pub read_ahead_uploads: usize,
    /// When the View's submission went to the GPU (2026-11-29). The Preview
    /// is drawn after it, so the tick judges a dropped View frame by this,
    /// not by when `render_frame` returned. `None` from test fixtures.
    pub view_submitted_at: Option<Instant>,
}

/// One bus's draw, by phase (step F's render-phases extension, log-only).
/// `build` resolves the scene and its layers (texture lookups, and any upload
/// a draw does); `encode` records the pass (uniform writes and bind groups
/// included); `finish` closes the encoder; `submit` is `queue.submit`, where
/// the CPU waits if the GPU's queue is backed up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BusPhases {
    pub build: Duration,
    pub encode: Duration,
    pub finish: Duration,
    pub submit: Duration,
    /// `encode`, split by call (step 11's spike, log-only).
    pub split: EncodeSplit,
    /// The render thread's CPU time over `encode`, the pass's end, `finish`
    /// and `submit` (2026-11-29, log-only). #241's step 6 had a View frame
    /// with `view_finish_ms` 23.1 and `view_encode_end_ms` 11.8 on 1-2 ms of
    /// the View's CPU: these say which of those phases waited and which
    /// worked.
    pub cpu: BusCpu,
}

/// A bus's CPU time by phase, beside its wall times in `BusPhases`. CPU close
/// to wall: the phase was working. CPU far below wall: it waited (a lock in
/// the driver, the GPU, or the thread descheduled).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BusCpu {
    pub encode: Duration,
    /// The pass's end (its drop), summed over the bus's passes.
    pub end: Duration,
    pub finish: Duration,
    pub submit: Duration,
}

/// Where a bus's `encode` went, by wgpu call (step 11's first-tick spike, the
/// user's ruling of 2026-11-19 23:30; log-only). `encoder` is
/// `create_command_encoder`; `views` every `create_view` (the target's and
/// each layer's texture's), summed; `pass` is `begin_render_pass` and
/// `set_pipeline`; `uniforms` every `queue.write_buffer`, summed; `binds`
/// every `create_bind_group`, summed; `draws` every `set_bind_group` and
/// `draw`, summed; `end` the pass's end (its drop). What `encode` holds
/// beyond all seven is the rest, printed as such.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EncodeSplit {
    pub encoder: Duration,
    pub views: Duration,
    pub pass: Duration,
    pub uniforms: Duration,
    pub binds: Duration,
    pub draws: Duration,
    pub end: Duration,
}

impl EncodeSplit {
    /// Every part the split times.
    pub fn timed(&self) -> Duration {
        self.encoder + self.views + self.pass + self.uniforms + self.binds + self.draws + self.end
    }
}

impl BusPhases {
    pub fn total(&self) -> Duration {
        self.build + self.encode + self.finish + self.submit
    }
}

/// Where a `render_frame`'s time went, by phase (step F, log-only): the
/// package sync, the View's loop re-acquire and the ladder's shed, the
/// read-ahead, and each bus's draw. The View's draw is the part `render_ms`
/// is about; the rest runs before it inside the same call.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RenderPhases {
    /// The frame-start device poll (one poller, #225): the render thread's
    /// one poll a frame, before `sync`. Timed so that a late frame whose time
    /// lies outside every other phase says whether it was this poll (PR
    /// #234's step 5, 2026-11-25: render 41.3 ms, 1.2 ms CPU, no phase over
    /// 2 ms). Log-only.
    pub poll: Duration,
    pub sync: Duration,
    pub reacquire: Duration,
    pub read_ahead: Duration,
    pub preview: BusPhases,
    pub view: BusPhases,
    /// The render thread's own CPU time over the same spans (R21's
    /// diagnostic, log-only). Beside the wall times above it says whether a
    /// slow phase was working (CPU close to wall) or waiting: descheduled, or
    /// blocked on a lock (CPU far below wall).
    pub cpu: PhaseCpu,
    /// Set on the frame a live source joined or left: the upload threads'
    /// resync, wall and CPU (R21's diagnostic; the second key's item 7b).
    pub live_resync: Option<LiveResync>,
    /// Read-ahead stage (a), log-only: the read-ahead's own split, its
    /// uploads and its bytes.
    pub read_ahead_detail: ReadAheadPhases,
}

/// Where the read-ahead's time went in one frame (read-ahead stage (a), the
/// user's ruling of 2026-11-18 01:15; log-only). `reclaim` is
/// `UploadPool::reclaim` (a `device.poll` when buffers are in flight);
/// `stage` is every `UploadPool::stage` (the copy into a mapped staging
/// buffer, a buffer's creation when the pool grows, and the recorded
/// `copy_buffer_to_texture`); `submit` is the upload encoder's `queue.submit`.
/// `bytes` is the decoded frames' bytes copied.
///
/// Stage (a2): the fourth phase, everything else the pump times. `walk` is the
/// scene walk (what each bus shows, the on-air order, the View's assets);
/// `encoder` is `create_command_encoder` and, on a tick that staged nothing,
/// the unsubmitted encoder's drop; `spawn` is the decoder workers started
/// (`ReadAhead::spawn`); `poll` is the workers' `poll`. What the phase holds
/// beyond all seven is the rest, printed as such.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReadAheadPhases {
    /// Copies the copy thread finished, recorded this frame, and their copy
    /// time on that thread (not this one's).
    pub copies_done: usize,
    pub copied_off_thread: Duration,
    pub reclaim: Duration,
    pub stage: Duration,
    pub submit: Duration,
    pub walk: Duration,
    pub encoder: Duration,
    pub spawn: Duration,
    pub poll: Duration,
    pub uploads: usize,
    pub bytes: u64,
    /// Stage (a3): the tick's stages split and summed, the slowest single
    /// stage, and the staging buffers created this tick.
    pub stage_split: crate::gpu::StageSplit,
    pub stage_max: Duration,
    pub created: usize,
}

impl ReadAheadPhases {
    /// The fourth phase: the parts outside reclaim, stage and submit.
    pub fn outside(&self) -> Duration {
        self.walk + self.encoder + self.spawn + self.poll
    }

    /// Every part the pump times.
    pub fn timed(&self) -> Duration {
        self.reclaim + self.stage + self.submit + self.outside()
    }
}

/// The render thread's CPU time per phase (see [`RenderPhases::cpu`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PhaseCpu {
    pub read_ahead: Duration,
    pub preview: Duration,
    pub view: Duration,
}

/// One resync of the live upload threads, on the render thread: starting a
/// joining source's thread and stopping (joining) a leaving one's.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LiveResync {
    pub wall: Duration,
    pub cpu: Duration,
    pub uploaders_before: usize,
    pub uploaders_after: usize,
}

/// A ticker's belt, by its element and its box's size in pixels.
type Belts = HashMap<(String, [u32; 2]), crate::belt::Belt<wgpu::Texture>>;

pub struct RenderLoop {
    pub gpu: Gpu,
    pub targets: RenderTargets,
    pub state: Arc<EngineState>,
    pub watchdog: Watchdog,
    /// Uploaded image textures by asset id; rebuilt when the package
    /// generation changes, never per frame.
    textures: HashMap<String, wgpu::Texture>,
    /// The lines of each chart, by line and then case (§7.20).
    strips: HashMap<String, Vec<wgpu::Texture>>,
    /// Since when each chart is on the View, and when it was last drawn there:
    /// it comes once, and not again with a cut or a Move to another scene.
    charts_up: std::cell::RefCell<HashMap<String, (u64, u64)>>,
    /// Uploaded video ring buffers by asset id (SPEC §12.7). Built at load
    /// time; the render loop only indexes into them — except under ladder
    /// rung 2, which sheds off-air rings and re-acquires them on demand.
    video_rings: HashMap<String, VideoRing>,
    /// Every shed and re-acquire rung 2 caused, in order (WU6's record).
    pub loop_cache_events: Vec<LoopCacheEvent>,
    /// The uploaded fallback slate.
    fallback_tex: wgpu::Texture,
    /// 1x1 white texture; solid layers are this modulated by a colour.
    white: wgpu::Texture,
    white_view: wgpu::TextureView,
    /// The packaged faces, rebuilt at the load boundary. Behind a mutex because
    /// shaping needs `&mut` and `draw_for` runs behind `&self`.
    fonts: std::sync::Mutex<crate::text::FontBook>,
    /// Rasterized text by content key. This is what makes §6.5's "shape once
    /// per content change" true rather than aspirational: a hit costs a hash
    /// lookup, and only a miss shapes.
    text_cache: std::sync::Mutex<HashMap<String, wgpu::Texture>>,
    /// What each ticker has on, by its element and its box's size
    /// ([`crate::belt`]).
    belts: std::sync::Mutex<Belts>,
    /// The off-render-thread text worker ([`crate::text_prep`]). Text a
    /// command put on air is shaped and uploaded there; this loop only adopts
    /// the texture.
    text_prep: Arc<crate::text_prep::TextPrep>,
    /// How many rasterizations have happened. A counter rather than a log line
    /// because the texture-discipline test asserts on it: a second of scrolling
    /// must add zero.
    pub text_rasterizations: std::sync::atomic::AtomicU64,
    /// Declared texts this loop could not make into a texture (too large, or
    /// refused by the GPU): drawn as nothing, and never shaped again until
    /// the package changes (review4 step 1).
    text_refused: std::sync::Mutex<std::collections::HashSet<String>>,
    loaded_generation: u64,
    /// The read-ahead's staging buffers (SPEC §12.8.1): its uploads run in the
    /// frame path, where `write_texture`'s per-call staging costs the deadline.
    uploads: crate::gpu::UploadPool,
    /// The read-ahead's copy thread (frame path only; the load's prime copies
    /// in place).
    copier: Copier,
    /// The house rate, for the show-time to source-time mapping (SPEC §18).
    house_rate: u32,
    pipeline: wgpu::RenderPipeline,
    /// The same pipeline with a `Bgra8Unorm` colour target, for drawing into a
    /// zero-copy record surface. See [`build_pipeline`].
    pipeline_bgra: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    uniforms: wgpu::Buffer,
    /// The clean pass's uniform slots (v0.4.22 row 1).
    uniforms_clean: wgpu::Buffer,
    /// And of the picture for the camera (v0.4.46 row 51).
    uniforms_webcam: wgpu::Buffer,
    /// The canvases there have been, for as many scenes and groups as were in
    /// one frame (v0.4.46 row 60). One bus's submission is done with them
    /// before the other's begins, so both have the same.
    canvases: std::cell::RefCell<Vec<Canvas>>,
    /// Where the View is drawn once more this frame, for that camera.
    webcam_surface: Option<Arc<nbe_decode::zerocopy::SharedSurface>>,
    sampler: wgpu::Sampler,
    /// Test seam: extra work per View frame, to drive the deadline path. As
    /// long as it says, whatever the machine does meanwhile
    /// ([`crate::stood_still::work`]).
    pub injected_view_delay: Option<Duration>,
    /// Test seam: a stall in each Preview frame, to show it cannot make the
    /// View late (2026-11-29).
    pub injected_preview_delay: Option<Duration>,
    /// Test seam: sleep inside the live sources' resync on the frame they
    /// change, so a test knows the resync waited (R21's diagnostic reads its
    /// wall and CPU time).
    pub injected_resync_delay: Option<Duration>,
    /// Test seam (item 3 of the user's ruling of 2026-11-16 00:25): while
    /// set, the render loop does not publish its per-frame live telemetry
    /// (`LiveInputs::sync`), as a render thread running late would not. It
    /// changes nothing the engine does with frames.
    pub injected_live_publish_hold: bool,
    /// Test seam: make the preview render fail.
    pub fail_preview: bool,
    /// Test seam: the colour an empty Preview clears to (black when `None`),
    /// so a test can tell its red from its blue (v0.4.42 row 6's thumbnail).
    pub preview_clear: Option<wgpu::Color>,
    /// Test seam: make the VIEW render fail.
    ///
    /// §10.3's promise is that a failed View render puts the fallback slate on
    /// air. Only Preview had a seam, so the View's `Err` arm was unreachable
    /// and deleting `fallback_active.store(true)` from it left the whole suite
    /// green. The two slate tests set `fallback_active` by hand — they cover
    /// the drawing, not the engagement.
    pub fail_view: bool,
    consecutive_late: u32,
    consecutive_on_time: u32,
    /// Late frames since rung 1 engaged (rung 2's count; reset at nominal).
    late_at_rung1: u32,
    /// True while the View is in a failure episode, so the log is written
    /// once per episode rather than once per frame.
    view_failing: bool,
    /// How many frames the slate of a View that could not be drawn stays, and
    /// how many of them are left ([`Self::draw_again`]).
    slate_for: u32,
    slate_left: u32,
    /// When set, the View draws into this shared IOSurface instead of the
    /// built-in target — the zero-copy record tap (ZERO-COPY Phase 3b, step 4).
    ///
    /// One frame's loan from the pool, not the take's. The memo's Q2 said "the
    /// take's surface for the take's lifetime"; Q3, written after it, found
    /// that one surface cannot serve a take because it is one mutable
    /// allocation and the encoder is still reading frame N when the compositor
    /// starts N+1. The pool supersedes that phrasing, so the retarget is per
    /// frame and this field is set and cleared around each one.
    view_surface: Option<Arc<nbe_decode::zerocopy::SharedSurface>>,
    /// SPEC §9.6 (v0.4.22 row 1): whether this frame also draws the clean
    /// feed, the View without its overlays and graphics, set around each
    /// frame by the tick while a clean take runs; and the pool surface it
    /// draws into on a zero-copy take (the built-in `targets.clean` on a CPU
    /// take).
    clean_feed: bool,
    clean_surface: Option<Arc<nbe_decode::zerocopy::SharedSurface>>,
    /// SPEC §9.6.4 (v0.4.42 row 6): the Preview publish's pool loan, set and
    /// cleared around each frame by the tick, as the View's is. `None`: the
    /// Preview draws into the built-in `targets.preview`.
    preview_surface: Option<Arc<nbe_decode::zerocopy::SharedSurface>>,
    /// This frame's Preview draw into `preview_surface`, and the flag its
    /// completion sets: what the publish's encoder waits on, as the stream's
    /// waits on the View's. Cleared at the start of every frame; set only
    /// when the Preview drew into a loaned surface.
    preview_submission: Option<wgpu::SubmissionIndex>,
    preview_done: Option<std::sync::Arc<crate::record::DrawDoneFlag>>,
    /// R31: this frame's View draw, as the GPU will report it done. Set by the
    /// View's submit and cleared at the start of every frame, so a View that
    /// failed to draw hands on no index from an earlier frame.
    view_submission: Option<wgpu::SubmissionIndex>,
    /// Set when the GPU finished `view_submission` (`queue.on_submitted_work_done`,
    /// fired inside this thread's own poll): what the record and stream
    /// threads wait on instead of polling the device (one poller, 2026-11-24).
    view_done: Option<std::sync::Arc<crate::record::DrawDoneFlag>>,
    /// One poller (2026-11-24): how many times this thread has polled the
    /// device at a frame's start. A waiter reads it to tell "the render
    /// thread is polling, the GPU is slow" from "the render thread is not
    /// drawing", and polls itself only in the second case.
    poll_sync: std::sync::Arc<crate::record::PollSync>,
    /// One upload thread per live source in the package (`live.rs`), keyed
    /// by source id; started and stopped at the package boundary.
    live_uploaders: HashMap<String, crate::live::LiveUploader>,
    /// Since when every live source on the View has been fresh, while the
    /// live-loss slate is up: the recovery clock.
    live_fresh_since: Option<Instant>,
    /// How long each live source has given nothing, and the last look for it.
    live_unseen: HashMap<String, crate::live::Unseen>,
    live_looked_at: Option<Instant>,
    /// Each live source's frame synchroniser (`live::FrameSync`).
    live_sync: HashMap<String, crate::live::FrameSync>,
    /// The texture each live source shows this frame, chosen once a frame
    /// before either bus draws, so the View and the Preview agree.
    live_now: HashMap<String, wgpu::Texture>,
    /// The live sources' generation the upload threads were last synced to.
    live_generation: u64,
    /// Preview thumbnails for the local board (`thumbs.rs`, GUI PR 5), only
    /// with `NBE_PREVIEW_THUMBS` set. `None`: off, and nothing below runs.
    pub thumbs: Option<crate::thumbs::ThumbServer>,
    /// The board's View thumbnails (`NBE_VIEW_THUMBS`; off unless set): the
    /// View visible on the board with no stream (2026-12-19).
    pub view_thumbs: Option<crate::thumbs::ThumbServer>,
}

impl RenderLoop {
    pub async fn new(state: Arc<EngineState>) -> anyhow::Result<Self> {
        crate::stood_still::watch();
        let gpu = Gpu::init().await?;
        // SPEC v0.4.27 row 1: which GPU, on the tick.
        *state.gpu_line.locked() = gpu.line.clone();
        // The probe result is published here, in production, so telemetry
        // reports it because the engine put it there. Publishing (not
        // assigning) means a re-probe after device loss re-applies the
        // manifest cap instead of dropping it.
        state.set_probed_quality(gpu.quality);
        // The same publication, for the same reason, for the sibling fact: the
        // directive path probes the zero-copy chain on the device wgpu chose,
        // and on a dual-GPU machine (`docs/hardware-baseline.txt`) that is not
        // necessarily the system default. Published here so a re-init after
        // device loss replaces the handle rather than leaving a dead one.
        state.set_render_device(Arc::new(gpu.device.clone()));

        let targets = RenderTargets {
            view: gpu.make_texture(VIEW_W, VIEW_H, "view"),
            preview: gpu.make_texture(PREVIEW_W, PREVIEW_H, "preview"),
            clean: gpu.make_texture(VIEW_W, VIEW_H, "clean"),
        };
        let white = gpu.make_texture(1, 1, "white");
        gpu.upload_rgba(&white, 1, 1, &[255, 255, 255, 255]);
        let fallback_tex = gpu.make_texture(VIEW_W, VIEW_H, "fallback");

        let (pipeline, bind_layout) = build_pipeline(&gpu, wgpu::TextureFormat::Rgba8Unorm);
        // The BGRA sibling, for a zero-copy record surface. Built at init with
        // everything else: a pipeline compiled mid-take would be work inside
        // the frame path, which is the one thing this whole design refuses.
        let (pipeline_bgra, _) = build_pipeline(&gpu, wgpu::TextureFormat::Bgra8Unorm);
        let uniforms = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("layer-uniforms"),
            size: UNIFORM_STRIDE * MAX_LAYERS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // The clean pass's own slots: it is encoded in the View's submission,
        // after the View's pass, so it cannot share the View's buffer (one
        // write per buffer per submission lands before both passes).
        let uniforms_clean = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("layer-uniforms-clean"),
            size: UNIFORM_STRIDE * MAX_LAYERS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniforms_webcam = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("layer-uniforms-webcam"),
            size: UNIFORM_STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("layer-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let watchdog = Watchdog::new(state.clone());
        let house_rate = state.house_rate();
        let text_prep = crate::text_prep::TextPrep::spawn(
            gpu.device.clone(),
            gpu.queue.clone(),
            VIEW_W,
            VIEW_H,
        );
        *state.text_prep.locked() = Some(text_prep.clone());

        let mut me = Self {
            gpu,
            targets,
            state,
            watchdog,
            textures: HashMap::new(),
            strips: HashMap::new(),
            charts_up: Default::default(),
            video_rings: HashMap::new(),
            loop_cache_events: Vec::new(),
            fallback_tex,
            white_view: white.create_view(&wgpu::TextureViewDescriptor::default()),
            white,
            fonts: std::sync::Mutex::new(crate::text::FontBook::from_packaged(Vec::new())),
            text_cache: std::sync::Mutex::new(HashMap::new()),
            belts: std::sync::Mutex::default(),
            text_prep,
            text_rasterizations: std::sync::atomic::AtomicU64::new(0),
            text_refused: std::sync::Mutex::new(std::collections::HashSet::new()),
            loaded_generation: u64::MAX,
            uploads: crate::gpu::UploadPool::new(READ_AHEAD_STAGING_BUFFERS),
            copier: Copier::spawn(),
            house_rate,
            pipeline,
            pipeline_bgra,
            bind_layout,
            uniforms,
            uniforms_clean,
            uniforms_webcam,
            canvases: Default::default(),
            webcam_surface: None,
            sampler,
            injected_view_delay: None,
            injected_preview_delay: None,
            injected_resync_delay: None,
            injected_live_publish_hold: false,
            fail_preview: false,
            preview_clear: None,
            fail_view: false,
            consecutive_late: 0,
            consecutive_on_time: 0,
            late_at_rung1: 0,
            view_failing: false,
            slate_for: 0,
            slate_left: 0,
            view_surface: None,
            clean_feed: false,
            clean_surface: None,
            preview_surface: None,
            preview_submission: None,
            preview_done: None,
            view_submission: None,
            view_done: None,
            poll_sync: Default::default(),
            live_uploaders: HashMap::new(),
            live_fresh_since: None,
            live_unseen: HashMap::new(),
            live_looked_at: None,
            live_sync: HashMap::new(),
            live_now: HashMap::new(),
            live_generation: u64::MAX,
            thumbs: None,
            view_thumbs: None,
        };
        me.sync_package();
        // From here on a file put into the show is uploaded aside.
        me.state
            .media
            .set_card(me.gpu.device.clone(), me.gpu.queue.clone());
        Ok(me)
    }

    /// Turn the Preview thumbnails on (`NBE_PREVIEW_THUMBS`): listen on
    /// `127.0.0.1:port` and read the Preview back while a client is
    /// connected. Returns the port bound.
    pub fn enable_thumbs(&mut self, port: u16, house_rate: u32) -> std::io::Result<u16> {
        let server = crate::thumbs::ThumbServer::start(
            &self.gpu,
            &self.targets.preview,
            port,
            house_rate,
            crate::thumbs::ThumbBus::Preview,
        )?;
        let bound = server.port();
        self.thumbs = Some(server);
        Ok(bound)
    }

    /// Turn the View thumbnails on (`NBE_VIEW_THUMBS`): listen on
    /// `127.0.0.1:port` and read the View back while a client is connected.
    /// Returns the port bound.
    pub fn enable_view_thumbs(&mut self, port: u16, house_rate: u32) -> std::io::Result<u16> {
        let server = crate::thumbs::ThumbServer::start(
            &self.gpu,
            &self.targets.view,
            port,
            house_rate,
            crate::thumbs::ThumbBus::View,
        )?;
        let bound = server.port();
        self.view_thumbs = Some(server);
        Ok(bound)
    }

    /// Upload decoded assets when the package generation changes. Runs at load
    /// boundaries, not per frame (SPEC §7.13).
    pub fn sync_package(&mut self) {
        let generation = self.state.package_generation.load(Ordering::SeqCst);
        if generation == self.loaded_generation {
            return;
        }
        self.loaded_generation = generation;
        self.textures.clear();
        self.strips.clear();
        self.charts_up.borrow_mut().clear();
        // A new package means new faces and stale pixels. Both are rebuilt at
        // this boundary and never during a frame.
        {
            let index = self.state.package.locked();
            let faces: Vec<Vec<u8>> = index
                .as_ref()
                .map(|i| {
                    i.font_order
                        .iter()
                        .filter_map(|id| i.fonts.get(id).cloned())
                        .collect()
                })
                .unwrap_or_default();
            self.text_prep.set_fonts(generation, faces.clone());
            *self.fonts.locked() = crate::text::FontBook::from_packaged(faces);
        }
        self.text_cache.locked().clear();
        self.belts.locked().clear();
        self.text_refused.locked().clear();
        self.sync_live_uploaders();

        {
            let index = self.state.package.locked();
            if let Some(index) = index.as_ref() {
                for (asset_id, img) in &index.images {
                    let tex = self.gpu.make_texture(img.width, img.height, asset_id);
                    self.gpu.upload_rgba(&tex, img.width, img.height, &img.rgba);
                    self.textures.insert(asset_id.clone(), tex);
                }
                for (asset_id, data) in &index.charts {
                    let (device, queue) = (&self.gpu.device, &self.gpu.queue);
                    let strips = crate::media::strips_on_card(device, queue, data);
                    self.strips.insert(asset_id.clone(), strips);
                }
            }
        }

        // Video rings: one texture per resident frame, uploaded once at the
        // load boundary. `textureSlot = sourceIndex mod P` indexes them.
        self.video_rings.clear();
        self.loop_cache_events.clear();
        let ids: Vec<String> = self.state.video.locked().assets.keys().cloned().collect();
        for asset_id in ids {
            self.upload_ring(&asset_id);
        }
        // Step 4: the fallback slate is uploaded at load time. Its bytes come
        // from Prompt 03's residency load; an asset that will not decode
        // becomes a generated slate rather than nothing on air.
        let slate = self.state.fallback_image();
        self.fallback_tex = self
            .gpu
            .make_texture(slate.width, slate.height, "fallback-slate");
        self.gpu
            .upload_rgba(&self.fallback_tex, slate.width, slate.height, &slate.rgba);

        // The load waits for the GPU to finish its own uploads (every ring's
        // head frames, the images, the slate) before the show can draw. The
        // load is the tick before a show's frame 0 (`show.start` arrives
        // while it runs), and on CI the GPU was still 150-385 ms behind its
        // uploads when the load returned: frame 1's `queue.write_buffer`
        // waited behind them (step 11: 50-390 ms on main, up to 12 frames
        // never drawn and the watchdog's slate on air). The load boundary may
        // wait (`UploadPool::reclaim_waiting`'s rule); the frame path never
        // does, and the watchdog measures the View render, not this.
        let settling = std::time::Instant::now();
        self.gpu.queue.submit(std::iter::empty());
        self.uploads.reclaim_waiting(&self.gpu);
        tracing::info!(
            settle_ms = settling.elapsed().as_secs_f64() * 1000.0,
            "load: the GPU finished the load's uploads"
        );
        // The package is renderable: a resync that loaded it may now be
        // applied and acknowledged (2026-11-29).
        self.state
            .synced_generation
            .store(generation, Ordering::SeqCst);
    }

    /// Take in the files prepared aside since the last frame (v0.4.46 row 36),
    /// already on the card: a map insert each. Before the frame draws, and
    /// before a loop the draw lacks is uploaded here (`reacquire_for`).
    fn take_landings(&mut self) {
        for landing in self.state.media.take_landings() {
            match landing {
                Landing::Clip {
                    id,
                    head,
                    window,
                    length,
                    file,
                    to,
                    landed,
                } => {
                    let first = head.len() as u64;
                    let mut clip = ClipRing::new(length, first, window, file, Some(to));
                    for (slot, held) in clip.slot_frame.iter_mut().enumerate() {
                        *held = Some(first + slot as u64);
                    }
                    let ring = VideoRing {
                        period_frames: head.len() as u32,
                        textures: head,
                        source_frame_rate: to.rate,
                        clip: Some(clip),
                    };
                    self.video_rings.insert(id, ring);
                    // The loader may have stopped waiting: a new load.
                    let _ = landed.send(());
                }
                Landing::Still {
                    id,
                    picture,
                    landed,
                } => {
                    self.textures.insert(id, picture);
                    let _ = landed.send(());
                }
                Landing::Chart { id, strips, landed } => {
                    self.strips.insert(id, strips);
                    let _ = landed.send(());
                }
                Landing::Gone(id) => {
                    self.video_rings.remove(&id);
                    self.textures.remove(&id);
                    self.strips.remove(&id);
                }
            }
        }
    }

    /// Upload one video asset's decoded frames as its VRAM ring (SPEC §12.7).
    /// At load for every asset; again when ladder rung 2 shed it and a take
    /// or a preroll needs it back. `false` if the asset is not in the library.
    fn upload_ring(&mut self, asset_id: &str) -> bool {
        let mut library = self.state.video.locked();
        let Some(asset) = library.assets.get_mut(asset_id) else {
            return false;
        };
        let mut textures = Vec::with_capacity(asset.frames.len());
        for f in &asset.frames {
            let tex = self
                .gpu
                .make_frame_texture(f.layout, f.width, f.height, asset_id);
            self.gpu.upload_frame(&tex, f);
            textures.push(tex);
        }
        // SPEC §12.8.1: a plain clip's window past its head, primed with the
        // frames decoded at load. The prime is taken, not copied: a re-acquire
        // after rung 2 finds it empty, and the read-ahead re-primes (§10.5).
        let layout = asset.layout();
        let clip = asset.clip.as_mut().map(|c| {
            let head = textures.len() as u64;
            let slots = c
                .length_frames
                .saturating_sub(head)
                .min(u64::from(c.window_frames)) as usize;
            let window: Vec<wgpu::Texture> = (0..slots)
                .map(|_| {
                    self.gpu
                        .make_frame_texture(layout, asset.width, asset.height, asset_id)
                })
                .collect();
            let mut ring = ClipRing::new(
                c.length_frames,
                head,
                window,
                asset.source_path.clone(),
                asset.normalized,
            );
            // Through the staging pool, waiting for it when it is full: the
            // load boundary may wait, and `write_texture` would cost the prime
            // ten times as much. A pool that stays full after a wait (a lost
            // device) falls back to `write_texture` rather than spin.
            let mut enc = self.gpu.device.create_command_encoder(&Default::default());
            for f in std::mem::take(&mut c.prime) {
                if f.index >= head && f.index < ring.window_end() {
                    let s = ring.slot(f.index);
                    let tex = &ring.window[s];
                    if self
                        .uploads
                        .stage(&self.gpu.device, &mut enc, tex, &f)
                        .is_none()
                    {
                        let full = std::mem::replace(
                            &mut enc,
                            self.gpu.device.create_command_encoder(&Default::default()),
                        );
                        self.gpu.queue.submit([full.finish()]);
                        self.uploads.submitted();
                        self.uploads.reclaim_waiting(&self.gpu);
                        if self
                            .uploads
                            .stage(&self.gpu.device, &mut enc, tex, &f)
                            .is_none()
                        {
                            self.gpu.upload_frame(tex, &f);
                        }
                    }
                    ring.slot_frame[s] = Some(f.index);
                }
            }
            if self.uploads.has_staged() {
                self.gpu.queue.submit([enc.finish()]);
                self.uploads.submitted();
            }
            ring
        });
        // A clip's residency is its head and window (§12.8.1), a loop's its
        // plan (§12.5). One line logged both, so a clip's read as a 30-frame
        // streamed loop: `period` was its head, and `policy` came from a plan
        // that sizes nothing (§2c, R20's two-key pass, claim 12: a vestigial
        // log artifact, corrected in v0.4.8 row 13's PR).
        match clip.as_ref() {
            Some(c) => tracing::info!(
                asset = %asset_id,
                head = textures.len(),
                window = c.window.len(),
                length = c.length,
                "clip ring resident"
            ),
            None => tracing::info!(
                asset = %asset_id,
                frames = textures.len(),
                period = asset.period_frames,
                policy = ?asset.plan.cache_policy_selected,
                "loop ring resident"
            ),
        }
        let source_frame_rate = asset.source_frame_rate.round().max(1.0) as u32;
        let period_frames = asset.period_frames;
        drop(library);
        self.video_rings.insert(
            asset_id.to_string(),
            VideoRing {
                textures,
                period_frames,
                // Rounded: a source rate is a nominal cadence, and a
                // 23.976 source is a 24 fps cadence with a pulldown
                // pattern (SPEC §18), not 23 frames per second.
                source_frame_rate,
                clip,
            },
        );
        true
    }

    /// SPEC §12.8.1 rule 3: once a frame, move each clip's window to where
    /// the draw path reads it and refill it from the read-ahead, without
    /// blocking. The View positions a clip it shows; the Preview positions a
    /// clip only the Preview shows; a clip on neither rests at its head's end,
    /// primed for the next take. `uncapped` lifts the per-frame upload budget
    /// (the settle seam only). Returns the window frames uploaded.
    fn pump_read_ahead(&mut self, frame: u64, uncapped: bool) -> ReadAheadPhases {
        let walk_started = Instant::now();
        let mut wanted: HashMap<String, u64> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        let mut shown: Vec<ShownVideo> = Vec::new();
        for bus in [Bus::View, Bus::Preview] {
            for bus_scene in self.scene_for(bus, frame) {
                let clock = bus_scene.clock(frame);
                shown.extend(ShownVideo::all(&bus_scene.scene, bus, clock));
            }
        }
        // An overlay's loop is streamed when its file was found (row 44).
        shown.extend(self.overlay_videos(frame));
        self.note_on_air(&shown);
        for ShownVideo {
            bus,
            asset_id,
            goes_round: looping,
            since: t0,
            ..
        } in shown
        {
            if wanted.contains_key(&asset_id) {
                continue;
            }
            let Some(ring) = self.video_rings.get(&asset_id) else {
                continue;
            };
            let Some(clip) = ring.clip.as_ref() else {
                continue;
            };
            // What the draw path shows, held last frame included, so a clip
            // held past its end keeps that frame resident.
            let rate = ring.source_frame_rate;
            if let Some(i) = clip.index_on(bus, looping, (frame, t0), (rate, self.house_rate)) {
                wanted.insert(asset_id.clone(), i);
                order.push(asset_id);
            }
        }
        // On-air clips spend the budget first; resting clips re-prime after.
        for id in self.video_rings.keys() {
            if !wanted.contains_key(id) {
                order.push(id.clone());
            }
        }
        let mut budget = if uncapped {
            usize::MAX
        } else {
            READ_AHEAD_UPLOADS_PER_FRAME
        };
        let stage_share =
            Duration::from_secs_f64(read_ahead_stage_share() / f64::from(self.house_rate.max(1)));
        let mut uploaded = 0;
        // What the View draws now, for a clip given up on below: only an item
        // on the View is reported (review4 step 8).
        let view_assets = self.video_assets_for(Bus::View, frame);
        let mut given_up: Vec<(String, u64, bool)> = Vec::new();
        // Read-ahead stage (a), log-only: where the read-ahead's time goes.
        let mut detail = ReadAheadPhases {
            walk: walk_started.elapsed(),
            ..Default::default()
        };
        let reclaim_started = Instant::now();
        self.uploads.reclaim(&self.gpu);
        detail.reclaim = reclaim_started.elapsed();
        let encoder_started = Instant::now();
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        detail.encoder = encoder_started.elapsed();
        // The copies the copy thread has finished: recorded into this frame's
        // encoder, which is submitted before the draw, so each frame is
        // resident from this frame on. A copy whose slot moved on (a re-take,
        // a reset, a reload) is abandoned and its buffer recycled.
        while let Ok(done) = self.copier.done.try_recv() {
            let live = self
                .video_rings
                .get_mut(&done.asset)
                .and_then(|r| r.clip.as_mut())
                .filter(|c| c.copying.get(done.slot).copied().flatten() == Some(done.index));
            match live {
                Some(clip) => {
                    let finishing = Instant::now();
                    let (unmap, record) = self.uploads.finish(
                        &mut enc,
                        done.buffer,
                        &clip.window[done.slot],
                        done.stride,
                    );
                    detail.stage += finishing.elapsed();
                    clip.copying[done.slot] = None;
                    clip.slot_frame[done.slot] = Some(done.index);
                    detail.stage_split.unmap += unmap;
                    detail.stage_split.record += record;
                    detail.copies_done += 1;
                    detail.copied_off_thread += done.copy;
                }
                None => self.uploads.recycle(done.buffer),
            }
        }
        for id in order {
            let Some(ring) = self.video_rings.get_mut(&id) else {
                continue;
            };
            let Some(clip) = ring.clip.as_mut() else {
                continue;
            };
            if clip.window.is_empty() {
                continue;
            }
            clip.base = wanted.get(&id).copied().unwrap_or(clip.head).max(clip.head);
            if clip.pending.as_ref().is_some_and(|f| f.index < clip.base) {
                clip.pending = None;
            }
            // The worker is sequential: restart it at the first missing frame
            // when it is past that frame (a re-take, a reset to the head), or
            // so far behind it that decoding the gap would only be discarded.
            // Its position is the frame held back, when one is.
            let on_air = wanted.contains_key(&id);
            let missing = match (clip.first_missing(), clip.normalized) {
                (None, Some(_)) if !on_air => {
                    // A dropped clip at rest, all it needs to begin in place:
                    // its decoder closes until a bus has it again.
                    clip.worker = None;
                    clip.pending = None;
                    continue;
                }
                // On a bus: open again at once, not when the window moves.
                (None, Some(_)) if clip.worker.is_none() && clip.window_end() < clip.length => {
                    Some(clip.window_end())
                }
                (m, _) => m,
            };
            if let Some(m) = missing {
                let restart = match clip.worker.as_ref() {
                    // A first start, or the window moved back before a stall
                    // (a re-take, a reset): a fresh start, retries anew.
                    None if clip.stalled_at.is_none_or(|s| m < s) => {
                        clip.retries = 0;
                        clip.failed = false;
                        clip.retry_at = None;
                        true
                    }
                    // Given up on: the View holds; nothing is respawned while
                    // the window moves forward (a thread a frame, otherwise).
                    None if clip.failed => false,
                    // A stall: retry on the backoff, at the first missing frame
                    // as it stands then.
                    None => clip.retry_at.is_some_and(|t| Instant::now() >= t),
                    Some(w) => {
                        let next = clip.pending.as_ref().map(|f| f.index).unwrap_or(w.next());
                        next > m || m > next + clip.window.len() as u64
                    }
                };
                if restart {
                    if clip.retry_at.take().is_some() {
                        self.state.clip_retries_total.fetch_add(1, Ordering::SeqCst);
                        tracing::warn!(asset = %id, frame = m, retry = clip.retries, "clip read-ahead: retrying the decoder at its first missing frame");
                    }
                    clip.pending = None;
                    clip.stalled_at = None;
                    clip.delivered = false;
                    let spawn_started = Instant::now();
                    clip.worker = Some(ReadAhead::spawn(
                        &id,
                        clip.path.clone(),
                        clip.normalized,
                        m,
                        clip.length,
                    ));
                    detail.spawn += spawn_started.elapsed();
                }
            }
            let mut served = false;
            while budget > 0 {
                let delivered = match clip.pending.take() {
                    Some(f) => Delivery::Frame(f),
                    None => match clip.worker.as_mut() {
                        Some(w) => {
                            let poll_started = Instant::now();
                            let polled = w.poll();
                            detail.poll += poll_started.elapsed();
                            polled
                        }
                        None => break,
                    },
                };
                match delivered {
                    Delivery::Frame(f) => {
                        let j = f.index;
                        if j < clip.base || clip.resident(j) || clip.in_flight(j) {
                            continue;
                        }
                        if !crate::gpu::fits(&clip.window[0], &f) {
                            tracing::error!(asset = %id, frame = j, width = f.width, height = f.height, "clip read-ahead: the file is not the one that was loaded");
                            clip.worker = None;
                            clip.failed = true;
                            clip.stalled_at = Some(j);
                            given_up.push((id.clone(), j, true));
                            break;
                        }
                        if j >= clip.window_end() {
                            clip.pending = Some(f);
                            break;
                        }
                        // The stage share spent: an on-air clip still takes
                        // its first upload of the frame, and any clip a frame
                        // its window needs soon; the rest waits for a later
                        // frame, held like one past the window.
                        if !uncapped
                            && detail.stage >= stage_share
                            && (served || !on_air)
                            && clip
                                .first_missing()
                                .is_none_or(|m| m >= clip.base + READ_AHEAD_URGENT_FRAMES)
                        {
                            clip.pending = Some(f);
                            break;
                        }
                        let s = clip.slot(j);
                        // A copy still in flight into this slot is for a frame
                        // the window has moved past (a re-take, a reset): it is
                        // abandoned, and its done recycles the buffer.
                        if clip.copying[s].is_some_and(|k| k != j) {
                            clip.copying[s] = None;
                        }
                        let stage_started = Instant::now();
                        let staging = self
                            .uploads
                            .begin(&self.gpu.device, crate::gpu::Block::of(&f));
                        let one_stage = stage_started.elapsed();
                        detail.stage += one_stage;
                        let Some(staging) = staging else {
                            // Every staging buffer is in flight: the frame
                            // waits for a later tick, held like one past the
                            // window.
                            clip.pending = Some(f);
                            budget = 0;
                            break;
                        };
                        // Stage (a3): summed, the slowest kept whole. The
                        // copy itself is the copy thread's (`copied_off_thread`).
                        detail.stage_split.create += staging.split.create;
                        detail.stage_split.map += staging.split.map;
                        detail.stage_max = detail.stage_max.max(one_stage);
                        detail.created += usize::from(staging.split.created);
                        detail.bytes += f.pixels.len() as u64;
                        // The slot is being rewritten: its old frame (passed by
                        // the draw, rule 3) leaves residency now, and `j`
                        // arrives when its copy is done (above, a later frame).
                        clip.slot_frame[s] = None;
                        clip.copying[s] = Some(j);
                        let job = CopyJob {
                            asset: id.clone(),
                            index: j,
                            slot: s,
                            staging,
                            frame: f,
                        };
                        if self.copier.jobs.send(job).is_err() {
                            tracing::error!(asset = %id, frame = j, "read-ahead: the copy thread is gone; the frame is not uploaded");
                            clip.copying[s] = None;
                        }
                        clip.delivered = true;
                        served = true;
                        budget -= 1;
                        uploaded += 1;
                    }
                    Delivery::Pending => break,
                    Delivery::Done => {
                        clip.worker = None;
                        let early = clip.first_missing();
                        // An early end (a decode failure or a file gone short):
                        // retry after a backoff; after the last, give up once.
                        if let Some(m) = early {
                            // A decoder that delivered a frame made progress:
                            // this is a new stall, retried anew.
                            if clip.delivered {
                                clip.retries = 0;
                            }
                            if !clip.failed {
                                if let Some(delay) = CLIP_RETRY_DELAYS.get(clip.retries) {
                                    clip.retries += 1;
                                    clip.retry_at = Some(Instant::now() + *delay);
                                } else {
                                    clip.failed = true;
                                    given_up.push((id.clone(), m, clip.path.exists()));
                                }
                            }
                        }
                        clip.stalled_at = early;
                        break;
                    }
                }
            }
        }
        // Before the frame's draw is submitted, so the draw samples the
        // uploaded frames.
        if self.uploads.has_staged() {
            let submit_started = Instant::now();
            self.gpu.queue.submit([enc.finish()]);
            detail.submit = submit_started.elapsed();
            self.uploads.submitted();
        } else {
            // Nothing staged: the encoder is dropped unsubmitted, timed with
            // its creation (stage (a2)).
            let drop_started = Instant::now();
            drop(enc);
            detail.encoder += drop_started.elapsed();
        }
        for (asset, at, file_exists) in given_up {
            self.clip_given_up(&asset, at, file_exists, frame, &view_assets);
        }
        detail.uploads = uploaded;
        detail
    }

    /// A clip given up on after its retries (review4 step 8, design (c),
    /// hold only). Counted always. If it is on the View: the item is reported
    /// `decodeError` with a `held` detail (the View keeps its last frame; the
    /// control plane marks it ERROR without raising the fallback), its end
    /// timer sends no `end`, and its audio fades out over 500 ms so sound does
    /// not run on under a frozen picture.
    fn clip_given_up(
        &self,
        asset: &str,
        at: u64,
        file_exists: bool,
        frame: u64,
        view_assets: &std::collections::BTreeSet<String>,
    ) {
        self.state
            .clip_failures_total
            .fetch_add(1, Ordering::SeqCst);
        let code = if file_exists {
            "E_CLIP_DECODE"
        } else {
            "E_CLIP_MISSING"
        };
        let item = self.state.view_item.locked().clone();
        // Two scenes are on the View while one goes over into the other: it is
        // the one that plays the clip (v0.4.46 row 80: the hand may hold them
        // there, and give back the one that goes).
        let going = self.state.transition.locked().clone();
        let from = going
            .filter(|t| !t.is_complete(frame))
            .and_then(|t| t.from_item);
        if let (Some(from), Some(to)) = (from, &item) {
            if &from != to && !self.item_plays(to, asset) && self.item_plays(&from, asset) {
                tracing::error!(asset, item = %from, frame = at, code, "clip given up on after its retries, in the scene that goes off the View");
                self.state.failed_items.locked().insert(from.clone());
                self.report_held(from, asset, at, code);
                return;
            }
        }
        let Some(item) = item.filter(|_| view_assets.contains(asset)) else {
            tracing::warn!(
                asset,
                frame = at,
                code,
                "clip given up on after its retries; not on the View, not reported"
            );
            return;
        };
        tracing::error!(asset, item = %item, frame = at, code, "clip given up on after its retries; the View holds its last frame");
        self.state.failed_items.locked().insert(item.clone());
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::TakeItem {
                item_ref: String::new(),
                sources: Vec::new(),
                t0: frame,
                mode: "follow".to_string(),
                ramp_ms: 500.0,
                crossfade_frames: 0,
                library_db: self.state.library_level_on_view(),
                mic_closed: self.state.mic_closed(),
            });
        self.report_held(item, asset, at, code);
    }

    fn report_held(&self, item: String, asset: &str, at: u64, code: &str) {
        self.state.item_events.locked().push((
            item,
            nbe_protocol::ItemEvent::DecodeError,
            Some(format!(
                "{} {code}: clip {asset} stopped decoding at source frame {at}; the View holds its last frame",
                nbe_protocol::HELD_DETAIL_PREFIX
            )),
        ));
    }

    /// `item`'s scene, as the show has it now, plays the video `asset`.
    fn item_plays(&self, item: &str, asset: &str) -> bool {
        let package = self.state.package.locked();
        let Some(index) = package.as_ref() else {
            return false;
        };
        let scene = index.resolve_at(Some(item), None);
        let plays = scene.pictures().into_iter().any(|(layer, _)| {
            matches!(&layer.source, crate::scene::LayerSource::Video { asset_id, .. } if asset_id == asset)
        });
        plays
    }

    /// Test and bench seam: pump the read-ahead, uncapped, until every clip's
    /// window is full and its decoder is held at the window's end (a frame
    /// past the window delivered and held back: occupancy, rule 3), or the
    /// decoder has finished; or `timeout` passes. A full window alone is not
    /// settled: a decoder still free to run would overwrite it. Settled also
    /// waits for the GPU to consume the staged uploads, so the next frame
    /// starts with every staging buffer free. Production never calls this: the
    /// tick pumps once a frame, within the frame's upload budget (SPEC §12.8.1
    /// rule 3).
    pub fn settle_read_ahead(&mut self, frame: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            self.pump_read_ahead(frame, true);
            let settled = self
                .video_rings
                .values()
                .filter_map(|r| r.clip.as_ref())
                .all(|c| {
                    c.window.is_empty()
                        || (c.first_missing().is_none()
                            && c.copying.iter().all(Option::is_none)
                            && (c.worker.is_none() || c.pending.is_some()))
                });
            if settled {
                self.uploads.reclaim_waiting(&self.gpu);
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// R47's diagnostic seam (tests and inspection only; production never
    /// calls it): every clip's window as it stands for source frame `j`, for
    /// a failure's message. It reads and changes nothing. Its slot texture is
    /// the window slot `j` lives in, so a test can read back the slot's own
    /// picture as well as the View's: a slot holding the wrong frame or no
    /// picture reads differently from a clip layer that drew nothing.
    pub fn clip_window_report(&self, j: u64) -> Vec<ClipWindowReport> {
        let mut out: Vec<ClipWindowReport> = self
            .video_rings
            .iter()
            .filter_map(|(id, ring)| {
                let c = ring.clip.as_ref()?;
                let slot = (j >= c.head && !c.window.is_empty()).then(|| c.slot(j));
                Some(ClipWindowReport {
                    asset_id: id.clone(),
                    head: c.head,
                    base: c.base,
                    window_len: c.window.len(),
                    frame: j,
                    resident: c.resident(j),
                    slot,
                    slot_frame: slot.and_then(|s| c.slot_frame[s]),
                    first_missing: c.first_missing(),
                    pending: c.pending.as_ref().map(|f| f.index),
                    worker_next: c.worker.as_ref().map(|w| w.next()),
                    last_presented: c.last_presented.get(),
                    slot_texture: slot.map(|s| c.window[s].clone()),
                })
            })
            .collect();
        out.sort_by(|a, b| a.asset_id.cmp(&b.asset_id));
        out
    }

    /// The video assets `bus` draws at `frame` — both sides of a transition
    /// in flight on the View. What "on air" means for rung 2.
    fn video_assets_for(&self, bus: Bus, frame: u64) -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        for bus_scene in self.scene_for(bus, frame) {
            for (layer, _) in bus_scene.scene.pictures() {
                if let crate::scene::LayerSource::Video { asset_id, .. } = &layer.source {
                    out.insert(asset_id.clone());
                }
            }
        }
        out
    }

    /// The loops resident in VRAM now (tests and the record).
    pub fn resident_loops(&self) -> std::collections::BTreeSet<String> {
        self.video_rings.keys().cloned().collect()
    }

    /// The clips a decoder is open for now (tests and the record).
    pub fn clips_decoding(&self) -> usize {
        let clips = self.video_rings.values().filter_map(|r| r.clip.as_ref());
        clips.filter(|c| c.worker.is_some()).count()
    }

    /// Rung 2: shed the ring of every loop NOT feeding the View at `frame`.
    /// The View's loops are excluded first, so the invariant — no eviction
    /// can freeze what is on air (§10.5) — holds by construction here, and
    /// is guarded by `the_on_air_loop_is_never_shed_and_the_view_keeps_its_cadence`.
    fn shed_off_air_loops(&mut self, frame: u64) {
        let on_air = self.video_assets_for(Bus::View, frame);
        let off_air: Vec<String> = self
            .video_rings
            .keys()
            .filter(|a| !on_air.contains(*a))
            .cloned()
            .collect();
        for asset_id in off_air {
            self.video_rings.remove(&asset_id);
            self.state.loops_shed_total.fetch_add(1, Ordering::SeqCst);
            tracing::warn!(asset = %asset_id, frame, "ladder rung 2: off-air loop cache shed");
            self.loop_cache_events
                .push(LoopCacheEvent::Shed { frame, asset_id });
        }
    }

    /// Re-upload every loop `bus` needs at `frame` that is not resident.
    fn reacquire_for(&mut self, bus: Bus, frame: u64, reason: &'static str) {
        for asset_id in self.video_assets_for(bus, frame) {
            if self.video_rings.contains_key(&asset_id) || !self.upload_ring(&asset_id) {
                continue;
            }
            self.state
                .loops_reacquired_total
                .fetch_add(1, Ordering::SeqCst);
            tracing::info!(asset = %asset_id, frame, reason, "loop cache re-acquired");
            self.loop_cache_events.push(LoopCacheEvent::Reacquired {
                frame,
                asset_id,
                reason,
            });
        }
    }

    /// Render one master-clock frame on both buses.
    ///
    /// The View renders unconditionally — including while the clock is
    /// STOPPED, where the engine still owes the operator a picture.
    pub fn render_frame(&mut self, frame: u64, deadline: Option<Duration>) -> FrameReport {
        let mut phases = RenderPhases::default();
        // One poller (2026-11-24): the device's one poll a frame, here, on
        // this thread. It fires the completion flags of finished View draws
        // (`queue.on_submitted_work_done`) that the record and stream threads
        // wait on. Non-blocking. `reclaim` skips its own poll with no upload
        // in flight, so without this a static scene's flags fired only when a
        // later submit happened to triage the finished work: on CI's slow GPU,
        // too late for the waiters, which then polled the device themselves
        // (#225's first CI run: 116 lock acquires by `nbe-record`).
        //
        // Only while a thread waits on a draw (2026-11-29): with nobody
        // waiting the poll fired no flag anyone needed, and on CI one held this
        // thread 40.5 ms ([CI-read], #241's dress, step 5, before any take).
        // The heartbeat advances every frame either way.
        use std::sync::atomic::Ordering;
        if self.poll_sync.waiters.load(Ordering::Acquire) > 0 {
            let poll_started = Instant::now();
            let _ = self.gpu.device.poll(wgpu::PollType::Poll);
            phases.poll = poll_started.elapsed();
            self.poll_sync.polls.fetch_add(1, Ordering::Release);
        }
        self.poll_sync.frames.fetch_add(1, Ordering::Release);
        self.view_submission = None;
        self.view_done = None;
        self.preview_submission = None;
        self.preview_done = None;
        let sync_started = Instant::now();
        self.sync_package();
        self.take_landings();
        phases.sync = sync_started.elapsed();

        let rung = self.state.rung();
        // The View always has its loops: a take of a shed loop re-acquires it
        // here, before the View draws (rung 2 never sheds what is on air, so
        // this only ever re-uploads a loop that was off air when it was shed).
        let reacquire_started = Instant::now();
        self.reacquire_for(Bus::View, frame, "take");
        if rung >= Rung::LoopsShed {
            self.shed_off_air_loops(frame);
        }
        phases.reacquire = reacquire_started.elapsed();
        phases.live_resync = self.check_live_loss(frame);
        let read_ahead_started = Instant::now();
        let read_ahead_cpu = thread_cpu_time();
        phases.read_ahead_detail = self.pump_read_ahead(frame, false);
        let read_ahead_uploads = phases.read_ahead_detail.uploads;
        let read_ahead = read_ahead_started.elapsed();
        phases.read_ahead = read_ahead;
        phases.cpu.read_ahead = thread_cpu_time().saturating_sub(read_ahead_cpu);

        let preview_due = match rung {
            Rung::Nominal => true,
            Rung::PreviewHalfRate | Rung::LoopsShed => frame.is_multiple_of(2),
        };
        let started = Instant::now();
        let view_cpu = thread_cpu_time();
        if let Some(d) = self.injected_view_delay {
            crate::stood_still::work(d);
        }
        let view = self.render_bus(Bus::View, frame, &mut phases.view);
        phases.cpu.view = thread_cpu_time().saturating_sub(view_cpu);
        let view_drew = view.is_ok();
        match view {
            Ok(submission) => {
                self.view_submission = Some(submission);
                // One poller: the completion is signalled by this thread's
                // own poll, at the next frame's `reclaim`, so the record and
                // stream threads need not poll the device (2026-11-24).
                let done = std::sync::Arc::new(crate::record::DrawDoneFlag::default());
                let signal = done.clone();
                self.gpu.queue.on_submitted_work_done(move || signal.set());
                self.view_done = Some(done);
                // Recovery is worth exactly one line too.
                if self.view_failing {
                    tracing::info!(frame, "view render recovered");
                    self.view_failing = false;
                }
                self.draw_again();
            }
            Err(e) => {
                // Log once per fault episode: a persistent failure at frame
                // rate buries every other line in the log.
                if !self.view_failing {
                    tracing::error!(err = %e, frame, "view render failed; engaging fallback");
                    self.view_failing = true;
                }
                let draw = crate::state::FallbackSource::Draw;
                if !self.state.fallback_held_by(draw) {
                    self.state.engage_fallback(draw);
                    let longer = self.slate_for.saturating_mul(2);
                    self.slate_for = longer.clamp(DRAW_AGAIN, 30 * DRAW_AGAIN);
                }
                self.slate_left = self.slate_for;
            }
        }
        let elapsed = started.elapsed();
        // When the View's submission went to the GPU: the frame's drop is
        // judged by it, not by when render_frame returns (2026-11-29).
        let view_submitted_at = Instant::now();
        // The board's View thumbnail (off unless NBE_VIEW_THUMBS): a copy and
        // a map request, never a wait; after the View's submission is
        // stamped, so the drop judgement never waits on it. It reads
        // wherever the View drew (a zero-copy surface is BGRA; the thumbnail
        // swaps it back).
        if view_drew {
            if let Some(thumbs) = self.view_thumbs.as_mut() {
                let target = match &self.view_surface {
                    Some(s) => s.texture(),
                    None => &self.targets.view,
                };
                thumbs.after_draw(&self.gpu, target, frame);
            }
        }

        // The Preview AFTER the View (2026-11-29). It was drawn first, so a
        // Preview stall delayed the View's submit and cost a View frame
        // ([CI-read]: main e3d164b's dress, frame 207: preview_finish_ms 32.9
        // of render_ms 34.1, 1.7 ms CPU; #236's dress, preview_encode_ms 32.9).
        // SPEC §10.5: the Preview may degrade, the View may not.
        // Preview re-prerolls its loops only once rung 2 has cleared; under
        // rung 2 it draws without them (the preview may degrade; the View
        // may not).
        if preview_due && rung < Rung::LoopsShed {
            self.reacquire_for(Bus::Preview, frame, "preroll");
        }

        // Never allowed to affect the View: its failure is counted and
        // swallowed here (SPEC §10.2 — preview misses are logged,
        // never counted as dropped frames).
        let mut preview_failed = false;
        if preview_due {
            if let Some(d) = self.injected_preview_delay {
                std::thread::sleep(d);
            }
            let preview_cpu = thread_cpu_time();
            let preview = self.render_bus(Bus::Preview, frame, &mut phases.preview);
            // The Preview publish (v0.4.42 row 6): its encoder waits on this
            // draw, as the stream's waits on the View's.
            if let (Ok(submission), Some(_)) = (preview.as_ref(), self.preview_surface.as_ref()) {
                self.preview_submission = Some(submission.clone());
                let done = std::sync::Arc::new(crate::record::DrawDoneFlag::default());
                let signal = done.clone();
                self.gpu.queue.on_submitted_work_done(move || signal.set());
                self.preview_done = Some(done);
            }
            // The board's thumbnail (off unless NBE_PREVIEW_THUMBS): a copy
            // and a map request, never a wait; inside the Preview's own time.
            // It reads wherever the Preview drew (a publish surface is BGRA;
            // the thumbnail swaps it back).
            if preview.is_ok() {
                if let Some(thumbs) = self.thumbs.as_mut() {
                    let target = match &self.preview_surface {
                        Some(s) => s.texture(),
                        None => &self.targets.preview,
                    };
                    thumbs.after_draw(&self.gpu, target, frame);
                }
            }
            phases.cpu.preview = thread_cpu_time().saturating_sub(preview_cpu);
            if let Err(e) = preview {
                preview_failed = true;
                self.state.preview_missed.fetch_add(1, Ordering::SeqCst);
                tracing::warn!(err = %e, frame, "preview render missed (View unaffected)");
            }
        }

        // Step 3: the watchdog hears the measured lateness — never a
        // constant (§10.3, unchanged). A dropped frame is the loop's to count
        // against the master clock, not this render's duration (§10.2, the
        // user's ruling of 2026-10-28: `tick.rs`).
        let mut view_stood_still = Duration::ZERO;
        let view_late_by = match deadline {
            Some(budget) if elapsed > budget => {
                let late = elapsed - budget;
                // Not the time in which the whole engine stood still, this
                // frame with it (§10.3; v0.4.46 row 43).
                view_stood_still = crate::stood_still::between(started, started + elapsed);
                let own = late.saturating_sub(view_stood_still);
                let frames_missed = (own.as_secs_f64() / budget.as_secs_f64()).ceil() as u64;
                self.watchdog.report_frame(frames_missed.max(1), budget);
                Some(late)
            }
            _ => {
                self.watchdog
                    .report_frame(0, deadline.unwrap_or(crate::watchdog::TICK));
                None
            }
        };
        self.update_rung(view_late_by.is_some());

        FrameReport {
            frame,
            phases,
            rendered_preview: preview_due && !preview_failed,
            view_late_by,
            view_stood_still,
            preview_failed,
            read_ahead,
            read_ahead_uploads,
            view_submitted_at: Some(view_submitted_at),
        }
    }

    /// A View frame was drawn. Under the slate of one that could not be, the
    /// View itself is tried again after a while, each time after twice as long
    /// (v0.4.46 row 73): what failed once may never again, and nobody should
    /// have to notice to get the show back.
    fn draw_again(&mut self) {
        if !self
            .state
            .fallback_held_by(crate::state::FallbackSource::Draw)
        {
            // Drawn for as long as it was last under the slate: it is well.
            self.slate_left = self.slate_left.saturating_sub(1);
            if self.slate_left == 0 {
                self.slate_for = 0;
            }
            return;
        }
        self.slate_left = self.slate_left.saturating_sub(1);
        if self.slate_left == 0 {
            self.slate_left = self.slate_for;
            self.state
                .release_fallback(crate::state::FallbackSource::Draw);
        }
    }

    /// Degradation ladder: preview yields first, the View never does.
    ///
    /// A ladder, in order (§10.5, AC-27): rung 1 after `RUNG1_AFTER_LATE`
    /// consecutive late frames; rung 2 only FROM rung 1, after
    /// `RUNG2_AFTER_LATE` further late frames while rung 1 was in force — it
    /// did not relieve the pressure. `RESTORE_AFTER_ON_TIME` consecutive
    /// on-time frames restore nominal.
    fn update_rung(&mut self, late: bool) {
        if late {
            self.consecutive_late += 1;
            self.consecutive_on_time = 0;
            match self.state.rung() {
                Rung::Nominal if self.consecutive_late >= RUNG1_AFTER_LATE => {
                    self.state.set_rung(Rung::PreviewHalfRate);
                    self.late_at_rung1 = 0;
                }
                Rung::PreviewHalfRate => {
                    self.late_at_rung1 += 1;
                    if self.late_at_rung1 >= RUNG2_AFTER_LATE {
                        self.state.set_rung(Rung::LoopsShed);
                    }
                }
                _ => {}
            }
        } else {
            self.consecutive_on_time += 1;
            self.consecutive_late = 0;
            if self.consecutive_on_time >= RESTORE_AFTER_ON_TIME {
                self.state.set_rung(Rung::Nominal);
                self.late_at_rung1 = 0;
            }
        }
    }

    /// Resolve what a bus shows this frame, as (scene, alpha) pairs drawn in
    /// order. A running mix contributes two entries.
    ///
    /// The bus inputs are read once into a `FrameSnapshot` before the package
    /// is touched: taking four locks across a frame invited a torn read the
    /// moment decode threads started writing to the same state.
    pub fn scene_for(&self, bus: Bus, frame: u64) -> Vec<BusScene> {
        let mut out = self.transition_scenes_for(bus, frame);
        // v0.4.43 row 2: a sting plays over the transition's output, below
        // the overlays (§7.10: `View = overlay(transition(A, B))`), on the
        // View only. It is emitted here, not drawn aside, so the read-ahead
        // streams its clip as it streams any clip on air.
        if bus == Bus::View {
            if let Some(sting) = self.sting_scene(frame) {
                out.push(sting);
            }
        }
        out
    }

    /// The sting over the View at `frame`, while its clip runs: full frame,
    /// its own clock from its first frame. Past its last frame, nothing (a
    /// sting does not hold its last frame, as a clip item does).
    fn sting_scene(&self, frame: u64) -> Option<BusScene> {
        let sting = self.state.sting.locked().clone()?;
        let ring = self.video_rings.get(&sting.asset_id)?;
        let clip = ring.clip.as_ref()?;
        crate::decode::clip_source_index(
            frame,
            sting.start_frame,
            clip.length,
            ring.source_frame_rate,
            self.house_rate,
        )?;
        Some(BusScene {
            scene: ResolvedScene {
                layers: vec![Layer {
                    source: LayerSource::Video {
                        asset_id: sting.asset_id,
                        looping: false,
                        play: Play::default(),
                    },
                    rect: crate::scene::FULL_RECT,
                    crop: crate::scene::FULL_RECT,
                    key: None,
                    effects: Effects::NONE,
                    opacity: 1.0,
                    z: 0,
                    out_after: None,
                    frame: None,
                }],
            },
            alpha: 1.0,
            t0: sting.start_frame,
            clip_t0: sting.start_frame,
            held: 0,
            clip: None,
            mask: None,
        })
    }

    /// What the transition puts on a bus at `frame` (`scene_for`'s first
    /// part: the View's item or its transition, or the Preview's item).
    fn transition_scenes_for(&self, bus: Bus, frame: u64) -> Vec<BusScene> {
        let snapshot = self.state.frame_snapshot();
        let at = Some(frame);
        let index = self.state.package.locked();
        let Some(index) = index.as_ref() else {
            return Vec::new();
        };
        if bus == Bus::Preview {
            // Preview has its own `t0` — the frame its item was armed. Pinning
            // it to 0 made an armed clip preview as black once the master clock
            // passed the clip's own length.
            let t0 = snapshot.preview_item_start_frame;
            let clip_t0 = snapshot.preview_cue.clip_t0(t0, frame);
            return vec![BusScene {
                scene: index.resolve_at(snapshot.preview_item.as_deref(), at),
                alpha: 1.0,
                t0,
                clip_t0,
                held: clip_t0 - t0,
                clip: None,
                mask: None,
            }];
        }
        match snapshot.transition {
            // Before the boundary the transition was issued for, the outgoing
            // item is still what is on air: no transition begins mid-frame.
            Some(t) if frame < t.start_frame => {
                vec![BusScene {
                    scene: index.resolve_at(t.from_item.as_deref(), at),
                    alpha: 1.0,
                    t0: t.from_t0(frame),
                    clip_t0: t.from_t0(frame),
                    held: t.from_held(frame),
                    clip: None,
                    mask: None,
                }]
            }
            // A move (v0.4.46 row 18): each element where it is on its way,
            // bottom-up (`scene::move_between`), each on its own item's
            // clock: an element only in the outgoing scene reads the
            // outgoing item's, every other the incoming item's.
            Some(t) if t.kind == crate::scene::TransitionKind::Move && !t.is_complete(frame) => {
                let from = index.resolve_identified(t.from_item.as_deref(), at);
                let to = index.resolve_identified(Some(&t.to_item), at);
                crate::scene::move_between(&from, &to, t.progress(frame), t.easing)
                    .into_iter()
                    .map(|(layer, side)| {
                        let t0 = t.move_t0(side, frame);
                        let held = match side {
                            crate::scene::MoveSide::From => t.from_held(frame),
                            crate::scene::MoveSide::To => 0,
                        };
                        BusScene {
                            scene: ResolvedScene {
                                layers: vec![layer],
                            },
                            alpha: 1.0,
                            t0,
                            clip_t0: t0,
                            held,
                            clip: None,
                            mask: None,
                        }
                    })
                    .collect()
            }
            // A slide or a swipe (v0.4.46 row 20): each scene whole, drawn
            // where it is on its way (`scene::slide_offsets`), each on its own
            // item's clock. A swipe's outgoing scene stays where it is.
            Some(t)
                if matches!(
                    t.kind,
                    crate::scene::TransitionKind::Slide | crate::scene::TransitionKind::Swipe
                ) && !t.is_complete(frame) =>
            {
                let (outgoing, incoming) =
                    crate::scene::slide_offsets(t.kind, t.direction, t.easing, t.progress(frame));
                // A scene that travels is a frame that travels: black where
                // nothing of it is, and none of it reaches past its edge.
                let its = |[x, y]: [f32; 2]| Some([x, y, x + 1.0, y + 1.0]);
                let mut out = Vec::new();
                if let Some(from) = t.from_item.as_deref() {
                    out.push(BusScene {
                        scene: crate::scene::shifted(
                            index.resolve_at(Some(from), at),
                            outgoing.unwrap_or([0.0, 0.0]),
                        ),
                        alpha: 1.0,
                        t0: t.from_t0(frame),
                        clip_t0: t.from_t0(frame),
                        held: t.from_held(frame),
                        clip: outgoing.and_then(its),
                        mask: None,
                    });
                }
                out.push(BusScene {
                    scene: crate::scene::shifted(index.resolve_at(Some(&t.to_item), at), incoming),
                    alpha: 1.0,
                    t0: t.start_frame,
                    clip_t0: t.start_frame,
                    held: 0,
                    clip: its(incoming),
                    mask: None,
                });
                out
            }
            // A dip (v0.4.46 row 20): the colour over the outgoing scene, up
            // to whole at the middle; then the incoming scene over the
            // colour (`scene::dip_alphas`). What the colour covers whole is
            // not drawn.
            Some(t) if t.kind == crate::scene::TransitionKind::Dip && !t.is_complete(frame) => {
                let (colour, incoming) = crate::scene::dip_alphas(t.progress(frame));
                let mut out = Vec::new();
                if colour < 1.0 {
                    if let Some(from) = t.from_item.as_deref() {
                        out.push(BusScene {
                            scene: index.resolve_at(Some(from), at),
                            alpha: 1.0,
                            t0: t.from_t0(frame),
                            clip_t0: t.from_t0(frame),
                            held: t.from_held(frame),
                            clip: None,
                            mask: None,
                        });
                    }
                }
                if colour > 0.0 {
                    out.push(BusScene {
                        scene: crate::scene::solid_scene(t.color),
                        alpha: colour,
                        t0: t.start_frame,
                        clip_t0: t.start_frame,
                        held: 0,
                        clip: None,
                        mask: None,
                    });
                }
                if incoming > 0.0 {
                    out.push(BusScene {
                        scene: index.resolve_at(Some(&t.to_item), at),
                        alpha: incoming,
                        t0: t.start_frame,
                        clip_t0: t.start_frame,
                        held: 0,
                        clip: None,
                        mask: None,
                    });
                }
                out
            }
            // A mix, or a wipe (v0.4.43 row 1): the same layering; only how
            // the incoming item draws differs (`Transition::incoming_at`: a
            // mix's alpha over the whole frame, a wipe's whole item over the
            // part its edge has revealed).
            Some(t) if t.kind.is_timed() && !t.is_complete(frame) => {
                let (alpha, clip, mask) = t.incoming_at(frame);
                let mut out = Vec::new();
                if let Some(u) = t.underlay.as_ref() {
                    // Mid-mix interrupt: the frozen layers composite beneath
                    // the new to_item at its fresh α, so frame S_new shows
                    // exactly what frame S_new−1 showed plus C@0. Flat by
                    // construction (see `scene::Underlay`): emit bottom-up,
                    // each layer with its own t0 (§12.1) — the same clocks an
                    // ordinary mix reads.
                    for f in &u.layers {
                        out.push(BusScene {
                            scene: index.resolve_at(Some(&f.item), at),
                            alpha: f.alpha,
                            t0: f.t0,
                            clip_t0: f.t0,
                            held: 0,
                            clip: f.clip,
                            mask: f.mask.clone(),
                        });
                    }
                } else if let Some(from) = t.from_item.as_deref() {
                    // The outgoing scene keeps reading from its own start.
                    out.push(BusScene {
                        scene: index.resolve_at(Some(from), at),
                        alpha: 1.0,
                        t0: t.from_t0(frame),
                        clip_t0: t.from_t0(frame),
                        held: t.from_held(frame),
                        clip: None,
                        mask: None,
                    });
                }
                out.push(BusScene {
                    scene: index.resolve_at(Some(&t.to_item), at),
                    alpha,
                    t0: t.start_frame,
                    clip_t0: t.start_frame,
                    held: 0,
                    clip,
                    mask,
                });
                out
            }
            _ => {
                // `item.stop` (SPEC §16.4): the stopped item holds the picture
                // it showed at the stop. Sliding its `t0` forward with the
                // master clock keeps every source index (§12.1: a function of
                // `frame - t0`) where it was at the stop frame.
                let mut held = 0;
                if let Some((item, at)) = self.state.view_hold.locked().as_ref() {
                    if snapshot.view_item.as_deref() == Some(item.as_str()) {
                        held = frame.saturating_sub(*at);
                    }
                }
                let t0 = snapshot.view_item_start_frame + held;
                vec![BusScene {
                    scene: index.resolve_at(snapshot.view_item.as_deref(), at),
                    alpha: 1.0,
                    t0,
                    clip_t0: t0,
                    held,
                    clip: None,
                    mask: None,
                }]
            }
        }
    }

    /// The texture the View draws into this frame: the loaned surface if one
    /// is in place, the built-in target otherwise.
    ///
    /// One answer to "what is the View", used by the draw, the readback and
    /// every layout calculation that asks the View its size, so those cannot disagree.
    /// Test seam: the video assets with a ring resident on the GPU, sorted.
    /// A loaded clip that draws nothing is either absent from the video
    /// library, or in it with no ring here, or ringed and still undrawn; the
    /// tests' diagnoses read this to tell which (the loaded-clip-black
    /// sightings, 2026-11-23/24). Production never calls it.
    #[doc(hidden)]
    pub fn resident_video_assets(&self) -> Vec<String> {
        let mut assets: Vec<String> = self.video_rings.keys().cloned().collect();
        assets.sort();
        assets
    }

    pub fn view_target(&self) -> &wgpu::Texture {
        match &self.view_surface {
            Some(s) => s.texture(),
            None => &self.targets.view,
        }
    }

    /// R31: the submission that drew this frame's View, when it drew. The
    /// zero-copy tap waits on it before the encoder reads the surface: the
    /// GPU completes a submission after `submit` returns, and an encoder that
    /// reads first records the picture the surface held before.
    pub fn view_submission(&self) -> Option<wgpu::SubmissionIndex> {
        self.view_submission.clone()
    }

    /// The flag `view_submission`'s completion sets (one poller, 2026-11-24).
    pub fn view_done(&self) -> Option<std::sync::Arc<crate::record::DrawDoneFlag>> {
        self.view_done.clone()
    }

    /// The render thread's poll count (one poller, 2026-11-24).
    pub fn poll_sync(&self) -> std::sync::Arc<crate::record::PollSync> {
        self.poll_sync.clone()
    }

    /// Point the View at a shared surface for the next frame, or back at the
    /// built-in target with `None`.
    ///
    /// **Dimensions are asserted here and the swap fails loudly on mismatch.**
    /// This is the carried obligation the memo's Q2 GO was conditional on:
    /// `targets.view` is allocated at `VIEW_W x VIEW_H`, and a differently
    /// shaped substitute would not error — it would hand every consumer a
    /// buffer of the wrong shape, including `readback_view` and therefore every
    /// golden-frame suite, which would read wrong-shaped pixels as content.
    pub fn set_view_surface(
        &mut self,
        surface: Option<Arc<nbe_decode::zerocopy::SharedSurface>>,
    ) -> anyhow::Result<()> {
        if let Some(s) = &surface {
            let (w, h) = s.dimensions();
            let (vw, vh) = (self.targets.view.width(), self.targets.view.height());
            if (w, h) != (vw, vh) {
                anyhow::bail!(
                    "E_NO_ZEROCOPY: record surface is {w}x{h} but the View is {vw}x{vh}; \
                     refusing to retarget"
                );
            }
        }
        self.view_surface = surface;
        Ok(())
    }

    /// SPEC §9.6 (v0.4.22 row 1): draw the clean feed this frame, into
    /// `surface` (a zero-copy clean take's pool loan) or, with none, into the
    /// built-in `targets.clean`. Off draws nothing beyond the View.
    pub fn set_clean_feed(
        &mut self,
        on: bool,
        surface: Option<Arc<nbe_decode::zerocopy::SharedSurface>>,
    ) -> anyhow::Result<()> {
        if let Some(s) = &surface {
            let (w, h) = s.dimensions();
            let (vw, vh) = (self.targets.view.width(), self.targets.view.height());
            if (w, h) != (vw, vh) {
                anyhow::bail!(
                    "E_NO_ZEROCOPY: clean surface is {w}x{h} but the View is {vw}x{vh}; \
                     refusing to retarget"
                );
            }
        }
        self.clean_feed = on;
        self.clean_surface = if on { surface } else { None };
        Ok(())
    }

    /// SPEC §9.8 (v0.4.46 row 51): draw the View once more this frame, into
    /// `surface`, for the camera other programs show; `None`: not this frame.
    pub fn set_webcam_surface(
        &mut self,
        surface: Option<Arc<nbe_decode::zerocopy::SharedSurface>>,
    ) {
        self.webcam_surface = surface;
    }

    /// Whether this frame draws the clean feed.
    pub fn clean_feed(&self) -> bool {
        self.clean_feed
    }

    /// SPEC §9.6.4 (v0.4.42 row 6): point the Preview at the publish's pool
    /// surface for the next frame, or back at the built-in target with
    /// `None`. Dimensions are asserted, as the View's are.
    pub fn set_preview_surface(
        &mut self,
        surface: Option<Arc<nbe_decode::zerocopy::SharedSurface>>,
    ) -> anyhow::Result<()> {
        if let Some(s) = &surface {
            let (w, h) = s.dimensions();
            let (pw, ph) = (self.targets.preview.width(), self.targets.preview.height());
            if (w, h) != (pw, ph) {
                anyhow::bail!(
                    "E_NO_ZEROCOPY: publish surface is {w}x{h} but the Preview is {pw}x{ph}; \
                     refusing to retarget"
                );
            }
        }
        self.preview_surface = surface;
        Ok(())
    }

    /// Where the Preview draws this frame.
    pub fn preview_target(&self) -> &wgpu::Texture {
        match &self.preview_surface {
            Some(s) => s.texture(),
            None => &self.targets.preview,
        }
    }

    /// This frame's Preview draw into a loaned surface, when it drew there.
    pub fn preview_submission(&self) -> Option<wgpu::SubmissionIndex> {
        self.preview_submission.clone()
    }

    /// The flag `preview_submission`'s completion sets.
    pub fn preview_done(&self) -> Option<std::sync::Arc<crate::record::DrawDoneFlag>> {
        self.preview_done.clone()
    }

    /// The clean feed's target this frame (the loaned surface, else the
    /// built-in one).
    pub fn clean_target(&self) -> &wgpu::Texture {
        match &self.clean_surface {
            Some(s) => s.texture(),
            None => &self.targets.clean,
        }
    }

    /// The clean feed's pixels, as `readback_view` reads the View's: a CPU
    /// clean take's record frame.
    pub async fn readback_clean(&self) -> Vec<u8> {
        self.try_readback_clean()
            .await
            .expect("readback: the clean feed's copy was mapped")
    }

    /// `readback_clean`, an error and never a panic when the copy is not
    /// mapped: the record path's call (SPEC v0.4.44 row 10).
    pub async fn try_readback_clean(&self) -> Result<Vec<u8>, crate::gpu::ReadbackError> {
        let target = self.clean_target();
        let bgra = target.format() == wgpu::TextureFormat::Bgra8Unorm;
        let mut px = self.gpu.try_readback_rgba(target).await?;
        if bgra {
            for p in px.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
            }
        }
        Ok(px)
    }

    fn render_bus(
        &self,
        bus: Bus,
        frame: u64,
        phases: &mut BusPhases,
    ) -> anyhow::Result<wgpu::SubmissionIndex> {
        let build_started = Instant::now();
        if bus == Bus::Preview && self.fail_preview {
            anyhow::bail!("injected preview failure");
        }
        if bus == Bus::View && self.fail_view {
            anyhow::bail!("injected view failure");
        }
        let target = match bus {
            Bus::View => self.view_target(),
            Bus::Preview => self.preview_target(),
        };
        // §7.10 / FTB-above-DSK: the fallback slate composites ABOVE the
        // overlay level. Under fallback no overlay draws reach the View — the
        // `else` branch (scene + overlay_draws) is skipped entirely, so a
        // fallback frame contains no overlay pixels. Overlay runtimes are NOT
        // cleared: recovery restores the pre-fallback on-air set. Animation
        // alpha stays a pure function of the master clock throughout;
        // housekeeping drops (completed exits) defer to the first
        // non-fallback frame because overlay_draws — the only place that
        // drops — does not run while the slate is up.
        let show_fallback = bus == Bus::View && self.state.fallback_active();

        self.state.slides.locked().frame(bus, frame);
        let mut draws = Draws::default();
        let mut clean_len = 0usize;
        if show_fallback {
            draws.list.push(Draw::new(
                self.fallback_tex.clone(),
                LayerUniform {
                    luma: COMPOSED,
                    ..LayerUniform::plain([1.0, 1.0, 1.0, 1.0], crate::scene::FULL_RECT)
                },
            ));
        } else {
            for bus_scene in self.scene_for(bus, frame) {
                self.push_scene(bus, &bus_scene, frame, &mut draws);
            }
            // §7.10: `View = overlay(transition(A, B))`. Overlay elements
            // composite after the transition output, every frame, and only on
            // the View bus (v0.4.17 row 1: overlays composite on the View
            // only).
            if bus == Bus::View {
                // SPEC §9.6 (v0.4.22 row 1): the clean feed is everything
                // drawn before this point.
                clean_len = draws.list.len();
                self.overlay_draws(frame, &mut draws);
                self.graphic_draws(frame, &mut draws);
            }
        }
        // The slate's frame has no overlay stage: the clean feed is all of it.
        if show_fallback {
            clean_len = draws.list.len();
        }
        // SPEC §7.16 (v0.4.20 row 1): the View's last stage, above the scene,
        // the overlays, the graphics and the fallback slate. A black quad at
        // the fade's level; nothing is drawn while the View is clear.
        let mut ftb_draw = None;
        if bus == Bus::View {
            let level = self.state.ftb_level(frame);
            if level > 0.0 {
                let quad = Draw::new(
                    self.white.clone(),
                    LayerUniform::plain([0.0, 0.0, 0.0, level], crate::scene::FULL_RECT),
                );
                ftb_draw = Some(quad.clone());
                draws.list.push(quad);
            }
        }

        // The clean feed (SPEC §9.6, v0.4.22 row 1): the scene stage (or the
        // slate) and the fade, without the overlays and graphics between
        // them. The fade is the program's, not a graphic: a faded View
        // records black on the clean feed too.
        let clean_draws: Option<Vec<Draw>> = (bus == Bus::View && self.clean_feed).then(|| {
            let mut c: Vec<_> = draws.list[..clean_len].to_vec();
            c.extend(ftb_draw);
            c
        });
        phases.build = build_started.elapsed();
        let encode_started = Instant::now();
        let encode_cpu = thread_cpu_time();
        // Step 11 (log-only): each call timed into the split.
        let split = &mut phases.split;
        let t = Instant::now();
        let mut enc = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        split.encoder = t.elapsed();
        // An empty scene is black — a defined picture (a test may colour
        // the Preview's).
        let clear = match (bus, self.preview_clear) {
            (Bus::Preview, Some(c)) => c,
            _ => wgpu::Color::BLACK,
        };
        // What is drawn together first, for all that is drawn after it here.
        let canvases = self.canvases.borrow();
        for (canvas, pictures) in canvases.iter().zip(&draws.first) {
            self.encode_composite(
                &mut enc,
                canvas.of(bus),
                pictures,
                &canvas.uniforms,
                wgpu::Color::TRANSPARENT,
                split,
                &mut phases.cpu,
            );
        }
        self.encode_composite(
            &mut enc,
            target,
            &draws.list,
            &self.uniforms,
            clear,
            split,
            &mut phases.cpu,
        );
        // The clean feed, in the same submission: the View's `DrawDone`
        // covers it, so the record thread waits on nothing new (one poller).
        if let Some(clean) = &clean_draws {
            self.encode_composite(
                &mut enc,
                self.clean_target(),
                clean,
                &self.uniforms_clean,
                wgpu::Color::BLACK,
                split,
                &mut phases.cpu,
            );
        }
        // The camera's picture is the finished View, whichever of the two
        // formats it was drawn in, and in the same submission too.
        if let (Bus::View, Some(s)) = (bus, &self.webcam_surface) {
            let whole = LayerUniform::plain([1.0, 1.0, 1.0, 1.0], crate::scene::FULL_RECT);
            self.encode_composite(
                &mut enc,
                s.texture(),
                &[Draw::new(target.clone(), whole)],
                &self.uniforms_webcam,
                wgpu::Color::BLACK,
                split,
                &mut phases.cpu,
            );
        }
        phases.encode = encode_started.elapsed();
        let finish_cpu = thread_cpu_time();
        phases.cpu.encode = finish_cpu.saturating_sub(encode_cpu);
        let finish_started = Instant::now();
        let commands = enc.finish();
        phases.finish = finish_started.elapsed();
        let submit_cpu = thread_cpu_time();
        phases.cpu.finish = submit_cpu.saturating_sub(finish_cpu);
        let submit_started = Instant::now();
        let submission = self.gpu.queue.submit([commands]);
        phases.submit = submit_started.elapsed();
        phases.cpu.submit = thread_cpu_time().saturating_sub(submit_cpu);
        Ok(submission)
    }

    /// One composite pass of `draws` into `target`, its layer uniforms
    /// written to `uniforms` in one `write_buffer` first.
    #[allow(clippy::too_many_arguments)]
    fn encode_composite(
        &self,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        draws: &[Draw],
        uniforms: &wgpu::Buffer,
        clear: wgpu::Color,
        split: &mut EncodeSplit,
        cpu: &mut BusCpu,
    ) {
        let t = Instant::now();
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        split.views += t.elapsed();
        // Every layer's uniforms in ONE `queue.write_buffer` for the bus, not
        // one per layer. Each call takes the device's snatch lock and the
        // queue's pending-writes lock and stages its own copy; on CI every GPU
        // wait whose phases were split sat in those per-layer calls (#183's
        // `uniforms`: 21.9 of 22.1 ms, 28.5 of 28.8, 29.7 of 29.9). Ordering
        // is unchanged: the write lands before this bus's submit (below), and
        // the other bus writes only after it, as before. Slot i stays at
        // `UNIFORM_STRIDE * i`, which the bind groups below point at.
        let layers = draws.len().min(MAX_LAYERS as usize);
        if layers > 0 {
            let t = Instant::now();
            // On the stack: 32 KiB at MAX_LAYERS, no heap allocation per frame.
            let mut scratch = [0u8; UNIFORM_SCRATCH_BYTES];
            let stride = UNIFORM_STRIDE as usize;
            for (i, draw) in draws.iter().take(layers).enumerate() {
                let mut uniform = draw.how;
                if let Some((w, h)) = crate::gpu::luma_size(&draw.tex) {
                    uniform.luma = [w as f32, h as f32, 0.0, 0.0];
                }
                let bytes = bytemuck::bytes_of(&uniform);
                scratch[i * stride..i * stride + bytes.len()].copy_from_slice(bytes);
            }
            let used = (layers - 1) * stride + std::mem::size_of::<LayerUniform>();
            self.gpu.queue.write_buffer(uniforms, 0, &scratch[..used]);
            split.uniforms += t.elapsed();
        }
        {
            let t = Instant::now();
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(match target.format() {
                wgpu::TextureFormat::Bgra8Unorm => &self.pipeline_bgra,
                _ => &self.pipeline,
            });
            split.pass = t.elapsed();
            for (i, draw) in draws.iter().take(MAX_LAYERS as usize).enumerate() {
                let offset = UNIFORM_STRIDE * i as u64;
                let t = Instant::now();
                let whole = wgpu::TextureViewDescriptor::default();
                let tex_view = draw.tex.create_view(&whole);
                let pattern = draw.pattern.as_ref().map(|p| p.create_view(&whole));
                split.views += t.elapsed();
                let t = Instant::now();
                let bind = self
                    .gpu
                    .device
                    .create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("layer"),
                        layout: &self.bind_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: uniforms,
                                    offset,
                                    size: std::num::NonZeroU64::new(
                                        std::mem::size_of::<LayerUniform>() as u64,
                                    ),
                                }),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&tex_view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Sampler(&self.sampler),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::TextureView(
                                    pattern.as_ref().unwrap_or(&self.white_view),
                                ),
                            },
                        ],
                    });
                split.binds += t.elapsed();
                let t = Instant::now();
                pass.set_bind_group(0, &bind, &[]);
                pass.draw(0..6, 0..1);
                split.draws += t.elapsed();
            }
            let t = Instant::now();
            let end_cpu = thread_cpu_time();
            drop(pass);
            split.end += t.elapsed();
            cpu.end += thread_cpu_time().saturating_sub(end_cpu);
        }
    }

    /// One scene of the frame. One that shares the frame with another is one
    /// whole picture there, black where nothing of it is, as it is on the air
    /// alone (v0.4.46 row 61): what is behind a picture in it is not seen
    /// through it, and nothing jumps when the other scene is gone.
    fn push_scene(&self, bus: Bus, scene: &BusScene, frame: u64, draws: &mut Draws) {
        // A plain clip reads its cue's clock (`clip_t0`); live inputs and
        // loops always run.
        let clock = scene.clock(frame);
        let before = std::mem::take(&mut draws.list);
        for layer in &scene.scene.layers {
            self.push_layer(bus, layer, 1.0, clock, draws);
        }
        let mut pictures = std::mem::replace(&mut draws.list, before);
        let shares = scene.alpha < 1.0 || scene.clip.is_some() || scene.mask.is_some();
        if shares && !(pictures.len() == 1 && pictures[0].fills(&self.white)) {
            let ground = LayerUniform::plain([0.0, 0.0, 0.0, 1.0], crate::scene::FULL_RECT);
            pictures.insert(0, Draw::new(self.white.clone(), ground));
            // Behind a hard straight edge each is there or is not: what is in
            // front hides what is behind it. Anywhere else they are put
            // together first.
            if scene.alpha < 1.0 || scene.mask.is_some() {
                if let Some(canvas) = self.on_canvas(bus, &mut pictures, draws) {
                    let whole = LayerUniform::plain([1.0; 4], crate::scene::FULL_RECT);
                    pictures = vec![Draw::new(canvas, whole)];
                }
            }
        }
        let mask = scene.mask.as_ref();
        let pattern = mask.and_then(|m| self.textures.get(m.opening.picture.as_ref()?));
        for mut d in pictures {
            d.how.color[3] *= scene.alpha;
            if let Some(part) = scene.clip {
                d.how.clip = both(d.how.clip, part);
            }
            if let Some(m) = mask {
                d.how.mask = m.told(pattern.is_some());
                d.pattern = pattern.cloned();
            }
            draws.list.push(d);
        }
    }

    /// Has `pictures` drawn together first, and is where: `None`, and they are
    /// left, when there is no canvas left for them.
    fn on_canvas(
        &self,
        bus: Bus,
        pictures: &mut Vec<Draw>,
        draws: &mut Draws,
    ) -> Option<wgpu::Texture> {
        let next = draws.first.len();
        if next == CANVASES_MAX {
            return None;
        }
        let mut canvases = self.canvases.borrow_mut();
        if canvases.len() == next {
            canvases.push(Canvas::new(&self.gpu));
        }
        draws.first.push(std::mem::take(pictures));
        Some(canvases[next].of(bus).clone())
    }

    /// A layer's draws, appended in order. A text layer with a backing draws
    /// the backing first: a solid fill of the layer's whole box, at the
    /// backing's opacity times the layer's (an overlay's fade fades both),
    /// directly under its text. A text layer that draws nothing this frame
    /// draws no backing either.
    fn push_layer(&self, bus: Bus, layer: &Layer, alpha: f32, clock: Clock, draws: &mut Draws) {
        // v0.4.46 row 34: a graphic with a time goes by itself, on the View. On
        // the Preview nothing has begun, so it is there to be seen.
        let alpha = match layer.out_after {
            Some(_) if bus == Bus::View => {
                let up = crate::graphics::still_up(clock.frame, clock.t0, layer.out_after);
                if up <= 0.0 {
                    return;
                }
                alpha * up
            }
            _ => alpha * self.left_of(bus, layer, clock),
        };
        if alpha <= 0.0 {
            return;
        }
        match &layer.frame {
            Some(f) => self.framed(bus, layer, f, alpha, clock, draws),
            None => self.push_picture(bus, layer, alpha, None, clock, draws),
        }
    }

    /// How much there is to be seen on the View of a clip that goes at its end
    /// (§12.8.2), and of the frame it is in: less from its last picture on.
    fn left_of(&self, bus: Bus, layer: &Layer, clock: Clock) -> f32 {
        let LayerSource::Video {
            asset_id,
            looping: false,
            play,
        } = &layer.source
        else {
            return 1.0;
        };
        if bus != Bus::View || play.at_end != AtEnd::Hide {
            return 1.0;
        }
        let Some(lasts) = self.lasts(asset_id) else {
            return 1.0;
        };
        let past = clock
            .frame
            .checked_sub(clock.of(bus, false, play).saturating_add(lasts));
        past.map_or(1.0, |past| play.left_after(past, self.house_rate))
    }

    /// How many frames of the house a clip lasts, if its file says.
    fn lasts(&self, asset_id: &str) -> Option<u64> {
        let ring = self.video_rings.get(asset_id)?;
        let length = crate::video::known_end(ring.clip.as_ref()?.length)?;
        Some(house_frames(
            length,
            ring.source_frame_rate,
            self.house_rate,
        ))
    }

    /// Every clip on the View that ends, for whoever asks how much is left of
    /// it. A scene that is stopped says nothing new: its clips stand still.
    fn note_on_air(&self, shown: &[ShownVideo]) {
        let view = || shown.iter().filter(|v| v.bus == Bus::View);
        if view().any(|v| v.held) {
            return;
        }
        let mut now: Vec<crate::clips::At> = Vec::new();
        for v in view().filter(|v| !v.goes_round && !v.play.element.is_empty()) {
            let Some(frames) = self.lasts(&v.asset_id) else {
                continue;
            };
            let at = crate::clips::At {
                scene: v.play.scene.clone(),
                element: v.play.element.clone(),
                since: v.since,
                frames,
            };
            // In a transition from a scene to itself the one that comes.
            now.retain(|a| (&a.scene, &a.element) != (&at.scene, &at.element));
            now.push(at);
        }
        self.state.clips.locked().is(now);
    }

    /// A picture in its frame (§7.19), the lowest first: its shadow, the
    /// ground, the band, the words, the picture and the edge. Words that go from
    /// under the picture to beside it go behind it. While it comes or goes they
    /// do as one: nothing of it is seen through anything of it.
    fn framed(
        &self,
        bus: Bus,
        layer: &Layer,
        f: &crate::frame::Framed,
        alpha: f32,
        clock: Clock,
        draws: &mut Draws,
    ) {
        use crate::frame::part_of;
        let (look, plan, rect) = (&f.shape.look, &f.shape.plan, layer.rect);
        let radius = look.radius(rect);
        let cut = |d: &mut Draw, edge: f32, soft: f32| {
            d.how.within = rect;
            d.how.cut = [radius, edge, soft, 1.0];
        };
        let fill = |color: [f32; 4], place: [f32; 4]| {
            let there = color[3] > 0.0 && place[2] > 0.0 && place[3] > 0.0;
            there.then(|| Draw::new(self.white.clone(), LayerUniform::plain(color, place)))
        };
        let before = std::mem::take(&mut draws.list);
        if let Some((below, soft, dark)) = look.shade(rect) {
            let [x, y, w, h] = below;
            let (dx, dy) = (soft * VIEW_H as f32 / VIEW_W as f32, soft);
            let round = [x - dx, y - dy, w + 2.0 * dx, h + 2.0 * dy];
            if let Some(mut d) = fill([0.0, 0.0, 0.0, dark], round) {
                cut(&mut d, 0.0, 2.0 * soft);
                d.how.within = below;
                draws.list.push(d);
            }
        }
        if let Some(mut d) = fill(look.ground, rect) {
            cut(&mut d, 0.0, 0.0);
            draws.list.push(d);
        }
        if let Some(mut d) = fill(look.band, part_of(rect, plan.band)) {
            cut(&mut d, 0.0, 0.0);
            draws.list.push(d);
        }
        for line in &f.lines {
            let size = plan.size(line.part) * rect[3];
            draws
                .list
                .extend(self.framed_words(line, part_of(rect, plan.place(line.part)), size));
        }
        let place = part_of(rect, plan.picture);
        if place[2] > 0.0 && place[3] > 0.0 {
            let picture = Layer {
                rect: place,
                opacity: 1.0,
                frame: None,
                ..layer.clone()
            };
            let first = draws.list.len();
            self.push_picture(bus, &picture, 1.0, Some(look), clock, draws);
            for d in &mut draws.list[first..] {
                cut(d, 0.0, 0.0);
            }
        }
        let edge = look.edge_wide(rect);
        let [r, g, b, _] = look.edge;
        if edge > 0.0 {
            if let Some(mut d) = fill([r, g, b, 1.0], rect) {
                cut(&mut d, edge, 0.0);
                draws.list.push(d);
            }
        }
        let mut parts = std::mem::replace(&mut draws.list, before);
        let opacity = layer.opacity * alpha;
        if opacity < 1.0 && parts.len() > 1 {
            if let Some(canvas) = self.on_canvas(bus, &mut parts, draws) {
                let how = LayerUniform {
                    luma: COMPOSED,
                    ..LayerUniform::plain([1.0, 1.0, 1.0, opacity], crate::scene::FULL_RECT)
                };
                draws.list.push(Draw::new(canvas, how));
                return;
            }
        }
        for mut d in parts {
            d.how.color[3] *= opacity;
            draws.list.push(d);
        }
    }

    /// The words of a frame at the top left of `place`, their letters `size`
    /// high: smaller or larger than they were shaped while their box is on its
    /// way. Those that are not shaped yet are the ones before them for so long.
    fn framed_words(&self, line: &crate::frame::Line, place: [f32; 4], size: f32) -> Option<Draw> {
        let words = self.text_prep.line(line)?;
        let (vw, vh) = self.text_prep.view_size();
        let (vw, vh) = (vw.max(1) as f32, vh.max(1) as f32);
        let by = size * vh / words.size_px;
        let [x, y, ..] = place;
        // As it was shaped, pixel for pixel, where it stands.
        let still = (by - 1.0).abs() < 0.002;
        let (by, x, y) = if still {
            (1.0, (x * vw).round() / vw, (y * vh).round() / vh)
        } else {
            (by, x, y)
        };
        let (w, h) = (words.tex.width() as f32, words.tex.height() as f32);
        let rect = [x, y, w * by / vw, h * by / vh];
        let how = LayerUniform::plain([1.0, 1.0, 1.0, line.alpha], rect);
        Some(Draw::new(words.tex, how))
    }

    /// A layer without its frame. `look` is that of the one it is in: it is as
    /// large there as it goes, all of it is seen or it fills its place.
    fn push_picture(
        &self,
        bus: Bus,
        layer: &Layer,
        alpha: f32,
        look: Option<&crate::frame::Look>,
        clock: Clock,
        draws: &mut Draws,
    ) {
        let whole = look.map(|l| l.whole);
        let Some(d) = (match &layer.source {
            LayerSource::Slides {
                scene,
                element_id,
                slides,
            } => {
                let of = (bus, scene.as_deref(), element_id.as_str());
                let at = (clock.frame, clock.t0);
                let rate = self.house_rate;
                let shown = self.state.slides.locked().shown(of, at, slides, rate);
                self.slides(layer, alpha, slides, &shown, &mut draws.list);
                return;
            }
            LayerSource::Chart {
                asset_id,
                data,
                seen,
            } => {
                let come = self.chart_come(bus, asset_id, clock.frame);
                let under = look.map_or([0.0; 4], |l| l.ground);
                self.charted(
                    bus,
                    layer,
                    (asset_id, data, seen, under),
                    (alpha, come),
                    draws,
                );
                return;
            }
            LayerSource::Together { layers, .. } => self
                .together(bus, layer, layers, alpha, clock, draws)
                .map(|d| fitted(d, whole))
                .and_then(|d| self.blurred(bus, d, layer.effects, draws)),
            LayerSource::Text(t) if t.scroll => {
                draws.list.extend(self.ground(layer, alpha));
                self.ticker(t, layer, alpha, clock.frame, &mut draws.list);
                return;
            }
            LayerSource::Text(_) | LayerSource::Solid(_) => self.draw_for(bus, layer, alpha, clock),
            _ => self
                .draw_for(bus, layer, alpha, clock)
                .map(|d| fitted(d, whole))
                .and_then(|d| self.blurred(bus, d, layer.effects, draws)),
        }) else {
            return;
        };
        draws.list.extend(self.ground(layer, alpha));
        draws.list.push(d);
    }

    /// What a text stands on (`fields.backingColor`): all of its box.
    fn ground(&self, layer: &Layer, alpha: f32) -> Option<Draw> {
        let LayerSource::Text(TextLayer {
            backing: Some([r, g, b, a]),
            ..
        }) = &layer.source
        else {
            return None;
        };
        let how = LayerUniform::plain([*r, *g, *b, *a * layer.opacity * alpha], layer.rect);
        Some(Draw::new(self.white.clone(), how))
    }

    /// A slideshow's picture, or the two of them while one comes in the place
    /// of the other (v0.4.46 row 62). What is behind the box is seen through a
    /// mix as through the two of them put together: never between two that
    /// have no transparency.
    fn slides(
        &self,
        layer: &Layer,
        alpha: f32,
        slides: &crate::slides::Slides,
        shown: &crate::slides::Shown,
        list: &mut Vec<Draw>,
    ) {
        use crate::slides::{placed, Change};
        let area = layer.rect;
        let opacity = layer.opacity * alpha;
        let picture = |id: &Option<String>| {
            let tex = self.textures.get(id.as_ref()?)?;
            let size = (tex.width(), tex.height());
            let (rect, uv) = placed(area, size, (VIEW_W, VIEW_H), slides.fill);
            let how = LayerUniform {
                uv,
                luma: COMPOSED,
                ..LayerUniform::plain([1.0, 1.0, 1.0, opacity], rect)
            };
            Some(Draw::new(tex.clone(), how))
        };
        let (mut from, mut now) = (picture(&shown.from), picture(&shown.now));
        let part = shown.part;
        match slides.change {
            Change::Slide if part < 1.0 => {
                let gone = part * part * (3.0 - 2.0 * part);
                let way = if shown.back { -area[2] } else { area[2] };
                let inside = [area[0], area[1], area[0] + area[2], area[1] + area[3]];
                for (d, by) in [(&mut from, -way * gone), (&mut now, way * (1.0 - gone))] {
                    if let Some(d) = d {
                        d.how.rect[0] += by;
                        d.how.clip = inside;
                    }
                }
            }
            _ => {
                if let Some(d) = &mut now {
                    d.how.color[3] = opacity * part;
                }
                if let Some(d) = &mut from {
                    // Where the other one is on the frame, as a part of it.
                    let [x, y, w, h] = now.as_ref().map_or([2.0, 2.0, 1.0, 1.0], |n| n.how.rect);
                    let [u, v, wide, high] = now.as_ref().map_or(UV_FULL, |n| n.how.uv);
                    let (sx, sy) = (wide / w.max(1e-6), high / h.max(1e-6));
                    d.how.mask = [[LEAVES, part, 0.0, 0.0], [sx, sy, u - x * sx, v - y * sy]];
                    d.pattern = now.as_ref().map(|n| n.tex.clone());
                }
            }
        }
        list.extend(from);
        list.extend(now);
    }

    /// How far the lines of a chart have come at `frame`: on the View they run
    /// from the first place to the last once it is there. In the Preview they
    /// are as they will be.
    fn chart_come(&self, bus: Bus, asset_id: &str, frame: u64) -> f32 {
        if bus != Bus::View {
            return 1.0;
        }
        let mut up = self.charts_up.borrow_mut();
        let there = up.entry(asset_id.to_string()).or_insert((frame, frame));
        // A frame that was not drawn in time is no reason to begin again, and
        // the frames of a show that started again are not those before it.
        const MISSED: u64 = 15;
        if frame < there.0 || frame > there.1 + MISSED {
            *there = (frame, frame);
        }
        there.1 = frame;
        let gone = (frame - there.0) as f32 / (CHART_SECONDS * self.house_rate.max(1) as f32);
        let p = gone.min(1.0);
        p * p * (3.0 - 2.0 * p)
    }

    /// A chart (§7.20) in its layer's box, the lowest first: its ground when it
    /// has no frame, its letters and axes, its lines, and the dots on them.
    /// `come` is how far the lines are, `under` the ground of its frame.
    fn charted(
        &self,
        bus: Bus,
        layer: &Layer,
        (asset_id, data, seen, under): (&str, &crate::chart::Data, &crate::chart::Seen, [f32; 4]),
        (alpha, come): (f32, f32),
        draws: &mut Draws,
    ) {
        use crate::frame::part_of;
        let place = layer.rect;
        if !(place[2] > 0.0 && place[3] > 0.0) {
            return;
        }
        let drawn = seen.drawn(|shape| data.plan(shape));
        // Its pixels are those of the box it was worked out for.
        let by = place[3] / drawn.high.max(1e-6) / VIEW_H as f32;
        let mut parts = Vec::new();
        let fill = |color: [f32; 4], rect: [f32; 4]| {
            Draw::new(self.white.clone(), LayerUniform::plain(color, rect))
        };
        // Its own ground, and its frame's under it: between a frame and none
        // there is as much ground as of the two that are, and one colour.
        let own = drawn.ground;
        let ground: [f32; 4] = match under[3] > 0.0 {
            true => std::array::from_fn(|i| under[i] + (crate::chart::GROUND[i] - under[i]) * own),
            false => crate::chart::GROUND,
        };
        if own > 0.0 {
            let was = (under[3] / (1.0 - own).max(1e-3)).min(1.0);
            let whole = was + (1.0 - was) * own;
            let much = 1.0 - (1.0 - whole) / (1.0 - under[3]).max(1e-3);
            parts.push(fill(
                [ground[0], ground[1], ground[2], much.clamp(0.0, 1.0)],
                place,
            ));
        }
        // The one it goes to is asked for as soon as it sets out.
        let sheets: Vec<_> = drawn
            .sheets
            .iter()
            .map(|(plan, shape, _)| self.text_prep.sheet(&data.sheet_of(plan, shape)))
            .collect();
        for ((plan, _, much), sheet) in drawn.sheets.iter().zip(&sheets) {
            let Some(sheet) = sheet.as_ref().filter(|_| *much > 0.0) else {
                continue;
            };
            let rect = self.on_pixels(place, [plan.wide, plan.high]);
            let how = LayerUniform {
                uv: [0.0, 0.0, 1.0, sheet.part],
                ..LayerUniform::plain([1.0, 1.0, 1.0, *much], rect)
            };
            parts.push(Draw::new(sheet.tex.clone(), how));
        }
        let strips = self.strips.get(asset_id);
        for line in &drawn.lines {
            let at = data.strip_of(line);
            let Some(tex) = strips.and_then(|s| s.get(at)) else {
                continue;
            };
            let on = part_of(place, line.place);
            let long = data.strips()[at].long * on[2] * VIEW_W as f32 / VIEW_H as f32;
            parts.push(Draw::new(tex.clone(), lined(on, line, by, (come, long))));
        }
        let shape = VIEW_H as f32 / VIEW_W as f32;
        for dot in &drawn.dots {
            // It comes when its line has come to it.
            let there = ((come - dot.along) / 0.04 + 1.0).clamp(0.0, 1.0);
            let there = if come >= 1.0 { 1.0 } else { there };
            let much = dot.alpha * there;
            let [x, y] = [
                place[0] + dot.at[0] * place[2],
                place[1] + dot.at[1] * place[3],
            ];
            let round = |color: [f32; 4], half: f32| {
                let (w, h) = (half * shape, half);
                let mut d = fill(color, [x - w, y - h, 2.0 * w, 2.0 * h]);
                d.how.effects[1][3] = 1.0;
                d
            };
            // The ring is what is under it.
            let ring = [ground[0], ground[1], ground[2], much];
            let [r, g, b] = dot.color;
            if much > 0.0 {
                parts.push(round(ring, (dot.round + dot.ring) * by));
                parts.push(round([r, g, b, much], dot.round * by));
            }
            // What it says is a piece of the sheet: of another one, of another
            // size, that would be something else.
            let made = sheets.get(dot.sheet).and_then(Option::as_ref);
            let said = dot.said * there;
            if let Some(made) = made.filter(|made| made.own && said > 0.0) {
                let size = |i: usize, all: u32| (dot.piece[i] * all as f32).round() as u32;
                let size = [size(2, made.tex.width()), size(3, made.tex.height())];
                let there = self.on_pixels(part_of(place, dot.place), size);
                let how = LayerUniform {
                    uv: dot.piece,
                    ..LayerUniform::plain([1.0, 1.0, 1.0, said], there)
                };
                parts.push(Draw::new(made.tex.clone(), how));
            }
        }
        let opacity = layer.opacity * alpha;
        if (opacity < 1.0 && parts.len() > 1) || parts.len() > CHART_DRAWS {
            if let Some(canvas) = self.on_canvas(bus, &mut parts, draws) {
                let how = LayerUniform {
                    luma: COMPOSED,
                    ..LayerUniform::plain([1.0, 1.0, 1.0, opacity], crate::scene::FULL_RECT)
                };
                draws.list.push(Draw::new(canvas, how));
                return;
            }
        }
        for mut d in parts {
            d.how.color[3] *= opacity;
            draws.list.push(d);
        }
    }

    /// `rect`, on whole pixels of the View where a picture of this size is as
    /// large there as it is.
    fn on_pixels(&self, rect: [f32; 4], size: [u32; 2]) -> [f32; 4] {
        let view = [VIEW_W as f32, VIEW_H as f32];
        let as_large = |i: usize| (rect[i + 2] * view[i] - size[i] as f32).abs() < 1.0;
        if !(as_large(0) && as_large(1)) {
            return rect;
        }
        let at = |i: usize| (rect[i] * view[i]).round() / view[i];
        let long = |i: usize| size[i] as f32 / view[i];
        [at(0), at(1), long(0), long(1)]
    }

    /// `layers` drawn together first, on nothing: `layer` shows that as one
    /// picture (v0.4.46 row 60). None of what is in it, and it shows none.
    fn together(
        &self,
        bus: Bus,
        layer: &Layer,
        layers: &[Layer],
        alpha: f32,
        clock: Clock,
        draws: &mut Draws,
    ) -> Option<Draw> {
        let before = std::mem::take(&mut draws.list);
        for l in layers {
            self.push_layer(bus, l, 1.0, clock, draws);
        }
        let mut pictures = std::mem::replace(&mut draws.list, before);
        if pictures.is_empty() {
            return None;
        }
        let texture = self.on_canvas(bus, &mut pictures, draws)?;
        let color = [1.0, 1.0, 1.0, layer.opacity * alpha];
        Some(Draw::new(
            texture,
            LayerUniform {
                uv: layer.crop,
                luma: COMPOSED,
                key: layer.key.map_or(NO_KEY, |k| k.told()),
                effects: layer.effects.told(),
                ..LayerUniform::plain(color, layer.rect)
            },
        ))
    }

    /// `d`, blurred where its element is: drawn small first, and that along
    /// each line and then down each. Nothing at all when there is no canvas
    /// left for it: what is to be blurred is not shown as it is.
    fn blurred(&self, bus: Bus, d: Draw, effects: Effects, draws: &mut Draws) -> Option<Draw> {
        let far = effects.blur();
        if far <= 0.0 {
            return Some(d);
        }
        let (rect, color) = (d.how.rect, d.how.color);
        let small = [0.0, 0.0, SMALL, SMALL];
        let mut first = d;
        let corners = std::mem::take(&mut first.how.effects[1][3]);
        (first.how.rect, first.how.color) = (small, [1.0; 4]);
        let mut canvas = self.on_canvas(bus, &mut vec![first], draws)?;
        let size = [canvas.width() as f32, canvas.height() as f32];
        // As far each way on the frame, whatever the shape of its box: in small
        // pixels, a step of up to two of which reads both.
        let shape = size[0] / size[1];
        let far = far * (rect[2] * shape).min(rect[3]);
        let along = [far / (rect[2] * shape), far / rect[3]];
        for way in 0..2 {
            let pixels = along[way] * SMALL * size[way];
            let steps = (pixels / 2.0).ceil().clamp(1.0, BLUR_STEPS);
            let mut blur = [0.0, 0.0, steps, 0.0];
            blur[way] = pixels / steps / size[way];
            let how = LayerUniform {
                uv: small,
                luma: COMPOSED,
                blur,
                ..LayerUniform::plain([1.0; 4], small)
            };
            canvas = self.on_canvas(bus, &mut vec![Draw::new(canvas, how)], draws)?;
        }
        // Its edge is the middle of its outermost pixels: beyond them there is
        // nothing.
        let [w, h] = size.map(|s| 0.5 / s);
        let mut how = LayerUniform {
            uv: [w, h, SMALL - 2.0 * w, SMALL - 2.0 * h],
            luma: COMPOSED,
            ..LayerUniform::plain(color, rect)
        };
        how.effects[1][3] = corners;
        Some(Draw::new(canvas, how))
    }

    fn draw_for(&self, bus: Bus, layer: &Layer, alpha: f32, clock: Clock) -> Option<Draw> {
        let frame = clock.frame;
        // A text layer's text sits inside its box by its backing's padding
        // (`TextLayer::text_inset_px`, in View pixels); every other layer, and
        // text with no padding, is drawn in its box exactly as declared.
        let rect = match &layer.source {
            LayerSource::Text(t) => crate::text_prep::inset_rect(
                layer.rect,
                t.text_inset_px,
                self.view_target().width(),
                self.view_target().height(),
            ),
            _ => layer.rect,
        };
        let (tex, mut color) = match &layer.source {
            // Drawn by `together`, by `slides` and by `charted`.
            LayerSource::Together { .. }
            | LayerSource::Slides { .. }
            | LayerSource::Chart { .. } => return None,
            LayerSource::Solid(c) => (self.white.clone(), *c),
            // Text is drawn from a raster produced off the frame path. The
            // colour is already baked into the raster's own pixels, so the
            // layer's tint is white and the existing blend does the rest —
            // which is what keeps text on the same `draw_for` every other
            // element uses, rather than a second pipeline.
            LayerSource::Text(t) => (self.text_texture(t, frame, rect)?, [1.0, 1.0, 1.0, 1.0]),
            LayerSource::Image(asset) => (self.textures.get(asset)?.clone(), [1.0, 1.0, 1.0, 1.0]),
            // The newest uploaded frame: an atomic read of the ring, never a
            // wait or a copy (`live.rs`).
            LayerSource::Live { source_id } => {
                self.state.live.note_drawn(source_id);
                (self.live_now.get(source_id)?.clone(), [1.0, 1.0, 1.0, 1.0])
            }
            // SPEC §12.1: which frame shows is a pure function of the master
            // clock. The ring textures were uploaded at load; this is a lookup.
            // SPEC §12.8.1: a plain clip draws its head, then its window. A
            // frame not yet resident is a miss: the layer holds (rule 4), the
            // View counts it, and nothing waits on the decoder. At the clip's
            // end it holds its last frame on the View and is not drawn on the
            // Preview (rule 5, `clip_index_on`).
            // A file found for a missing loop is streamed too, and goes round
            // (v0.4.46 row 44).
            LayerSource::Video {
                asset_id,
                looping,
                play,
            } if self
                .video_rings
                .get(asset_id)
                .is_some_and(|r| r.clip.is_some()) =>
            {
                let ring = self.video_rings.get(asset_id)?;
                let clip = ring.clip.as_ref()?;
                let rates = (ring.source_frame_rate, self.house_rate);
                let since = clock.of(bus, *looping, play);
                let again = *looping || play.at_end == AtEnd::Again;
                let i = clip.index_on(bus, again, (frame, since), rates)?;
                let shown = if clip.resident(i) {
                    i
                } else {
                    if bus == Bus::View {
                        self.state
                            .read_ahead_misses_total
                            .fetch_add(1, Ordering::SeqCst);
                    }
                    clip.hold_for(i)
                };
                if bus == Bus::View {
                    clip.last_presented.set(Some(shown));
                }
                (
                    clip.texture(&ring.textures, shown)?.clone(),
                    [1.0, 1.0, 1.0, 1.0],
                )
            }
            LayerSource::Video {
                asset_id,
                looping,
                play,
            } => {
                let ring = self.video_rings.get(asset_id)?;
                let t0 = clock.of(bus, *looping, play);
                // SPEC §12.1: source frame is a function of the master clock
                // AND the frame this item went on air. Passing 0 here reads a
                // clip taken at master frame N from source frame N.
                let source_index = if *looping {
                    crate::decode::loop_source_index(
                        frame,
                        t0,
                        ring.period_frames as u64,
                        ring.source_frame_rate,
                        self.house_rate,
                    )?
                } else {
                    clip_index_on(
                        bus,
                        frame,
                        t0,
                        ring.period_frames as u64,
                        ring.source_frame_rate,
                        self.house_rate,
                    )?
                };
                let slot = crate::loop_cache::texture_slot(source_index, ring.period_frames)?;
                let tex = ring
                    .textures
                    .get(slot)
                    // Streamed loops hold the last resident frame rather than
                    // blocking the render thread (SPEC §12.8).
                    .or_else(|| ring.textures.last())?;
                (tex.clone(), [1.0, 1.0, 1.0, 1.0])
            }
        };
        color[3] *= layer.opacity * alpha;
        let uv = match &layer.source {
            LayerSource::Text(_) | LayerSource::Solid(_) => UV_FULL,
            // v0.4.46 row 58: the part of the picture that is shown.
            _ => layer.crop,
        };
        let luma = match &layer.source {
            LayerSource::Solid(_) | LayerSource::Text(_) => NO_LUMA,
            _ => COMPOSED,
        };
        // Words and a colour have no picture to do anything to.
        let (key, effects) = match (&layer.source, &layer.key) {
            (LayerSource::Text(_) | LayerSource::Solid(_), _) => (NO_KEY, Effects::NONE),
            (_, None) => (NO_KEY, layer.effects),
            (_, Some(k)) => (k.told(), layer.effects),
        };
        Some(Draw::new(
            tex,
            LayerUniform {
                uv,
                luma,
                key,
                effects: effects.told(),
                ..LayerUniform::plain(color, rect)
            },
        ))
    }

    /// Read the View target back as RGBA8. Inspection and test path only.
    ///
    /// Reads whatever the View currently IS — the loaned surface while one is
    /// in place. **RGBA8 stays the contract across the retarget**: a record
    /// surface is `Bgra8Unorm`, so its bytes come back blue-first, and handing
    /// those to a caller that asked for RGBA would swap red and blue in every
    /// golden-frame comparison rather than fail. The swizzle is here, not in
    /// `Gpu::readback_rgba`, because it is a property of this accessor's
    /// promise and not of reading a texture.
    ///
    /// Nothing in production calls this during a zero-copy take — that is the
    /// point of the take — so the cost is paid only by inspection and tests.
    pub async fn readback_view(&self) -> Vec<u8> {
        self.try_readback_view()
            .await
            .expect("readback: the View's copy was mapped")
    }

    /// `readback_view`, an error and never a panic when the copy is not
    /// mapped: the record path's call (SPEC v0.4.44 row 10).
    pub async fn try_readback_view(&self) -> Result<Vec<u8>, crate::gpu::ReadbackError> {
        let target = self.view_target();
        let bgra = target.format() == wgpu::TextureFormat::Bgra8Unorm;
        let mut px = self.gpu.try_readback_rgba(target).await?;
        if bgra {
            for p in px.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
            }
        }
        Ok(px)
    }

    /// The videos the overlays on air show: each one's asset, whether it
    /// loops, and the frame it reads from.
    fn overlay_videos(&self, frame: u64) -> Vec<ShownVideo> {
        let on_air: Vec<(String, u64)> = {
            let overlays = self.state.overlays.locked();
            overlays
                .iter()
                .map(|(id, rt)| (id.clone(), rt.anim_start))
                .collect()
        };
        if on_air.is_empty() {
            return Vec::new();
        }
        let index = self.state.package.locked();
        let Some(index) = index.as_ref() else {
            return Vec::new();
        };
        let mut videos = Vec::new();
        for (id, t0) in on_air {
            let scene = index.resolve_overlay_at(&id, Some(frame));
            videos.extend(ShownVideo::all(&scene, Bus::View, Clock::from(frame, t0)));
        }
        videos
    }

    /// The on-air overlay draws for this frame, appended after the transition
    /// output. Each overlay's alpha is its master-clock animation value, and a
    /// completed exit drops the overlay from the on-air set (§7.10).
    fn overlay_draws(&self, frame: u64, draws: &mut Draws) {
        let mut to_drop = Vec::new();
        let on_air: Vec<(String, f32, u64)> = {
            let mut overlays = self.state.overlays.locked();
            let mut out = Vec::new();
            for (id, rt) in overlays.iter() {
                let alpha = overlay_alpha(*rt, frame);
                if rt.phase == crate::state::OverlayPhase::Exit && alpha <= 0.0 {
                    to_drop.push(id.clone());
                    continue;
                }
                out.push((id.clone(), alpha, rt.anim_start));
            }
            for id in &to_drop {
                overlays.remove(id);
            }
            out
        };
        if on_air.is_empty() {
            return;
        }
        let index = self.state.package.locked();
        let Some(index) = index.as_ref() else {
            return;
        };
        for (id, alpha, t0) in on_air {
            for layer in index.resolve_overlay_at(&id, Some(frame)).layers {
                // Overlay timelines key off the master clock. A video overlay
                // reads from its own went-on-air frame (`anim_start`, the first
                // frame it was visible), independent of any take — §12.1's t0.
                let clock = Clock::from(frame, t0);
                self.push_layer(Bus::View, &layer, alpha, clock, draws);
            }
        }
    }

    /// One upload thread per camera the package names, each reading the
    /// mailbox `show.load` started; the rest stopped. Package boundary only.
    fn sync_live_uploaders(&mut self) {
        self.live_generation = self.state.live.generation.load(Ordering::SeqCst);
        // Every running video source: the package's cameras, and guests that
        // joined by command (PR D).
        let ids: Vec<String> = self.state.live.video_source_ids();
        // One whose source was stopped and is there again reads a mailbox
        // nothing comes into any more.
        let current = |k: &str, up: &crate::live::LiveUploader| {
            let mailbox = self.state.live.mailbox(k);
            mailbox.is_some_and(|m| std::sync::Arc::ptr_eq(&m, &up.mailbox))
        };
        self.live_uploaders.retain(|k, up| current(k, up));
        let kept = |k: &String| self.live_uploaders.contains_key(k);
        self.live_sync.retain(|k, _| kept(k));
        self.live_unseen.retain(|k, _| kept(k));
        self.live_now.retain(|k, _| kept(k));
        for id in ids {
            if self.live_uploaders.contains_key(&id) {
                continue;
            }
            let Some(mailbox) = self.state.live.mailbox(&id) else {
                tracing::warn!(source = %id, "live source not running; its layer draws nothing");
                continue;
            };
            let up = crate::live::LiveUploader::start(
                id.clone(),
                mailbox,
                self.gpu.device.clone(),
                self.gpu.queue.clone(),
            );
            self.live_uploaders.insert(id, up);
        }
    }

    /// SPEC §10.3 trigger 3: a live source on the View with no frame for
    /// `LIVE_LOSS_MS` puts the slate up; `LIVE_RECOVER_MS` of fresh frames
    /// (or no live source on the View any more) takes it down.
    fn check_live_loss(&mut self, frame: u64) -> Option<LiveResync> {
        // A source started or stopped since the last frame (a guest joined or
        // left): one upload thread more or less, started here, off the draw.
        // Its wall and CPU time are measured (R21's diagnostic): stopping a
        // leaving source's thread joins it on this thread.
        let mut resync = None;
        if self.state.live.generation.load(Ordering::SeqCst) != self.live_generation {
            let wall = Instant::now();
            let cpu = thread_cpu_time();
            let uploaders_before = self.live_uploaders.len();
            if let Some(d) = self.injected_resync_delay {
                std::thread::sleep(d);
            }
            self.sync_live_uploaders();
            resync = Some(LiveResync {
                wall: wall.elapsed(),
                cpu: thread_cpu_time().saturating_sub(cpu),
                uploaders_before,
                uploaders_after: self.live_uploaders.len(),
            });
        }
        // Each live layer on the View, with where it sits: a guest in a box
        // does not take the slate when it has no frames (v0.4.45 row 1).
        let live_layers: Vec<(String, [f32; 4])> = self
            .scene_for(Bus::View, frame)
            .iter()
            .flat_map(|s| s.scene.pictures())
            .filter_map(|(l, rect)| match &l.source {
                LayerSource::Live { source_id } => Some((source_id.clone(), rect)),
                _ => None,
            })
            .collect();
        let on_view: Vec<String> = live_layers.iter().map(|(id, _)| id.clone()).collect();
        // This frame's camera frames: one step per tick while on the View
        // (counted), the newest otherwise (not counted: nobody is watching).
        let mut published = Vec::new();
        for (id, up) in &self.live_uploaders {
            let newest = up.ring.newest_seq();
            let sync = self.live_sync.entry(id.clone()).or_default();
            let seq = if on_view.contains(id) {
                sync.advance(newest)
            } else {
                sync.drawn_seq = newest;
                newest
            };
            // The chosen frame, or — if the ring no longer holds it — the
            // newest, and then the synchroniser moves to what is shown, so
            // the View never steps back to an older frame next tick.
            let shown = match up.ring.claim(seq) {
                Some(tex) => Some(tex),
                None => {
                    let n = up.ring.newest_seq();
                    let tex = up.ring.claim(n);
                    if tex.is_some() && n > sync.drawn_seq {
                        if on_view.contains(id) {
                            sync.skips += n - sync.drawn_seq - 1;
                        }
                        sync.drawn_seq = n;
                    }
                    tex
                }
            };
            // None before its first picture, and while one of another size is
            // on its way up (another camera): the last one stays until then.
            if let Some(tex) = shown {
                self.live_now.insert(id.clone(), tex);
            }
            published.push((id.clone(), (sync.clone(), up.ring.clone())));
        }
        if !published.is_empty() && !self.injected_live_publish_hold {
            let mut out = self.state.live.sync.locked();
            for (id, v) in published {
                out.insert(id, v);
            }
        }
        // Every source is looked at, on the View or not: one that has been
        // away all along is lost at once when it is taken.
        let now = Instant::now();
        let looked_at = self.live_looked_at.replace(now);
        let since = looked_at.map_or(Duration::ZERO, |t| now - t);
        let mut there = Vec::new();
        for id in self.live_uploaders.keys() {
            let Some(mailbox) = self.state.live.mailbox(id) else {
                continue;
            };
            let unseen = self.live_unseen.entry(id.clone()).or_default();
            if !unseen.look(&mailbox, since) {
                there.push(id);
            }
        }
        {
            let ids = self.live_uploaders.keys();
            let away: std::collections::BTreeSet<&String> =
                ids.filter(|id| !there.contains(id)).collect();
            let mut said = self.state.live.lost.locked();
            if !said.iter().eq(away.iter().copied()) {
                *said = away.into_iter().cloned().collect();
            }
        }
        let lost: Vec<&String> = on_view
            .iter()
            .filter(|id| !there.contains(id))
            .filter(|id| {
                let rects: Vec<[f32; 4]> = live_layers
                    .iter()
                    .filter(|(l, _)| l == *id)
                    .map(|(_, r)| *r)
                    .collect();
                crate::live::loss_takes_the_slate(id, &rects)
            })
            .collect();
        let held = self
            .state
            .fallback_held_by(crate::state::FallbackSource::LiveLoss);
        if !lost.is_empty() {
            self.live_fresh_since = None;
            {
                let mut away = self.state.live_away.locked();
                if !away.iter().eq(lost.iter().copied()) {
                    *away = lost.iter().map(|id| id.to_string()).collect();
                }
            }
            if !held {
                // The age of the newest frame when the slate went up: the
                // claim (§10.3, one frame after the deadline) is about this
                // number, not about when a source decided to stop.
                let age_ms = lost
                    .iter()
                    .filter_map(|id| self.state.live.mailbox(id).and_then(|m| m.age()))
                    .map(|a| a.as_millis() as u64)
                    .min()
                    .unwrap_or(u64::MAX);
                tracing::warn!(frame, sources = ?lost, age_ms, "live source lost on the View: fallback slate");
                self.state
                    .engage_fallback(crate::state::FallbackSource::LiveLoss);
            }
            return resync;
        }
        if !held {
            return resync;
        }
        let since = *self.live_fresh_since.get_or_insert_with(Instant::now);
        // Another scene that has none of those lost is on at once.
        let left = {
            let away = self.state.live_away.locked();
            !away.iter().any(|id| on_view.contains(id))
        };
        if left || since.elapsed() >= Duration::from_millis(crate::live::LIVE_RECOVER_MS) {
            tracing::info!(
                frame,
                "live source recovered (or left the View): slate released"
            );
            self.state
                .release_fallback(crate::state::FallbackSource::LiveLoss);
            self.live_fresh_since = None;
        }
        resync
    }

    /// The runtime graphics' draws (`graphic.show`, `breaking.show`;
    /// [`crate::graphics`]), after the declared overlays: the overlay level,
    /// View only, covered by a fallback slate like every overlay.
    fn graphic_draws(&self, frame: u64, draws: &mut Draws) {
        let layers = self.state.graphics.locked().layers();
        for layer in layers {
            self.push_layer(Bus::View, &layer, 1.0, Clock::from(frame, 0), draws);
        }
    }

    /// Read the Preview target back as RGBA8.
    pub async fn readback_preview(&self) -> Vec<u8> {
        self.gpu.readback_rgba(&self.targets.preview).await
    }
}

/// An overlay's opacity this frame, a pure function of the master clock and the
/// frame it went on/off air (§7.10). `anim_start` is `master_frame + 1` as set
/// by the directive, so the first animated frame is `anim_start` and completion
/// lands at `anim_start + duration_frames - 1`.
/// The source index a plain clip's layer shows on `bus` at master frame
/// `frame`, for an item that went on air at `t0` (SPEC §12.8.1).
///
/// Inside its length: the master clock's index (§12.1). At or past its length
/// the clip has ended (rule 5, amended 2026-11-15). On the View the layer
/// holds the clip's last frame for as long as the item stays on the View, so
/// a clip with nothing after it never cuts to black; a take or a cut changes
/// the View's scene and so releases it. On the Preview an ended clip is not
/// drawn. The clip's audio is not held: it ends with the clip (§8.4).
fn clip_index_on(
    bus: Bus,
    frame: u64,
    t0: u64,
    length: u64,
    source_rate: u32,
    house_rate: u32,
) -> Option<u64> {
    match crate::decode::clip_source_index(frame, t0, length, source_rate, house_rate) {
        Some(i) => Some(i),
        None if bus == Bus::View && length > 0 && frame >= t0 => Some(length - 1),
        None => None,
    }
}

fn overlay_alpha(rt: crate::state::OverlayRuntime, frame: u64) -> f32 {
    use crate::state::OverlayPhase;
    match rt.phase {
        OverlayPhase::Steady => 1.0,
        OverlayPhase::Enter => {
            let elapsed = frame as i64 - rt.anim_start as i64 + 1;
            if elapsed <= 0 {
                0.0
            } else {
                (elapsed as f32 / rt.duration_frames.max(1) as f32).min(1.0)
            }
        }
        OverlayPhase::Exit => {
            let elapsed = frame as i64 - rt.anim_start as i64 + 1;
            if elapsed <= 0 {
                1.0
            } else {
                (1.0 - elapsed as f32 / rt.duration_frames.max(1) as f32).max(0.0)
            }
        }
    }
}

/// A picture in its place in a frame, in its own shape: `whole` is how far it
/// is from filling the place to being seen all of.
fn fitted(mut d: Draw, whole: Option<f32>) -> Draw {
    let Some(whole) = whole else { return d };
    let (w, h) = crate::gpu::luma_size(&d.tex).unwrap_or((d.tex.width(), d.tex.height()));
    // The part of it that is shown is a picture of its own.
    let [_, _, u, v] = d.how.uv;
    let size = |n: u32, part: f32| ((n as f32 * part).round() as u32).max(1);
    let placed = |fill| {
        let (size, frame) = ((size(w, u), size(h, v)), (VIEW_W, VIEW_H));
        crate::slides::placed(d.how.rect, size, frame, fill)
    };
    let ((over, part), (inside, all)) = (placed(true), placed(false));
    let mix = |a: [f32; 4], b: [f32; 4]| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * whole);
    d.how.uv = crate::frame::part_of(d.how.uv, mix(part, all));
    d.how.rect = mix(over, inside);
    d
}

impl RenderLoop {
    /// Resolve a text layer to a texture, shaping only when the content changed.
    ///
    /// The content of a clock is a function of the master clock, so this is
    /// called every frame — but the *string* changes about once a second, and
    /// the cache is keyed on the string. That is what keeps §6.5's no-per-frame-
    /// relayout rule true for an element whose face is literally a clock.
    fn text_texture(
        &self,
        t: &crate::scene::TextLayer,
        frame: u64,
        rect: [f32; 4],
    ) -> Option<wgpu::Texture> {
        let content = self.resolve_text(t, frame);
        if content.is_empty() {
            return None;
        }
        let w = self.view_target().width().max(1);
        let h = self.view_target().height().max(1);
        let spec = crate::text_prep::spec_for(&content, t.color, w, h, rect);
        let key = crate::text_prep::key_for(&t.element_id, &spec);

        if let Some(hit) = self.text_cache.locked().get(&key) {
            return Some(hit.clone());
        }

        // Prepared off the render thread (a command's text, or a clock face a
        // `clock.configure` prepared): adopt it. A lookup, no shaping.
        if let Some(p) = self.text_prep.take(&key) {
            self.adopt_text(&t.element_id, key, p.tex.clone());
            return Some(p.tex);
        }

        // Text a command put on air is never shaped here. Its handler prepared
        // it before acknowledging; not finding it means the worker is behind,
        // and the honest frame draws the layer as nothing and counts it.
        if t.prepared_only {
            self.text_prep
                .misses_total
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.text_prep.request(key, &t.element_id, spec);
            return None;
        }

        // Declared text (the package's own strings, clock faces): shaped here
        // on the frame its content first appears, as before this worker. A
        // text that cannot become a texture is drawn as nothing and
        // remembered, so this frame path does not reshape it every frame.
        let made = self.shape_here(&t.element_id, &key, &spec)?;
        self.adopt_text(&t.element_id, key, made.tex.clone());
        Some(made.tex)
    }

    /// The picture of a text of the package's own, made on this frame.
    fn shape_here(
        &self,
        element_id: &str,
        key: &str,
        spec: &crate::text::TextSpec,
    ) -> Option<crate::belt::Strip<wgpu::Texture>> {
        if self.text_refused.locked().contains(key) {
            return None;
        }
        let shaped = {
            let mut book = self.fonts.locked();
            crate::text::TextRaster::rasterize_checked(&mut book, spec)
        };
        let raster = match shaped {
            Ok(r) => r,
            Err(crate::text::TextRefusal::Nothing) => return None,
            Err(too_large) => {
                tracing::warn!(element = %element_id, reason = %too_large, "declared text refused; the layer draws nothing");
                self.text_refused.locked().insert(key.to_string());
                return None;
            }
        };
        self.text_rasterizations
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let tex = match crate::text_prep::make_texture_checked(
            &self.gpu.device,
            &self.gpu.queue,
            raster.width,
            raster.height,
            &raster.rgba,
            element_id,
        ) {
            Ok(tex) => tex,
            Err(why) => {
                tracing::warn!(element = %element_id, reason = %why, "declared text refused; the layer draws nothing");
                self.text_refused.locked().insert(key.to_string());
                return None;
            }
        };
        let wide = raster.text_width.max(1) as f32;
        Some(crate::belt::Strip {
            tex,
            wide,
            part: wide / raster.width as f32,
        })
    }

    /// What of a ticker is in its box at this frame ([`crate::belt`]). Its
    /// pictures are made by the text worker before they are due; only the
    /// show's own words, which nothing has asked for, are made here, as every
    /// declared text is.
    fn ticker(
        &self,
        t: &crate::scene::TextLayer,
        layer: &Layer,
        alpha: f32,
        frame: u64,
        list: &mut Vec<Draw>,
    ) {
        use crate::belt::{Item, Made, Strip, What};
        let crate::scene::TextContent::Static(own) = &t.content else {
            return;
        };
        let size = {
            let target = self.view_target();
            [target.width().max(1), target.height().max(1)]
        };
        let [vw, vh] = size.map(|s| s as f32);
        let rect = crate::text_prep::inset_rect(layer.rect, t.text_inset_px, size[0], size[1]);
        let band = crate::belt::Band::of(rect, t.color, size);
        let told = self.state.graphics.locked().ticker.clone();
        let words: Arc<[Item]> = match told.items.is_empty() {
            true => [Item::plain(own)].into(),
            false => told.items.clone(),
        };
        let mut belts = self.belts.locked();
        let which = (t.element_id.clone(), [band.wide as u32, band.high as u32]);
        let belt = belts.entry(which).or_default();
        // A few at the most: a frame does not wait for a long text.
        let mut here = 3 * usize::from(told.items.is_empty());
        let mut make = |spec: &crate::text::TextSpec| {
            let key = crate::text_prep::key_for(&t.element_id, spec);
            if let Some(p) = self.text_prep.take(&key) {
                let wide = p.text_width as f32;
                return Made::Yes(Strip {
                    tex: p.tex,
                    wide,
                    part: wide / p.width as f32,
                });
            }
            if self.text_prep.refuses(&key) {
                return Made::Never;
            }
            if here > 0 {
                here -= 1;
                let made = self.shape_here(&t.element_id, &key, spec);
                return made.map_or(Made::Never, Made::Yes);
            }
            self.text_prep
                .request_strip(key, &t.element_id, spec.clone());
            Made::NotYet
        };
        let time = crate::belt::Time {
            frame,
            rate: self.house_rate,
            speed: t.speed_px_per_frame,
        };
        let seen = belt.show(&told, &words, band, time, &mut make);
        drop(belts);
        // On whole pixels: the words are drawn as they were shaped.
        let (left, top) = ((rect[0] * vw).round(), (rect[1] * vh).round());
        let place = |[x, y, w, h]: [f32; 4]| [(left + x) / vw, (top + y) / vh, w / vw, h / vh];
        let there = layer.opacity * alpha;
        for s in seen {
            list.push(match s.what {
                What::Words { tex, uv } => Draw::new(
                    tex,
                    LayerUniform {
                        uv,
                        ..LayerUniform::plain([1.0, 1.0, 1.0, there], place(s.at))
                    },
                ),
                What::Fill {
                    color: [r, g, b, a],
                    whole,
                    round,
                } => Draw::new(
                    self.white.clone(),
                    LayerUniform {
                        within: place(whole),
                        cut: [round / vh, 0.0, 0.0, 1.0],
                        ..LayerUniform::plain([r, g, b, a * there], place(s.at))
                    },
                ),
            });
        }
    }

    /// Make `key` the element's one cached texture. One entry per element is
    /// what keeps a stream of updates from accumulating textures.
    fn adopt_text(&self, element_id: &str, key: String, tex: wgpu::Texture) {
        let prefix = format!("{element_id}|");
        let mut cache = self.text_cache.locked();
        cache.retain(|k, _| !k.starts_with(&prefix));
        cache.insert(key, tex);
    }

    /// The string a text layer shows at this frame. A declared clock shows the
    /// configuration `clock.configure` set, if any.
    fn resolve_text(&self, t: &crate::scene::TextLayer, frame: u64) -> String {
        match &t.content {
            crate::scene::TextContent::Static(s) => s.clone(),
            crate::scene::TextContent::Clock(c) => {
                let over = self
                    .state
                    .graphics
                    .locked()
                    .clock_overrides
                    .get(&t.element_id)
                    .cloned();
                self.clock_face(over.as_ref().unwrap_or(c), frame)
            }
        }
    }

    /// Render a clock face (§16.13).
    ///
    /// `showElapsed` reads the **master clock** and never wall time — the whole
    /// point of a show-elapsed clock is that it agrees with the frames going to
    /// air, and a host clock that slews would disagree with them.
    fn clock_face(&self, c: &crate::scene::ClockSpec, frame: u64) -> String {
        clock_face_inner(c, frame, self.house_rate)
    }
}

/// The clock-face derivation, exposed for tests.
///
/// A test that restates the formatting logic proves only that it can restate
/// it. This is the same function the render loop calls, so an assertion here is
/// an assertion about what goes to air.
pub fn clock_face_for_test(c: &crate::scene::ClockSpec, frame: u64, house_rate: u32) -> String {
    clock_face_inner(c, frame, house_rate)
}

/// The derivation itself, free of `self` so both callers share one copy.
fn clock_face_inner(c: &crate::scene::ClockSpec, frame: u64, house_rate: u32) -> String {
    let rate = house_rate.max(1) as u64;
    let total_seconds = if c.show_elapsed {
        frame / rate
    } else {
        // The host's local time of day (v0.4.45 row 2): seconds since the
        // epoch alone are UTC, eight hours off on a California show.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        nbe_decode::local_time::local_secs(now).max(0) as u64
    };
    let h = (total_seconds / 3600) % 24;
    let m = (total_seconds / 60) % 60;
    let sec = total_seconds % 60;
    let colon = if c.blink_colon && frame % rate >= rate / 2 {
        " "
    } else {
        ":"
    };
    match c.format.as_str() {
        "HH:mm" => format!("{h:02}{colon}{m:02}"),
        "hh:mm A" => {
            let ampm = if h < 12 { "AM" } else { "PM" };
            let h12 = if h % 12 == 0 { 12 } else { h % 12 };
            format!("{h12:02}{colon}{m:02} {ampm}")
        }
        _ => format!("{h:02}{colon}{m:02}{colon}{sec:02}"),
    }
}

/// Build the composite pipeline for one colour-target format.
///
/// The format is a parameter because the View is not always `Rgba8Unorm` any
/// more. A zero-copy record surface is `Bgra8Unorm` — that is forced by the
/// other end of the chain, where VideoToolbox wants `kCVPixelFormatType_32BGRA`
/// — and wgpu refuses a pipeline whose colour target does not match the render
/// pass attachment:
///
///   "Render pipeline targets are incompatible with render pass ... the
///    RenderPass uses textures with formats [Some(Bgra8Unorm)] but the
///    RenderPipeline with 'composite' label uses attachments with formats
///    [Some(Rgba8Unorm)]"
///
/// Found by the step-4 retarget test. The memo's Q2 argued the retarget was a
/// drop-in because "the IOSurface-backed texture is a `wgpu::Texture` like any
/// other"; it is, but its FORMAT is not the View's, and Q2's carried obligation
/// named only dimensions. Both are now asserted — dimensions in
/// [`RenderLoop::set_view_surface`], format by there being a pipeline for it.
///
/// The shader is unchanged and needs no variant: a fragment shader writes an
/// RGBA-ordered `vec4`, and the attachment's format decides how that lands in
/// memory. Nothing swizzles in the shader, so nothing can disagree.
fn build_pipeline(
    gpu: &Gpu,
    format: wgpu::TextureFormat,
) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout) {
    let shader = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("composite"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
    let bind_layout = gpu
        .device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layer"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
    let layout = gpu
        .device
        .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("composite"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
    let pipeline = gpu
        .device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("composite"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
    (pipeline, bind_layout)
}

const SHADER: &str = r#"
struct Params {
  color: vec4<f32>,
  rect: vec4<f32>,
  uv: vec4<f32>,
  clip: vec4<f32>,
  // A 4:2:0 frame's size; 1 for a picture made of others; and 1 for a line of
  // a chart, of which the next three say something else (`lined`).
  luma: vec4<f32>,
  // The wall's hue, how bright it is, and 1 to take it out by the one, 2 by
  // the other; then where it is gone, where all is kept, how much of its light
  // is taken back and how wide the edge is; then the part that is kept.
  wall: vec4<f32>,
  how: vec4<f32>,
  matte: vec4<f32>,
  // The opening a wipe's scene is seen through: which shape, how far it is, how
  // wide its edge and the frame for its height; then the way it runs.
  shape: vec4<f32>,
  run: vec4<f32>,
  // What each colour is multiplied by, and the power it is raised to; then the
  // contrast, how full the colours are, how sharp and how round the corners.
  tone: vec4<f32>,
  edges: vec4<f32>,
  // A step of a blur along its line, and how many each way.
  blur: vec4<f32>,
  // The box it is a part of; then how round that is, how wide its edge when
  // there is only that, how soft it ends, and 1 for one that there is.
  within: vec4<f32>,
  cut: vec4<f32>,
};
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var pattern: texture_2d<f32>;

struct VsOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
  // Where on the target, normalised: what the clip is tested against.
  @location(1) at: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
  var corners = array<vec2<f32>, 6>(
    vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
    vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0)
  );
  let c = corners[i];
  let x = p.rect.x + c.x * p.rect.z;
  let y = p.rect.y + c.y * p.rect.w;
  var out: VsOut;
  out.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
  // uv = (0,0,1,1) reproduces `out.uv = c` exactly, which is what every
  // non-scrolling layer passes.
  out.uv = c * p.uv.zw + p.uv.xy;
  out.at = vec2<f32>(x, y);
  return out;
}

// A 4:2:0 frame's chroma, the two bytes at column i, row j of its half-size
// picture, which lies under the luma.
fn chroma(i: vec2<i32>, size: vec2<i32>) -> vec2<f32> {
  let c = clamp(i, vec2<i32>(0), size / 2 - 1);
  let at = vec2<i32>(c.x * 2, size.y + c.y);
  return vec2<f32>(textureLoad(tex, at, 0).r, textureLoad(tex, at + vec2<i32>(1, 0), 0).r);
}

// A 4:2:0 frame's colour: BT.709, video range (nbe-decode's Layout::Nv12).
fn nv12(uv: vec2<f32>) -> vec4<f32> {
  let size = p.luma.xy;
  // In luma pixels, never past the last row's middle: under it is chroma.
  let at = clamp(uv * size, vec2<f32>(0.5), size - 0.5);
  let y = textureSampleLevel(tex, samp, at / vec2<f32>(size.x, size.y * 1.5), 0.0).r;
  // A chroma sample sits on every other column, and between two rows.
  let c = vec2<f32>((at.x - 0.5) * 0.5, at.y * 0.5 - 0.5);
  let i = vec2<i32>(floor(c));
  let part = c - floor(c);
  let whole = vec2<i32>(size);
  let above = mix(chroma(i, whole), chroma(i + vec2<i32>(1, 0), whole), part.x);
  let below = mix(chroma(i + vec2<i32>(0, 1), whole), chroma(i + vec2<i32>(1, 1), whole), part.x);
  let l = (y * 255.0 - 16.0) / 219.0;
  let d = (mix(above, below, part.y) * 255.0 - 128.0) / 224.0;
  let rgb = vec3<f32>(
    l + 1.5748 * d.y,
    l - 0.1873 * d.x - 0.4681 * d.y,
    l + 1.8556 * d.x,
  );
  return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// How bright, and the hue: `key.rs` has the same sum.
fn split(c: vec3<f32>) -> vec3<f32> {
  let y = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
  return vec3<f32>(y, (c.b - y) / 1.8556, (c.r - y) / 1.5748);
}

// How much of a colour is kept: 0 is the wall.
fn keeps(c: vec3<f32>) -> f32 {
  let s = split(c);
  var near = 1.0 - max(abs(s.x - p.wall.z), 2.0 * length(s.yz)) / 0.25;
  if (p.wall.w < 1.5) {
    let size = length(p.wall.xy);
    let dir = p.wall.xy / size;
    let along = dot(s.yz, dir);
    // In the shade it has less colour, by as much as it has less light.
    let lit = clamp(s.x / p.wall.z, 0.35, 1.0);
    near = (along - length(s.yz - dir * along)) / (size * lit);
  }
  return 1.0 - smoothstep(p.how.y, p.how.x, near);
}

fn picture(uv: vec2<f32>) -> vec4<f32> {
  if (p.luma.x > 0.0) {
    return nv12(uv);
  }
  return plain(textureSampleLevel(tex, samp, uv, 0.0));
}

// A picture made of others has its transparency in its colours.
fn plain(c: vec4<f32>) -> vec4<f32> {
  if (p.luma.z > 0.0 && c.a > 0.0) {
    return vec4<f32>(min(c.rgb / c.a, vec3<f32>(1.0)), c.a);
  }
  return c;
}

// The picture without the wall behind it (SPEC 7.11).
fn keyed(c: vec4<f32>, uv: vec2<f32>) -> vec4<f32> {
  if (uv.x < p.matte.x || uv.y < p.matte.y || uv.x > p.matte.z || uv.y > p.matte.w) {
    return vec4<f32>(0.0);
  }
  var kept = keeps(c.rgb);
  if (p.how.w > 0.0) {
    var size = p.luma.xy;
    if (size.x == 0.0) {
      size = vec2<f32>(textureDimensions(tex));
    }
    let d = p.how.w / size;
    let round = keeps(picture(uv + vec2<f32>(d.x, 0.0)).rgb)
      + keeps(picture(uv - vec2<f32>(d.x, 0.0)).rgb)
      + keeps(picture(uv + vec2<f32>(0.0, d.y)).rgb)
      + keeps(picture(uv - vec2<f32>(0.0, d.y)).rgb);
    kept = (2.0 * kept + round) / 6.0;
  }
  var rgb = c.rgb;
  if (p.wall.w < 1.5) {
    // The wall's own light on who is before it, as bright as it was.
    let s = split(rgb);
    let dir = normalize(p.wall.xy);
    let hue = s.yz - dir * max(dot(s.yz, dir), 0.0) * p.how.z;
    let r = s.x + 1.5748 * hue.y;
    let b = s.x + 1.8556 * hue.x;
    let g = (s.x - 0.2126 * r - 0.0722 * b) / 0.7152;
    rgb = clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
  }
  return vec4<f32>(rgb, c.a * kept);
}

// Its colours as they are set (SPEC 7.18): `effects.rs` has the same sum.
fn toned(c: vec3<f32>) -> vec3<f32> {
  let lit = pow(min(c * p.tone.rgb, vec3<f32>(1.0)), vec3<f32>(p.tone.w));
  let far = (lit - 0.5) * p.edges.x + 0.5;
  return clamp(mix(vec3<f32>(split(far).x), far, p.edges.y), vec3<f32>(0.0), vec3<f32>(1.0));
}

// How bright it is there, and whether anything is.
fn light(uv: vec2<f32>) -> vec2<f32> {
  if (p.luma.x > 0.0) {
    let at = clamp(uv * p.luma.xy, vec2<f32>(0.5), p.luma.xy - 0.5);
    let y = textureSampleLevel(tex, samp, at / (p.luma.xy * vec2<f32>(1.0, 1.5)), 0.0).r;
    return vec2<f32>((y * 255.0 - 16.0) / 219.0, 1.0);
  }
  let c = plain(textureSampleLevel(tex, samp, uv, 0.0));
  return vec2<f32>(split(c.rgb).x * c.a, c.a);
}

// How much brighter it is there than round it, `d` away.
fn stands_out(uv: vec2<f32>, d: vec2<f32>) -> f32 {
  let x = vec2<f32>(d.x, 0.0);
  let y = vec2<f32>(0.0, d.y);
  let round = light(uv + x) + light(uv - x) + light(uv + y) + light(uv - y);
  let here = light(uv);
  if (here.y <= 0.0 || round.y <= 0.0) {
    return 0.0;
  }
  return here.x / here.y - round.x / round.y;
}

// The picture along a line, the nearer the more of it; its colours have its
// transparency in them.
fn blurred(uv: vec2<f32>) -> vec4<f32> {
  let half = 0.5 / vec2<f32>(textureDimensions(tex));
  let steps = i32(p.blur.z);
  var sum = vec4<f32>(0.0);
  var all = 0.0;
  for (var i = -steps; i <= steps; i++) {
    let far = f32(i) / p.blur.z;
    let much = exp(-4.5 * far * far);
    let at = clamp(uv + f32(i) * p.blur.xy, p.uv.xy + half, p.uv.xy + p.uv.zw - half);
    sum += much * textureSampleLevel(tex, samp, at, 0.0);
    all += much;
  }
  return sum / all;
}

// How much of the box is there, its corners round; `pixel` is one's height.
fn rounded(at: vec2<f32>, pixel: f32) -> f32 {
  let shape = vec2<f32>(16.0 / 9.0, 1.0);
  let half = p.rect.zw * shape * 0.5;
  let round = p.edges.w * min(half.x, half.y);
  let q = abs((at - p.rect.xy) * shape - half) - half + round;
  let out = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - round;
  return clamp(0.5 - out / pixel, 0.0, 1.0);
}

// How much of the box it is a part of is there (SPEC 7.19), or of its edge.
fn boxed(at: vec2<f32>, pixel: f32) -> f32 {
  let shape = vec2<f32>(16.0 / 9.0, 1.0);
  let half = p.within.zw * shape * 0.5;
  let round = min(p.cut.x, min(half.x, half.y));
  let q = abs((at - p.within.xy) * shape - half) - half + round;
  let out = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - round;
  let soft = max(p.cut.z, pixel);
  let inside = clamp(0.5 - out / soft, 0.0, 1.0);
  if (p.cut.y > 0.0) {
    return inside * clamp(0.5 + (out + p.cut.y) / pixel, 0.0, 1.0);
  }
  // A shadow has no line where it begins or ends.
  return select(inside, inside * inside * (3.0 - 2.0 * inside), p.cut.z > 0.0);
}

// When the opening comes to a place on the frame: 0 at its start, 1 at its end.
fn comes(at: vec2<f32>) -> f32 {
  let along = dot(at, p.run.xy) + p.run.z;
  let out = (at - 0.5) * vec2<f32>(p.shape.w, 1.0);
  var when = 0.0;
  switch i32(p.shape.x) {
    case 1: { return along; }
    case 4: { return abs(abs(along - 0.5) * 2.0 - p.run.w); }
    case 5: { return fract(along * 8.0); }
    case 2: { when = length(out) / length(vec2<f32>(p.shape.w, 1.0) * 0.5); }
    case 3: { when = fract(atan2(out.x, -out.y) / 6.28318530718 + 1.0); }
    default: { when = split(textureSampleLevel(pattern, samp, at, 0.0).rgb).x; }
  }
  return when * p.run.x + p.run.z;
}

// How much of it is there: all behind the edge, nothing before it.
fn there(at: vec2<f32>) -> f32 {
  let soft = p.shape.z;
  return clamp((p.shape.y * (1.0 + soft) - comes(at)) / soft, 0.0, 1.0);
}

// How much is left of a picture of a slideshow that another comes in the place
// of (SPEC 7.17), under it: with both as much of what is behind them is seen as
// through a mix of the two.
fn left(at: vec2<f32>) -> f32 {
  let uv = at * p.run.xy + p.run.zw;
  var over = 0.0;
  if (all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0))) {
    over = textureSampleLevel(pattern, samp, uv, 0.0).a * p.shape.y * p.color.a;
  }
  return (1.0 - p.shape.y) / (1.0 - over);
}

// A point of a line of a chart: how high it is, 0 to 1, or less than 0 where
// there is none; and how far along the line.
fn point(i: i32) -> vec2<f32> {
  let t = round(textureLoad(tex, vec2<i32>(i, 0), 0) * 255.0);
  let high = t.r * 256.0 + t.g;
  return vec2<f32>(select(high / 65534.0, -1.0, high > 65534.5), (t.b * 256.0 + t.a) / 65535.0);
}

// How much of a line of a chart is at a place (SPEC 7.20). `wall` is where its
// numbers run, from the first to the last and from the highest to the lowest;
// `how` half its width, how far it has come, how much of it there is where it is
// broken, and into how many pieces.
fn lined(at: vec2<f32>, pixel: f32) -> f32 {
  let shape = vec2<f32>(16.0 / 9.0, 1.0);
  let size = p.wall.zw * shape;
  let here = (at - p.wall.xy) * shape;
  let last = i32(textureDimensions(tex).x) - 1;
  let step = size.x / f32(last);
  let far = p.how.x + pixel;
  let i = i32(floor(here.x / step));
  let each = clamp(i32(ceil(far / step)), 1, 23);
  // Most of its box it is nowhere near.
  let mid = clamp(i, 0, last);
  var ends = textureLoad(tex, vec2<i32>(mid, 1), 0).rg;
  if (each > 7) {
    let a = textureLoad(tex, vec2<i32>(max(mid - 16, 0), 1), 0).rg;
    let b = textureLoad(tex, vec2<i32>(min(mid + 16, last), 1), 0).rg;
    ends = vec2<f32>(min(ends.x, min(a.x, b.x)), max(ends.y, max(a.y, b.y)));
  }
  if (here.y < (1.0 - ends.y) * size.y - far || here.y > (1.0 - ends.x) * size.y + far) {
    return 0.0;
  }
  let first = clamp(i - each, 0, last);
  var a = point(first);
  var was = vec2<f32>(f32(first) * step, (1.0 - a.x) * size.y);
  var near = 1.0e9;
  var along = 0.0;
  if (a.x >= 0.0) {
    near = distance(here, was);
    along = a.y;
  }
  for (var j = first + 1; j <= min(i + each + 1, last); j++) {
    let b = point(j);
    let next = vec2<f32>(f32(j) * step, (1.0 - b.x) * size.y);
    if (b.x >= 0.0) {
      var t = 1.0;
      if (a.x >= 0.0) {
        let way = next - was;
        t = clamp(dot(here - was, way) / dot(way, way), 0.0, 1.0);
      }
      let d = distance(here, select(next, mix(was, next, t), a.x >= 0.0));
      if (d < near) {
        near = d;
        along = select(b.y, mix(a.y, b.y, t), a.x >= 0.0);
      }
    }
    a = b;
    was = next;
  }
  var much = clamp((p.how.x - near) / pixel + 0.5, 0.0, 1.0);
  if (p.how.y < 1.0) {
    much = much * clamp((p.how.y * size.x - here.x) / pixel + 0.5, 0.0, 1.0);
  }
  if (p.how.z < 1.0) {
    // From the middle of the nearest piece, in pieces.
    let off = abs(fract(along * p.how.w - 0.5 * p.how.z + 0.5) - 0.5);
    let soft = pixel * p.how.w / p.matte.x;
    much = much * clamp((0.5 * p.how.z - off) / soft + 0.5, 0.0, 1.0);
  }
  return much;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
  // Sampled first: a texture sample needs uniform control flow, and so does
  // what a pixel of the target is.
  var c = plain(textureSample(tex, samp, in.uv));
  let step = fwidth(in.uv);
  let pixel = fwidth(in.at.y);
  if (p.luma.x > 0.0) {
    c = nv12(in.uv);
  }
  if (p.blur.z > 0.0) {
    c = plain(blurred(in.uv));
  }
  if (p.luma.w > 0.0) {
    c = vec4<f32>(1.0, 1.0, 1.0, lined(in.at, pixel));
  } else if (p.wall.w > 0.0) {
    c = keyed(c, in.uv);
  }
  if (p.edges.z > 0.0) {
    var size = p.luma.xy;
    if (size.x == 0.0) {
      size = vec2<f32>(textureDimensions(tex));
    }
    let more = 1.5 * p.edges.z * stands_out(in.uv, max(step, 1.0 / size));
    c = vec4<f32>(clamp(c.rgb + more, vec3<f32>(0.0), vec3<f32>(1.0)), c.a);
  }
  if (p.tone.w > 0.0) {
    c = vec4<f32>(toned(c.rgb), c.a);
  }
  if (p.edges.w > 0.0) {
    c.a = c.a * rounded(in.at, pixel);
  }
  if (p.cut.w > 0.0) {
    c.a = c.a * boxed(in.at, pixel);
  }
  c = c * p.color;
  if (p.shape.x == 7.0) {
    c.a = c.a * left(in.at);
  } else if (p.shape.x > 0.0) {
    c.a = c.a * there(in.at);
  }
  if (in.at.x < p.clip.x || in.at.x >= p.clip.z || in.at.y < p.clip.y || in.at.y >= p.clip.w) {
    discard;
  }
  return c;
}
"#;
