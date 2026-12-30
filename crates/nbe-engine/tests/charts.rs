//! SPEC v0.4.46 row 70, §7.20: a chart, in panels and combined.
//!
//! Pixels, through the real render loop. GPU required; no adapter fails
//! loudly. With `NBE_CHART_FILE` the pictures are of another file's numbers.

use nbe_engine::directive::{DirectiveError, DirectiveHandler};
use nbe_engine::render::{RenderLoop, VIEW_H, VIEW_W};
use nbe_engine::state::{EngineState, OutgoingQueue};
use nbe_protocol::{
    command, DirectiveFrame, DirectiveKind, EngineFrame, MediaReport, MediaState, PROTOCOL_VERSION,
};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

type Px = [u8; 3];
const BACK: Px = [0, 0, 255];
/// A chart's own ground, and the colours of its first and second line.
const GROUND: Px = [0x11, 0x19, 0x20];
const FIRST: Px = [0x33, 0x8c, 0xed];
const SECOND: Px = [0xe7, 0x66, 0x24];

fn boxed([x, y, w, h]: [f32; 4]) -> Value {
    json!({ "x": x, "y": y, "w": w, "h": h })
}

fn back() -> Value {
    json!({ "id": "back", "kind": "graphic", "z": 0, "templateId": "t", "fields": { "color": "#0000ff" } })
}

/// Two lines of two cases each. The highest of the second case is 100 for the
/// one, in the middle, and 40 for the other, a quarter of the way along.
fn numbers() -> Value {
    json!({
        "title": "Rain and heat over the harbour", "onAirLabel": "Made up", "sourceLine": "This test",
        "years": [2000, 2010, 2020, 2030, 2040],
        "scenarios": [{ "id": "a", "label": "As it is" }, { "id": "b", "label": "With trees" }],
        "series": [
            { "id": "rain", "label": "Rain", "unit": "mm",
              "values": { "a": [0, 50, 100, 25, 0], "b": [0, 50, 100, 50, 0] } },
            { "id": "heat", "label": "Heat", "unit": "degrees",
              "values": { "a": [10, 40, 20, 5, 2], "b": [10, 40, 20, 10, 5] } }
        ]
    })
}

const SHOULDER: [f32; 4] = [0.6, 0.06, 0.36, 0.62];

fn package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([12, 200, 90, 255]))
        .save(dir.path().join("media/slate.png"))
        .unwrap();
    let own = match std::env::var("NBE_CHART_FILE") {
        Ok(file) => std::fs::read_to_string(file).unwrap(),
        Err(_) => numbers().to_string(),
    };
    std::fs::write(dir.path().join("media/numbers.json"), own).unwrap();
    let frame = |heading: &str| {
        json!({
            "color": "#e8a33d", "width": 0.3, "corners": 0.06, "panel": "#111920", "opacity": 1,
            "accent": "#7a1f12", "heading": heading
        })
    };
    let scene = |id: &str, chart: Value| json!({ "id": id, "elements": [back(), chart] });
    let manifest = json!({
        "manifestVersion": "0.4",
        "network": { "id": "nbe", "name": "T" },
        "show": {
            "id": "s", "title": "T", "fallbackAssetId": "slate",
            "video": { "width": 1920, "height": 1080, "frameRate": 30, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16, "truePeakDbtp": -1.5 }
        },
        "assets": [
            { "id": "slate", "kind": "image", "source": "media/slate.png" },
            { "id": "numbers", "kind": "chart", "source": "media/numbers.json" }
        ],
        "scenes": [
            scene("BOX", json!({ "id": "c", "kind": "chart", "z": 1, "assetId": "numbers",
                "transform": boxed(SHOULDER), "frame": frame("Twice the resources?") })),
            scene("PANELS", json!({ "id": "c", "kind": "chart", "z": 1, "assetId": "numbers" })),
            scene("TOGETHER", json!({ "id": "c", "kind": "chart", "z": 1, "assetId": "numbers",
                "chart": { "look": "combined" } })),
            { "id": "PLAIN", "elements": [back()] }
        ],
        "control": { "bindings": [] },
        "rundown": { "id": "R", "items": [
            { "id": "A", "kind": "sceneRef", "sceneRef": "BOX" },
            { "id": "B", "kind": "sceneRef", "sceneRef": "PANELS" },
            { "id": "C", "kind": "sceneRef", "sceneRef": "TOGETHER" },
            { "id": "D", "kind": "sceneRef", "sceneRef": "PLAIN" }
        ]}
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

/// A frame of the View, read back.
struct Seen(Vec<u8>);

impl Seen {
    /// Kept as `<name>.png` in the folder `NBE_CHARTS_PICTURES`, to be looked at.
    fn keep(&self, name: &str) {
        let Ok(dir) = std::env::var("NBE_CHARTS_PICTURES") else {
            return;
        };
        let picture = image::RgbaImage::from_raw(VIEW_W, VIEW_H, self.0.clone()).unwrap();
        picture.save(format!("{dir}/{name}.png")).unwrap();
    }

    fn at(&self, (x, y): (f32, f32)) -> Px {
        let (x, y) = ((x * VIEW_W as f32) as u32, (y * VIEW_H as f32) as u32);
        let i = ((y * VIEW_W + x) * 4) as usize;
        [self.0[i], self.0[i + 1], self.0[i + 2]]
    }

    /// The part of `rect` whose pixels are `like`.
    fn share(&self, [x, y, w, h]: [f32; 4], like: impl Fn(Px) -> bool) -> f32 {
        let (across, down) = (200, 200);
        let there = (0..across * down).filter(|n| {
            let (i, j) = (n % across, n / across);
            let at = |i: usize, of: usize| (i as f32 + 0.5) / of as f32;
            like(self.at((x + w * at(i, across), y + h * at(j, down))))
        });
        there.count() as f32 / (across * down) as f32
    }
}

fn near(a: Px, b: Px) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3)
}

