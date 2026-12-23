//! The master-bus compressor (SPEC §8.2 #1, U6), as the operator ruled it on
//! 2026-12-06: on by default with the "gentle" preset; "medium", "strong" and
//! "off" built in; the user can turn it off; full control later.
//!
//! - **Placement:** after the bus sum and the master gain, before the
//!   limiter. The limiter stays the only ceiling: the compressor has no makeup
//!   gain, so it never raises the level.
//! - **Feed-forward, stereo-linked:** one gain for both channels, from the
//!   mean of the two channels' squares, so the image holds.
//! - **RMS detector:** a one-pole mean square with a 10 ms time constant.
//! - **Gain computer:** threshold, ratio and a soft knee (the quadratic knee
//!   of Giannoulis, Massberg and Reiss, JAES 2012), in dB.
//! - **Ballistics:** the gain reduction follows the computer's with separate
//!   attack and release time constants, in dB. Attack is at least 5 ms,
//!   §8.7.1's minimum ramp.
//! - **Transparent below the knee:** with no reduction the gain is exactly
//!   1.0, so the input passes bit for bit. `off` is a bypass.
//!
//! A preset is a row in [`PRESETS`]: voice and instrument presets, and the
//! effects built later, are more rows. A show may override any parameter on
//! any preset but `off`; that is the full control.
//!
//! All state is fixed-size; `process` allocates nothing and locks nothing
//! (§8.9: it runs inside `AudioGraph::render`).

use crate::audio::SAMPLE_RATE;

/// §8.7.1's minimum ramp: no gain moves faster.
pub const MIN_ATTACK_MS: f64 = 5.0;
/// The detector's mean-square time constant.
pub const DETECTOR_MS: f64 = 10.0;
/// The preset in force when a show names none (the operator's ruling).
pub const DEFAULT_PRESET: &str = "gentle";

/// The compressor's settings: a preset's row, with any show overrides.
#[derive(Debug, Clone, PartialEq)]
pub struct CompressorSettings {
    /// The preset this started from: `gentle`, `medium`, `strong` or `off`.
    pub preset: String,
    pub threshold_dbfs: f64,
    pub ratio: f64,
    pub knee_db: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
}

impl CompressorSettings {
    /// Whether this is the bypass.
    pub fn is_off(&self) -> bool {
        self.preset == "off"
    }
}

/// One built-in preset.
pub struct Preset {
    pub name: &'static str,
    pub threshold_dbfs: f64,
    pub ratio: f64,
    pub knee_db: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
}

/// The built-in presets: three strengths (`gentle`, the default; `medium`;
/// `strong`), four sound types (v0.4.33), and `off`, listed so a show can
/// name it; its numbers are never used. Every row is a starting point.
pub const PRESETS: &[Preset] = &[
    Preset {
        name: "gentle",
        threshold_dbfs: -20.0,
        ratio: 2.0,
        knee_db: 6.0,
        attack_ms: 10.0,
        release_ms: 200.0,
    },
    Preset {
        name: "medium",
        threshold_dbfs: -24.0,
        ratio: 3.0,
        knee_db: 6.0,
        attack_ms: 8.0,
        release_ms: 150.0,
    },
    Preset {
        name: "strong",
        threshold_dbfs: -28.0,
        ratio: 4.0,
        knee_db: 4.0,
        attack_ms: 5.0,
        release_ms: 100.0,
    },
    // Sound-type presets (SPEC v0.4.33 row 1; the operator's D1 of
    // 2026-12-06: "soft human voice, loud human voice, regular human voice,
    // instruments"). STARTING POINTS (the rule of 2026-12-07): the numbers
    // were chosen from the usual shape of such settings, not measured or
    // tuned on real sources. A softer voice gets a lower threshold so quiet
    // speech is caught; a louder one a higher threshold and ratio; voices
    // attack fast and release short to follow syllables; instruments attack
    // slower so their transients pass, and release longer.
    Preset {
        name: "voiceSoft",
        threshold_dbfs: -30.0,
        ratio: 2.5,
        knee_db: 6.0,
        attack_ms: 8.0,
        release_ms: 150.0,
    },
    Preset {
        name: "voice",
        threshold_dbfs: -24.0,
        ratio: 3.0,
        knee_db: 6.0,
        attack_ms: 5.0,
        release_ms: 120.0,
    },
    Preset {
        name: "voiceLoud",
        threshold_dbfs: -18.0,
        ratio: 4.0,
        knee_db: 4.0,
        attack_ms: 5.0,
        release_ms: 100.0,
    },
    Preset {
        name: "instruments",
        threshold_dbfs: -20.0,
        ratio: 2.0,
        knee_db: 8.0,
        attack_ms: 25.0,
        release_ms: 250.0,
    },
    Preset {
        name: "off",
        threshold_dbfs: 0.0,
        ratio: 1.0,
        knee_db: 0.0,
        attack_ms: MIN_ATTACK_MS,
        release_ms: 100.0,
    },
];

