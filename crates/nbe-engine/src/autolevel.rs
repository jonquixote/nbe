//! The master auto-level (SPEC v0.4.30 row 1; §8.2 #3, U7): a slow gain on
//! the master bus toward the show's `loudnessTargetLufs`, driven by the
//! program's short-term loudness (the operator's ruling of 2026-12-06, D2:
//! "Measure, warn and auto-level").
//!
//! - It sits after the master gain and before the compressor, so the
//!   compressor and the limiter still guard what it does.
//! - The loop is closed on the program meter (what leaves the limiter), so
//!   the program settles at the target whatever the compressor takes.
//! - The gain rises at most [`MAX_BOOST_DB`] and falls at most
//!   [`MAX_CUT_DB`], and moves at most [`MAX_RATE_DB_PER_S`]: a slow level,
//!   not a compressor (v0.4.39: the cut limit is wider than the boost, since
//!   a cut never raises noise and broadcast-23 needs about 7 dB of it).
//! - It holds still inside ±[`DEADBAND_LU`] of the target, so the loop's
//!   delay (the 3 s short-term window) cannot make it hunt.
//! - It freezes below the gate: with no short-term reading yet, or a reading
//!   more than [`GATE_BELOW_TARGET_LU`] under the target (silence, a pause),
//!   the gain holds. Silence never pumps it up. The gate is [`gate`], the
//!   one per-reading decision the tick also reports (v0.4.39).
//! - Off, it is a bypass: the gain is exactly 1.0.

use crate::loudness::{LUFS_FLOOR, NO_MEASUREMENT};

/// The most the gain rises above 0 dB (v0.4.39, the operator's cap: the
/// too-quiet alert's 6 LU line; a program that needs more is the faders').
pub const MAX_BOOST_DB: f64 = 6.0;
/// The most the gain falls below 0 dB (v0.4.39): a cut never raises noise.
pub const MAX_CUT_DB: f64 = 12.0;
/// The fastest the gain moves, dB per second.
pub const MAX_RATE_DB_PER_S: f64 = 0.5;
/// Within this many LU of the target, the gain holds.
pub const DEADBAND_LU: f64 = 1.0;
/// A short-term reading this many LU under the target, or lower, is a pause:
/// the gain holds.
pub const GATE_BELOW_TARGET_LU: f64 = 20.0;
/// The target with no profile and no override: `streaming-16`'s (v0.4.39),
/// a chosen default, not a measured one.
pub const DEFAULT_TARGET_LUFS: f64 = -16.0;
/// The destination profile used when the show names none (v0.4.39).
pub const DEFAULT_PROFILE: &str = "streaming-16";

/// The destination profiles (v0.4.39, the operator's ruling of 2026-12-07)
/// and their integrated targets, LUFS.
pub const PROFILES: [(&str, f64); 3] = [
    ("streaming-14", -14.0),
    ("streaming-16", -16.0),
    ("broadcast-23", -23.0),
];

/// The loudness target in force for a show, and where it came from: chosen
/// once at `show.load`, never changed mid-show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoudnessTarget {
    pub lufs: f64,
    /// The profile named, or the default's; `None` for an override alone.
    pub profile: Option<&'static str>,
    /// `"override"`, `"profile"` or `"default"` (no profile, no override).
    pub source: &'static str,
}

/// The show's target (v0.4.39): its override, else its profile's, else
/// `streaming-16` labelled as the default. An unknown profile name is
/// `None` here (the schema refuses it before a load gets this far); the
/// caller logs it and the default applies.
pub fn resolve_target(
    profile: Option<&str>,
    override_lufs: Option<f64>,
) -> Result<LoudnessTarget, String> {
    let named = match profile {
        None => None,
        Some(p) => match PROFILES.iter().find(|(n, _)| *n == p) {
            Some(&(n, lufs)) => Some((n, lufs)),
            None => return Err(format!("unknown loudness profile {p:?}")),
        },
    };
    Ok(match (override_lufs, named) {
        (Some(lufs), named) => LoudnessTarget {
            lufs,
            profile: named.map(|(n, _)| n),
            source: "override",
        },
        (None, Some((n, lufs))) => LoudnessTarget {
            lufs,
            profile: Some(n),
            source: "profile",
        },
        (None, None) => LoudnessTarget {
            lufs: DEFAULT_TARGET_LUFS,
            profile: Some(DEFAULT_PROFILE),
            source: "default",
        },
    })
}