struct Engine {
    state: Arc<EngineState>,
    out: Arc<OutgoingQueue>,
    handler: DirectiveHandler,
    render: RenderLoop,
    sv: u64,
    frame: u64,
    dir: tempfile::TempDir,
}

impl Engine {
    async fn new(item: &str) -> Engine {
        let state = Arc::new(EngineState::new(30));
        let out = Arc::new(OutgoingQueue::default());
        let handler = DirectiveHandler::new(state.clone(), out.clone());
        let render = RenderLoop::new(state.clone()).await.unwrap_or_else(|e| {
            panic!("wgpu adapter unavailable; tests must FAIL loudly, not skip: {e}")
        });
        let dir = package();
        let path = dir.path().to_string_lossy().to_string();
        let mut e = Engine {
            state,
            out,
            handler,
            render,
            sv: 0,
            frame: 0,
            dir,
        };
        e.send("show.load", json!({}), json!({ "packagePath": path }))
            .await
            .unwrap();
        let (to, cut) = (json!({ "itemRef": item }), json!({ "transition": "cut" }));
        e.send("view.cut", to, cut).await.unwrap();
        *e.state.transition.lock().unwrap() = None;
        e
    }

    async fn send(
        &mut self,
        command: &str,
        target: Value,
        payload: Value,
    ) -> Result<(), DirectiveError> {
        self.sv += 1;
        let frame = DirectiveFrame {
            v: PROTOCOL_VERSION.into(),
            kind: DirectiveKind::Directive,
            seq: self.sv,
            state_version: self.sv,
            command: command.into(),
            target,
            payload,
        };
        self.handler.apply(&frame).await
    }

    async fn set(&mut self, element: &str, patch: Value) -> Result<(), DirectiveError> {
        let set = json!({ "elementId": element, "patch": patch });
        self.send("element.set", json!({}), set).await
    }

    async fn chart(&mut self, chart: Value) {
        self.set("c", json!({ "chart": chart })).await.unwrap();
    }

    async fn view(&mut self) -> Seen {
        self.frame += 1;
        self.render
            .render_frame(self.frame, Some(Duration::from_secs(5)));
        Seen(self.render.readback_view().await)
    }
}

impl Seen {
    /// Where the pixels like `color` are in the part of the View from `x` to
    /// `x + w`: the first and the last of its rows that has one, below what is
    /// at its head.
    fn rows(&self, color: Px, x: f32, w: f32) -> Option<(f32, f32)> {
        let across = |n: u32| x + w * (n as f32 + 0.5) / 40.0;
        let rows: Vec<f32> = (VIEW_H * 3 / 20..VIEW_H)
            .map(|y| (y as f32 + 0.5) / VIEW_H as f32)
            .filter(|y| (0..40).any(|n| near(self.at((across(n), *y)), color)))
            .collect();
        Some((*rows.first()?, *rows.last()?))
    }

