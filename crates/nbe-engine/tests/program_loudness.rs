//! The program meter in the real graph (SPEC v0.4.28 row 1; §8.2 #3 and #4,
//! U7's meter): it reads what leaves the master limiter.
//!
//! Rendered offline (`AudioGraph::render`): no device, no wall clock.

use nbe_engine::audio::{AudioGraph, BusId, Source, CHANNELS, SAMPLE_RATE};

const HOUSE_RATE: u32 = 30;
const BLOCK: usize = SAMPLE_RATE as usize / HOUSE_RATE as usize;

fn render_seconds(g: &mut AudioGraph, seconds: f64, first_frame: u64) -> u64 {
    let mut buf = vec![0.0f32; BLOCK * CHANNELS];
    let blocks = (seconds * HOUSE_RATE as f64).round() as u64;
    for f in first_frame..first_frame + blocks {
        g.render(&mut buf, f);
    }
    first_frame + blocks
}

/// A 997 Hz tone at −23 dBFS on one bus reads −23 LUFS (±0.2) short-term
/// and integrated: the program, through the bus and master gains and the
/// limiter, which stays transparent below its ceiling.
#[test]
fn a_tone_at_minus_23_dbfs_reads_minus_23_lufs_on_the_program() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 997.0,
            amplitude: 10f32.powf(-23.0 / 20.0),
        }],
    );
    render_seconds(&mut g, 6.0, 0);
    let r = g.program_loudness();
    assert!((r.short_term_lufs - -23.0).abs() <= 0.2, "{r:?}");
    assert!((r.integrated_lufs - -23.0).abs() <= 0.2, "{r:?}");
    let tp = g.take_program_true_peak_dbtp();
    assert!((tp - -23.0).abs() <= 0.3, "true peak {tp}");
}

/// The meter is after the limiter: four buses at 0.8 sum to +10 dBFS before
/// it, and the program's true peak still reads at the −1.5 dBTP ceiling
/// (within the detector's 0.3 dB), not +10.
#[test]
fn the_true_peak_is_read_after_the_limiter() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    for id in [BusId::Mic, BusId::Clip, BusId::Music, BusId::Guest] {
        g.set_source(
            id,
            vec![Source::Tone {
                hz: 220.0,
                amplitude: 0.8,
            }],
        );
    }
    render_seconds(&mut g, 2.0, 0);
    let tp = g.take_program_true_peak_dbtp();
    assert!(tp <= -1.5 + 0.3 && tp > -4.0, "true peak {tp} dBTP");
}

/// A reset starts the integrated loudness again; the short-term runs on.
#[test]
fn the_reset_starts_the_integrated_loudness_again() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 997.0,
            amplitude: 10f32.powf(-30.0 / 20.0),
        }],
    );
    let next = render_seconds(&mut g, 4.0, 0);
    g.reset_program_loudness();
    let r = g.program_loudness();
    assert_eq!(
        r.integrated_lufs,
        nbe_engine::loudness::NO_MEASUREMENT,
        "{r:?}"
    );
    assert!((r.short_term_lufs - -30.0).abs() <= 0.2, "{r:?}");
    render_seconds(&mut g, 1.0, next);
    assert!((g.program_loudness().integrated_lufs - -30.0).abs() <= 0.2);
}

/// The command the directives send (`show.load`, `record.start`) resets the
/// integrated loudness through `audio_control::apply`, the driver's path.
#[test]
fn the_reset_command_reaches_the_meter() {
    use nbe_engine::audio_control::{apply, AudioCommand};
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 997.0,
            amplitude: 10f32.powf(-30.0 / 20.0),
        }],
    );
    render_seconds(&mut g, 2.0, 0);
    assert_ne!(
        g.program_loudness().integrated_lufs,
        nbe_engine::loudness::NO_MEASUREMENT
    );
    apply(
        &mut g,
        vec![AudioCommand::ResetProgramLoudness {
            reason: "record.start",
        }],
        &std::collections::BTreeMap::new(),
    );
    assert_eq!(
        g.program_loudness().integrated_lufs,
        nbe_engine::loudness::NO_MEASUREMENT
    );
}
