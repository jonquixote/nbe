//! Prompt 07b — the graphics layer: text, templates, ticker and clock.
//!
//! The overlay level (07) built the host; this proves what composites onto it.
//! Every render test drives a real `RenderLoop` headless on wgpu and reads the
//! View back, the same pattern `prompt07_overlay.rs` established.
//!
//! Two rules are load-bearing and each has a test that fails without it:
//! shaping happens off the frame path (§6.5, §7.13), and the packaged font is
//! the only font (§0.1 assumption 11).

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::scene::{ClockSpec, LayerSource, PackageIndex, TextContent};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_engine::text::{shape_report, FontBook, TextRaster, TextSpec};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use std::path::Path;
use std::sync::Arc;

/// The packaged face every test here uses, read from the fixture that declares
/// it. Nothing loads a system font, and there is no code path that could.
const PACKAGED_FONT: &str = "../../tests/fixtures/overlay_show/media/Amiri-Regular.ttf";

fn font_bytes() -> Vec<u8> {
    std::fs::read(PACKAGED_FONT)
        .or_else(|_| std::fs::read("tests/fixtures/overlay_show/media/Amiri-Regular.ttf"))
        .expect("the fixture's packaged font must be readable")
}

fn spec(text: &str, grow: bool) -> TextSpec {
    TextSpec {
        text: text.into(),
        size_px: 48.0,
        color: [1.0, 1.0, 1.0, 1.0],
        width_px: 1280,
        height_px: 64,
        grow_to_text: grow,
        face: nbe_engine::text::Face::Show,
    }
}

// ---------------------------------------------------------------------------
// AC-15 — RTL, Unicode, multilingual. Asserted on what the shaper DID, not on
// whether pixels happened to be lit: a left-to-right run of isolated Arabic
// forms also lights pixels, and it is wrong.
// ---------------------------------------------------------------------------

#[test]
fn ac15_latin_shapes_left_to_right_in_source_order() {
    let mut book = FontBook::from_packaged(vec![font_bytes()]);
    let r = shape_report(&mut book, &spec("BREAKING NEWS", true), true).unwrap();
    assert!(!r.any_rtl, "Latin must not resolve right-to-left");
    assert_eq!(r.glyph_count, 13, "one glyph per character for this string");
    let ascending: Vec<usize> = (0..13).collect();
    assert_eq!(
        r.starts, ascending,
        "LTR text lays out in source order; got {:?}",
        r.starts
    );
}

#[test]
fn ac15_arabic_resolves_rtl_and_uses_joined_forms() {
    let mut book = FontBook::from_packaged(vec![font_bytes()]);
    let advanced = shape_report(&mut book, &spec("عاجل", true), true).unwrap();
    let basic = shape_report(&mut book, &spec("عاجل", true), false).unwrap();

    assert!(advanced.any_rtl, "Arabic must resolve right-to-left");
    // The discriminating half. Advanced shaping selects the *joined* form of
    // each letter; basic shaping selects the isolated one. Same string, same
    // font, different glyph ids — and if shaping were off, these would match.
    assert_ne!(
        advanced.glyph_ids, basic.glyph_ids,
        "advanced shaping must select different glyphs from basic; \
         identical ids mean the shaper ran in isolated-form mode"
    );
}

#[test]
fn ac15_a_mixed_paragraph_reorders_the_rtl_run_inside_it() {
    // The strongest evidence available without eyeballing pixels: in "NEWS عاجل"
    // the Latin run lays out in ascending source order and the Arabic run that
    // follows lays out in DESCENDING source order, because bidi reversed it
    // inside an otherwise left-to-right paragraph.
    let mut book = FontBook::from_packaged(vec![font_bytes()]);
    let r = shape_report(&mut book, &spec("NEWS عاجل", true), true).unwrap();

    let latin: Vec<usize> = r.starts.iter().copied().take(5).collect();
    let arabic: Vec<usize> = r.starts.iter().copied().skip(5).collect();

    assert!(
        latin.windows(2).all(|w| w[0] < w[1]),
        "the Latin run must ascend; got {latin:?}"
    );
    assert!(
        arabic.len() >= 2 && arabic.windows(2).all(|w| w[0] > w[1]),
        "the Arabic run must descend — that descent IS the bidi reordering; got {arabic:?}"
    );
}

