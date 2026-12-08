//! The operator's one-click switch for the master dynamics (SPEC v0.4.32
//! row 1; the operator's rule of 2026-12-07: "a visible indicator and
//! one-click bypass"). `audio.dynamics.set` reaches the graph as
//! `AudioCommand::SetDynamicsActive`: the compressor's bypass keeps its
//! settings and releases without a step; the auto-level's switch keeps the
//! show's target, and off ramps back to unity over one block.
//!
//! Rendered offline (`AudioGraph::render`): no device, no wall clock.

use nbe_engine::audio::{AudioGraph, BusId, Source, CHANNELS, SAMPLE_RATE};
use nbe_engine::audio_control::{apply, AudioCommand, DynamicsProcessor};
use nbe_engine::compressor::default_settings;
use nbe_protocol::DirectiveFrame;

const HOUSE_RATE: u32 = 30;
const BLOCK: usize = SAMPLE_RATE as usize / HOUSE_RATE as usize;

fn render(g: &mut AudioGraph, frames: &mut u64, seconds: f64) -> Vec<f32> {
    let mut out = Vec::new();
    let mut buf = vec![0.0f32; BLOCK * CHANNELS];
    for _ in 0..(seconds * HOUSE_RATE as f64).round() as u64 {
        g.render(&mut buf, *frames);
        *frames += 1;
        out.extend_from_slice(&buf);
    }
    out
}

fn rms_db(x: &[f32]) -> f64 {
    let ms: f64 = x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len() as f64;
    10.0 * ms.log10()
}

fn tail_rms(out: &[f32]) -> f64 {
    rms_db(&out[out.len() - SAMPLE_RATE as usize * CHANNELS / 2..])
}

fn tone(g: &mut AudioGraph, rms_dbfs: f32) {
    g.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 997.0,
            amplitude: 10f32.powf(rms_dbfs / 20.0) * 2f32.sqrt(),
        }],
    );
}

fn run(g: &mut AudioGraph, cmd: AudioCommand) {
    apply(g, vec![cmd], &std::collections::BTreeMap::new());
}

fn directive(payload: serde_json::Value) -> Result<AudioCommand, String> {
    let frame = DirectiveFrame {
        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
        kind: nbe_protocol::DirectiveKind::Directive,
        seq: 1,
        state_version: 1,
        command: "audio.dynamics.set".into(),
        target: serde_json::Value::Null,
        payload,
    };
    AudioCommand::from_directive(&frame).map_err(|e| e.to_string())
}

/// The directive parses to the command; a bad processor or a missing
/// `active` is refused, never guessed.
#[test]
fn the_directive_parses_and_refuses() {
    assert_eq!(
        directive(serde_json::json!({ "processor": "compressor", "active": false })),
        Ok(AudioCommand::SetDynamicsActive {
            processor: DynamicsProcessor::Compressor,
            active: false
        })
    );
    assert_eq!(
        directive(serde_json::json!({ "processor": "autoLevel", "active": true })),
        Ok(AudioCommand::SetDynamicsActive {
            processor: DynamicsProcessor::AutoLevel,
            active: true
        })
    );
    assert!(directive(serde_json::json!({ "processor": "limiter", "active": false })).is_err());
    assert!(directive(serde_json::json!({ "processor": "compressor" })).is_err());
}

/// Bypassed, `gentle` stops compressing, releasing over its 200 ms constant
/// (no step); its settings stay, so restoring brings the reduction back.
#[test]
fn the_compressor_bypass_releases_and_restores() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let mut f = 0;
    run(
        &mut g,
        AudioCommand::SetCompressor {
            settings: default_settings(),
            source: "default",
        },
    );
    tone(&mut g, -10.0);
    let on = tail_rms(&render(&mut g, &mut f, 2.0));
    assert!((on - -15.0).abs() <= 0.3, "gentle in: {on:.2}");

    run(
        &mut g,
        AudioCommand::SetDynamicsActive {
            processor: DynamicsProcessor::Compressor,
            active: false,
        },
    );
    assert!(g.compressor_bypassed());
    assert_eq!(
        g.compressor_settings(),
        &default_settings(),
        "settings kept"
    );
    let out = render(&mut g, &mut f, 2.0);
    // The first 10 ms after the switch are still mostly compressed: a
    // release, not a step to −10.
    let first = rms_db(&out[..SAMPLE_RATE as usize / 100 * CHANNELS]);
    assert!(first < -13.0, "first 10 ms {first:.2}: stepped");
    let off = tail_rms(&out);
    assert!((off - -10.0).abs() <= 0.1, "bypassed: {off:.2}");
    g.take_compressor_reduction_db();
    render(&mut g, &mut f, 0.5);
    // The release is exponential: 2.5 s after the switch only its tail is
    // left (5 dB · e^-12.5), far under anything audible.
    let tail = g.take_compressor_reduction_db();
    assert!(tail < 0.01, "release tail {tail} dB");

    run(
        &mut g,
        AudioCommand::SetDynamicsActive {
            processor: DynamicsProcessor::Compressor,
            active: true,
        },
    );
    let back = tail_rms(&render(&mut g, &mut f, 2.0));
    assert!((back - -15.0).abs() <= 0.3, "restored: {back:.2}");
}

