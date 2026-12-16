//! Main-loop record handoff (Prompt 09 WU-pipe, SPEC §9.3).
//!
//! Runs AFTER `render_frame` and its deadline check, which are untouched. Two
//! pure functions the loop calls per recorded frame:
//!
//! 1. [`should_skip_record_frame`]: the budget pre-check. When the View's
//!    measured time already meets or exceeds the frame budget, the record
//!    frame SKIPS before any readback — no readback await, no encode, no
//!    pushes. Un-timed: a skip costs nothing by definition. Record degrades,
//!    View never waits.
//! 2. [`handoff_record_frame`]: `try_send` the readback to the record thread
//!    over the bounded channel. A full channel sheds (never blocks) and
//!    reports `sent=false` so the loop counts the skip. The caller's measured
//!    readback plus the handoff itself form [`HandoffOutcome::feed_ms`] — the
//!    loop's `record_tap_ms` input, kept OFF the render budget by construction
//!    (measured here, only ever added to the record counter).
//!
//! No threads, no file I/O, no encode here: the record thread
//! ([`thread`](crate::record::thread)) owns the encoder, the writer, and the
//! tap drain. `record.stop` / `show.stop` quiescence ends the take there.

use crate::lock::LockExt;
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nbe_decode::zerocopy::{SharedSurface, SurfacePool};

use crate::record::thread::RecordMsg;
use crate::record::{CountSkip, SkipPath};

/// What one record handoff did, for the loop's separate accounting and tests.
#[derive(Debug)]
pub struct HandoffOutcome {
    /// True when the frame reached the record thread's queue.
    pub sent: bool,
    /// Handoff cost in milliseconds: the caller's measured readback PLUS the
    /// `try_send` — the loop's `record_tap_ms` input, kept OFF the render
    /// budget by construction. Zero on a shed handoff performed with
    /// `Duration::ZERO` readback (nothing was spent: the frame never left).
    pub feed_ms: f64,
}

/// Budget pre-check (degradation ladder: record yields, View never waits).
/// `render_elapsed` is the View's measured time this frame, `budget` its
/// frame budget (`None` while STOPPED: always feed — a missed deadline is
/// meaningless with no show clock running).
pub fn should_skip_record_frame(render_elapsed: Duration, budget: Option<Duration>) -> bool {
    match budget {
        Some(b) => render_elapsed >= b,
        None => false,
    }
}

// ---------------------------------------------------------------------------
// The draw's completion (R31)
// ---------------------------------------------------------------------------

/// How long the record thread waits for the GPU to finish a frame's View draw
/// before it gives the frame up. A draw takes milliseconds; a GPU that has not
/// finished in a second is stalled, and the frame is skipped (counted), never
/// encoded from a surface the draw has not reached. The wait is the record
/// thread's: the View never waits for it.
pub const DRAW_WAIT: Duration = Duration::from_secs(1);

/// How often the record thread re-checks a draw it is waiting on. Each check
/// is a zero-timeout poll; the thread sleeps between them (see [`DrawDone`]'s
/// wait for why it never blocks inside wgpu).
pub const DRAW_POLL: Duration = Duration::from_micros(500);

/// A frame's View draw, as the GPU will report it done.
///
/// R31: on the zero-copy path the View draws into a pool surface and the
/// surface goes to the encoder after `submit` returns, which is before the GPU
/// has finished the draw. VideoToolbox could read it first and record the
/// picture the surface held before: the previous frame usually (the pool
/// hands out its first free surface, mostly the same one), an older one when
/// another surface was used (S1's frame 41 in frame 43's slot). Measured on
/// the normative machine by R31's probe: 20 and 28 such frames in 10 minutes
/// without a completion wait, 0 and 0 with one. The record thread now waits on
/// this before encoding.
pub trait AwaitDraw {
    /// Block until the GPU reports the draw complete, at most `timeout`.
    /// False when it did not.
    fn wait(&self, timeout: Duration) -> bool;
}

/// Set when the GPU has finished a View submission. `queue.on_submitted_work_done`
/// sets it, and that callback runs inside a device poll: the render thread's
/// own, at the start of every frame (`render_frame`).
#[derive(Debug, Default)]
pub struct DrawDoneFlag {
    done: std::sync::Mutex<bool>,
    cv: std::sync::Condvar,
}