/// A preset's settings by name, or `None` for a name the table lacks.
pub fn preset(name: &str) -> Option<CompressorSettings> {
    PRESETS
        .iter()
        .find(|p| p.name == name)
        .map(|p| CompressorSettings {
            preset: p.name.to_string(),
            threshold_dbfs: p.threshold_dbfs,
            ratio: p.ratio,
            knee_db: p.knee_db,
            attack_ms: p.attack_ms,
            release_ms: p.release_ms,
        })
}

/// The default: `gentle`.
pub fn default_settings() -> CompressorSettings {
    preset(DEFAULT_PRESET).expect("the default preset is in the table")
}

/// A show's `audio.compressor` (`schemas/manifest.v0.4.json`): a preset
/// (default `gentle`), and any of its parameters overridden. `off` ignores
/// the overrides. An unknown preset is an error; the schema refuses it before
/// a package gets here, so the engine reports it and uses the default.
pub fn from_manifest(v: &serde_json::Value) -> Result<CompressorSettings, String> {
    let name = v
        .get("preset")
        .and_then(|p| p.as_str())
        .unwrap_or(DEFAULT_PRESET);
    let mut s = preset(name).ok_or_else(|| format!("unknown compressor preset {name:?}"))?;
    if s.is_off() {
        return Ok(s);
    }
    let num = |key: &str| v.get(key).and_then(|x| x.as_f64());
    if let Some(x) = num("thresholdDbfs") {
        s.threshold_dbfs = x;
    }
    if let Some(x) = num("ratio") {
        s.ratio = x.max(1.0);
    }
    if let Some(x) = num("kneeDb") {
        s.knee_db = x.max(0.0);
    }
    if let Some(x) = num("attackMs") {
        s.attack_ms = x.max(MIN_ATTACK_MS);
    }
    if let Some(x) = num("releaseMs") {
        s.release_ms = x.max(MIN_ATTACK_MS);
    }
    Ok(s)
}

/// The schema's bounds on the overrides (`CompressorSpec`), which the
/// operator's runtime command (`audio.compressor.set`, v0.4.34) shares.
pub const THRESHOLD_DBFS_RANGE: (f64, f64) = (-60.0, 0.0);
pub const RATIO_RANGE: (f64, f64) = (1.0, 20.0);
pub const KNEE_DB_RANGE: (f64, f64) = (0.0, 24.0);
pub const ATTACK_MS_RANGE: (f64, f64) = (5.0, 500.0);
pub const RELEASE_MS_RANGE: (f64, f64) = (10.0, 5000.0);

/// The operator's runtime change to the compressor (`audio.compressor.set`,
/// v0.4.34): a preset, any parameter, or both, applied over the settings in
/// force. Parsed off the audio thread; applying it allocates only the
/// preset's name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CompressorAdjust {
    pub preset: Option<String>,
    pub threshold_dbfs: Option<f64>,
    pub ratio: Option<f64>,
    pub knee_db: Option<f64>,
    pub attack_ms: Option<f64>,
    pub release_ms: Option<f64>,
}

