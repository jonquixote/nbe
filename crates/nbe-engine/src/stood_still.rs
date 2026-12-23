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
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How often the sleeping thread wakes.
const BEAT: Duration = Duration::from_millis(20);
/// Awake later than this, it did not run: a busy Mac wakes it a few
/// milliseconds late.
const STILL: Duration = Duration::from_millis(100);

struct Pulse {
    last: Instant,
    still: Duration,
}

impl Pulse {
    /// All the time stood still until `now`, with what is going on as it is
    /// asked: the one who asks may run again before the sleeping thread does.
    fn so_far(&self, now: Instant) -> Duration {
        let gap = now.saturating_duration_since(self.last);
        self.still + if gap > STILL { gap } else { Duration::ZERO }
    }

    fn beat(&mut self, now: Instant) {
        self.still = self.so_far(now);
        self.last = now;
    }
}

/// What `pulse` says at the moment it is asked. Without one nothing is known
/// to have stood still, and a late frame is late by all of its time.
fn read(pulse: Option<&Mutex<Pulse>>) -> Duration {
    pulse.map_or(Duration::ZERO, |p| p.locked().so_far(Instant::now()))
}

/// How long the engine has stood still, in all, since this was first asked.
pub fn so_far() -> Duration {
    static PULSE: OnceLock<Option<Mutex<Pulse>>> = OnceLock::new();
    let pulse = PULSE.get_or_init(|| {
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
        Some(Mutex::new(Pulse {
            last: Instant::now(),
            still: Duration::ZERO,
        }))
    });
    read(pulse.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_wake_that_did_not_come_is_time_stood_still() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut p = Pulse {
            last: t0,
            still: Duration::ZERO,
        };
        // A busy Mac wakes it late, and it is not counted.
        for at in [21, 60, 155] {
            p.beat(ms(at));
        }
        assert_eq!(p.so_far(ms(250)), Duration::ZERO);
        // It stands still for 800 ms: known before the thread has run, and
        // counted once when it has.
        assert_eq!(p.so_far(ms(955)), Duration::from_millis(800));
        p.beat(ms(956));
        assert_eq!(p.so_far(ms(960)), Duration::from_millis(801));
        // Again: both are counted.
        p.beat(ms(1_956));
        assert_eq!(p.so_far(ms(1_976)), Duration::from_millis(1_801));
    }

    #[test]
    fn without_a_pulse_no_time_is_let_off() {
        assert_eq!(read(None), Duration::ZERO);
        // A pulse that has not beaten for a second says so.
        let last = Instant::now() - Duration::from_secs(1);
        let still = Duration::ZERO;
        let p = Mutex::new(Pulse { last, still });
        assert!(read(Some(&p)) >= Duration::from_secs(1));
    }
}
