//! The master auto-level (SPEC v0.4.30 row 1; §8.2 #3, U7), in the real
//! graph and from `show.load`: on by default toward the show's target, at
//! most ±6 dB at 0.5 dB/s, frozen in a pause, off per show.
//!
//! Rendered offline (`AudioGraph::render`): no device, no wall clock.

use nbe_engine::audio::{AudioGraph, BusId, Source, CHANNELS, SAMPLE_RATE};
use nbe_engine::audio_control::{apply, AudioCommand};
use nbe_engine::autolevel::{MAX_GAIN_DB, MAX_RATE_DB_PER_S};
use std::sync::Arc;

const HOUSE_RATE: u32 = 30;
const BLOCK: usize = SAMPLE_RATE as usize / HOUSE_RATE as usize;

fn render(g: &mut AudioGraph, seconds: f64) {
    let mut buf = vec![0.0f32; BLOCK * CHANNELS];
    for f in 0..(seconds * HOUSE_RATE as f64).round() as u64 {
        g.render(&mut buf, f);
    }
}

/// A 997 Hz tone on the music bus at `lufs` (a stereo sine's loudness is
/// within 0.1 LU of its RMS dBFS plus 3.01 at 1 kHz; the K-weighting adds
/// about +0.7 dB at 997 Hz, so this is approximate and the tests allow it).
fn tone(g: &mut AudioGraph, rms_dbfs: f32) {
    g.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 997.0,
            amplitude: 10f32.powf(rms_dbfs / 20.0) * 2f32.sqrt(),
        }],
    );
}

fn on(g: &mut AudioGraph, target: f64) {
    apply(
        g,
        vec![AudioCommand::SetAutoLevel {
            enabled: true,
            target_lufs: target,
            source: "default",
        }],
        &std::collections::BTreeMap::new(),
    );
}

/// Before any `show.load` the auto-level is off: a quiet tone stays quiet.
#[test]
fn before_a_show_it_is_off() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    assert!(!g.auto_level().enabled());
    tone(&mut g, -30.0);
    render(&mut g, 10.0);
    assert_eq!(g.auto_level().gain_db(), 0.0);
}

/// A quiet program is raised no faster than 0.5 dB/s, and no more than 6 dB.
#[test]
fn a_quiet_program_is_raised_slowly_to_at_most_6_db() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    on(&mut g, -16.0);
    tone(&mut g, -30.0);
    render(&mut g, 5.0);
    let early = g.auto_level().gain_db();
    // The short-term window fills at 3 s; from then the gain may rise.
    assert!(
        early > 0.5 && early <= MAX_RATE_DB_PER_S * 2.0 + 1e-9,
        "after 5 s: {early}"
    );
    render(&mut g, 15.0);
    assert_eq!(
        g.auto_level().gain_db(),
        MAX_GAIN_DB,
        "after 20 s: at its limit"
    );
    let st = g.program_loudness().short_term_lufs;
    assert!(
        st < -16.0 - 1.0,
        "still under the target, so the alert's job: {st}"
    );
}

/// A loud program settles inside the deadband of the target.
#[test]
fn a_loud_program_settles_at_the_target() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    on(&mut g, -16.0);
    tone(&mut g, -16.0);
    render(&mut g, 30.0);
    let gain = g.auto_level().gain_db();
    assert!(gain < -1.0 && gain > -MAX_GAIN_DB, "gain {gain}");
    let st = g.program_loudness().short_term_lufs;
    assert!((st - -16.0).abs() <= 1.3, "short-term {st}");
}

/// A pause holds the gain: silence never pumps it up.
#[test]
fn a_pause_holds_the_gain() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    on(&mut g, -16.0);
    tone(&mut g, -26.0);
    render(&mut g, 8.0);
    let held = g.auto_level().gain_db();
    assert!(held > 1.0, "it rose first: {held}");
    g.set_source(BusId::Music, vec![]);
    render(&mut g, 10.0);
    // A short-term window still holding the tone's tail may move it a little
    // in the first 3 s; then silence holds it.
    let after = g.auto_level().gain_db();
    assert!(after <= held + 1.5 + 1e-9, "{held} -> {after}");
    render(&mut g, 10.0);
    assert_eq!(g.auto_level().gain_db(), after, "silence holds it");
}

fn load_show(extra: serde_json::Value) -> Vec<AudioCommand> {
    use nbe_engine::directive::DirectiveHandler;
    use nbe_engine::state::{EngineState, OutgoingQueue};
    use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        64,
        32,
        image::Rgba([10, 20, 30, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    std::fs::write(dir.path().join("media/slate.png"), &png).unwrap();
    let mut audio =
        serde_json::json!({ "sampleRate": 48000, "loudnessTargetLufs": -16, "truePeakDbtp": -1.5 });
    for (k, v) in extra.as_object().unwrap() {
        audio[k] = v.clone();
    }
    let manifest = serde_json::json!({
        "manifestVersion": "0.4",
        "network": { "id": "nbe", "name": "T" },
        "show": {
            "id": "s", "title": "T",
            "video": {"width": 1920, "height": 1080, "frameRate": 30, "colorSpace": "rec709"},
            "audio": audio,
            "fallbackAssetId": "slate"
        },
        "assets": [{ "id": "slate", "kind": "image", "source": "media/slate.png" }],
        "scenes": [],
        "rundown": { "id": "R", "items": [] }
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    let state = Arc::new(EngineState::new(30));
    let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
    let frame = DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: 1,
        state_version: 1,
        command: "show.load".into(),
        target: serde_json::json!({}),
        payload: serde_json::json!({ "packagePath": dir.path().to_string_lossy() }),
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(handler.apply(&frame))
        .expect("show.load");
    let pending = state.audio_commands.lock().unwrap().clone();
    pending
}

fn auto_level_commands(cmds: &[AudioCommand]) -> Vec<AudioCommand> {
    cmds.iter()
        .filter(|c| matches!(c, AudioCommand::SetAutoLevel { .. }))
        .cloned()
        .collect()
}

/// `show.load` sets the auto-level once: off by default (v0.4.31), on toward
/// the show's target when the show says so.
#[test]
fn show_load_sets_the_auto_level() {
    assert_eq!(
        auto_level_commands(&load_show(serde_json::json!({}))),
        vec![AudioCommand::SetAutoLevel {
            enabled: false,
            target_lufs: -16.0,
            source: "default"
        }],
    );
    assert_eq!(
        auto_level_commands(&load_show(
            serde_json::json!({ "loudnessTargetLufs": -23, "autoLevel": true })
        )),
        vec![AudioCommand::SetAutoLevel {
            enabled: true,
            target_lufs: -23.0,
            source: "show"
        }],
    );
}