impl DrawDoneFlag {
    /// The GPU finished the submission: wake every waiter.
    pub fn set(&self) {
        *self.done.locked() = true;
        self.cv.notify_all();
    }

    /// Wait for [`set`](Self::set), at most `timeout`; whether it was set.
    pub fn wait_for(&self, timeout: Duration) -> bool {
        let done = self.done.locked();
        let (done, _) = self.cv.wait_timeout_while(done, timeout, |d| !*d).unwrap();
        *done
    }
}

/// How long the render thread may go without polling before a waiter takes it
/// to be not drawing (a test's last frame, a show's end, a stalled loop) and
/// checks the fence itself, so that the frame is still encoded. The render
/// thread polls once a frame. 500 ms is 15 frames at 30 fps: a loop silent that
/// long is a watchdog matter, and the window covers CI's VM freezes (266 ms
/// seen on 11-24's starved runner).
/// ~~A fixed 100 ms wait on the flag~~ fell back on CI, where a slow GPU
/// finished later than that while the render thread polled throughout.
/// ~~250 ms~~ was too close to a starved CI runner's frame interval.
pub const RENDER_POLL_STALE: Duration = Duration::from_millis(500);

/// How often a waiter re-reads the render thread's poll count while it waits.
const FLAG_SLICE: Duration = Duration::from_millis(25);

/// The View draw's submission on the engine's device, and the flag its
/// completion sets.
///
/// **One poller** (the user's direction of 2026-11-24, item 1).
/// - **The defect.** The record and stream threads used to find the draw done
///   by polling the device every [`DRAW_POLL`] (500 µs). Each poll takes
///   wgpu-core's device and queue locks (`Device::command_indices`,
///   `Queue::life_tracker`).
/// - **The evidence.** On CI's 3-vCPU VMs a poller descheduled while holding
///   them blocked the render thread, as the lock probe (NBE_LOCK_TIMING)
///   measured: the render thread waited 13.0 and 20.4 ms on
///   `Queue::life_tracker` behind `nbe-record`. Frame 80 was submitted late
///   3 ms after one such wait.
/// - **The fix.** A waiter waits on the [`DrawDoneFlag`], which the render
///   thread's own once-a-frame poll sets, and touches no wgpu lock while that
///   thread keeps polling. Only when it has not polled for
///   [`RENDER_POLL_STALE`] (it is not drawing) does the waiter fall back to
///   its old zero-timeout fence check, so that a last frame is still encoded.
///
/// ~~The lock is held for microseconds.~~ (Measured: 8 ms and more on CI.)
/// It still never blocks inside wgpu, for the reason that rule exists:
/// a blocking `poll(Wait)` holds the snatch lock for its whole wait.
#[derive(Debug, Clone)]
pub struct DrawDone {
    device: wgpu::Device,
    submission: wgpu::SubmissionIndex,
    done: std::sync::Arc<DrawDoneFlag>,
    sync: std::sync::Arc<PollSync>,
}

/// What the render thread and the draw waiters share (one poller).
/// - `frames`: the render thread's frame count, the heartbeat a waiter reads
///   to tell "drawing" from "stopped".
/// - `waiters`: how many threads are inside [`DrawDone`]'s wait right now.
///   The render thread polls the device at a frame's start only while it is
///   above zero (2026-11-29). A poll with nobody waiting fired no flag anyone
///   needed, and on CI one held the render thread 40.5 ms ([CI-read], #241's
///   dress, step 5: frame_poll_ms 40.53 of render_ms 42.3, before any take).
/// - `polls`: the frame-start polls actually made (tests read it).
#[derive(Debug, Default)]
pub struct PollSync {
    pub frames: std::sync::atomic::AtomicU64,
    pub waiters: std::sync::atomic::AtomicUsize,
    pub polls: std::sync::atomic::AtomicU64,
}

/// Counts a waiter out of [`PollSync::waiters`] on every exit path.
struct Waiting<'a>(&'a PollSync);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0
            .waiters
            .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

impl DrawDone {
    pub fn new(
        device: wgpu::Device,
        submission: wgpu::SubmissionIndex,
        done: std::sync::Arc<DrawDoneFlag>,
        sync: std::sync::Arc<PollSync>,
    ) -> Self {
        Self {
            device,
            submission,
            done,
            sync,
        }
    }