    /// How far to the right there is any of `color` under `top`.
    fn right_most(&self, color: Px, top: f32) -> f32 {
        let there = |x: f32| {
            (0..400).any(|n| near(self.at((x, top + (1.0 - top) * n as f32 / 400.0)), color))
        };
        let all = (0..VIEW_W).map(|x| (x as f32 + 0.5) / VIEW_W as f32);
        all.rev().find(|x| there(*x)).unwrap_or(0.0)
    }

    fn differs(&self, other: &Seen) -> usize {
        let (a, b) = (self.0.as_chunks::<4>().0, other.0.as_chunks::<4>().0);
        a.iter().zip(b).filter(|(a, b)| a != b).count()
    }
}

impl Engine {
    /// The View when all that is to be in it is there: its letters are made
    /// beside the render loop, and its lines take their time.
    async fn whole(&mut self) -> Seen {
        self.view().await;
        self.frame += 90;
        let mut last = self.view().await;
        for _ in 0..400 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let next = self.view().await;
            let letters = next.share([0.0, 0.0, 1.0, 1.0], |p| p.iter().all(|c| *c > 200));
            if letters > 0.0001 && next.0 == last.0 {
                return next;
            }
            last = next;
        }
        last.keep("restless");
        panic!("it never came to rest");
    }

    async fn to(&mut self, item: &str, how: Value) {
        self.send("view.take", json!({ "itemRef": item }), how)
            .await
            .unwrap();
    }
}

/// A MOVE that a hand holds at `part` of its way.
fn held(part: f32) -> Value {
    json!({ "transition": "move", "durationFrames": 20, "handPosition": part })
}

/// All of them on one axis: each goes up to 100 % where it is highest, and the
/// other places are as far down as they are less.
#[tokio::test]
async fn combined_each_line_is_a_part_of_its_own_highest() {
    let v = Engine::new("C").await.whole().await;
    v.keep("together");
    let up_to = v.right_most(FIRST, 0.3);
    // Its axis begins right of the numbers on it, and ends left of the edge.
    let across: Vec<f32> = (0..VIEW_W)
        .map(|x| (x as f32 + 0.5) / VIEW_W as f32)
        .filter(|x| v.rows(FIRST, *x, 0.0).is_some_and(|(top, _)| top > 0.3))
        .collect();
    let (x0, x1) = (across[0], up_to);
    assert!(x0 > 0.03 && x1 > 0.9 && x1 < 0.99, "{x0} to {x1}");
    let at = |part: f32| x0 + (x1 - x0) * part;
    // The first of its rows: the second case is never under the first. The
    // legend has their colours too.
    let height = |color: Px, part: f32| {
        let seen = v.rows(color, at(part) - 0.001, 0.002);
        seen.unwrap_or_else(|| panic!("{color:?} at {part} of {x0} to {x1}"))
            .0
    };
    // Rain: 0, 50, 100, 50, 0 of 100. Heat: 10, 40, 20, 10, 5 of 40.
    let (none, all) = (height(FIRST, 0.002), height(FIRST, 0.5));
    let of = |y: f32| (none - y) / (none - all);
    let heat = [(0.002, 0.25), (0.25, 1.0), (0.75, 0.25), (0.998, 0.125)];
    for (part, much) in heat {
        let seen = of(height(SECOND, part));
        assert!(
            (seen - much).abs() < 0.03,
            "heat at {part}: {seen}, not {much}"
        );
    }
    let half = of(height(FIRST, 0.75));
    assert!((half - 0.5).abs() < 0.03, "rain at three quarters: {half}");
    assert!(near(v.at((0.99, 0.5)), GROUND));
    // What it is and where it is from is read over a ticker.
    let small = |p: Px| p.iter().all(|c| *c > 120) && !near(p, FIRST);
    assert_eq!(v.share([0.0, 0.925, 1.0, 0.075], small), 0.0);
    assert!(v.share([0.03, 0.86, 0.4, 0.06], small) > 0.01);
}

