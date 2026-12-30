//! SPEC v0.4.46 row 17 — the library's level in each scene.
//!
//! The soundboard (the library) plays on the sfx bus in every scene. An item
//! may set the library's own level (`audio.sceneLevel.set`): a take of it
//! moves the library to that level over the transition's own length, the
//! soundboard's voices playing on through the move, and a take of an item
//! with none returns it to the operator's level. The operator's fader still
//! sets that shared level; an item on air with its own keeps its own.
//!
//! The graph half runs on `apply` and `render` alone. The directive half runs
//! the handler with no render loop: CPU only, no GPU.

use nbe_engine::audio::{AudioGraph, BusId, CHANNELS, SAMPLE_RATE};
use nbe_engine::audio_control::{apply, AudioCommand};
use nbe_engine::directive::DirectiveHandler;
use nbe_engine::scene::ElementAudio;
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use std::collections::BTreeMap;
use std::sync::Arc;

const HOUSE_RATE: u32 = 30;
/// One master frame of sample frames.
const BLOCK: usize = SAMPLE_RATE as usize / HOUSE_RATE as usize;

fn tone(hz: f32, amplitude: f32, seconds: f32) -> Arc<Vec<f32>> {
    let frames = (SAMPLE_RATE as f32 * seconds) as usize;
    let mut v = Vec::with_capacity(frames * CHANNELS);
    for n in 0..frames {
        let s = amplitude * (2.0 * std::f32::consts::PI * hz * n as f32 / SAMPLE_RATE as f32).sin();
        for _ in 0..CHANNELS {
            v.push(s);
        }
    }
    Arc::new(v)
}

/// Render `blocks` master frames from `frame`; the output, and the next frame.
fn render(g: &mut AudioGraph, frame: u64, blocks: u64) -> (Vec<f32>, u64) {
    let mut out = Vec::with_capacity(BLOCK * CHANNELS * blocks as usize);
    for f in frame..frame + blocks {
        let mut buf = vec![0.0; BLOCK * CHANNELS];
        g.render(&mut buf, f);
        out.extend_from_slice(&buf);
    }
    (out, frame + blocks)
}

fn take(
    item: &str,
    sources: Vec<ElementAudio>,
    t0: u64,
    crossfade_frames: u64,
    library_db: Option<f32>,
) -> AudioCommand {
    AudioCommand::TakeItem {
        item_ref: item.into(),
        sources,
        t0,
        mode: "follow".into(),
        ramp_ms: 10.0,
        crossfade_frames,
        library_db,
        mic_closed: false,
    }
}

fn sfx_db(g: &AudioGraph) -> f32 {
    g.bus(BusId::Sfx).gain_now_db()
}

/// A tone's level in `buf` (left channel), by a single-bin DFT: which of two
/// sources a bus plays, whatever the master chain does to the level.
fn tone_level(buf: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    let n = buf.len() / CHANNELS;
    for i in 0..n {
        let s = buf[i * CHANNELS] as f64;
        let w = 2.0 * std::f64::consts::PI * hz as f64 * i as f64 / SAMPLE_RATE as f64;
        re += s * w.cos();
        im -= s * w.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / n as f64) as f32
}

/// The library moves with the transition: a mix into an item with its own
/// level reaches it over the mix's frames, not at once and not in a click's
/// ramp; the voice plays on throughout; the shared fader does not move an
/// item that sets its own; a cut to an item with none returns the library to
/// the shared level, as the fader last left it.
#[test]
fn a_take_moves_the_library_to_the_incoming_items_level_over_the_transition() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let lib: BTreeMap<String, Arc<Vec<f32>>> = BTreeMap::new();
    g.trigger("bed", tone(440.0, 0.3, 4.0), 0.0);
    let (_, f) = render(&mut g, 0, 3);
    assert!(
        sfx_db(&g).abs() < 0.01,
        "precondition: the library at the operator's 0 dB"
    );

    // A 15-frame (500 ms) mix into B, whose library level is -12 dB.
    apply(&mut g, vec![take("B", vec![], f, 15, Some(-12.0))], &lib);
    let (_, f) = render(&mut g, f, 5);
    let mid = sfx_db(&g);
    assert!(
        mid < -0.5 && mid > -11.0,
        "a third of the way through the mix the library is on its way, not there: {mid:.2} dB"
    );
    let (_, f) = render(&mut g, f, 12);
    assert!(
        (sfx_db(&g) + 12.0).abs() < 0.05,
        "at the mix's end, B's level: {:.2} dB",
        sfx_db(&g)
    );
    assert_eq!(
        g.active_voices(),
        1,
        "the soundboard's voice plays on through the move"
    );

    // The shared fader moves while B is on air: B keeps its own.
    apply(
        &mut g,
        vec![AudioCommand::BusSet {
            bus: "sfx".into(),
            guest_id: None,
            gain_db: Some(-6.0),
            muted: None,
        }],
        &lib,
    );
    let (_, f) = render(&mut g, f, 3);
    assert!(
        (sfx_db(&g) + 12.0).abs() < 0.05,
        "B keeps its own level: {:.2} dB",
        sfx_db(&g)
    );

    // A cut to C, which sets none: the shared level, as the fader left it.
    apply(&mut g, vec![take("C", vec![], f, 0, None)], &lib);
    let (_, _) = render(&mut g, f, 3);
    assert!(
        (sfx_db(&g) + 6.0).abs() < 0.05,
        "C plays the library at the shared -6 dB: {:.2} dB",
        sfx_db(&g)
    );
    assert_eq!(g.active_voices(), 1);
}

