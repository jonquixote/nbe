//! The master compressor (SPEC v0.4.29 row 1; §8.2 #1, U6), in the real graph
//! and from `show.load`: on by default with `gentle` (the operator's ruling
//! of 2026-12-06), a show's preset and overrides, `off` a bypass.
//!
//! Rendered offline (`AudioGraph::render`): no device, no wall clock.

use nbe_engine::audio::{AudioGraph, BusId, Source, CHANNELS, SAMPLE_RATE};
use nbe_engine::audio_control::{apply, AudioCommand};
use nbe_engine::compressor::{default_settings, preset};
use std::sync::Arc;

const HOUSE_RATE: u32 = 30;
const BLOCK: usize = SAMPLE_RATE as usize / HOUSE_RATE as usize;

fn render(g: &mut AudioGraph, seconds: f64) -> Vec<f32> {
    let mut out = Vec::new();
    let mut buf = vec![0.0f32; BLOCK * CHANNELS];
    for f in 0..(seconds * HOUSE_RATE as f64).round() as u64 {
        g.render(&mut buf, f);
        out.extend_from_slice(&buf);
    }
    out
}

fn rms_db(x: &[f32]) -> f64 {
    let ms: f64 = x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len() as f64;
    10.0 * ms.log10()
}

/// A 997 Hz tone with an RMS of −10 dBFS (peak −7 dBFS, under the limiter's
/// ceiling) on the music bus.
fn loud_tone(g: &mut AudioGraph) {
    g.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 997.0,
            amplitude: 10f32.powf(-10.0 / 20.0) * 2f32.sqrt(),
        }],
    );
}

/// The program's RMS over the last half second.
fn tail_rms(out: &[f32]) -> f64 {
    rms_db(&out[out.len() - SAMPLE_RATE as usize * CHANNELS / 2..])
}

/// Before any `show.load` the graph's compressor is the bypass: the tone
/// leaves at its own level.
#[test]
fn before_a_show_the_compressor_is_a_bypass() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    assert!(g.compressor_settings().is_off());
    loud_tone(&mut g);
    let got = tail_rms(&render(&mut g, 2.0));
    assert!((got - -10.0).abs() <= 0.1, "RMS {got:.2}");
}

/// `gentle` through `apply` (the driver's path): 10 dB over its −20 dBFS
/// threshold at 2:1 leaves 5 dB lower, and the reduction is reported.
#[test]
fn gentle_through_apply_reduces_the_program() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    apply(
        &mut g,
        vec![AudioCommand::SetCompressor {
            settings: default_settings(),
            source: "default",
        }],
        &std::collections::BTreeMap::new(),
    );
    assert_eq!(g.compressor_settings(), &default_settings());
    loud_tone(&mut g);
    let got = tail_rms(&render(&mut g, 2.0));
    assert!((got - -15.0).abs() <= 0.3, "RMS {got:.2}, want −15");
    let gr = g.take_compressor_reduction_db();
    assert!((4.5..=5.5).contains(&gr), "reduction {gr:.2} dB");
    assert_eq!(g.take_compressor_reduction_db(), 0.0, "taken");
}

/// The compressor is before the limiter: a hot program still leaves under
/// the limiter's ceiling with `gentle` in force.
#[test]
fn the_limiter_stays_the_ceiling() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_compressor(default_settings());
    for id in [BusId::Mic, BusId::Clip, BusId::Music, BusId::Guest] {
        g.set_source(
            id,
            vec![Source::Tone {
                hz: 220.0,
                amplitude: 0.8,
            }],
        );
    }
    let out = render(&mut g, 1.0);
    let peak = out.iter().fold(0.0f64, |m, &v| m.max(v.abs() as f64));
    assert!(
        peak <= 10f64.powf(-1.5 / 20.0) * (1.0 + 1e-6),
        "peak {peak}"
    );
    // The compressor is before the limiter: it sees the summed +7 dBFS RMS
    // (27 dB over gentle's threshold, so about 13.5 dB of reduction), not the
    // limiter's output (at most −1.5 dBTP, which would be under 8 dB).
    let gr = g.take_compressor_reduction_db();
    assert!(
        gr > 11.0,
        "reduction {gr:.2} dB: the compressor must see the pre-limiter sum"
    );
}

fn load_show(compressor: Option<serde_json::Value>) -> Vec<AudioCommand> {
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
    if let Some(c) = compressor {
        audio["compressor"] = c;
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
        "scenes": [{ "id": "SCN_FIXTURE", "elements": [] }],
        "rundown": { "id": "R", "items": [{ "id": "FIXTURE", "kind": "sceneRef", "sceneRef": "SCN_FIXTURE" }] },
        "control": { "bindings": [] }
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

fn compressor_commands(cmds: &[AudioCommand]) -> Vec<AudioCommand> {
    cmds.iter()
        .filter(|c| matches!(c, AudioCommand::SetCompressor { .. }))
        .cloned()
        .collect()
}

/// `show.load` sets the compressor once: `gentle` when the show names none
/// (the operator's default), the show's preset and overrides when it does,
/// and `off` when the show turns it off.
#[test]
fn show_load_sets_the_compressor() {
    assert_eq!(
        compressor_commands(&load_show(None)),
        vec![AudioCommand::SetCompressor {
            settings: default_settings(),
            source: "default"
        }],
        "no compressor declared: gentle"
    );
    let mut strong = preset("strong").unwrap();
    strong.ratio = 6.0;
    assert_eq!(
        compressor_commands(&load_show(Some(
            serde_json::json!({ "preset": "strong", "ratio": 6 })
        ))),
        vec![AudioCommand::SetCompressor {
            settings: strong,
            source: "show"
        }],
    );
    assert_eq!(
        compressor_commands(&load_show(Some(serde_json::json!({ "preset": "off" })))),
        vec![AudioCommand::SetCompressor {
            settings: preset("off").unwrap(),
            source: "show"
        }],
    ); // v0.4.33: a sound-type preset, named by the show like any other.
    for name in ["voiceSoft", "voice", "voiceLoud", "instruments"] {
        assert_eq!(
            compressor_commands(&load_show(Some(serde_json::json!({ "preset": name })))),
            vec![AudioCommand::SetCompressor {
                settings: preset(name).unwrap(),
                source: "show"
            }],
            "{name}"
        );
    }
}