#[test]
fn ac15_accented_latin_keeps_its_diacritics() {
    let mut book = FontBook::from_packaged(vec![font_bytes()]);
    let plain = TextRaster::rasterize(&mut book, &spec("Eleccion Inigo", true)).unwrap();
    let accented = TextRaster::rasterize(&mut book, &spec("Elección Íñigo", true)).unwrap();
    let ink = |r: &TextRaster| r.rgba.chunks(4).filter(|p| p[3] > 0).count();
    assert!(
        ink(&accented) > ink(&plain),
        "accents are additional ink: accented {} vs plain {}",
        ink(&accented),
        ink(&plain)
    );
}

// ---------------------------------------------------------------------------
// The packaged-font rule (§0.1 assumption 11, portability.md row 7).
// ---------------------------------------------------------------------------

#[test]
fn without_a_packaged_face_nothing_is_drawn_and_no_host_font_is_found() {
    // This machine has hundreds of system fonts installed. A book built from no
    // packaged bytes must still find none of them.
    let mut empty = FontBook::from_packaged(vec![]);
    assert!(empty.is_empty());
    assert!(
        TextRaster::rasterize(&mut empty, &spec("BREAKING", false)).is_none(),
        "an empty book must draw nothing rather than fall back to a host face"
    );
    let mut packaged = FontBook::from_packaged(vec![font_bytes()]);
    assert_eq!(
        packaged.families(),
        &["Amiri".to_string()],
        "the only family available is the one the package declared"
    );
    assert!(TextRaster::rasterize(&mut packaged, &spec("BREAKING", false)).is_some());
}

// ---------------------------------------------------------------------------
// Texture discipline (§6.5: shape once per content change; §7.13: never on the
// frame path). Asserted on layout CALL COUNTS, not on timings.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_second_of_scrolling_triggers_no_relayout_while_a_content_change_triggers_one() {
    let dir = tempfile::tempdir().unwrap();
    write_graphics_package(dir.path());
    let (state, handler, mut render) = render_engine(dir.path()).await;
    show_overlay(&handler, "ol_ticker").await;
    *state.view_item.lock().unwrap() = Some("A1".into());

    // First frame: the content is new, so exactly one rasterization.
    render.render_frame(1, None);
    let after_first = render
        .text_rasterizations
        .load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(after_first, 1, "the first frame shapes the ticker once");

    // A second of scrolling at the house rate. The offset moves every frame and
    // the content does not, so this must add nothing.
    for f in 2..=31 {
        render.render_frame(f, None);
    }
    assert_eq!(
        render
            .text_rasterizations
            .load(std::sync::atomic::Ordering::SeqCst),
        after_first,
        "30 frames of scrolling must not re-shape: scroll is a sampling offset, \
         not a relayout"
    );
}

#[tokio::test]
async fn the_clock_reshapes_a_handful_of_times_a_second_not_once_a_frame() {
    let dir = tempfile::tempdir().unwrap();
    write_graphics_package(dir.path());
    let (state, handler, mut render) = render_engine(dir.path()).await;
    show_overlay(&handler, "ol_clock").await;
    *state.view_item.lock().unwrap() = Some("A1".into());

    // The bound below proves "not once a frame" firmly — 60 frames may produce at
    // most 5 shapes — and "about once a second" only loosely, which is why the
    // name says a handful rather than exactly one. With blinkColon on, the
    // rendered string changes twice a second, so one-per-second was never the
    // right number to claim.
    //
    // A clock's content is a function of the master clock, so it is the hardest
    // case for "no per-frame relayout" — and it still must not shape per frame.
    // Two seconds at 30 fps with blinkColon on changes the string twice a
    // second (the colon), so the bound is one shape per half-second, not 60.
    for f in 0..60 {
        render.render_frame(f, None);
    }
    let n = render
        .text_rasterizations
        .load(std::sync::atomic::Ordering::SeqCst);
    assert!(
        n <= 5,
        "two seconds of clock must shape a handful of times, not once a frame; got {n}"
    );
    assert!(n >= 2, "the clock face must actually change; got {n}");
}