    /// This frame's View draw, to wait on before an encoder reads the surface
    /// it drew into: `None` when the View did not draw this frame. The record
    /// loan (R31) and the stream handoff (R35) both take it from here.
    pub fn of_view(render: &crate::render::RenderLoop) -> Option<Self> {
        let submission = render.view_submission()?;
        let done = render.view_done()?;
        Some(Self::new(
            render.gpu.device.clone(),
            submission,
            done,
            render.poll_sync(),
        ))
    }

    /// This frame's Preview draw into the publish surface (v0.4.42 row 6):
    /// `None` when the Preview did not draw into one this frame.
    pub fn of_preview(render: &crate::render::RenderLoop) -> Option<Self> {
        let submission = render.preview_submission()?;
        let done = render.preview_done()?;
        Some(Self::new(
            render.gpu.device.clone(),
            submission,
            done,
            render.poll_sync(),
        ))
    }
}

impl AwaitDraw for DrawDone {
    fn wait(&self, timeout: Duration) -> bool {
        use std::sync::atomic::Ordering;
        let deadline = Instant::now() + timeout;
        // Counted in, so the render thread polls for us; out on every return.
        self.sync.waiters.fetch_add(1, Ordering::AcqRel);
        let _waiting = Waiting(&self.sync);
        // The render thread's poll fires the flag: no wgpu lock taken here,
        // for as long as that thread keeps polling.
        let mut polls = self.sync.frames.load(Ordering::Acquire);
        let mut polled_at = Instant::now();
        loop {
            let now = Instant::now();
            if now >= deadline {
                return self.done.wait_for(Duration::ZERO);
            }
            if self.done.wait_for(FLAG_SLICE.min(deadline - now)) {
                return true;
            }
            let p = self.sync.frames.load(Ordering::Acquire);
            if p != polls {
                polls = p;
                polled_at = Instant::now();
            } else if polled_at.elapsed() >= RENDER_POLL_STALE {
                break;
            }
        }
        // The render thread has stopped polling: check the fence ourselves.
        loop {
            match self.device.poll(wgpu::PollType::Wait {
                submission_index: Some(self.submission.clone()),
                timeout: Some(Duration::ZERO),
            }) {
                Ok(_) => return true,
                Err(wgpu::PollError::Timeout) if Instant::now() < deadline => {
                    std::thread::sleep(DRAW_POLL);
                }
                Err(_) => return false,
            }
        }
    }
}

/// Encode a zero-copy frame only once its draw is done: `None` (a skip, for
/// the caller to count) when the GPU did not finish within [`DRAW_WAIT`].
/// The one place the order lives, so a test holds it.
pub fn encode_after_draw<R>(drawn: &dyn AwaitDraw, encode: impl FnOnce() -> R) -> Option<R> {
    if !drawn.wait(DRAW_WAIT) {
        return None;
    }
    Some(encode())
}

/// Hand one recorded frame to the record thread. `rgba` is the View readback
/// the caller already awaited; `readback_elapsed` is how long that await cost
/// (folded into `feed_ms`, never into the render budget). Never blocks: a
/// full (or gone) channel sheds and reports `sent=false` for the loop's skip
/// counter.
pub fn handoff_record_frame(
    rgba: Vec<u8>,
    tx: &SyncSender<RecordMsg>,
    readback_elapsed: Duration,
) -> HandoffOutcome {
    send_record_frame(rgba, None, tx, readback_elapsed)
}

/// [`handoff_record_frame`] carrying the master frame the View drew (the
/// record trace's join, `NBE_RECORD_TRACE`).
fn send_record_frame(
    rgba: Vec<u8>,
    frame: Option<u64>,
    tx: &SyncSender<RecordMsg>,
    readback_elapsed: Duration,
) -> HandoffOutcome {
    let readback_ms = readback_elapsed.as_secs_f64() * 1000.0;
    let started = Instant::now();
    match tx.try_send(RecordMsg::Frame { rgba, frame }) {
        Ok(()) => HandoffOutcome {
            sent: true,
            feed_ms: readback_ms + started.elapsed().as_secs_f64() * 1000.0,
        },
        Err(_) => HandoffOutcome {
            sent: false,
            feed_ms: readback_ms,
        },
    }
}