/// A `show.load` starts from the show's settings: it clears a bypass.
#[test]
fn a_show_load_clears_the_bypass() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    run(
        &mut g,
        AudioCommand::SetDynamicsActive {
            processor: DynamicsProcessor::Compressor,
            active: false,
        },
    );
    assert!(g.compressor_bypassed());
    run(
        &mut g,
        AudioCommand::SetCompressor {
            settings: default_settings(),
            source: "show",
        },
    );
    assert!(!g.compressor_bypassed());
}

/// Off by default (v0.4.31); switched on, it levels toward the show's target,
/// which the switch keeps; switched off, the gain reads 0 dB at once and the
/// samples ramp back to unity over one block, then pass untouched.
#[test]
fn the_auto_level_switch_keeps_the_target_and_ramps_off() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let mut f = 0;
    run(
        &mut g,
        AudioCommand::SetAutoLevel {
            enabled: false,
            target_lufs: -20.0,
            source: "default",
            profile: None,
            target_source: "override",
        },
    );
    tone(&mut g, -30.0);
    render(&mut g, &mut f, 4.0);
    assert_eq!(g.auto_level().gain_db(), 0.0, "off: no levelling");

    run(
        &mut g,
        AudioCommand::SetDynamicsActive {
            processor: DynamicsProcessor::AutoLevel,
            active: true,
        },
    );
    assert!(g.auto_level().enabled());
    assert_eq!(
        g.auto_level().target_lufs(),
        -20.0,
        "the show's target kept"
    );
    let raised = render(&mut g, &mut f, 8.0);
    let gain = g.auto_level().gain_db();
    assert!(gain > 1.0, "on: raised, {gain}");
    let level_on = tail_rms(&raised);

    run(
        &mut g,
        AudioCommand::SetDynamicsActive {
            processor: DynamicsProcessor::AutoLevel,
            active: false,
        },
    );
    assert_eq!(
        g.auto_level().gain_db(),
        0.0,
        "off: the gain in force is 0 dB"
    );
    let out = render(&mut g, &mut f, 2.0);
    // The first block ramps from the last gain down to unity. Read past the
    // limiter's lookahead (`latency_frames`, 5 ms), whose delay still holds
    // samples from before the switch: 2 ms there are ~15% into the ramp, so
    // still well over unity, where a step would read the unity level.
    let lat = g.latency_frames();
    let at = (lat + SAMPLE_RATE as usize / 1000) * CHANNELS;
    let window = &out[at..at + SAMPLE_RATE as usize / 500 * CHANNELS];
    let ramping = rms_db(window);
    assert!(
        ramping > -30.0 + gain * 0.6,
        "{ramping:.2} just after the switch (raised {level_on:.2}, gain {gain:.2}): stepped"
    );
    let off = tail_rms(&out);
    assert!((off - -30.0).abs() <= 0.1, "off: untouched, {off:.2}");
}