// ---------------------------------------------------------------------------
// The clock reads the MASTER clock, never wall time (§16.13, §11).
// ---------------------------------------------------------------------------

#[test]
fn show_elapsed_is_derived_from_the_master_frame() {
    // Rendered through the same helper the engine uses, so this is the real
    // derivation rather than a restatement of it.
    let at = |frame: u64, blink: bool| {
        nbe_engine::render::clock_face_for_test(
            &ClockSpec {
                show_elapsed: true,
                format: "HH:mm:ss".into(),
                blink_colon: blink,
            },
            frame,
            30,
        )
    };
    assert_eq!(at(0, false), "00:00:00");
    assert_eq!(
        at(30, false),
        "00:00:01",
        "one second is one house-rate of frames"
    );
    assert_eq!(at(30 * 59, false), "00:00:59");
    assert_eq!(at(30 * 60, false), "00:01:00");
    assert_eq!(at(30 * 3600, false), "01:00:00");
    // Frame 29 is still second zero: the clock counts completed seconds, so it
    // never shows a second the show has not finished.
    assert_eq!(at(29, false), "00:00:00");
}

#[test]
fn blink_colon_blinks_on_the_beat() {
    let at = |frame: u64| {
        nbe_engine::render::clock_face_for_test(
            &ClockSpec {
                show_elapsed: true,
                format: "HH:mm:ss".into(),
                blink_colon: true,
            },
            frame,
            30,
        )
    };
    // Lit for the first half of each second, dark for the second half — a
    // function of the frame, so it cannot drift.
    assert!(at(0).contains(':'), "lit at the top of the second");
    assert!(at(14).contains(':'), "still lit just before the half");
    assert!(!at(15).contains(':'), "dark at the half");
    assert!(!at(29).contains(':'), "still dark at the end of the second");
    assert!(at(30).contains(':'), "lit again on the next second");
}

// ---------------------------------------------------------------------------
// AC-24's remaining half: a take must not perturb the ticker's scroll.
// ---------------------------------------------------------------------------

#[test]
fn the_scroll_offset_is_unperturbed_by_a_take() {
    // The offset is a pure function of (masterFrame, speed, period). A take
    // changes the scene under the band and touches none of those, so the only
    // way it could perturb the scroll is if the implementation kept an
    // accumulator — which is exactly what this forbids.
    let period = 900u32;
    let speed = 4.0;
    let before: Vec<f32> = (100..110)
        .map(|f| nbe_engine::text::ticker_offset_px(f, speed, period))
        .collect();
    // "Take" here is anything that is not the master frame: re-evaluating in a
    // different order, after other work, with other elements on air.
    let after: Vec<f32> = (100..110)
        .rev()
        .map(|f| nbe_engine::text::ticker_offset_px(f, speed, period))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    assert_eq!(
        before, after,
        "the offset depends on the frame and nothing else"
    );
    assert_eq!(
        before[0], 400.0,
        "frame 100 x 4 px = 400 px into the period"
    );
}

