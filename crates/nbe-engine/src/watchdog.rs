//! The frame watchdog (SPEC §10.3): a deadline accumulator with a fault
//! counter, logging, the fallback-slate trigger, and — since Prompt 11 WU8 —
//! the recovery that takes its slate down again.

use crate::state::{EngineState, FallbackSource};
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

/// K: consecutive on-time View frames that clear a tripped watchdog's slate
/// (SPEC §10.3, v0.4.7; Prompt 11 WU8, a named choice).
///
/// An unbroken run of on-time frames, reset by any late one: one on-time frame
/// in a bad patch clears nothing. 30 is the tree's own measure of "the pressure has
/// cleared": the ladder restores to nominal after `RESTORE_AFTER_ON_TIME` = 30
/// consecutive on-time frames (`render.rs`), so the slate comes down on the
/// same frame the ladder stands down, never while the ladder still reads the
/// machine as under pressure.
pub const WATCHDOG_CLEAR_AFTER_ON_TIME: u64 = 30;

/// How long the View must have all but stopped before the slate takes its
/// place (SPEC §10.3, v0.4.46 row 73): the operator's ruling of 2026-12-28,
/// that a Mac which falls behind for a moment must not interrupt the show.
pub const WATCHDOG_PATIENCE: Duration = Duration::from_secs(3);

/// Of that time, the part the viewers saw nothing new in: five sixths, which
/// is a picture that moves less than 5 times a second at 30 fps. One that
/// moves 10 times a second is a poor picture, and still the show.
const STOPPED: (u64, u64) = (5, 6);

/// Watches how much of the show its viewers miss. While the View has all but
/// stopped for `WATCHDOG_PATIENCE` its slate goes live, until
/// `WATCHDOG_CLEAR_AFTER_ON_TIME` consecutive on-time frames take it down.
pub struct Watchdog {
    state: Arc<EngineState>,
    /// Frames missed at each of the last frames, the oldest first: as many of
    /// them as cover `WATCHDOG_PATIENCE`.
    recent: VecDeque<u64>,
    /// The watchdog holds the slate (between a trip and its recovery).
    tripped: bool,
    /// On-time frames in a row since the last late one, while tripped.
    consecutive_on_time: u64,
}

impl Watchdog {
    pub fn new(state: Arc<EngineState>) -> Self {
        Self {
            state,
            recent: VecDeque::new(),
            tripped: false,
            consecutive_on_time: 0,
        }
    }

    /// One frame's deadline report, against the `budget` of one frame.
    /// `frames_missed == 0` means on time.
    pub fn report_frame(&mut self, frames_missed: u64, budget: Duration) {
        let patience = frames_in(WATCHDOG_PATIENCE, budget);
        // The trouble before this frame: one late frame after it says that it
        // goes on. A single frame, however long, is over when it is drawn.
        let stopped = frames_missed > 0 && self.has_stopped(patience);
        // No frame is more than a third of it, so that it takes several.
        self.recent.push_back(frames_missed.min(patience / 3));
        while self.span() - self.recent.front().map_or(0, |m| m + 1) >= patience {
            self.recent.pop_front();
        }
        if frames_missed == 0 {
            if self.tripped {
                self.consecutive_on_time += 1;
                if self.consecutive_on_time >= WATCHDOG_CLEAR_AFTER_ON_TIME {
                    self.tripped = false;
                    self.consecutive_on_time = 0;
                    self.recent.clear();
                    self.state.release_fallback(FallbackSource::Watchdog);
                    self.state
                        .watchdog_clears_total
                        .fetch_add(1, Ordering::SeqCst);
                    tracing::info!(
                        on_time = WATCHDOG_CLEAR_AFTER_ON_TIME,
                        "watchdog: recovered; clearing its fallback slate"
                    );
                }
            }
            return;
        }
        self.consecutive_on_time = 0;
        if stopped && !self.tripped {
            // One trip per episode: counted and logged once, not on every
            // late frame that follows while the slate is already up.
            self.tripped = true;
            self.state.engage_fallback(FallbackSource::Watchdog);
            self.state
                .watchdog_trips_total
                .fetch_add(1, Ordering::SeqCst);
            tracing::error!(
                missed = self.recent.iter().sum::<u64>(),
                of = self.span(),
                "watchdog: fault — the View has all but stopped; activating fallback slate"
            );
        }
    }

    /// How many frames of the show `recent` covers: each drawn, and those
    /// missed for it.
    fn span(&self) -> u64 {
        self.recent.iter().map(|m| m + 1).sum()
    }