/// A panel for each kind, and in each a colour for each case.
#[tokio::test]
async fn in_panels_the_colours_are_those_of_the_cases() {
    let v = Engine::new("B").await.whole().await;
    v.keep("panels");
    for (name, x) in [("rain", 0.0), ("heat", 0.5)] {
        for color in [FIRST, SECOND] {
            let share = v.share([x, 0.25, 0.5, 0.65], |p| near(p, color));
            assert!(share > 0.001, "{name}: {share}");
        }
    }
    // The first case is orange, and it is what is over the other.
    let mut e = Engine::new("B").await;
    e.chart(json!({ "lines": ["heat"] })).await;
    let v = e.whole().await;
    v.keep("one");
    let share = |c: Px| v.share([0.0, 0.25, 1.0, 0.65], |p| near(p, c));
    assert!(
        share(SECOND) > share(FIRST),
        "{} {}",
        share(SECOND),
        share(FIRST)
    );
}

/// Its lines are drawn from their beginning when it comes, once.
#[tokio::test]
async fn when_it_comes_its_lines_run_from_the_left() {
    let mut e = Engine::new("C").await;
    let there = e.whole().await;
    e.send(
        "view.cut",
        json!({ "itemRef": "D" }),
        json!({ "transition": "cut" }),
    )
    .await
    .unwrap();
    *e.state.transition.lock().unwrap() = None;
    for _ in 0..20 {
        assert_eq!(e.view().await.at((0.5, 0.5)), BACK);
    }
    e.send(
        "view.cut",
        json!({ "itemRef": "C" }),
        json!({ "transition": "cut" }),
    )
    .await
    .unwrap();
    *e.state.transition.lock().unwrap() = None;
    let mut right = Vec::new();
    for _ in 0..50 {
        right.push(e.view().await.right_most(FIRST, 0.3));
    }
    assert!(right[0] < 0.1, "{right:?}");
    assert!(right.is_sorted(), "{right:?}");
    let half = right[24];
    assert!((0.4..0.65).contains(&half), "half way at {half}");
    let last = e.view().await;
    assert_eq!(last.differs(&there), 0, "and is there after 1.6 seconds");
}

/// A change of its look is a way from the one to the other: over some frames
/// each line goes there, and at its end it is what it is when it comes so.
#[tokio::test]
async fn it_goes_from_panels_to_one_axis_on_the_air() {
    let there = Engine::new("C").await.whole().await;
    let mut e = Engine::new("B").await;
    let first = e.whole().await;
    let change =
        json!({ "elementId": "c", "patch": { "chart": { "look": "combined" } }, "overFrames": 12 });
    // What takes a while is told by the show's clock.
    e.state.clock.lock().unwrap().start();
    while e.state.master_frame().unwrap() == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    e.send("element.set", json!({}), change).await.unwrap();
    e.frame = e.state.master_frame().unwrap();
    let mut seen = Vec::new();
    for _ in 0..12 {
        let v = e.view().await;
        assert!(near(v.at((0.995, 0.5)), GROUND));
        seen.push((v.differs(&first), v.differs(&there)));
    }
    let on_its_way = |s: &&(usize, usize)| s.0 > 0 && s.1 > 0;
    assert!(seen.iter().filter(on_its_way).count() >= 8, "{seen:?}");
    assert_eq!(e.whole().await.differs(&there), 0);
    // And back, by the part that was changed.
    e.chart(json!({ "look": "panels" })).await;
    assert_eq!(e.whole().await.differs(&first), 0);
}