/// One reading's two answers (v0.4.39), decided in one place so the
/// auto-level and the alerts can never disagree on what counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadingGate {
    /// The alerts count it: a short-term reading exists and is over the
    /// absolute gate (−70 LUFS; the meter clamps silence to exactly −70).
    pub alert_counts_reading: bool,
    /// The auto-level may move on it: the alerts' gate, and also within
    /// [`GATE_BELOW_TARGET_LU`] of the target (a pause or room tone holds it).
    pub autolevel_may_act: bool,
}

/// The per-reading decision (v0.4.39). `short_term_lufs` is the program
/// meter's short-term reading (`NO_MEASUREMENT` before its window fills).
pub fn gate(short_term_lufs: f64, target_lufs: f64) -> ReadingGate {
    let counts = short_term_lufs != NO_MEASUREMENT && short_term_lufs > LUFS_FLOOR;
    ReadingGate {
        alert_counts_reading: counts,
        autolevel_may_act: counts && short_term_lufs >= target_lufs - GATE_BELOW_TARGET_LU,
    }
}

fn db_to_lin(db: f64) -> f32 {
    10f64.powf(db / 20.0) as f32
}

/// The auto-level's state. Allocation-free; owned by the audio graph.
#[derive(Debug, Clone)]
pub struct AutoLevel {
    enabled: bool,
    target_lufs: f64,
    gain_db: f64,
    /// The linear gain at the end of the last block, ramped from in the next.
    lin: f32,
}

impl Default for AutoLevel {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoLevel {
    /// Off: the graph's state before any `show.load`.
    pub fn new() -> Self {
        Self {
            enabled: false,
            target_lufs: DEFAULT_TARGET_LUFS,
            gain_db: 0.0,
            lin: 1.0,
        }
    }