/// The level of the item on air changed by itself (a fader on a scene with
/// its own level) moves the library now, over a fader's ramp; `None` returns
/// it to the shared level.
#[test]
fn a_change_to_the_item_on_air_is_heard_now() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let lib: BTreeMap<String, Arc<Vec<f32>>> = BTreeMap::new();
    let (_, f) = render(&mut g, 0, 2);
    apply(
        &mut g,
        vec![AudioCommand::LibraryLevelNow {
            gain_db: Some(-20.0),
        }],
        &lib,
    );
    let (_, f) = render(&mut g, f, 2);
    assert!((sfx_db(&g) + 20.0).abs() < 0.05, "{:.2}", sfx_db(&g));
    apply(
        &mut g,
        vec![AudioCommand::LibraryLevelNow { gain_db: None }],
        &lib,
    );
    let (_, _) = render(&mut g, f, 2);
    assert!(sfx_db(&g).abs() < 0.05, "{:.2}", sfx_db(&g));
}

/// A fader moved while a take fades its bus to silence for the new source
/// leaves the swap whole: the new source plays, at the fader's level. Before
/// v0.4.46 row 17 the fader's ramp turned the fade back up, the bus never
/// reached silence, and the swap waited for it for ever: the old source
/// played on under the new picture.
#[test]
fn a_fader_moved_mid_swap_does_not_strand_the_new_source() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let mut lib: BTreeMap<String, Arc<Vec<f32>>> = BTreeMap::new();
    lib.insert("a".into(), tone(440.0, 0.3, 4.0));
    lib.insert("b".into(), tone(1000.0, 0.3, 4.0));
    let music = |asset: &str| ElementAudio {
        element_id: "bed".into(),
        asset_id: asset.into(),
        bus: "music".into(),
        gain_db: 0.0,
        looping: true,
        ..Default::default()
    };
    apply(&mut g, vec![take("A", vec![music("a")], 0, 0, None)], &lib);
    let (_, f) = render(&mut g, 0, 6);

    // A mix to B, and the music fader moves before the fade reaches silence.
    apply(
        &mut g,
        vec![
            take("B", vec![music("b")], f, 15, None),
            AudioCommand::BusSet {
                bus: "music".into(),
                guest_id: None,
                gain_db: Some(-3.0),
                muted: None,
            },
        ],
        &lib,
    );
    let (_, f) = render(&mut g, f, 20);
    let (out, _) = render(&mut g, f, 10);
    let (a, b) = (tone_level(&out, 440.0), tone_level(&out, 1000.0));
    assert!(
        b > 0.05 && a < b * 0.05,
        "B's source plays and A's is gone (440 Hz {a:.4}, 1 kHz {b:.4})"
    );
    assert!(
        (g.bus(BusId::Music).gain_now_db() + 3.0).abs() < 0.05,
        "at the fader's level: {:.2} dB",
        g.bus(BusId::Music).gain_now_db()
    );
}

// --- the directive half ---------------------------------------------------

fn directive(
    command: &str,
    sv: u64,
    target: serde_json::Value,
    payload: serde_json::Value,
) -> DirectiveFrame {
    DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: sv,
        state_version: sv,
        command: command.into(),
        target,
        payload,
    }
}

fn level(sv: u64, item: &str, gain: serde_json::Value) -> DirectiveFrame {
    directive(
        "audio.sceneLevel.set",
        sv,
        serde_json::json!({}),
        serde_json::json!({ "itemId": item, "bus": "sfx", "gainDb": gain }),
    )
}