// ---------------------------------------------------------------------------
// The zero-copy tap's two extra seams (ZERO-COPY Phase 3b, step 3)
// ---------------------------------------------------------------------------

/// Take this frame's surface, or count a skip — **asked before the draw**.
///
/// [`should_skip_record_frame`] above runs AFTER `render_frame`, because it
/// needs the View's measured time. The free-surface question cannot wait that
/// long: on the zero-copy path the draw goes *into* the surface, so by the time
/// the budget check runs the damage a missing surface would do is already done.
/// Asking here preserves the discipline's promise — record degrades, the View
/// never waits — at the only point where it can still be kept.
///
/// The counter is the same `skipped_record_frames` the budget skip and the
/// shed handoff feed, deliberately: `record_tap_ms` and the skip count are how
/// the two paths are compared in a soak, and a skip that counted differently
/// by path would make the span counters incomparable exactly when the
/// comparison matters.
pub fn acquire_record_surface(
    pool: &SurfacePool,
    skipped: &dyn CountSkip,
) -> Option<Arc<SharedSurface>> {
    match pool.acquire() {
        Some(s) => Some(s),
        None => {
            skipped.count(SkipPath::NoSurface, 1);
            None
        }
    }
}

/// Hand one drawn-into surface to the record thread. The mirror of
/// [`handoff_record_frame`], minus the readback that no longer happens.
///
/// `readback_elapsed` has no analogue here and there is no parameter for one:
/// the zero-copy path's `feed_ms` is the `try_send` alone, which is the
/// measurement the before/after table compares. A shed still reports
/// `sent=false` so the loop counts it — but note that a shed here is now the
/// *rare* case, because the free-surface question already refused the frames
/// the channel had no room for.
pub fn handoff_record_surface(
    surface: Arc<SharedSurface>,
    drawn: DrawDone,
    frame: u64,
    tx: &SyncSender<RecordMsg>,
) -> HandoffOutcome {
    let started = Instant::now();
    match tx.try_send(RecordMsg::Surface {
        surface,
        drawn,
        frame,
    }) {
        Ok(()) => HandoffOutcome {
            sent: true,
            feed_ms: started.elapsed().as_secs_f64() * 1000.0,
        },
        Err(_) => HandoffOutcome {
            sent: false,
            feed_ms: 0.0,
        },
    }
}

// ---------------------------------------------------------------------------
// The loop's two seams (ZERO-COPY Phase 3b, step 5)
// ---------------------------------------------------------------------------

/// What [`begin_tap_frame`] decided, carried across the draw.
///
/// `surface` is the pool's loan for THIS frame; holding it is what keeps the
/// surface out of the free list until the encoder is done.
#[derive(Debug, Default)]
pub struct TapLoan {
    surface: Option<Arc<SharedSurface>>,
    /// True when the take is on the zero-copy path at all. Distinguishes "this
    /// take is CPU readback" (`false`, `surface` None) from "this take is
    /// zero-copy but the pool was empty" (`true`, `surface` None) — the second
    /// has already counted its skip and must not count a second one, nor fall
    /// through to a readback the take did not choose.
    zero_copy_take: bool,
    /// R31: this frame's View draw into `surface`, set by [`Self::mark_drawn`]
    /// after the draw. A zero-copy surface without one is never handed off.
    drawn: Option<DrawDone>,
    /// The master frame the View drew (the record trace's join).
    frame: Option<u64>,
    /// SPEC §9.6 (v0.4.22 row 1): the take records the clean feed, so
    /// `surface` holds the clean pass, not the View, and is not the stream's
    /// to share.
    clean: bool,
}

impl TapLoan {
    pub fn is_zero_copy(&self) -> bool {
        self.zero_copy_take
    }
    pub fn has_surface(&self) -> bool {
        self.surface.is_some()
    }
    /// The take records the clean feed (v0.4.22 row 1).
    pub fn is_clean(&self) -> bool {
        self.clean
    }
    /// **After the draw**: record which submission drew this frame's View, and
    /// the master frame it drew. The record thread waits on that submission
    /// before the encoder reads the surface (R31). A View that failed to draw
    /// has no submission this frame, and its surface is then never handed off.
    pub fn mark_drawn(&mut self, render: &crate::render::RenderLoop, frame: u64) {
        self.frame = Some(frame);
        if self.surface.is_some() {
            self.drawn = DrawDone::of_view(render);
        }
    }