/// The indicator's source (v0.4.32): the switch reaches the tick, the
/// compressor's line `bypassed`, the auto-level's `enabled` with source
/// `operator`; a `show.load` puts the compressor's back.
#[test]
fn the_switch_reaches_the_tick() {
    use nbe_engine::audio_driver::{AudioDriver, NullSink};
    use nbe_engine::state::EngineState;
    let state = std::sync::Arc::new(EngineState::new(HOUSE_RATE));
    let push = |c: AudioCommand| state.audio_commands.lock().unwrap().push(c);
    push(AudioCommand::SetCompressor {
        settings: default_settings(),
        source: "default",
    });
    push(AudioCommand::SetAutoLevel {
        enabled: false,
        target_lufs: -16.0,
        source: "default",
        profile: Some("streaming-16"),
        target_source: "default",
    });
    let mut driver = AudioDriver::new(state.clone(), Box::new(NullSink::new(BLOCK)), HOUSE_RATE);
    driver.cycle(0);
    let tick =
        |s: &EngineState| serde_json::to_value(nbe_engine::telemetry::build_tick(s)).unwrap();
    let t = tick(&state);
    assert_eq!(t["audioCompressor"]["bypassed"], false);
    assert_eq!(t["audioAutoLevel"]["enabled"], false);
    assert_eq!(t["audioAutoLevel"]["source"], "default");
    // v0.4.39: the target's profile and source reach the tick.
    assert_eq!(t["audioAutoLevel"]["profile"], "streaming-16");
    assert_eq!(t["audioAutoLevel"]["targetSource"], "default");

    push(AudioCommand::SetDynamicsActive {
        processor: DynamicsProcessor::Compressor,
        active: false,
    });
    push(AudioCommand::SetDynamicsActive {
        processor: DynamicsProcessor::AutoLevel,
        active: true,
    });
    driver.cycle(1);
    let t = tick(&state);
    assert_eq!(t["audioCompressor"]["bypassed"], true);
    assert_eq!(t["audioCompressor"]["preset"], "gentle", "settings kept");
    assert_eq!(t["audioAutoLevel"]["enabled"], true);
    assert_eq!(t["audioAutoLevel"]["source"], "operator");

    push(AudioCommand::SetCompressor {
        settings: default_settings(),
        source: "show",
    });
    driver.cycle(2);
    assert_eq!(
        tick(&state)["audioCompressor"]["bypassed"],
        false,
        "a load clears it"
    );
}

/// The operator's runtime control (`audio.compressor.set`, v0.4.34) in the
/// real graph: a harder ratio compresses more; the change keeps a bypass;
/// the tick carries the settings now in force with source `operator`.
#[test]
fn the_operators_compressor_control() {
    use nbe_engine::audio_driver::{AudioDriver, NullSink};
    use nbe_engine::compressor::CompressorAdjust;
    use nbe_engine::state::EngineState;
    let frame = |payload: serde_json::Value| DirectiveFrame {
        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
        kind: nbe_protocol::DirectiveKind::Directive,
        seq: 1,
        state_version: 1,
        command: "audio.compressor.set".into(),
        target: serde_json::Value::Null,
        payload,
    };
    assert_eq!(
        AudioCommand::from_directive(&frame(serde_json::json!({ "ratio": 8 }))).ok(),
        Some(AudioCommand::AdjustCompressor(CompressorAdjust {
            ratio: Some(8.0),
            ..Default::default()
        }))
    );
    assert!(AudioCommand::from_directive(&frame(serde_json::json!({}))).is_err());

    let mut g = AudioGraph::new(HOUSE_RATE);
    let mut f = 0;
    run(
        &mut g,
        AudioCommand::SetCompressor {
            settings: default_settings(),
            source: "default",
        },
    );
    tone(&mut g, -10.0);
    let gentle = tail_rms(&render(&mut g, &mut f, 2.0));
    run(
        &mut g,
        AudioCommand::from_directive(&frame(serde_json::json!({ "ratio": 8 }))).unwrap(),
    );
    let harder = tail_rms(&render(&mut g, &mut f, 2.0));
    // 10 dB over a −20 threshold: 2:1 leaves −15, 8:1 about −18.75.
    assert!((gentle - -15.0).abs() <= 0.3, "gentle {gentle:.2}");
    assert!((harder - -18.75).abs() <= 0.4, "8:1 {harder:.2}");

    run(
        &mut g,
        AudioCommand::SetDynamicsActive {
            processor: DynamicsProcessor::Compressor,
            active: false,
        },
    );
    run(
        &mut g,
        AudioCommand::from_directive(&frame(serde_json::json!({ "ratio": 4 }))).unwrap(),
    );
    assert!(g.compressor_bypassed(), "a change keeps the bypass");
    assert_eq!(g.compressor_settings().ratio, 4.0);

    let state = std::sync::Arc::new(EngineState::new(HOUSE_RATE));
    state
        .audio_commands
        .lock()
        .unwrap()
        .push(AudioCommand::SetCompressor {
            settings: default_settings(),
            source: "default",
        });
    let mut driver = AudioDriver::new(state.clone(), Box::new(NullSink::new(BLOCK)), HOUSE_RATE);
    driver.cycle(0);
    state.audio_commands.lock().unwrap().push(
        AudioCommand::from_directive(&frame(
            serde_json::json!({ "preset": "voice", "releaseMs": 300 }),
        ))
        .unwrap(),
    );
    driver.cycle(1);
    let t = serde_json::to_value(nbe_engine::telemetry::build_tick(&state)).unwrap();
    assert_eq!(t["audioCompressor"]["preset"], "voice");
    assert_eq!(t["audioCompressor"]["source"], "operator");
    assert_eq!(t["audioCompressor"]["releaseMs"], 300.0);
    assert_eq!(t["audioCompressor"]["thresholdDbfs"], -24.0);
}