#[tokio::test]
async fn a_cut_and_a_mix_do_not_reshape_the_ticker() {
    let dir = tempfile::tempdir().unwrap();
    write_graphics_package(dir.path());
    let (state, handler, mut render) = render_engine(dir.path()).await;
    show_overlay(&handler, "ol_ticker").await;
    *state.view_item.lock().unwrap() = Some("A1".into());

    render.render_frame(10, None);
    let shapes_before = render
        .text_rasterizations
        .load(std::sync::atomic::Ordering::SeqCst);

    // A cut, then a mix — both DISPATCHED through the directive handler.
    //
    // This test previously performed the cut by writing `state.view_item` and
    // the mix by writing `state.transition` directly, so a test named for a cut
    // and a mix entered neither `on_take` nor any handler. A two-key pass found
    // it by applying §2a rule 7 — the rule the same PR had just added — and
    // proved it with a positive control: `panic!` on entry to `on_take` left
    // this test green while the repaired overlay guards failed. That is the
    // third instance of the trap, in the third suite.
    take(
        &handler,
        3,
        "A2",
        serde_json::json!({ "transition": "cut" }),
    )
    .await;
    render.render_frame(11, None);

    // The clock is stopped in this harness, so `on_take` arms at frame 0
    // (`master_frame().map(|f| f + 1).unwrap_or(0)`) — the window below covers
    // the whole 15-frame mix the dispatched take arms, which is what the old
    // hand-written `start_frame: 12` was standing in for.
    take(
        &handler,
        4,
        "A1",
        serde_json::json!({ "transition": "mix", "durationFrames": 15 }),
    )
    .await;
    let armed = state
        .transition
        .lock()
        .unwrap()
        .clone()
        .expect("the dispatched take must arm a transition");
    assert_eq!(armed.kind, nbe_engine::scene::TransitionKind::Mix);
    assert_eq!(armed.duration_frames, 15);
    assert_eq!(
        armed.start_frame, 0,
        "clock stopped: the take arms at frame 0"
    );
    for f in 0..=16 {
        render.render_frame(f, None);
    }

    assert_eq!(
        render
            .text_rasterizations
            .load(std::sync::atomic::Ordering::SeqCst),
        shapes_before,
        "neither a cut nor a mix may re-shape the ticker — its content did not change"
    );
}

// ---------------------------------------------------------------------------
// The composition seam: text resolves through the same walk as everything else.
// ---------------------------------------------------------------------------

#[test]
fn a_ticker_element_resolves_to_a_text_layer_through_the_scene_walk() {
    let dir = tempfile::tempdir().unwrap();
    write_graphics_package(dir.path());
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("manifest.json")).unwrap())
            .unwrap();
    let idx = PackageIndex::build(&manifest, dir.path());

    let layers = idx.resolve_overlay("ol_ticker").layers;
    assert_eq!(layers.len(), 1);
    match &layers[0].source {
        LayerSource::Text(t) => {
            assert!(t.scroll, "a ticker scrolls");
            assert_eq!(
                t.font_asset_ids,
                vec!["amiri".to_string()],
                "the font comes from the element's template, not from a default"
            );
            match &t.content {
                TextContent::Static(s) => assert!(s.contains("BREAKING")),
                other => panic!("a ticker carries static text, got {other:?}"),
            }
        }
        other => panic!("a ticker must resolve to a text layer, got {other:?}"),
    }

    // And a clock resolves to clock content, not to a string frozen at index
    // time — the string is the render loop's to derive per frame.
    match &idx.resolve_overlay("ol_clock").layers[0].source {
        LayerSource::Text(t) => match &t.content {
            TextContent::Clock(c) => {
                assert!(c.show_elapsed, "the fixture asks for showElapsed");
                assert!(c.blink_colon);
            }
            other => panic!("a clock carries clock content, got {other:?}"),
        },
        other => panic!("a clock must resolve to a text layer, got {other:?}"),
    }
}

