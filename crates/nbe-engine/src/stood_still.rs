//! The time in which the whole engine stood still (SPEC §10.3, v0.4.46
//! row 43).
//!
//! When the Mac stops for a moment, every thread of the engine stops with it.
//! A frame that was being drawn then is late by all of that time, and none of
//! it is the frame's own work: by the time anybody can look, the show goes on
//! as before. A thread that does nothing but sleep tells the two apart. A
//! frame that takes too long leaves this thread running; a machine that stood
//! still stopped it too.

use crate::lock::LockExt;
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How often the sleeping thread wakes.
const BEAT: Duration = Duration::from_millis(20);
/// Awake later than this, it did not run: a busy Mac wakes it a few
/// milliseconds late.
const STILL: Duration = Duration::from_millis(100);
/// How many of the last standstills are kept. One frame has few.
const KEPT: usize = 32;

struct Pulse {
    last: Instant,
    /// From when until when, the newest at the back.
    still: VecDeque<(Instant, Instant)>,
}

impl Pulse {
    fn new(now: Instant) -> Self {
        Self {
            last: now,
            still: VecDeque::with_capacity(KEPT),
        }
    }

    /// How much of the time from `from` to `to` it stood still, with what is
    /// going on as it is asked, at `now`: the one who asks may run again
    /// before the sleeping thread does.
    fn between(&self, from: Instant, to: Instant, now: Instant) -> Duration {
        let going_on = Some((self.last, now)).filter(|s| is_still(*s));
        let all = self.still.iter().copied().chain(going_on);
        all.map(|(a, b)| b.min(to).saturating_duration_since(a.max(from)))
            .sum()
    }

    fn beat(&mut self, now: Instant) {
        if is_still((self.last, now)) {
            if self.still.len() == KEPT {
                self.still.pop_front();
            }
            self.still.push_back((self.last, now));
        }
        self.last = now;
    }
}

fn is_still((from, to): (Instant, Instant)) -> bool {
    to.saturating_duration_since(from) > STILL
}

/// `None` in it is a pulse that could not be started.
static PULSE: OnceLock<Option<Mutex<Pulse>>> = OnceLock::new();

/// Start the thread that tells, once for the whole engine. Nothing is known
/// from before it.
pub fn watch() {
    PULSE.get_or_init(|| {
        let beats = std::thread::Builder::new().name("nbe-pulse".into());
        let started = beats.spawn(|| loop {
            std::thread::sleep(BEAT);
            if let Some(Some(p)) = PULSE.get() {
                p.locked().beat(Instant::now());
            }
        });
        if let Err(e) = started {
            tracing::error!(err = %e, "no pulse: a Mac that stands still counts as a late frame");
            return None;
        }
        Some(Mutex::new(Pulse::new(Instant::now())))
    });
}

/// How much of the time from `from` to `to` the engine stood still.
pub fn between(from: Instant, to: Instant) -> Duration {
    read(PULSE.get().and_then(|p| p.as_ref()), from, to)
}

/// What `pulse` says at the moment it is asked. Without one nothing is known
/// to have stood still, and a late frame is late by all of its time.
fn read(pulse: Option<&Mutex<Pulse>>, from: Instant, to: Instant) -> Duration {
    pulse.map_or(Duration::ZERO, |p| {
        p.locked().between(from, to, Instant::now())
    })
}

/// Work that takes `long`, for the tests: a sleep goes on while the machine
/// stands still, and work does not.
pub(crate) fn work(long: Duration) {
    let from = Instant::now();
    loop {
        let now = Instant::now();
        let done = (now - from).saturating_sub(between(from, now));
        match long.checked_sub(done) {
            Some(left) if !left.is_zero() => std::thread::sleep(left),
            _ => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_wake_that_did_not_come_is_time_stood_still() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let within = |p: &Pulse, from, to, now| p.between(ms(from), ms(to), ms(now)).as_millis();
        let still = |p: &Pulse, from, now| within(p, from, now, now);
        let mut p = Pulse::new(t0);
        // A busy Mac wakes it late, and it is not counted.
        for at in [21, 60, 155] {
            p.beat(ms(at));
        }
        assert_eq!(still(&p, 0, 250), 0);
        // It stands still for 800 ms: known before the thread has run, and
        // counted once when it has.
        assert_eq!(still(&p, 0, 955), 800);
        p.beat(ms(956));
        assert_eq!(still(&p, 0, 960), 801);
        // Again: both are counted.
        p.beat(ms(1_956));
        assert_eq!(still(&p, 0, 1_976), 1_801);
        // Only what was within the time asked for.
        assert_eq!(still(&p, 900, 1_976), 56 + 1_000);
        assert_eq!(still(&p, 1_500, 1_976), 456);
        assert_eq!(still(&p, 1_960, 1_976), 0);
        assert_eq!(still(&p, 2_100, 2_200), 100, "since before it was asked");
        assert_eq!(within(&p, 1_500, 1_700, 2_200), 200);
        assert_eq!(within(&p, 1_960, 1_970, 2_200), 10, "known only later");
    }

    #[test]
    fn it_keeps_the_newest() {
        let t0 = Instant::now();
        let mut p = Pulse::new(t0);
        let second = Duration::from_secs(1);
        let end = t0 + (KEPT as u32 + 8) * second;
        while p.last < end {
            let next = p.last + second;
            p.beat(next);
        }
        assert_eq!(p.between(t0, end, end), KEPT as u32 * second);
        assert_eq!(p.between(end - 3 * second, end, end), 3 * second);
    }

    #[test]
    fn without_a_pulse_no_time_is_let_off() {
        let second = Duration::from_secs(1);
        let from = Instant::now() - second;
        assert_eq!(read(None, from, from + second), Duration::ZERO);
        // A pulse that has not beaten for a second says so.
        let p = Mutex::new(Pulse::new(from));
        assert_eq!(read(Some(&p), from, from + second), second);
    }
}