impl CompressorAdjust {
    /// From the command's payload: an unknown preset, a number outside the
    /// schema's bounds, or nothing to change is refused, never clamped.
    pub fn from_json(v: &serde_json::Value) -> Result<Self, String> {
        let preset = match v.get("preset") {
            None => None,
            Some(p) => {
                let name = p.as_str().ok_or("preset must be a string")?;
                if self::preset(name).is_none() {
                    return Err(format!("unknown compressor preset {name:?}"));
                }
                Some(name.to_string())
            }
        };
        let num = |key: &str, (lo, hi): (f64, f64)| -> Result<Option<f64>, String> {
            match v.get(key) {
                None => Ok(None),
                Some(x) => {
                    let x = x.as_f64().ok_or(format!("{key} must be a number"))?;
                    if !(lo..=hi).contains(&x) {
                        return Err(format!("{key} {x} is outside {lo}..={hi}"));
                    }
                    Ok(Some(x))
                }
            }
        };
        let a = Self {
            preset,
            threshold_dbfs: num("thresholdDbfs", THRESHOLD_DBFS_RANGE)?,
            ratio: num("ratio", RATIO_RANGE)?,
            knee_db: num("kneeDb", KNEE_DB_RANGE)?,
            attack_ms: num("attackMs", ATTACK_MS_RANGE)?,
            release_ms: num("releaseMs", RELEASE_MS_RANGE)?,
        };
        if a == Self::default() {
            return Err("audio.compressor.set changes nothing".into());
        }
        Ok(a)
    }

    /// The settings after this change. A named preset replaces every number,
    /// then the overrides apply. Numbers alone over `off` start from the
    /// default preset, so moving a control never does nothing; naming `off`
    /// is the bypass preset and ignores the numbers, as in a show.
    pub fn apply_to(&self, base: &CompressorSettings) -> CompressorSettings {
        let mut s = match &self.preset {
            Some(name) => preset(name).unwrap_or_else(default_settings),
            None if base.is_off() => default_settings(),
            None => base.clone(),
        };
        if s.is_off() {
            return s;
        }
        if let Some(x) = self.threshold_dbfs {
            s.threshold_dbfs = x;
        }
        if let Some(x) = self.ratio {
            s.ratio = x.max(1.0);
        }
        if let Some(x) = self.knee_db {
            s.knee_db = x.max(0.0);
        }
        if let Some(x) = self.attack_ms {
            s.attack_ms = x.max(MIN_ATTACK_MS);
        }
        if let Some(x) = self.release_ms {
            s.release_ms = x.max(MIN_ATTACK_MS);
        }
        s
    }
}

/// The static curve: the gain reduction in dB (≥ 0) for a detector level
/// in dBFS.
pub fn gain_reduction_db(level_db: f64, s: &CompressorSettings) -> f64 {
    let slope = 1.0 - 1.0 / s.ratio;
    let over = level_db - s.threshold_dbfs;
    if s.knee_db > 0.0 && 2.0 * over.abs() <= s.knee_db {
        let x = over + s.knee_db / 2.0;
        slope * x * x / (2.0 * s.knee_db)
    } else if over > 0.0 {
        slope * over
    } else {
        0.0
    }
}

fn coeff(ms: f64) -> f64 {
    (-1.0 / (ms / 1000.0 * SAMPLE_RATE as f64)).exp()
}

/// The master compressor.
pub struct MasterCompressor {
    settings: CompressorSettings,
    detector_coeff: f64,
    attack_coeff: f64,
    release_coeff: f64,
    /// The detector's mean square.
    mean_square: f64,
    /// The gain reduction applied, dB (≥ 0).
    reduction_db: f64,
    /// The most reduction since the last take, dB.
    max_reduction_db: f64,
    /// The gain the last frame had.
    gain: f64,
    /// The operator's one-click bypass (`audio.dynamics.set`, v0.4.32): the
    /// settings stay, the reduction releases to 0 over the release time.
    bypassed: bool,
}

impl MasterCompressor {
    pub fn new(settings: CompressorSettings) -> Self {
        let mut c = Self {
            settings: settings.clone(),
            detector_coeff: coeff(DETECTOR_MS),
            attack_coeff: 0.0,
            release_coeff: 0.0,
            mean_square: 0.0,
            reduction_db: 0.0,
            max_reduction_db: 0.0,
            gain: 1.0,
            bypassed: false,
        };
        c.set(settings);
        c
    }

    /// New settings (`show.load`). The detector and the reduction carry on,
    /// so a change ramps rather than steps.
    pub fn set(&mut self, settings: CompressorSettings) {
        self.attack_coeff = coeff(settings.attack_ms.max(MIN_ATTACK_MS));
        self.release_coeff = coeff(settings.release_ms.max(MIN_ATTACK_MS));
        self.settings = settings;
    }

    pub fn settings(&self) -> &CompressorSettings {
        &self.settings
    }