/// The spectrum analyzer (`audio.analyzer.set`, v0.4.35): off by default, the
/// tick carries no spectrum and the ring stays empty; on, a 1 kHz tone reads
/// in the 1 kHz third-octave band and well under it two bands away; off
/// again, the spectrum is gone.
#[test]
fn the_spectrum_analyzer_is_off_by_default_and_switches() {
    use nbe_engine::audio_driver::{AudioDriver, NullSink};
    use nbe_engine::state::EngineState;
    let frame = |active: bool| DirectiveFrame {
        v: nbe_protocol::PROTOCOL_VERSION.to_string(),
        kind: nbe_protocol::DirectiveKind::Directive,
        seq: 1,
        state_version: 1,
        command: "audio.analyzer.set".into(),
        target: serde_json::Value::Null,
        payload: serde_json::json!({ "active": active }),
    };
    assert!(AudioCommand::from_directive(&DirectiveFrame {
        payload: serde_json::json!({}),
        ..frame(true)
    })
    .is_err());

    let state = std::sync::Arc::new(EngineState::new(HOUSE_RATE));
    let mut driver = AudioDriver::new(state.clone(), Box::new(NullSink::new(BLOCK)), HOUSE_RATE);
    // Unity: the compressor off, so the band reads the tone's own level.
    state
        .audio_commands
        .lock()
        .unwrap()
        .push(AudioCommand::SetCompressor {
            settings: nbe_engine::compressor::preset("off").unwrap(),
            source: "show",
        });
    driver.graph.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: 10f32.powf(-12.0 / 20.0),
        }],
    );
    let tick = |state: &EngineState| {
        serde_json::to_value(nbe_engine::telemetry::build_tick(state)).unwrap()
    };
    for f in 0..HOUSE_RATE as u64 {
        driver.cycle(f);
    }
    assert!(
        tick(&state).get("masterSpectrumDb").is_none(),
        "off by default"
    );
    assert!(
        state.analyzer_ring.lock().unwrap().latest(10).is_empty(),
        "nothing copied while off"
    );

    state
        .audio_commands
        .lock()
        .unwrap()
        .push(AudioCommand::from_directive(&frame(true)).unwrap());
    for f in 0..2 * HOUSE_RATE as u64 {
        driver.cycle(100 + f);
    }
    let t = tick(&state);
    let bands = t["masterSpectrumDb"].as_array().expect("on: a spectrum");
    assert_eq!(bands.len(), nbe_engine::analyzer::BAND_CENTRES_HZ.len());
    let at = |i: usize| bands[i].as_f64().unwrap();
    // Band 16 is 1 kHz. The music bus's fader and the limiter sit between the
    // tone and the band, so the level is read loosely; the shape is the point.
    assert!(at(16) > -30.0 && at(16) < 0.0, "1 kHz band {:.1}", at(16));
    assert!(
        at(14) < at(16) - 30.0 && at(18) < at(16) - 30.0,
        "{:.1} {:.1} {:.1}",
        at(14),
        at(16),
        at(18)
    );

    state
        .audio_commands
        .lock()
        .unwrap()
        .push(AudioCommand::from_directive(&frame(false)).unwrap());
    driver.cycle(1000);
    assert!(tick(&state).get("masterSpectrumDb").is_none(), "off again");
}