#[test]
fn a_template_naming_no_font_resolves_an_empty_font_list() {
    // What this proves is exactly its name: the RESOLVED list is empty.
    //
    // It is deliberately not named for what the element then draws, because the
    // element draws anyway — `text_texture` rasterizes against the whole
    // `FontBook` and `rasterize` takes `families.first()`, so a font-less
    // template gets the package's first declared face. That fallback is
    // package-internal and assumption 11 forbids only HOST fonts, so the
    // behaviour is defensible; the earlier name for this test
    // (`..._draws_no_text`) claimed a behaviour the code does not have, which
    // was not. Per-template font selection does not exist — see the 07b records
    // and the v0.5 agenda.
    let dir = tempfile::tempdir().unwrap();
    write_graphics_package(dir.path());
    let raw = std::fs::read_to_string(dir.path().join("manifest.json")).unwrap();
    let mut manifest: serde_json::Value = serde_json::from_str(&raw).unwrap();
    manifest["templates"][0]
        .as_object_mut()
        .unwrap()
        .remove("fontAssetIds");
    let idx = PackageIndex::build(&manifest, dir.path());
    match &idx.resolve_overlay("ol_ticker").layers[0].source {
        LayerSource::Text(t) => assert!(
            t.font_asset_ids.is_empty(),
            "a template naming no face must offer none"
        ),
        other => panic!("expected text, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// The doubled raster — the invariant that makes the wrap seamless.
// ---------------------------------------------------------------------------

/// Ink per column: how much the glyphs cover, as a profile across the raster.
fn ink_profile(r: &TextRaster) -> Vec<u32> {
    let (w, h) = (r.width as usize, r.height as usize);
    (0..w)
        .map(|x| (0..h).map(|y| u32::from(r.rgba[(y * w + x) * 4 + 3])).sum())
        .collect()
}

/// Pearson correlation of two ink profiles.
fn profile_correlation(a: &[u32], b: &[u32]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let (a, b) = (&a[..n], &b[..n]);
    let ma = a.iter().sum::<u32>() as f64 / n as f64;
    let mb = b.iter().sum::<u32>() as f64 / n as f64;
    let mut num = 0.0;
    let mut da = 0.0;
    let mut db = 0.0;
    for i in 0..n {
        let (x, y) = (a[i] as f64 - ma, b[i] as f64 - mb);
        num += x * y;
        da += x * x;
        db += y * y;
    }
    if da <= 0.0 || db <= 0.0 {
        return 0.0;
    }
    num / (da.sqrt() * db.sqrt())
}

#[test]
fn the_ticker_raster_carries_the_item_twice_so_the_wrap_shows_no_jump() {
    // The design claim: the raster holds the item twice, so a window of at most
    // one period lies wholly inside the texture and the wrap needs no repeating
    // sampler.
    //
    // **What is NOT the guarantee, measured rather than assumed:** the raster is
    // not pixel-identical across the period. Glyphs land at sub-pixel offsets,
    // so the second copy is phase-shifted a fraction of a pixel from the first —
    // for "BREAKING NEWS" only 147 of 485 columns match exactly. A test
    // asserting column equality fails on correct output, which is how this test
    // found out.
    //
    // What IS the guarantee is that the two halves carry the same *content*, and
    // column-ink correlation measures exactly that. Measured separation, three
    // strings, this face: doubled 0.9538-0.9844, single copy -0.1254-0.2708.
    // The 0.85 threshold sits in a gap wider than either cluster.
    let mut book = FontBook::from_packaged(vec![font_bytes()]);

    for content in ["BREAKING NEWS", "BREAKING NEWS — عاجل", "SHORT"] {
        let laid_out = nbe_engine::text::ticker_layout(content);
        let raster = TextRaster::rasterize(&mut book, &spec(&laid_out, true)).unwrap();
        let period = nbe_engine::text::ticker_period_px(raster.text_width) as usize;
        let w = raster.width as usize;

        assert!(
            period > 0 && 2 * period <= w + 1,
            "period {period} must be half of width {w}"
        );

        let prof = ink_profile(&raster);
        let first = &prof[..period.min(w)];
        let second = &prof[period..(2 * period).min(w)];
        let c = profile_correlation(first, second);
        assert!(
            c >= 0.85,
            "the two halves must carry the same item ({content:?}): correlation {c:.4} < 0.85. \
             A single copy scores near zero — that is the failure this catches."
        );

        // The seam, stated as what a sliding window actually reads. A window
        // crossing the boundary sees the first copy's trailing gap and then the
        // second copy's opening glyphs — and those opening glyphs must be the
        // same content as the first copy's opening glyphs, or the wrap jumps.
        //
        // Deliberately NOT compared on the gap itself: the gap is eight spaces,
        // so two windows inside it are both blank, have zero variance, and
        // correlate to exactly 0.0 — a number that says nothing about the seam.
        // The heads carry ink, so they can actually disagree.
        let probe = period.min(96);
        let head_of_first = &prof[..probe];
        let head_of_second = &prof[period..period + probe];
        let seam = profile_correlation(head_of_first, head_of_second);
        assert!(
            seam >= 0.85,
            "the copy after the boundary must open with the same glyphs as the copy \
             before it ({content:?}): seam correlation {seam:.4} < 0.85"
        );
    }
}

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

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

/// Dispatch a REAL `view.take` through the directive handler — the path.
async fn take(handler: &DirectiveHandler, sv: u64, item: &str, payload: serde_json::Value) {
    handler
        .apply(&directive(
            "view.take",
            sv,
            serde_json::json!({ "itemRef": item }),
            payload,
        ))
        .await
        .unwrap();
}

async fn show_overlay(handler: &DirectiveHandler, id: &str) {
    handler
        .apply(&directive(
            "overlay.show",
            2,
            serde_json::json!({ "overlayId": id }),
            serde_json::json!({}),
        ))
        .await
        .unwrap();
}

async fn render_engine(
    dir: &Path,
) -> (
    Arc<EngineState>,
    DirectiveHandler,
    nbe_engine::render::RenderLoop,
) {
    let state = Arc::new(EngineState::new(30));
    let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
    handler
        .apply(&directive(
            "show.load",
            1,
            serde_json::json!({}),
            serde_json::json!({ "packagePath": dir.to_string_lossy() }),
        ))
        .await
        .unwrap();
    let render = nbe_engine::render::RenderLoop::new(state.clone())
        .await
        .unwrap();
    (state, handler, render)
}

/// A package with a real packaged font, a ticker, a banner and a clock.
fn write_graphics_package(dir: &Path) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    std::fs::write(dir.join("media/Amiri-Regular.ttf"), font_bytes()).unwrap();
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 10, 10, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    std::fs::write(dir.join("media/slate.png"), &png).unwrap();

    let manifest = serde_json::json!({
        "manifestVersion": "0.4",
        "network": { "id": "nbe", "name": "T" },
        "show": { "id": "s", "title": "graphics", "fallbackAssetId": "slate",
                  "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16, "truePeakDbtp": -1.5 }, "video": { "width": 1920, "height": 1080, "frameRate": 30, "colorSpace": "rec709" } },
        "assets": [
            { "id": "amiri", "kind": "font", "source": "media/Amiri-Regular.ttf" },
            { "id": "slate", "kind": "image", "source": "media/slate.png", "format": "png" }
        ],
        "templates": [
            { "id": "tpl_ticker", "kind": "ticker", "fontAssetIds": ["amiri"],
              "fields": [{ "name": "text" }] },
            { "id": "tpl_banner", "kind": "breakingBanner", "fontAssetIds": ["amiri"],
              "fields": [{ "name": "headline" }] }
        ],
        "scenes": [
            { "id": "SCN_A", "elements": [{ "id": "bg_a", "kind": "graphic", "z": 0, "templateId": "t",
                "fields": { "color": "#ff0000" }, "transform": { "x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0 } }] },
            { "id": "SCN_B", "elements": [{ "id": "bg_b", "kind": "graphic", "z": 0, "templateId": "t",
                "fields": { "color": "#0000ff" }, "transform": { "x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0 } }] }
        ],
        "overlays": [
            { "id": "ol_ticker", "elements": [{ "id": "tick", "kind": "ticker", "z": 1,
                "templateId": "tpl_ticker",
                "fields": { "text": "BREAKING — Elección Íñigo — عاجل", "speedPxPerFrame": 4 },
                "transform": { "x": 0.0, "y": 0.9, "w": 1.0, "h": 0.1 } }] },
            { "id": "ol_banner", "elements": [{ "id": "band", "kind": "graphic", "z": 1,
                "templateId": "tpl_banner", "fields": { "headline": "BREAKING NEWS" },
                "transform": { "x": 0.0, "y": 0.0, "w": 1.0, "h": 0.08 } }] },
            { "id": "ol_clock", "elements": [{ "id": "clk", "kind": "clock", "z": 1,
                "templateId": "tpl_banner",
                "clock": { "mode": "showElapsed", "format": "HH:mm:ss", "blinkColon": true },
                "transform": { "x": 0.0, "y": 0.0, "w": 0.2, "h": 0.08 } }] }
        ],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [
            { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN_A" },
            { "id": "A2", "kind": "sceneRef", "sceneRef": "SCN_B" }
        ] }
    });
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
}