/// A MOVE from the box over a shoulder, in panels, to a scene where the same
/// numbers are combined on the whole screen.
#[tokio::test]
async fn a_move_takes_it_from_the_box_to_the_whole_screen() {
    let mut e = Engine::new("A").await;
    let first = e.whole().await;
    first.keep("box");
    let [x, y, w, h] = SHOULDER;
    assert_eq!(first.share([0.0, 0.0, x - 0.01, 1.0], |p| p == BACK), 1.0);
    let orange = first.share(SHOULDER, |p| near(p, SECOND));
    assert!(orange > 0.001, "its lines are in the box: {orange}");
    let words = |p: Px| p.iter().all(|c| *c > 200);
    assert!(
        first.share([x, y + 0.8 * h, w, 0.2 * h], words) > 0.02,
        "and its heading"
    );
    for (n, part) in [0.2, 0.5, 0.8].into_iter().enumerate() {
        let mut e = Engine::new("A").await;
        e.whole().await;
        e.to("C", held(part)).await;
        for _ in 0..30 {
            e.view().await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let v = e.view().await;
        v.keep(&format!("way-{n}"));
        // Its box on the way, whole: what is behind it is not seen through it.
        // A Move leaves softly and arrives softly.
        let part = part * part * (3.0 - 2.0 * part);
        let now = [
            x * (1.0 - part),
            y * (1.0 - part),
            w + (1.0 - w) * part,
            h + (1.0 - h) * part,
        ];
        let inside = [now[0] + 0.01, now[1] + 0.01, now[2] - 0.02, now[3] - 0.02];
        let blue = |p: Px| p[2] > 0xa0 && p[1] < 0x40;
        assert_eq!(v.share(inside, blue), 0.0, "at {part}");
        assert_eq!(v.share([0.0, 0.0, now[0] - 0.01, 1.0], |p| p == BACK), 1.0);
        let lines = v.share(inside, |p| p.iter().any(|c| *c > 0x90));
        assert!(lines > 0.004, "its lines on their way at {part}: {lines}");
    }
    let there = Engine::new("C").await.whole().await;
    e.to("C", json!({ "transition": "move", "durationFrames": 10 }))
        .await;
    for _ in 0..12 {
        e.view().await;
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    *e.state.transition.lock().unwrap() = None;
    assert_eq!(e.whole().await.differs(&there), 0);
}

/// A file that is dropped into the show while it runs: as a table, too. One
/// that is none says why, and nothing stops.
#[tokio::test]
async fn a_dropped_table_is_a_chart_and_a_letter_is_none() {
    let mut e = Engine::new("D").await;
    e.out.drain();
    let (table, letter) = (
        e.dir.path().join("rain.csv"),
        e.dir.path().join("letter.csv"),
    );
    std::fs::write(
        &table,
        "Year,Rain (mm),Heat (degrees)\n2020,5,10\n2021,9,12\n2022,4,14\n",
    )
    .unwrap();
    std::fs::write(&letter, "Dear harbour,\nit rains.\n").unwrap();
    let media = json!([
        { "id": "table", "file": table, "kind": "chart" },
        { "id": "letter", "file": letter, "kind": "chart" }
    ]);
    let item = |id: &str| json!({ "id": format!("{id}-item"), "of": null, "sceneRef": id });
    let put = json!({ "added": [item("table"), item("letter")], "graphics": [], "media": media });
    e.send(command::RUNDOWN_ITEMS, json!({}), put)
        .await
        .unwrap();
    let mut said: Vec<MediaReport> = Vec::new();
    for _ in 0..500 {
        e.view().await;
        for f in e.out.drain() {
            if let EngineFrame::Media { media, .. } = f {
                said = media;
            }
        }
        if said.len() == 2 && said.iter().all(|m| m.state != MediaState::Loading) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let of = |id: &str| said.iter().find(|m| m.id == id).unwrap();
    let facts = of("table").chart.as_ref().unwrap();
    let names: Vec<_> = facts.lines.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        (of("table").state, names),
        (MediaState::Ready, vec!["Rain", "Heat"])
    );
    assert_eq!(of("letter").state, MediaState::Failed);
    let why = of("letter").reason.clone().unwrap();
    assert_eq!(why, "There are no numbers in it to show.");

    let (to, cut) = (
        json!({ "itemRef": "table-item" }),
        json!({ "transition": "cut" }),
    );
    e.send("view.cut", to, cut.clone()).await.unwrap();
    *e.state.transition.lock().unwrap() = None;
    let v = e.whole().await;
    v.keep("dropped");
    for (color, x) in [(FIRST, 0.0), (SECOND, 0.5)] {
        assert!(v.share([x, 0.2, 0.5, 0.7], |p| near(p, color)) > 0.001);
    }
}

#[tokio::test]
async fn what_is_no_chart_has_no_look_of_one() {
    let mut e = Engine::new("C").await;
    let why = e
        .set("back", json!({ "chart": { "look": "combined" } }))
        .await;
    let why = format!("{:?}", why.unwrap_err());
    assert!(
        why.contains("E_UNSUPPORTED_FEATURE") && why.contains("no chart"),
        "{why}"
    );
    for bad in [
        json!({ "look": "round" }),
        json!({ "lines": "rain" }),
        json!({ "colour": 1 }),
    ] {
        let why = e.set("c", json!({ "chart": bad })).await;
        assert!(format!("{:?}", why.unwrap_err()).contains("E_BAD_PAYLOAD"));
    }
    // Lines the file does not have are none of it: all are shown.
    let first = e.whole().await;
    e.chart(json!({ "lines": ["snow"] })).await;
    assert_eq!(e.whole().await.differs(&first), 0);
}