    /// Read-only share of this frame's surface (G1 both-live: one composite,
    /// N `Arc` holders). Cloning never moves the loan — the record handoff
    /// below is unchanged. No behavior change: pure getter.
    pub fn surface(&self) -> Option<Arc<SharedSurface>> {
        self.surface.clone()
    }
}

/// **Before the draw**: take this frame's surface and point the View at it.
///
/// The free-surface question cannot wait for the budget pre-check, which needs
/// the View's measured time and therefore runs after `render_frame`. On the
/// zero-copy path the draw goes INTO the surface, so by then a missing surface
/// has already cost a corrupted frame rather than a skipped one.
///
/// **Chain loss is an error here, not a quiet CPU frame.** A take that claims
/// `zeroCopy` and finds no pool has lost the chain mid-take, and Option A
/// (`docs/zero-copy-p3-design.md`, Q3') says such a take ends loudly rather
/// than substituting a transport nobody chose. `claims_zero_copy` is what
/// separates that from an ordinary CPU take, which also has no pool.
pub fn begin_tap_frame(
    render: &mut crate::render::RenderLoop,
    pool: Option<&SurfacePool>,
    claims_zero_copy: bool,
    skipped: &dyn CountSkip,
) -> Result<TapLoan, anyhow::Error> {
    let Some(pool) = pool else {
        if claims_zero_copy {
            anyhow::bail!(
                "E_NO_ZEROCOPY: the take's surface pool is gone mid-take; \
                 the chain was available at record.start and is not now"
            );
        }
        return Ok(TapLoan {
            clean: render.clean_feed(),
            ..TapLoan::default()
        });
    };
    let surface = acquire_record_surface(pool, skipped);
    // A clean take's surface takes the clean pass; the View draws where it
    // would without a take (v0.4.22 row 1).
    let clean = render.clean_feed();
    if let Some(s) = &surface {
        match clean {
            true => render.set_clean_feed(true, Some(s.clone()))?,
            false => render.set_view_surface(Some(s.clone()))?,
        }
    }
    Ok(TapLoan {
        surface,
        zero_copy_take: true,
        drawn: None,
        frame: None,
        clean,
    })
}

/// **Immediately after the draw**: put the View back on the built-in target.
///
/// Separate from [`end_tap_frame`] for two reasons. It must run whether or not
/// the take has a handoff endpoint — a retarget left in place would composite
/// the NEXT frame into a surface nobody is holding — and it needs `&mut
/// RenderLoop`, which cannot coexist with the readback closure `end_tap_frame`
/// takes (`&render`).
pub fn restore_view(render: &mut crate::render::RenderLoop, loan: &TapLoan) {
    if loan.zero_copy_take {
        // Infallible: clearing the retarget has no geometry to check.
        let _ = render.set_view_surface(None);
        if loan.clean {
            let _ = render.set_clean_feed(true, None);
        }
    }
}