    fn has_stopped(&self, patience: u64) -> bool {
        let (span, missed) = (self.span(), self.recent.iter().sum::<u64>());
        span >= patience && missed * STOPPED.1 >= span * STOPPED.0
    }

    /// The watchdog holds the slate.
    pub fn fault_active(&self) -> bool {
        self.tripped
    }
}

/// `time` in frames of `budget` each, at least 3.
fn frames_in(time: Duration, budget: Duration) -> u64 {
    let frames = time.as_secs_f64() / budget.as_secs_f64().max(0.001);
    (frames.round() as u64).max(3)
}

/// Watchdog cadence; Prompt 03 poller (frames arrive in 04).
pub const TICK: Duration = Duration::from_millis(33);

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_nanos(33_333_333);

    fn watchdog() -> (Arc<EngineState>, Watchdog) {
        let state = Arc::new(EngineState::new(30));
        (state.clone(), Watchdog::new(state))
    }

    /// How many frames of `missed` each it takes to put the slate up, and the
    /// time they took; nothing within `most`.
    fn until_slate(missed: impl Fn(u64) -> u64, most: u64) -> Option<(u64, f64)> {
        let (state, mut watchdog) = watchdog();
        let mut frames = 0;
        for n in 0..most {
            frames += missed(n) + 1;
            watchdog.report_frame(missed(n), FRAME);
            if state.fallback_active() {
                return Some((n + 1, frames as f64 * FRAME.as_secs_f64()));
            }
        }
        None
    }

    /// The operator's own report of 2026-12-28: "the slate can interrupt a
    /// healthy show by itself: the Mac falling briefly behind".
    #[test]
    fn a_mac_that_falls_behind_for_a_moment_keeps_the_show_on() {
        // Three late frames, which was enough until v0.4.46 row 73.
        assert_eq!(until_slate(|n| u64::from(n < 3), 200), None);
        // One frame that took a second; and one that took ten.
        assert_eq!(until_slate(|n| if n == 5 { 30 } else { 0 }, 200), None);
        assert_eq!(until_slate(|n| if n == 5 { 300 } else { 0 }, 200), None);
        // Two and a half seconds of the worst there is, then on time.
        assert_eq!(until_slate(|n| if n < 5 { 14 } else { 0 }, 200), None);
        // Every frame late, for five minutes: 15 pictures a second, then 10.
        assert_eq!(until_slate(|_| 1, 4_500), None);
        assert_eq!(until_slate(|_| 2, 3_000), None);
    }

    #[test]
    fn a_view_that_has_all_but_stopped_for_three_seconds_gets_the_slate() {
        // 5 pictures a second, and 1.
        for (missed, frames) in [(5, 16), (30, 4)] {
            let (n, seconds) = until_slate(|_| missed, 200).expect("it has stopped");
            assert_eq!(n, frames, "{missed} missed at each");
            assert!((3.0..=4.2).contains(&seconds), "after {seconds:.1} s");
        }
        // A good stretch before it buys nothing.
        let good = 3_000;
        let (n, _) = until_slate(|n| if n < good { 0 } else { 5 }, good + 200).unwrap();
        assert!((good + 16..=good + 18).contains(&n), "at frame {n}");
    }

    #[test]
    fn it_goes_by_time_whatever_the_rate_of_the_show() {
        for (rate, missed) in [(24, 5), (30, 5), (60, 10)] {
            let (state, mut watchdog) = watchdog();
            let budget = Duration::from_secs(1) / rate;
            let mut time = Duration::ZERO;
            while !state.fallback_active() {
                watchdog.report_frame(missed, budget);
                time += budget * (missed as u32 + 1);
                assert!(time < Duration::from_secs(5), "{rate} fps");
            }
            assert!(time >= WATCHDOG_PATIENCE, "{rate} fps: {time:?}");
        }
    }

    #[test]
    fn a_second_of_good_frames_takes_it_down_and_the_trouble_is_forgotten() {
        let (state, mut watchdog) = watchdog();
        for _ in 0..16 {
            watchdog.report_frame(5, FRAME);
        }
        assert!(state.fallback_active());
        for n in 1..=WATCHDOG_CLEAR_AFTER_ON_TIME {
            assert!(state.fallback_active(), "after {n} good ones");
            watchdog.report_frame(0, FRAME);
        }
        assert!(!state.fallback_active());
        watchdog.report_frame(5, FRAME);
        assert!(!state.fallback_active(), "it takes three seconds again");
    }
}