fn write_package(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &[20, 20, 20, 255].repeat(16),
            4,
            4,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    std::fs::write(dir.join("media/slate.png"), png).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::json!({
            "manifestVersion": "0.3",
            "network": { "id": "nbe", "name": "T" },
            "show": {
                "id": "s", "title": "T",
                "video": {"width":1920,"height":1080,"frameRate":30,"colorSpace":"rec709"},
                "audio": {"sampleRate":48000,"loudnessTargetLufs":-16,"truePeakDbtp":-1.5},
                "fallbackAssetId": "slate"
            },
            "qualityProfile": "potato",
            "assets": [ { "id": "slate", "kind": "image", "source": "media/slate.png" } ],
            "scenes": [
                { "id": "SA", "elements": [ { "id": "a", "kind": "graphic", "z": 1, "templateId": "t", "fields": { "color": "#ff0000" } } ] },
                { "id": "SB", "elements": [ { "id": "b", "kind": "graphic", "z": 1, "templateId": "t", "fields": { "color": "#00ff00" } } ] }
            ],
            "rundown": { "id": "R", "items": [
                { "id": "A1", "kind": "sceneRef", "sceneRef": "SA" },
                { "id": "B1", "kind": "sceneRef", "sceneRef": "SB" }
            ]},
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
}

use image::ImageEncoder;

fn drain(state: &EngineState) -> Vec<AudioCommand> {
    std::mem::take(&mut *state.audio_commands.lock().unwrap())
}

/// The command keeps each item's level on the engine: set for the item on
/// air, it is heard now; set for another, it waits for that item's take and
/// rides it; `null` returns an item to the shared level; a load clears them
/// all; a bus other than the library's, or a level out of range, is refused
/// and changes nothing.
#[tokio::test]
async fn the_engine_keeps_each_items_level_and_its_take_carries_it() {
    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    let h = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
    let path = dir.path().to_string_lossy().to_string();
    h.apply(&directive(
        "show.load",
        1,
        serde_json::json!({}),
        serde_json::json!({ "packagePath": path }),
    ))
    .await
    .unwrap();
    state.clock.lock().unwrap().start();
    h.apply(&directive(
        "view.take",
        2,
        serde_json::json!({ "itemRef": "A1" }),
        serde_json::json!({ "transition": "cut" }),
    ))
    .await
    .unwrap();
    drain(&state);

    // On air: heard now.
    h.apply(&level(3, "A1", serde_json::json!(-9.0)))
        .await
        .unwrap();
    assert!(
        matches!(drain(&state).as_slice(), [AudioCommand::LibraryLevelNow { gain_db: Some(g) }] if *g == -9.0),
        "A1 is on air: its level is heard now"
    );
    // Not on air: kept for its take.
    h.apply(&level(4, "B1", serde_json::json!(-15.0)))
        .await
        .unwrap();
    assert!(
        drain(&state).is_empty(),
        "B1 is not on air: nothing heard yet"
    );
    h.apply(&directive(
        "view.take",
        5,
        serde_json::json!({ "itemRef": "B1" }),
        serde_json::json!({ "transition": "mix", "durationFrames": 12 }),
    ))
    .await
    .unwrap();
    let cmds = drain(&state);
    assert!(
        cmds.iter().any(|c| matches!(c, AudioCommand::TakeItem { item_ref, library_db: Some(g), crossfade_frames: 12, .. }
            if item_ref == "B1" && *g == -15.0)),
        "B1's take carries its level over the mix's frames: {cmds:?}"
    );
    // Back to the shared level.
    h.apply(&level(6, "B1", serde_json::Value::Null))
        .await
        .unwrap();
    assert!(
        matches!(
            drain(&state).as_slice(),
            [AudioCommand::LibraryLevelNow { gain_db: None }]
        ),
        "null returns the item on air to the shared level"
    );
    assert_eq!(state.library_level("A1"), Some(-9.0), "A1 keeps its own");

    // Refused: not the library's bus; out of range; no level at all.
    for (sv, payload) in [
        (
            7,
            serde_json::json!({ "itemId": "A1", "bus": "music", "gainDb": -3.0 }),
        ),
        (
            8,
            serde_json::json!({ "itemId": "A1", "bus": "sfx", "gainDb": 30.0 }),
        ),
        (9, serde_json::json!({ "itemId": "A1", "bus": "sfx" })),
    ] {
        let r = h
            .apply(&directive(
                "audio.sceneLevel.set",
                sv,
                serde_json::json!({}),
                payload.clone(),
            ))
            .await;
        assert!(r.is_err(), "refused: {payload}");
    }
    assert_eq!(
        state.library_level("A1"),
        Some(-9.0),
        "a refusal changes nothing"
    );

    // A load starts every item at the shared level.
    h.apply(&directive(
        "show.load",
        10,
        serde_json::json!({}),
        serde_json::json!({ "packagePath": path }),
    ))
    .await
    .unwrap();
    assert_eq!(
        state.library_level("A1"),
        None,
        "a load clears the items' levels"
    );
    assert!(
        drain(&state)
            .iter()
            .any(|c| matches!(c, AudioCommand::LibraryLevelNow { gain_db: None })),
        "and the library returns to the shared level"
    );
}