/// **After the draw**: skip, or hand the frame off.
///
/// Returns the frame's `record_tap_ms` contribution. `readback` is the caller's
/// View readback, needed only on the CPU path and NOT awaited on the zero-copy
/// path — that removal is what the whole migration is for.
pub async fn end_tap_frame<F, Fut>(
    loan: TapLoan,
    render_elapsed: Duration,
    budget: Option<Duration>,
    tx: &SyncSender<RecordMsg>,
    skipped: &dyn CountSkip,
    readback: F,
) -> f64
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = (Result<Vec<u8>, crate::gpu::ReadbackError>, Duration)>,
{
    // A zero-copy take that found no free surface already counted its skip,
    // before the draw. Counting again here would double-count, and falling
    // through to a readback would run the path this take did not choose.
    if loan.zero_copy_take && loan.surface.is_none() {
        return 0.0;
    }
    if should_skip_record_frame(render_elapsed, budget) {
        skipped.count(SkipPath::OverBudget, 1);
        return 0.0;
    }
    let outcome = match (loan.surface, loan.drawn) {
        (Some(surface), Some(drawn)) => {
            handoff_record_surface(surface, drawn, loan.frame.unwrap_or(u64::MAX), tx)
        }
        // R31: a zero-copy surface with no draw to wait on (the View failed to
        // draw this frame, or the caller never marked it) is never handed to
        // the encoder: it would record whatever the surface held before.
        (Some(_), None) => {
            skipped.count(SkipPath::NoDraw, 1);
            return 0.0;
        }
        (None, _) => match readback().await {
            (Ok(rgba), elapsed) => send_record_frame(rgba, loan.frame, tx, elapsed),
            // SPEC v0.4.44 row 10: a readback that could not be mapped skips
            // this frame of the take, counted and logged; it never panics the
            // render thread (a black show). Its wait is the take's cost.
            (Err(e), elapsed) => {
                skipped.count(SkipPath::Readback, 1);
                tracing::warn!(frame = ?loan.frame, err = %e, "record: the readback failed; the frame is skipped");
                return elapsed.as_secs_f64() * 1000.0;
            }
        },
    };
    if !outcome.sent {
        skipped.count(SkipPath::QueueFull, 1);
    }
    outcome.feed_ms
}

/// Mid-take chain loss: end the take, loudly (ZERO-COPY Phase 3b, step 6).
///
/// **New behaviour, named as such.** Nothing in the tree answered this before,
/// because no live take used the chain. The honest framing: the probe was right
/// at `record.start`, and the chain died mid-take — device loss, surface
/// invalidation.
///
/// This is Option A of the memo's Q3'. Option B — fall back to readback
/// mid-recording — keeps the file whole but was rejected on two counts from the
/// tree rather than from taste. `record_tap_path` is *per take* by
/// construction, written once at selection and read by every tick after, so
/// Option B makes the field a lie for part of every take it applies to — and
/// the field's entire purpose is that a fallback is visible. And the
/// loud-failure precedent is strong and recent: `record.stop`'s finalize
/// failure withholds the ack rather than reporting a success it cannot vouch
/// for. A take that silently changes its own transport is the same class of
/// quiet substitution that rule refuses.
///
/// What happens: the session is ABANDONED, not finished — the file is kept
/// exactly as it is, which §9.3's finalization-free fragment policy makes
/// playable — the state returns to Idle, and the take's `record_tap_selection`
/// is left alone, because `zeroCopy` is the truth about the take that was.
///
/// Option B becomes attractive the day `record_tap_path` can carry a transition
/// rather than a value. That is a wire change and belongs to whoever wants it.
/// SPEC v0.4.40 row 5 (the operator's ruling of 2026-12-08: START on FAILED
/// is a fresh start). A take whose record thread ended without a stop leaves
/// the engine `Recording`, with the tick reading `failed`; a `record.start`
/// would be refused "already recording". This clears that take first: the
/// session is abandoned (its thread has already exited; the file is kept as
/// it is), the tap detached, the state returned to Idle. Returns the take's
/// own reason when it cleared one. A take that is still running is never
/// touched: `None`, and the start's own refusal stands.
pub fn clear_ended_take(state: &crate::state::EngineState) -> Option<String> {
    // Lock order as `record.stop`: the session first, the state inside it.
    let mut session_guard = state.record_session.locked();
    if *state.record_state.locked() != crate::state::RecordState::Recording {
        return None;
    }
    let reason = session_guard.as_ref().and_then(|s| s.ended_on_its_own())?;
    if let Some(mut session) = session_guard.take() {
        session.abandon();
    }
    *state.record_tap.locked() = None;
    *state.record_state.locked() = crate::state::RecordState::Idle;
    tracing::info!(%reason, "record.start: cleared a take that ended on its own (fresh start)");
    Some(reason)
}