    /// The operator's bypass (v0.4.32): bypassed, the reduction releases to 0
    /// over the release time constant, never a step, and the settings are
    /// kept, so bringing it back in restores them. `show.load` clears it.
    pub fn set_bypassed(&mut self, bypassed: bool) {
        self.bypassed = bypassed;
    }

    /// Whether it is compressing: not bypassed, and not the `off` preset.
    pub fn active(&self) -> bool {
        !self.bypassed && !self.settings.is_off()
    }

    pub fn bypassed(&self) -> bool {
        self.bypassed
    }

    /// One stereo frame.
    pub fn process(&mut self, left: f32, right: f32) -> (f32, f32) {
        let (l, r) = (left as f64, right as f64);
        let ms = (l * l + r * r) / 2.0;
        self.mean_square = ms + self.detector_coeff * (self.mean_square - ms);

        let target = if !self.active() || self.mean_square <= 1e-12 {
            0.0
        } else {
            gain_reduction_db(10.0 * self.mean_square.log10(), &self.settings)
        };
        let c = if target > self.reduction_db {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.reduction_db = target + c * (self.reduction_db - target);
        if self.reduction_db < 1e-9 {
            self.reduction_db = 0.0;
            self.gain = 1.0;
            return (left, right);
        }
        if self.reduction_db > self.max_reduction_db {
            self.max_reduction_db = self.reduction_db;
        }
        let g = 10f64.powf(-self.reduction_db / 20.0);
        self.gain = g;
        ((l * g) as f32, (r * g) as f32)
    }

    /// The gain the frame last processed had: for a second mix of that frame.
    pub fn gain(&self) -> f64 {
        self.gain
    }

    /// The most gain reduction since the last call, dB (0 with none), and the
    /// count starts again.
    pub fn take_max_reduction_db(&mut self) -> f64 {
        std::mem::take(&mut self.max_reduction_db)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_block(amp: f64, hz: f64, n: usize, start: usize) -> impl Iterator<Item = f32> {
        (start..start + n).map(move |i| {
            (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / SAMPLE_RATE as f64).sin()) as f32
        })
    }

    fn rms_db(x: &[f32]) -> f64 {
        let ms: f64 = x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len() as f64;
        10.0 * ms.log10()
    }

    /// The static curve at five points, gentle (−20 dBFS, 2:1, 6 dB knee):
    /// none below the knee, the knee's quadratic, the slope above it.
    #[test]
    fn the_static_curve() {
        let s = default_settings();
        assert_eq!(gain_reduction_db(-30.0, &s), 0.0);
        assert_eq!(gain_reduction_db(-23.0, &s), 0.0, "the knee's lower edge");
        assert!(
            (gain_reduction_db(-20.0, &s) - 0.375).abs() < 1e-12,
            "the threshold: (1 - 1/2) * 3² / (2 * 6)"
        );
        assert!(
            (gain_reduction_db(-17.0, &s) - 1.5).abs() < 1e-12,
            "the knee's upper edge meets the slope"
        );
        assert!(
            (gain_reduction_db(-10.0, &s) - 5.0).abs() < 1e-12,
            "10 dB over at 2:1 is 5 dB down"
        );
    }

    /// Steady state through the real detector and ballistics: a sine whose
    /// RMS is 10 dB over gentle's threshold leaves 5 dB lower (±0.2 dB).
    #[test]
    fn a_steady_loud_tone_is_reduced_by_the_curve() {
        let mut c = MasterCompressor::new(default_settings());
        // RMS −10 dBFS: peak amplitude 10^(−10/20)·√2.
        let amp = 10f64.powf(-10.0 / 20.0) * 2f64.sqrt();
        let mut out = Vec::new();
        for v in sine_block(amp, 1000.0, SAMPLE_RATE as usize * 2, 0) {
            out.push(c.process(v, v).0);
        }
        let tail = &out[out.len() - SAMPLE_RATE as usize / 2..];
        let got = rms_db(tail);
        assert!(
            (got - -15.0).abs() <= 0.2,
            "RMS out {got:.2} dBFS, want −15"
        );
    }

    /// Below the knee the compressor is transparent, bit for bit.
    #[test]
    fn below_the_knee_it_is_transparent() {
        let mut c = MasterCompressor::new(default_settings());
        let amp = 10f64.powf(-30.0 / 20.0);
        for v in sine_block(amp, 440.0, SAMPLE_RATE as usize, 0) {
            assert_eq!(c.process(v, -v), (v, -v));
        }
        assert_eq!(c.take_max_reduction_db(), 0.0);
    }

    /// `off` is a bypass however loud the input.
    #[test]
    fn off_is_a_bypass() {
        let mut c = MasterCompressor::new(preset("off").unwrap());
        for v in sine_block(0.99, 1000.0, SAMPLE_RATE as usize, 0) {
            assert_eq!(c.process(v, v), (v, v));
        }
    }

    /// Attack and release: after a step up the reduction reaches 63 % of its
    /// final value in about attack + the detector's 10 ms; after the step
    /// down it falls to 37 % in about the release time. Measured within a
    /// factor of two (the detector and the computer are in the loop).
    #[test]
    fn attack_and_release_follow_their_constants() {
        let s = preset("medium").unwrap(); // 8 ms attack, 150 ms release
        let mut c = MasterCompressor::new(s.clone());
        let loud = 10f64.powf(-6.0 / 20.0) * 2f64.sqrt();
        let quiet = 10f64.powf(-40.0 / 20.0) * 2f64.sqrt();
        let final_gr = gain_reduction_db(-6.0, &s);
        let mut t63 = None;
        for (i, v) in sine_block(loud, 1000.0, SAMPLE_RATE as usize, 0).enumerate() {
            c.process(v, v);
            if t63.is_none() && c.reduction_db >= 0.63 * final_gr {
                t63 = Some(i as f64 * 1000.0 / SAMPLE_RATE as f64);
            }
        }
        let t63 = t63.expect("reaches 63 %");
        assert!((5.0..=40.0).contains(&t63), "attack 63 % at {t63:.1} ms");
        let start = c.reduction_db;
        let mut t37 = None;
        for (i, v) in sine_block(quiet, 1000.0, SAMPLE_RATE as usize, 0).enumerate() {
            c.process(v, v);
            if t37.is_none() && c.reduction_db <= 0.37 * start {
                t37 = Some(i as f64 * 1000.0 / SAMPLE_RATE as f64);
            }
        }
        let t37 = t37.expect("releases to 37 %");
        assert!(
            (75.0..=300.0).contains(&t37),
            "release 37 % at {t37:.1} ms (150 ms constant)"
        );
    }

    /// Stereo-linked: a loud left and a silent right get the same gain, so
    /// the right stays silent and the left is reduced.
    #[test]
    fn one_gain_for_both_channels() {
        let mut c = MasterCompressor::new(preset("strong").unwrap());
        let amp = 0.9;
        let mut ratios = Vec::new();
        for v in sine_block(amp, 1000.0, SAMPLE_RATE as usize, 0) {
            let w = v * 0.5;
            let (l, r) = c.process(v, w);
            if v.abs() > 0.1 {
                ratios.push(((l / v) as f64, (r / w) as f64));
            }
        }
        for (gl, gr) in ratios.iter().rev().take(1000) {
            assert!((gl - gr).abs() < 1e-6, "left gain {gl} right gain {gr}");
            assert!(*gl < 0.9, "it reduces");
        }
    }

    /// A show's settings: a preset, overrides on it, `off` ignoring them,
    /// the §8.7.1 floor on attack, and an unknown preset refused.
    #[test]
    fn a_shows_settings() {
        let j = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
        assert_eq!(from_manifest(&j("{}")).unwrap(), default_settings());
        let m = from_manifest(&j(r#"{"preset":"medium","ratio":5,"attackMs":1}"#)).unwrap();
        assert_eq!(
            (m.preset.as_str(), m.ratio, m.attack_ms, m.threshold_dbfs),
            ("medium", 5.0, MIN_ATTACK_MS, -24.0)
        );
        assert!(from_manifest(&j(r#"{"preset":"off","ratio":8}"#))
            .unwrap()
            .is_off());
        assert!(from_manifest(&j(r#"{"preset":"loud"}"#)).is_err());
    }

    /// The presets get stronger in order, and every attack respects §8.7.1.
    #[test]
    fn the_presets() {
        let g = |name| gain_reduction_db(-10.0, &preset(name).unwrap());
        assert!(g("gentle") < g("medium") && g("medium") < g("strong"));
        for p in PRESETS {
            assert!(p.attack_ms >= MIN_ATTACK_MS, "{}", p.name);
        }
        assert!(preset("loud").is_none());
        assert_eq!(default_settings().preset, "gentle");
    }

    /// The schema's `preset` enum is exactly this table, every row inside the
    /// schema's bounds (v0.4.33), so a show may name each one and none is a
    /// value the schema would refuse as an override.
    #[test]
    fn the_schema_names_every_preset_within_its_bounds() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../../../schemas/manifest.v0.4.json")).unwrap();
        let spec = &schema["$defs"]["CompressorSpec"]["properties"];
        let mut named: Vec<&str> = spec["preset"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let mut table: Vec<&str> = PRESETS.iter().map(|p| p.name).collect();
        named.sort();
        table.sort();
        assert_eq!(named, table);
        let within = |key: &str, v: f64| {
            let lo = spec[key]["minimum"].as_f64().unwrap();
            let hi = spec[key]["maximum"].as_f64().unwrap();
            assert!((lo..=hi).contains(&v), "{key} {v} outside {lo}..={hi}");
        };
        for p in PRESETS.iter().filter(|p| p.name != "off") {
            within("thresholdDbfs", p.threshold_dbfs);
            within("ratio", p.ratio);
            within("kneeDb", p.knee_db);
            within("attackMs", p.attack_ms);
            within("releaseMs", p.release_ms);
        }
    }

    /// The sound types' shape (starting points, not tuned): a soft voice is
    /// caught lowest, a loud one hardest; instruments attack slowest of the
    /// four, so transients pass.
    #[test]
    fn the_sound_types_have_their_shape() {
        let p = |n: &str| preset(n).unwrap();
        assert!(p("voiceSoft").threshold_dbfs < p("voice").threshold_dbfs);
        assert!(p("voice").threshold_dbfs < p("voiceLoud").threshold_dbfs);
        assert!(p("voiceLoud").ratio > p("voice").ratio && p("voice").ratio > p("voiceSoft").ratio);
        for v in ["voiceSoft", "voice", "voiceLoud"] {
            assert!(p("instruments").attack_ms > p(v).attack_ms, "{v}");
        }
    }

    /// The operator's runtime change (v0.4.34): refused when it names an
    /// unknown preset, a number outside the schema's bounds, or nothing;
    /// applied over the settings in force; a preset replaces the numbers
    /// first; numbers over `off` start from the default; `off` ignores them.
    #[test]
    fn the_operators_adjust() {
        let j = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
        let adj = |s: &str| CompressorAdjust::from_json(&j(s));
        assert!(adj("{}").is_err(), "nothing to change");
        assert!(adj(r#"{"preset":"loud"}"#).is_err());
        assert!(adj(r#"{"ratio":0.5}"#).is_err(), "under 1:1");
        assert!(adj(r#"{"thresholdDbfs":3}"#).is_err(), "over 0 dBFS");
        assert!(adj(r#"{"attackMs":1}"#).is_err(), "under §8.7.1's 5 ms");
        assert!(adj(r#"{"releaseMs":"slow"}"#).is_err());

        let medium = preset("medium").unwrap();
        let s = adj(r#"{"ratio":6}"#).unwrap().apply_to(&medium);
        assert_eq!(
            (s.preset.as_str(), s.ratio, s.threshold_dbfs),
            ("medium", 6.0, -24.0),
            "over the settings in force"
        );
        let s = adj(r#"{"preset":"voice","kneeDb":2}"#)
            .unwrap()
            .apply_to(&medium);
        assert_eq!(
            (s.preset.as_str(), s.threshold_dbfs, s.knee_db),
            ("voice", -24.0, 2.0),
            "the preset first, then the numbers"
        );
        let off = preset("off").unwrap();
        let s = adj(r#"{"thresholdDbfs":-30}"#).unwrap().apply_to(&off);
        assert_eq!(
            (s.preset.as_str(), s.threshold_dbfs),
            ("gentle", -30.0),
            "numbers over off start from the default"
        );
        let s = adj(r#"{"preset":"off","ratio":8}"#)
            .unwrap()
            .apply_to(&medium);
        assert!(s.is_off() && s == off, "off ignores the numbers");
    }
}