    /// `show.load`: on or off, toward the show's target. The gain starts
    /// again from 0 dB.
    pub fn set(&mut self, enabled: bool, target_lufs: f64) {
        self.enabled = enabled;
        self.target_lufs = target_lufs;
        self.gain_db = 0.0;
        self.lin = 1.0;
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// The operator's one-click on/off (`audio.dynamics.set`, v0.4.32). The
    /// target stays. Off: the gain in force reads 0 dB at once, and the next
    /// block ramps the samples from the last gain to unity, never a step.
    /// On: the loop starts again from 0 dB.
    pub fn set_active(&mut self, active: bool) {
        if active == self.enabled {
            return;
        }
        self.enabled = active;
        self.gain_db = 0.0;
    }

    pub fn target_lufs(&self) -> f64 {
        self.target_lufs
    }

    /// The gain in force, dB (0 when off).
    pub fn gain_db(&self) -> f64 {
        self.gain_db
    }

    /// One step of the loop: `short_term_lufs` is the program meter's latest
    /// reading, `dt_s` the time this step covers. Returns the gain to reach
    /// by the end of the block, linear.
    pub fn update(&mut self, short_term_lufs: f64, dt_s: f64) -> f32 {
        if !self.enabled {
            return 1.0;
        }
        if gate(short_term_lufs, self.target_lufs).autolevel_may_act {
            let error = self.target_lufs - short_term_lufs;
            if error.abs() > DEADBAND_LU {
                let room = error.abs() - DEADBAND_LU;
                let step = room.min(MAX_RATE_DB_PER_S * dt_s).copysign(error);
                self.gain_db = (self.gain_db + step).clamp(-MAX_CUT_DB, MAX_BOOST_DB);
            }
        }
        db_to_lin(self.gain_db)
    }

    /// Apply one block's gain to interleaved stereo in place: a linear ramp
    /// from the last block's gain to `to`, so no step is ever audible.
    pub fn apply(&mut self, buf: &mut [f32], channels: usize, to: f32) {
        self.apply_beside(buf, None, channels, to);
    }

    /// [`Self::apply`], with the same gains on a second mix of the block
    /// (v0.4.46 row 38: the anchor's monitor).
    pub fn apply_beside(
        &mut self,
        buf: &mut [f32],
        mut beside: Option<&mut [f32]>,
        channels: usize,
        to: f32,
    ) {
        // Off with the last block at unity: a bypass. Off with a gain still
        // in the samples (just turned off): one ramp back to unity.
        if !self.enabled && self.lin == 1.0 {
            return;
        }
        let frames = buf.len() / channels;
        if frames == 0 {
            return;
        }
        let from = self.lin;
        if from == 1.0 && to == 1.0 {
            return;
        }
        let d = (to - from) / frames as f32;
        for f in 0..frames {
            let g = from + d * (f + 1) as f32;
            for c in 0..channels {
                buf[f * channels + c] *= g;
                if let Some(beside) = &mut beside {
                    beside[f * channels + c] *= g;
                }
            }
        }
        self.lin = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 0.1;

    fn on() -> AutoLevel {
        let mut a = AutoLevel::new();
        a.set(true, -16.0);
        a
    }

    /// Off is a bypass, whatever the reading.
    #[test]
    fn off_is_a_bypass() {
        let mut a = AutoLevel::new();
        assert_eq!(a.update(-30.0, DT), 1.0);
        let mut buf = [0.5f32; 8];
        a.apply(&mut buf, 2, 2.0);
        assert_eq!(buf, [0.5f32; 8]);
        assert_eq!(a.gain_db(), 0.0);
    }

    /// Too quiet: the gain rises at 0.5 dB/s, and stops at +6 dB.
    #[test]
    fn a_quiet_program_is_raised_slowly_and_at_most_6_db() {
        let mut a = on();
        a.update(-28.0, 1.0);
        assert!(
            (a.gain_db() - 0.5).abs() < 1e-12,
            "one second: {}",
            a.gain_db()
        );
        for _ in 0..100 {
            a.update(-28.0, 1.0);
        }
        assert_eq!(a.gain_db(), MAX_BOOST_DB);
        assert_eq!(MAX_BOOST_DB, 6.0, "the operator's cap (v0.4.39)");
    }

    /// Too loud: the gain falls, and stops at −12 dB (v0.4.39: a cut may go
    /// further than a boost).
    #[test]
    fn a_loud_program_is_lowered_and_at_most_12_db() {
        let mut a = on();
        a.update(-10.0, 2.0);
        assert!((a.gain_db() - -1.0).abs() < 1e-12, "{}", a.gain_db());
        for _ in 0..100 {
            a.update(5.0, 1.0);
        }
        assert_eq!(a.gain_db(), -MAX_CUT_DB);
        assert_eq!(MAX_CUT_DB, 12.0, "the operator's limit (v0.4.39)");
    }

    /// v0.4.39: the one per-reading decision. The alerts count any reading
    /// over −70 LUFS (silence reads exactly −70, so it never counts); the
    /// auto-level also needs it within 20 LU of the target.
    #[test]
    fn the_gate_decides_both_answers() {
        let g = |st| {
            let r = gate(st, -16.0);
            (r.alert_counts_reading, r.autolevel_may_act)
        };
        assert_eq!(g(NO_MEASUREMENT), (false, false), "no reading yet");
        assert_eq!(g(LUFS_FLOOR), (false, false), "silence: the meter's clamp");
        assert_eq!(g(-69.9), (true, false), "just over the absolute gate");
        assert_eq!(
            g(-41.0),
            (true, false),
            "25 LU under: the alerts count it, the auto-level holds"
        );
        assert_eq!(g(-36.01), (true, false));
        assert_eq!(
            g(-36.0),
            (true, true),
            "20 LU under is the gate's edge: it acts"
        );
        assert_eq!(g(-16.0), (true, true));
        assert_eq!(g(-2.0), (true, true), "far over: both");
        // The gate moves with the target.
        let b = gate(-41.0, -23.0);
        assert_eq!((b.alert_counts_reading, b.autolevel_may_act), (true, true));
    }

    /// v0.4.39: the override wins, then the profile, then streaming-16
    /// labelled as the default.
    #[test]
    fn the_target_resolves_override_then_profile_then_default() {
        let t = |p, o| resolve_target(p, o).unwrap();
        assert_eq!(
            t(None, None),
            LoudnessTarget {
                lufs: -16.0,
                profile: Some("streaming-16"),
                source: "default"
            }
        );
        assert_eq!(
            t(Some("streaming-14"), None),
            LoudnessTarget {
                lufs: -14.0,
                profile: Some("streaming-14"),
                source: "profile"
            }
        );
        assert_eq!(
            t(Some("streaming-16"), None),
            LoudnessTarget {
                lufs: -16.0,
                profile: Some("streaming-16"),
                source: "profile"
            }
        );
        assert_eq!(
            t(Some("broadcast-23"), None),
            LoudnessTarget {
                lufs: -23.0,
                profile: Some("broadcast-23"),
                source: "profile"
            }
        );
        assert_eq!(
            t(Some("broadcast-23"), Some(-18.0)),
            LoudnessTarget {
                lufs: -18.0,
                profile: Some("broadcast-23"),
                source: "override"
            }
        );
        assert_eq!(
            t(None, Some(-20.0)),
            LoudnessTarget {
                lufs: -20.0,
                profile: None,
                source: "override"
            }
        );
        assert!(resolve_target(Some("streaming-15"), None).is_err());
    }

    /// Within the deadband it holds; near its edge it moves only to the edge.
    #[test]
    fn the_deadband_holds_it() {
        let mut a = on();
        a.update(-16.9, 1.0);
        a.update(-15.1, 1.0);
        assert_eq!(a.gain_db(), 0.0);
        a.update(-17.2, 1.0);
        assert!((a.gain_db() - 0.2).abs() < 1e-9, "{}", a.gain_db());
    }

    /// No reading yet, silence, or a pause under the gate: it holds.
    #[test]
    fn it_freezes_below_the_gate() {
        let mut a = on();
        a.update(-28.0, 4.0);
        let held = a.gain_db();
        assert_eq!(held, 2.0);
        for st in [NO_MEASUREMENT, LUFS_FLOOR, -36.5, -50.0] {
            a.update(st, 10.0);
            assert_eq!(a.gain_db(), held, "short-term {st}");
        }
        a.update(-35.5, 1.0);
        assert!(a.gain_db() > held, "just above the gate it moves");
    }

    /// `set` starts the gain again from 0 dB.
    #[test]
    fn set_starts_again() {
        let mut a = on();
        a.update(-28.0, 4.0);
        a.set(true, -23.0);
        assert_eq!((a.gain_db(), a.target_lufs()), (0.0, -23.0));
    }

    /// A block ramps from the last gain to the new one, sample by sample.
    #[test]
    fn a_block_ramps() {
        let mut a = on();
        let mut buf = [1.0f32; 8];
        a.apply(&mut buf, 2, 2.0);
        assert_eq!(buf, [1.25, 1.25, 1.5, 1.5, 1.75, 1.75, 2.0, 2.0]);
        let mut buf = [1.0f32; 4];
        a.apply(&mut buf, 2, 2.0);
        assert_eq!(buf, [2.0; 4], "then holds");
    }
}