pub fn end_take_on_chain_loss(state: &crate::state::EngineState, cause: &str) -> String {
    *state.record_tap.locked() = None;
    if let Some(mut session) = state.record_session.locked().take() {
        session.abandon();
    }
    *state.record_state.locked() = crate::state::RecordState::Idle;
    let token = match cause.contains("E_NO_ZEROCOPY") {
        true => cause.to_string(),
        false => format!("E_NO_ZEROCOPY: {cause}"),
    };
    tracing::error!(
        err = %token,
        "record tap: zero-copy chain lost mid-take; take ended, file kept as-is"
    );
    token
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A draw whose completion the test decides, logging every call.
    struct FakeDraw<'a> {
        done: bool,
        log: &'a RefCell<Vec<String>>,
    }

    impl AwaitDraw for FakeDraw<'_> {
        fn wait(&self, timeout: Duration) -> bool {
            self.log.borrow_mut().push(format!("wait {timeout:?}"));
            self.done
        }
    }

    #[test]
    fn the_encoder_reads_a_zero_copy_surface_only_after_its_draw_completes() {
        let log = RefCell::new(Vec::new());
        let drawn = FakeDraw {
            done: true,
            log: &log,
        };
        let out = encode_after_draw(&drawn, || {
            log.borrow_mut().push("encode".into());
            7
        });
        assert_eq!(out, Some(7));
        assert_eq!(
            *log.borrow(),
            vec![format!("wait {DRAW_WAIT:?}"), "encode".to_string()],
            "R31: the wait on the View's draw comes first, bounded by DRAW_WAIT, then the encode"
        );
    }

    #[test]
    fn a_draw_that_never_completes_is_a_skip_never_an_encode() {
        let log = RefCell::new(Vec::new());
        let drawn = FakeDraw {
            done: false,
            log: &log,
        };
        let out = encode_after_draw(&drawn, || {
            log.borrow_mut().push("encode".into());
        });
        assert_eq!(out, None, "an unfinished draw is the caller's skip");
        assert_eq!(
            *log.borrow(),
            vec![format!("wait {DRAW_WAIT:?}")],
            "R31: a surface the GPU has not finished drawing is never encoded"
        );
    }

    const BUDGET: Duration = Duration::from_nanos(33_333_333);

    #[tokio::test]
    async fn a_draw_over_its_budget_is_counted_over_budget_and_never_read_back() {
        let skips = crate::record::SkipCount::default();
        let (tx, _rx) = std::sync::mpsc::sync_channel(4);
        let _ = end_tap_frame(
            TapLoan::default(),
            BUDGET,
            Some(BUDGET),
            &tx,
            &skips,
            || async { panic!("an over-budget frame is never read back") },
        )
        .await;
        assert_eq!(skips.path(SkipPath::OverBudget), 1);
        assert_eq!(skips.paths_total(), 1, "and under no other path (R46)");
    }

    #[tokio::test]
    async fn a_full_record_queue_is_counted_queue_full() {
        let skips = crate::record::SkipCount::default();
        // No slot and no receiver waiting: every send finds the queue full.
        let (tx, _rx) = std::sync::mpsc::sync_channel(0);
        let _ = end_tap_frame(
            TapLoan::default(),
            Duration::from_millis(1),
            Some(BUDGET),
            &tx,
            &skips,
            || async { (Ok(vec![0u8; 4]), Duration::ZERO) },
        )
        .await;
        assert_eq!(skips.path(SkipPath::QueueFull), 1);
        assert_eq!(skips.paths_total(), 1, "and under no other path (R46)");
    }

    #[tokio::test]
    async fn a_readback_that_could_not_be_mapped_is_a_skip_never_a_panic() {
        // SPEC v0.4.44 row 10 (C6): the render thread's record readback used
        // to `expect` the mapping; a GPU stalled past its bounded waits
        // panicked the render thread, and the show went black.
        let skips = crate::record::SkipCount::default();
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let feed_ms = end_tap_frame(
            TapLoan::default(),
            Duration::from_millis(1),
            Some(BUDGET),
            &tx,
            &skips,
            || async {
                (
                    Err(crate::gpu::ReadbackError("the GPU was stalled".into())),
                    Duration::from_millis(10),
                )
            },
        )
        .await;
        assert_eq!(skips.path(SkipPath::Readback), 1, "counted at the readback");
        assert_eq!(skips.paths_total(), 1, "and under no other path (R46)");
        assert!(rx.try_recv().is_err(), "nothing is sent to the encoder");
        assert!(
            (feed_ms - 10.0).abs() < 1e-6,
            "its wait is the take's cost: {feed_ms}"
        );
    }
}
