//! SPEC v0.4.46 row 28 — a web page on the View, in pixels.
//!
//! The helper's pictures are surfaces shared between two processes, read by
//! the upload thread where they lie. This draws them through the real render
//! loop: the page airs where its element puts it, a new picture replaces the
//! last, and a page whose helper is gone stands still, with no slate. The
//! helper is a stand-in (`common/page_helper.rs`). GPU required; no adapter
//! fails loudly.

#[path = "common/page_helper.rs"]
mod page_helper;

use nbe_engine::directive::DirectiveHandler;
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use page_helper::{Helper, PATIENCE};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RED: [u8; 4] = [255, 0, 0, 255];

/// Item A: a red fill, and the web page WEB over its right half.
fn write_package(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    image::RgbaImage::from_pixel(64, 32, image::Rgba([12, 200, 90, 255]))
        .save(dir.join("media/slate.png"))
        .unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::json!({
            "manifestVersion": "0.4",
            "network": { "id": "nbe", "name": "T" },
            "show": {
                "id": "s", "title": "T",
                "video": {"width":1920,"height":1080,"frameRate":30,"colorSpace":"rec709"},
                "audio": {"sampleRate":48000,"loudnessTargetLufs":-16,"truePeakDbtp":-1.5},
                "fallbackAssetId": "slate"
            },
            "qualityProfile": "potato",
            "assets": [ { "id": "slate", "kind": "image", "source": "media/slate.png" } ],
            "scenes": [ { "id": "S", "elements": [
                { "id": "base", "kind": "graphic", "z": 1, "templateId": "t",
                  "fields": { "color": "#ff0000" } },
                { "id": "page", "kind": "browser", "z": 2, "browserId": "WEB",
                  "transform": { "x": 0.5, "y": 0.0, "w": 0.5, "h": 1.0 } } ] } ],
            "rundown": { "id": "R", "items": [
                { "id": "A", "kind": "sceneRef", "sceneRef": "S" } ] },
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
}

fn directive(command: &str, sv: u64, payload: serde_json::Value) -> DirectiveFrame {
    DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: sv,
        state_version: sv,
        command: command.into(),
        target: if command == "view.take" {
            serde_json::json!({ "itemRef": "A" })
        } else {
            serde_json::json!({})
        },
        payload,
    }
}

struct Air {
    state: Arc<EngineState>,
    render: RenderLoop,
    frame: u64,
}

impl Air {
    /// The View's pixels at the middle of its left and of its right half.
    async fn halves(&mut self) -> ([u8; 4], [u8; 4]) {
        self.render.render_frame(self.frame, None);
        self.frame += 1;
        let bytes = self.render.readback_view().await;
        let px = |x: u32| {
            let i = ((VIEW_H / 2 * VIEW_W + x) * 4) as usize;
            [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
        };
        (px(VIEW_W / 4), px(VIEW_W * 3 / 4))
    }

    async fn right_half_reads(&mut self, want: [u8; 4], what: &str) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let (left, right) = self.halves().await;
            assert_eq!(left, RED, "the rest of the scene airs beside the page");
            if right == want {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: the page reads {right:?}, not {want:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_page_airs_where_its_element_is_and_stands_still_when_its_helper_is_gone() {
    // Two pictures, the second when it is told to go back; then it ends, and
    // the helper that takes its place never draws one.
    let helper = Helper::new(
        r#"if [ "$(grep -c start "$LOG")" -gt 1 ]; then while :; do say '{"on":"alive"}'; sleep 0.2; done; fi
ready
say '{"on":"frame","slot":0,"seq":1}'
while read -r line; do
  echo "$line" >> "$LOG"
  case "$line" in
    *back*) say '{"on":"frame","slot":1,"seq":2}' ;;
    *seeThrough*) say '{"on":"frame","slot":0,"seq":3}' ;;
    *reload*) say '{"on":"frame","slot":1,"seq":4}' ;;
    *forward*) exit 1 ;;
  esac
done"#,
    );
    // Not one colour: blue, green, red, so a swapped channel shows.
    let paint = |slot: usize, bgra: [u8; 4]| {
        assert!(helper.pictures[slot].write(|bytes, _| {
            for p in bytes.as_chunks_mut::<4>().0 {
                *p = bgra;
            }
        }));
    };
    paint(0, [200, 100, 50, 255]);
    paint(1, [30, 60, 90, 255]);
    std::env::set_var("NBE_PAGE_BIN", helper.program());

    let dir = tempfile::tempdir().unwrap();
    write_package(dir.path());
    let state = Arc::new(EngineState::new(30));
    let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
    let render = match RenderLoop::new(state.clone()).await {
        Ok(r) => r,
        Err(e) => panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}"),
    };
    let mut air = Air {
        state: state.clone(),
        render,
        frame: 100,
    };
    let path = dir.path().to_string_lossy().to_string();
    for (command, sv, payload) in [
        ("show.load", 1, serde_json::json!({ "packagePath": path })),
        ("view.take", 2, serde_json::json!({ "transition": "cut" })),
    ] {
        handler
            .apply(&directive(command, sv, payload))
            .await
            .unwrap();
        state.clock.lock().unwrap().start();
    }

    air.right_half_reads(RED, "no page is open: the element draws nothing")
        .await;
    assert!(!air.state.fallback_active(), "and that is not a loss");

    handler
        .apply(&directive(
            "browser.open",
            3,
            serde_json::json!({ "browserId": "WEB", "url": "https://news.example/" }),
        ))
        .await
        .unwrap();
    air.right_half_reads([50, 100, 200, 255], "the first picture")
        .await;
    helper.wait_for(r#"{"do":"watched","on":true}"#);

    let act = |sv: u64, action: &str| {
        directive(
            "browser.control",
            sv,
            serde_json::json!({ "browserId": "WEB", "action": action }),
        )
    };
    handler.apply(&act(4, "back")).await.unwrap();
    air.right_half_reads([90, 60, 30, 255], "the second picture")
        .await;

    // Row 88: a page without its background, half see-through here. macOS
    // draws such a picture with its transparency in its colours.
    paint(0, [100, 50, 25, 128]);
    handler.apply(&act(5, "seeThrough")).await.unwrap();
    air.right_half_reads([25 + 127, 50, 100, 255], "over what is behind it")
        .await;
    handler.apply(&act(6, "reload")).await.unwrap();
    air.right_half_reads([90, 60, 30, 255], "the second picture again")
        .await;

    // The helper ends. Well past a camera's deadline the page still shows
    // its last picture, and nothing else on the View has moved.
    handler.apply(&act(7, "forward")).await.unwrap();
    let gone = Instant::now();
    while gone.elapsed() < Duration::from_millis(nbe_engine::live::LIVE_LOSS_MS + 500) {
        let (left, right) = air.halves().await;
        assert_eq!((left, right), (RED, [90, 60, 30, 255]));
        assert!(!air.state.fallback_active(), "no slate for a page");
    }
    assert!(
        state.live.page("WEB").expect("the page").line().restarts >= 1,
        "precondition: its helper did end"
    );

    handler
        .apply(&directive(
            "browser.close",
            8,
            serde_json::json!({ "browserId": "WEB" }),
        ))
        .await
        .unwrap();
    air.right_half_reads(RED, "closed: the element draws nothing")
        .await;
}
