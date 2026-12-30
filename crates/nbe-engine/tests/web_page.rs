//! SPEC v0.4.46 row 28 — a web page in the show, the engine's half.
//!
//! The page runs in a helper process (`nbe-page`, the operator shell's
//! package, which has its own tests). Here a stand-in takes its place: a
//! shell script that speaks the helper's lines and names pictures this test
//! made, so what is checked is the engine's side of the wire: what it asks,
//! what it takes in, and what it does when a helper ends or goes silent.
//!
//! No GPU: the pictures are read from the mailbox. That a page airs as it was
//! drawn is `web_page_air.rs`'s.

#[path = "common/page_helper.rs"]
mod page_helper;

use nbe_engine::audio_control::AudioCommand;
use nbe_engine::directive::DirectiveHandler;
use nbe_engine::live::{browser_source_id, live_audio, loss_takes_the_slate, page_audio_id};
use nbe_engine::page::{PageAct, PageLevel};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{command::RESYNC, BrowserLine, DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
use page_helper::{until, Helper};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const NEWS: &str = "https://news.example/story?id=4";

fn open(state: &EngineState, helper: &Helper, id: &str, url: &str) {
    open_as(state, helper, id, url, false);
}

fn open_as(state: &EngineState, helper: &Helper, id: &str, url: &str, see_through: bool) {
    let (program, level) = (helper.program(), PageLevel::default());
    state
        .live
        .open_page(id, url, program, 30, level, see_through);
}

fn line(state: &EngineState, id: &str) -> Option<BrowserLine> {
    state
        .live
        .page_lines()
        .into_iter()
        .find(|l| l.browser_id == id)
}

/// The newest picture the engine has of the page: its number and first byte.
fn picture(state: &EngineState, id: &str) -> Option<(u64, u8)> {
    let mailbox = state.live.mailbox(&browser_source_id(id))?;
    let f = mailbox.take(Duration::from_millis(1))?;
    let byte = f.pixels.read(f.width, f.height, |b, _| b[0])?;
    Some((f.seq, byte))
}

#[test]
fn a_page_opens_shows_its_pictures_and_does_as_it_is_told() {
    let helper = Helper::new(
        r#"ready
page https://news.example/story
say 'a library printed this'
say '{"on":"frame","slot":0,"seq":7}'
say '{"on":"frame","slot":9,"seq":8}'
while read -r line; do echo "$line" >> "$LOG"; say '{"on":"alive"}'; done
echo end >> "$LOG""#,
    );
    let state = EngineState::new(30);
    assert!(!nbe_engine::awake::needed(&state));
    open(&state, &helper, "WEB", NEWS);
    assert_eq!(line(&state, "WEB").unwrap().state, "opening");
    assert!(
        nbe_engine::awake::needed(&state),
        "macOS draws no page while its display is off"
    );

    let (seq, byte) = until("a picture", || picture(&state, "WEB"));
    assert_eq!((seq, byte), (1, 10), "slot 0's picture, the first taken in");
    let l = until("news of the page", || {
        line(&state, "WEB").filter(|l| l.state == "open")
    });
    assert_eq!(
        (l.url.as_str(), l.title.as_str(), l.can_go_back, l.restarts),
        ("https://news.example/story", "T", true, 0)
    );

    let page = state.live.page("WEB").expect("the page");
    page.act(PageAct::Fill(true));
    page.open("https://example.com/next", false);
    helper.wait_for(r#"{"do":"open","url":"https://example.com/next"}"#);
    assert_eq!(
        helper.log(),
        [
            "start 30",
            r#"{"do":"open","url":"https://news.example/story?id=4"}"#,
            r#"{"do":"watched","on":false}"#,
            r#"{"do":"air","on":false}"#,
            r#"{"do":"fill","on":true}"#,
            r#"{"do":"open","url":"https://example.com/next"}"#,
        ],
        "one helper, told each thing once and in order"
    );

    // Closed, its helper ends by itself and nothing of the page is left.
    state.live.close_pages(|_| false);
    helper.wait_for("end");
    assert!(state.live.page_lines().is_empty());
    assert!(state.live.mailbox(&browser_source_id("WEB")).is_none());
}

/// SPEC v0.4.46 row 88: a page without its background is so from its first
/// picture, and with every helper it has after that: one that is started again
/// must not put a white sheet over the scene.
#[test]
fn a_page_without_its_background_stays_so_when_its_helper_ends() {
    let helper = Helper::new(
        r#"ready
n=$(grep -c '^start' "$LOG")
say '{"on":"page","page":{"url":"https://alerts.example/","seeThrough":true}}'
while read -r line; do
  echo "$line" >> "$LOG"
  case "$line$n" in *'"air"'*1) exit 0 ;; esac
  say '{"on":"alive"}'
done"#,
    );
    let state = EngineState::new(30);
    open_as(&state, &helper, "WEB", "https://alerts.example/", true);
    let opened = r#"{"do":"open","seeThrough":true,"url":"https://alerts.example/"}"#;
    until("the second helper", || {
        let opens = helper.log().iter().filter(|l| *l == opened).count();
        (opens == 2).then_some(())
    });
    until("its word on it", || {
        line(&state, "WEB").filter(|l| l.state == "open" && l.see_through)
    });

    // Put back by hand, and the next address with its own.
    let page = state.live.page("WEB").expect("the page");
    page.act(PageAct::SeeThrough(false));
    helper.wait_for(r#"{"do":"seeThrough","on":false}"#);
    assert!(!page.is_seen_through());
    page.open(NEWS, false);
    helper.wait_for(&format!(r#"{{"do":"open","url":"{NEWS}"}}"#));
}

/// SPEC v0.4.46 row 50: a window or a screen of this Mac. macOS's list of them
/// is asked for in the same breath as the page is opened, while its helper is
/// still starting, and comes up once: a helper that is started again shows
/// nothing until the operator asks, and does not put a list on their screen.
#[test]
fn what_to_show_of_this_mac_is_asked_once_and_after_the_address() {
    let helper = Helper::new(
        r#"ready
n=$(grep -c '^start' "$LOG")
while read -r line; do
  echo "$line" >> "$LOG"
  case "$line$n" in *'"air"'*1) exit 0 ;; esac
  say '{"on":"alive"}'
done"#,
    );
    let state = EngineState::new(30);
    open(&state, &helper, "SCREEN", nbe_engine::page::SCREEN);
    let page = state.live.page("SCREEN").expect("the page");
    page.act(PageAct::Choose);
    until("the second helper", || {
        let airs = helper.log().iter().filter(|l| l.contains("air")).count();
        (airs == 2).then_some(())
    });
    let (open, choose) = (r#"{"do":"open","url":"screen:"}"#, r#"{"do":"choose"}"#);
    let rest = [
        r#"{"do":"watched","on":false}"#,
        r#"{"do":"air","on":false}"#,
    ];
    let said = [
        &["start 30", open, choose][..],
        &rest,
        &["start 30", open],
        &rest,
    ]
    .concat();
    assert_eq!(helper.log(), said);
    page.act(PageAct::Choose);
    helper.wait_for(choose);
    until("the list, asked for again", || {
        let asked = helper.log().iter().filter(|l| *l == choose).count();
        (asked == 2).then_some(())
    });
}

/// SPEC v0.4.46 row 50: an app goes on playing on this Mac while the show has
/// its window, so this Mac does not play the show's copy; a page is silenced
/// here by its helper, and is played.
#[test]
fn an_app_of_this_mac_is_not_played_here_twice() {
    for (id, url, here) in [
        ("APP", nbe_engine::page::SCREEN, true),
        ("SITE", NEWS, false),
    ] {
        let helper = Helper::new(&format!(
            "ready\npage {url}\nwhile read -r line; do say '{{\"on\":\"alive\"}}'; done"
        ));
        let state = EngineState::new(30);
        open(&state, &helper, id, url);
        until("news of it", || {
            line(&state, id).filter(|l| l.state == "open")
        });
        let sound = live_audio(&page_audio_id(id)).expect("its sound");
        assert_eq!(sound.is_heard_here(), here, "{url}");
    }
}

/// A line of what a page plays: `frames` of the same left and right.
fn sound_line(frame: [f32; 2], frames: usize) -> String {
    use base64::prelude::{Engine, BASE64_STANDARD};
    let bytes: Vec<u8> = std::iter::repeat_n(frame, frames)
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect();
    let pcm = BASE64_STANDARD.encode(bytes);
    format!(r#"{{"on":"sound","rate":48000,"pcm":"{pcm}"}}"#)
}

/// SPEC v0.4.46 row 45: what the page plays is in the show, no louder than a
/// loudspeaker plays anything, and its helper is told when it is.
#[test]
fn what_a_page_plays_is_heard_and_its_helper_is_told_when() {
    let helper = Helper::new(&format!(
        r#"ready
say '{{"on":"sound","rate":0,"pcm":"AAAAAAAAAAA="}}'
say '{{"on":"sound","rate":48000,"pcm":"AAAAAA=="}}'
say '{{"on":"sound","rate":48000,"pcm":"not sound"}}'
say '{loud}'
say '{none}'
while read -r line; do echo "$line" >> "$LOG"; say '{{"on":"alive"}}'; done"#,
        loud = sound_line([7.0, -0.25], 9_600),
        none = sound_line([f32::NAN, f32::INFINITY], 8),
    ));
    let state = EngineState::new(30);
    open(&state, &helper, "PLAYS", NEWS);
    let id = page_audio_id("PLAYS");
    let sound = live_audio(&id).expect("there from the moment the page is");
    until("the sound", || {
        (sound.frames_in.load(Ordering::Relaxed) >= 9_608).then_some(())
    });
    assert_eq!(sound.frames_in.load(Ordering::Relaxed), 9_608);
    let off = r#"{"do":"air","on":false}"#;
    let told = |line: &str| helper.log().iter().filter(|l| *l == line).count();
    helper.wait_for(off);
    assert_eq!(told(r#"{"do":"air","on":true}"#), 0, "nobody hears it yet");

    let mut heard = vec![0.0f32; 2 * 3_200];
    let (first, second) = heard.split_at_mut(3_200);
    sound.mix_into(first, 0.5, 0);
    sound.mix_into(second, 0.5, 1);
    assert!(heard.iter().all(|v| v.is_finite()), "never not a number");
    let frame = [heard[3_198], heard[3_199]];
    let near = |a: f32, b: f32| (a - b).abs() < 0.001;
    assert!(near(frame[0], 0.5) && near(frame[1], -0.125), "{frame:?}");
    // The meter has the page as it is, before the clips' own fader.
    let peaks = state.live.page_peaks();
    assert_eq!(peaks.len(), 1);
    assert!(peaks[0].0 == "PLAYS" && near(peaks[0].1, 1.0), "{peaks:?}");
    assert!(state.live.page_peaks().is_empty(), "not read since");

    helper.wait_for(r#"{"do":"air","on":true}"#);
    until("told it is off the air", || (told(off) == 2).then_some(()));
    state.live.close_pages(|_| false);
    assert!(live_audio(&id).is_none(), "closed, it is not looked for");
}

#[test]
fn a_helper_that_ends_is_started_again_where_the_page_was() {
    // The first helper shows a picture, follows a link and ends; the next
    // one stays.
    let helper = Helper::new(
        r#"ready
if [ "$(grep -c start "$LOG")" = 1 ]; then
  say '{"on":"frame","slot":0,"seq":1}'
  page https://news.example/next
  exit 1
fi
say '{"on":"frame","slot":1,"seq":1}'
while read -r line; do echo "$line" >> "$LOG"; say '{"on":"alive"}'; done"#,
    );
    let state = EngineState::new(30);
    open(&state, &helper, "WEB", NEWS);
    helper.wait_for(r#"{"do":"open","url":"https://news.example/next"}"#);
    // Its pictures follow on: the layer never sees a number twice.
    until("the new helper's picture", || {
        picture(&state, "WEB").filter(|p| *p == (2, 20))
    });
    assert_eq!(line(&state, "WEB").unwrap().restarts, 1);
}

#[test]
fn a_helper_that_goes_silent_is_replaced() {
    replaced_when_stuck("exec sleep 600");
}

/// A busy Mac takes its time to start a program (2026-12-22: over 5 s, and
/// the helper was replaced for it, by one as slow).
#[test]
fn a_helper_that_is_slow_to_start_is_given_time() {
    let helper = Helper::new(
        r#"sleep 7
ready
say '{"on":"frame","slot":0,"seq":1}'
while :; do say '{"on":"alive"}'; sleep 0.2; done"#,
    );
    let state = EngineState::new(30);
    open(&state, &helper, "WEB", NEWS);
    assert_eq!(until("a picture", || picture(&state, "WEB")), (1, 10));
    assert_eq!(line(&state, "WEB").unwrap().restarts, 0);
}

/// The page still moves and plays, and its pictures and its sound still come,
/// while the helper takes no orders (2026-12-22: stuck behind a question
/// nobody could see).
#[test]
fn a_helper_that_sends_only_pictures_and_sound_is_replaced() {
    let sound = sound_line([0.1, 0.1], 48);
    replaced_when_stuck(&format!(
        r#"while :; do say '{{"on":"frame","slot":0,"seq":1}}'; say '{sound}'; sleep 0.2; done"#
    ));
}

/// The first helper gets stuck, `stuck`; the next one answers.
fn replaced_when_stuck(stuck: &str) {
    let helper = Helper::new(&format!(
        r#"ready
if [ "$(grep -c start "$LOG")" = 1 ]; then {stuck}; fi
while :; do say '{{"on":"alive"}}'; sleep 0.2; done"#
    ));
    let state = EngineState::new(30);
    let began = Instant::now();
    open(&state, &helper, "WEB", NEWS);
    until("a second start", || {
        (helper.log().iter().filter(|l| *l == "start 30").count() == 2).then_some(())
    });
    assert!(
        began.elapsed() >= Duration::from_secs(4),
        "a page that is only slow is given time: {:?}",
        began.elapsed()
    );
}

#[test]
fn a_page_nobody_draws_is_told_so() {
    let helper = Helper::plain();
    let state = EngineState::new(30);
    open(&state, &helper, "WEB", NEWS);
    helper.wait_for(r#"{"do":"watched","on":false}"#);
    let source = browser_source_id("WEB");
    until("the helper told it is watched", || {
        state.live.note_drawn(&source);
        state.live.note_drawn("camera:WEB");
        helper
            .log()
            .contains(&r#"{"do":"watched","on":true}"#.to_string())
            .then_some(())
    });
    until("the helper told it is not", || {
        (helper.log().last().unwrap() == r#"{"do":"watched","on":false}"#).then_some(())
    });
    assert_eq!(
        line(&state, "WEB").unwrap().restarts,
        0,
        "told as it ran: a new helper is told too"
    );
}

#[test]
fn a_page_with_no_new_picture_never_takes_the_slate() {
    assert!(!loss_takes_the_slate(
        &browser_source_id("WEB"),
        &[[0.0, 0.0, 1.0, 1.0]]
    ));
}

// -- the commands --------------------------------------------------------------

/// A show with the web page WEB in a scene and CHAT in an overlay, or, `other`,
/// with CHAT alone.
fn package(dir: &Path, other: bool) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    image::RgbaImage::from_pixel(64, 32, image::Rgba([1, 2, 3, 255]))
        .save(dir.join("media/slate.png"))
        .unwrap();
    let browser = if other { "CHAT" } else { "WEB" };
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
                { "id": "page", "kind": "browser", "z": 1, "browserId": browser,
                  "url": "https://start.example/" } ] } ],
            "overlays": [ { "id": "o", "elements": [
                { "id": "chat", "kind": "browser", "z": 9, "browserId": "CHAT" } ] } ],
            "rundown": { "id": "R", "items": [
                { "id": "A", "kind": "sceneRef", "sceneRef": "S" } ] },
            "control": { "bindings": [] }
        })
        .to_string(),
    )
    .unwrap();
}

struct Show {
    state: Arc<EngineState>,
    handler: DirectiveHandler,
    dir: tempfile::TempDir,
    sv: u64,
}

impl Show {
    async fn loaded() -> Self {
        let state = Arc::new(EngineState::new(30));
        let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
        let dir = tempfile::tempdir().unwrap();
        package(dir.path(), false);
        let mut show = Self {
            state,
            handler,
            dir,
            sv: 0,
        };
        show.load().await;
        show
    }

    async fn load(&mut self) {
        let path = self.dir.path().to_string_lossy().to_string();
        self.send("show.load", serde_json::json!({ "packagePath": path }))
            .await
            .expect("the show loads");
    }

    async fn send(&mut self, command: &str, payload: serde_json::Value) -> Result<(), String> {
        self.sv += 1;
        self.handler
            .apply(&DirectiveFrame {
                v: PROTOCOL_VERSION.into(),
                kind: DirectiveKind::Directive,
                seq: self.sv,
                state_version: self.sv,
                command: command.into(),
                target: serde_json::json!({}),
                payload,
            })
            .await
            .map_err(|e| e.to_string())
    }

    fn open_pages(&self) -> Vec<String> {
        self.state
            .live
            .page_lines()
            .into_iter()
            .map(|l| l.browser_id)
            .collect()
    }
}

/// `NBE_PAGE_BIN` belongs to the process, so what reads it is one test.
#[tokio::test(flavor = "multi_thread")]
async fn the_commands_open_steer_and_close_the_shows_pages() {
    let mut show = Show::loaded().await;
    let open = |id: &str, url: &str| serde_json::json!({ "browserId": id, "url": url });

    // No helper on this Mac: refused, in words that say what to do.
    std::env::remove_var("NBE_PAGE_BIN");
    let e = show.send("browser.open", open("WEB", NEWS)).await;
    let e = e.expect_err("no helper");
    assert!(
        e.starts_with("E_UNSUPPORTED") && e.contains("nbe up"),
        "{e}"
    );

    let helper = Helper::plain();
    std::env::set_var("NBE_PAGE_BIN", helper.program());
    for (command, payload, code) in [
        ("browser.open", open("OTHER", NEWS), "E_NOT_FOUND"),
        (
            "browser.open",
            open("WEB", "file:///etc/passwd"),
            "E_BAD_PAYLOAD",
        ),
        (
            "browser.control",
            serde_json::json!({ "browserId": "WEB", "action": "print" }),
            "E_BAD_PAYLOAD",
        ),
        (
            "browser.control",
            serde_json::json!({ "browserId": "WEB", "action": "back" }),
            "E_FORBIDDEN_STATE",
        ),
    ] {
        let e = show.send(command, payload).await.expect_err(command);
        assert!(e.contains(code), "{command}: {e}");
        assert!(!e.contains("passwd"), "an address is not repeated: {e}");
    }
    assert!(show.open_pages().is_empty(), "nothing opened");

    // Opened on the air (row 45), it is heard: the View took its item before
    // there was a page to hear. Off the air nothing is touched, and neither is
    // an item that is stopped.
    let played = |show: &Show| -> Vec<Vec<String>> {
        let sent = std::mem::take(&mut *show.state.audio_commands.lock().unwrap());
        sent.into_iter()
            .filter_map(|c| match c {
                AudioCommand::TakeItem { sources, .. } => {
                    Some(sources.into_iter().map(|e| e.asset_id).collect())
                }
                _ => None,
            })
            .collect()
    };
    let close = serde_json::json!({ "browserId": "WEB" });
    let starts = |h: &Helper| h.log().iter().filter(|l| *l == "start 30").count();
    // One closed before it began has nothing to say in the log.
    let begun = |n: usize| until("a helper's start", || (starts(&helper) == n).then_some(()));
    played(&show);
    show.send("browser.open", open("WEB", NEWS)).await.unwrap();
    assert!(played(&show).is_empty(), "nothing is on the View");
    begun(1);
    show.send("browser.close", close.clone()).await.unwrap();
    show.state.set_view_item(Some("A".into()));
    show.send("browser.open", open("WEB", NEWS)).await.unwrap();
    assert_eq!(played(&show), [["live:browser:WEB"]]);
    show.send("browser.open", open("WEB", NEWS)).await.unwrap();
    assert!(played(&show).is_empty(), "the page that is there goes on");
    begun(2);
    show.send("browser.close", close).await.unwrap();
    show.state.failed_items.lock().unwrap().insert("A".into());
    show.send("browser.open", open("WEB", NEWS)).await.unwrap();
    assert!(played(&show).is_empty(), "a failed item stays silent");
    show.state.failed_items.lock().unwrap().clear();
    show.state.set_view_item(None);
    until("the pages before it gone", || {
        let log = helper.log();
        let count = |w: &str| log.iter().filter(|l| *l == w).count();
        (count("start 30") == 3 && count("end") == 2).then_some(())
    });

    show.send(
        "browser.control",
        serde_json::json!({ "browserId": "WEB", "action": "reload" }),
    )
    .await
    .unwrap();
    helper.wait_for(r#"{"do":"open","url":"https://news.example/story?id=4"}"#);
    // Its own level: the page's, and nothing for the clips' bus (row 45).
    let level = |show: &Show, id: &str| {
        let l = show.state.live.page(id).expect("open").level();
        (l.gain_db, l.muted, (l.linear() * 100.0).round())
    };
    let set = |id: &str, what: serde_json::Value| {
        let mut p = serde_json::json!({ "bus": "clip", "browserId": id });
        p.as_object_mut()
            .unwrap()
            .extend(what.as_object().unwrap().clone());
        p
    };
    assert_eq!(level(&show, "WEB"), (0.0, false, 100.0));
    show.state.audio_commands.lock().unwrap().clear();
    for (what, is) in [
        (serde_json::json!({ "gainDb": -6 }), (-6.0, false, 50.0)),
        (serde_json::json!({ "muted": true }), (-6.0, true, 0.0)),
        (serde_json::json!({ "gainDb": 40 }), (12.0, true, 0.0)),
    ] {
        show.send("audio.bus.set", set("WEB", what)).await.unwrap();
        assert_eq!(level(&show, "WEB"), is);
    }
    assert!(show.state.audio_commands.lock().unwrap().is_empty());
    let e = show
        .send(
            "audio.bus.set",
            set("CHAT", serde_json::json!({ "gainDb": 0 })),
        )
        .await
        .expect_err("not open");
    assert!(e.contains("E_FORBIDDEN_STATE"), "{e}");

    // A page in an overlay is a page of the show too.
    show.send("browser.open", open("CHAT", NEWS)).await.unwrap();
    assert_eq!(show.open_pages(), ["CHAT", "WEB"]);
    begun(4);
    show.send("browser.close", serde_json::json!({ "browserId": "CHAT" }))
        .await
        .unwrap();
    assert_eq!(show.open_pages(), ["WEB"]);

    // A resync is the whole set: what is open stays as it is, what is
    // missing opens, and what is not in it closes.
    let before = 4;
    let resync = |show: &Show, pages: Option<serde_json::Value>| {
        let mut s = serde_json::json!({
            "showState": "LOADED",
            "packagePath": show.dir.path().to_string_lossy(),
            "packageLoadStateVersion": 1,
            "viewItem": null, "viewItemStartFrame": null, "previewItem": null,
            "visibleOverlays": [], "fallbackActive": false,
        });
        if let Some(p) = pages {
            s["browserPages"] = p;
            s["browserLevels"] = serde_json::json!({ "CHAT": { "gainDb": -9, "muted": true } });
            s["browserSeeThrough"] = serde_json::json!(["CHAT"]);
        }
        s
    };
    let s = resync(
        &show,
        Some(
            serde_json::json!({ "WEB": "https://elsewhere.example/", "CHAT": NEWS, "GONE": NEWS }),
        ),
    );
    show.send(RESYNC, s).await.unwrap();
    assert_eq!(show.open_pages(), ["CHAT", "WEB"]);
    assert_eq!(
        level(&show, "CHAT"),
        (-9.0, true, 0.0),
        "from its first sound"
    );
    assert_eq!(
        level(&show, "WEB"),
        (0.0, false, 100.0),
        "as the set has it"
    );
    let clear = |id: &str| show.state.live.page(id).expect(id).is_seen_through();
    assert_eq!((clear("CHAT"), clear("WEB")), (true, false), "row 88");
    until("CHAT's helper", || {
        (starts(&helper) == before + 1).then_some(())
    });
    assert!(
        !helper.log().iter().any(|l| l.contains("elsewhere")),
        "an open page stays where its links have led"
    );
    let s = resync(&show, None);
    show.send(RESYNC, s).await.unwrap();
    assert_eq!(show.open_pages(), ["CHAT", "WEB"], "absent: no word on it");
    let s = resync(&show, Some(serde_json::json!({ "WEB": NEWS })));
    show.send(RESYNC, s).await.unwrap();
    assert_eq!(show.open_pages(), ["WEB"]);

    // Taken out of its scene (row 37) it stays open, to be put back or closed;
    // a page the show never had is still none of its.
    let scenes = |elements: serde_json::Value| {
        serde_json::json!({ "added": [], "graphics": [], "media": [],
            "scenes": [{ "id": "S", "elements": elements }] })
    };
    let more = serde_json::json!([{ "id": "p", "kind": "browser", "browserId": "MORE" }]);
    show.send("rundown.items", scenes(more)).await.unwrap();
    show.send("browser.open", open("MORE", NEWS)).await.unwrap();
    show.send("rundown.items", scenes(serde_json::json!([])))
        .await
        .unwrap();
    assert_eq!(show.open_pages(), ["MORE", "WEB"]);
    let s = resync(
        &show,
        Some(serde_json::json!({ "WEB": NEWS, "MORE": NEWS })),
    );
    show.send(RESYNC, s).await.unwrap();
    assert_eq!(show.open_pages(), ["MORE", "WEB"]);
    let close = serde_json::json!({ "browserId": "MORE" });
    show.send("browser.close", close.clone()).await.unwrap();
    assert_eq!(show.open_pages(), ["WEB"]);
    let e = show.send("browser.close", close).await.expect_err("gone");
    assert!(e.contains("E_NOT_FOUND"), "{e}");

    // Row 50. A window of this Mac and a web page of the same name are not one
    // another, for a resync; a window that is there goes on.
    let screen = nbe_engine::page::SCREEN;
    for (meant, shares) in [(screen, &["WEB"][..]), (NEWS, &[]), (screen, &["WEB"])] {
        let s = resync(&show, Some(serde_json::json!({ "WEB": meant })));
        show.send(RESYNC, s).await.unwrap();
        assert_eq!(show.state.live.screen_shares(), shares, "{meant}");
        assert_eq!(show.open_pages(), ["WEB"]);
    }
    let there = |show: &Show| show.state.live.page("WEB").expect("open");
    let before = there(&show);
    let s = resync(&show, Some(serde_json::json!({ "WEB": screen })));
    show.send(RESYNC, s).await.unwrap();
    assert!(Arc::ptr_eq(&before, &there(&show)), "the same helper");
    // What the operator chose was for the show they had: a load ends it, of
    // the same show too, and no element gets it by its name. One that a resync
    // makes good is a load: the element has a helper that shows nothing yet.
    let mut s = resync(&show, Some(serde_json::json!({ "WEB": screen })));
    s["packageLoadStateVersion"] = serde_json::json!(99);
    show.send(RESYNC, s).await.unwrap();
    assert_eq!(show.state.live.screen_shares(), ["WEB"]);
    assert!(!Arc::ptr_eq(&before, &there(&show)), "a new helper");
    show.load().await;
    assert!(show.open_pages().is_empty(), "to be chosen again");
    show.send("browser.open", open("WEB", NEWS)).await.unwrap();

    // A load of a show that has the page keeps it; one that has not closes it.
    show.load().await;
    assert_eq!(show.open_pages(), ["WEB"]);
    package(show.dir.path(), true);
    show.load().await;
    assert!(show.open_pages().is_empty());

    // An unload closes every page.
    show.send("browser.open", open("CHAT", NEWS)).await.unwrap();
    show.send("show.unload", serde_json::json!({}))
        .await
        .unwrap();
    assert!(show.open_pages().is_empty());
}
