//! A chart (SPEC §7.20, v0.4.46 row 70): the lines of a file of numbers
//! ([`nbe_core::chart`]), each kind in a panel of its own, or all of them
//! combined on one axis.
//!
//! The two are one graphic. A line knows where it is in each, so that from the
//! one to the other it goes there, in its colour of there, while the letters of
//! the one give way to those of the other. What is where follows from the size
//! of the box and from what is shown in it: a small box, over a shoulder, has
//! fewer and larger letters for its size than a whole screen.
//!
//! Everything here is a sum on numbers and words. The letters and the lines of
//! the axes are one picture, made beforehand (`text_prep.rs`); the lines of the
//! numbers are drawn by the shader, out of a strip of numbers a line
//! ([`strip`]), as sharp at every size.

use crate::frame::{lines, part_of, wide, FOOT};
use crate::lock::LockExt;
use crate::render::{VIEW_H, VIEW_W};
use crate::text::{Face, FontBook, TextRaster, TextSpec};
use nbe_core::chart::{ChartData, Scale};
use serde_json::Value;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

/// The numbers of one file: the same ones wherever it is shown.
#[derive(Debug, Clone)]
pub struct Data(Arc<Known>);

#[derive(Debug)]
struct Known {
    data: ChartData,
    /// By line, then case.
    strips: Vec<Strip>,
    /// What was last worked out of where everything is, the newest last.
    plans: Mutex<Vec<(Shape, Arc<Plan>)>>,
    /// No other file's.
    id: u64,
}

/// Those on their way, on two monitors, and what a hand has just been at.
const PLANS_KEPT: usize = 8;

impl PartialEq for Data {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl From<ChartData> for Data {
    fn from(data: ChartData) -> Self {
        let cases = data.cases.len();
        let all = (0..data.series.len()).flat_map(|s| (0..cases).map(move |c| (s, c)));
        let strips = all.map(|(s, c)| strip(&data, s, c)).collect();
        let mut id = DefaultHasher::new();
        format!("{data:?}").hash(&mut id);
        Self(Arc::new(Known {
            data,
            strips,
            plans: Mutex::default(),
            id: id.finish(),
        }))
    }
}

impl Data {
    pub fn numbers(&self) -> &ChartData {
        &self.0.data
    }

    /// The lines as the shader has them, by line and then case.
    pub fn strips(&self) -> &[Strip] {
        &self.0.strips
    }

    /// Which of them a line is.
    pub fn strip_of(&self, line: &Line) -> usize {
        line.series * self.0.data.cases.len() + line.case
    }

    pub fn plan(&self, shape: &Shape) -> Arc<Plan> {
        let [_, _, w, h] = shape.rect;
        let shape = Shape {
            rect: [0.0, 0.0, w, h],
            ..*shape
        };
        let mut plans = self.0.plans.locked();
        if let Some((_, plan)) = plans.iter().find(|(s, _)| *s == shape) {
            return plan.clone();
        }
        let plan = Arc::new(Plan::of(&self.0.data, &shape));
        if plans.len() == PLANS_KEPT {
            plans.remove(0);
        }
        plans.push((shape, plan.clone()));
        plan
    }

    /// The picture of its letters where it is shown as `shape` has it.
    pub fn sheet(&self, shape: &Shape) -> Sheet {
        self.sheet_of(&self.plan(shape), shape)
    }

    pub fn sheet_of(&self, plan: &Plan, shape: &Shape) -> Sheet {
        let mut like = DefaultHasher::new();
        let Shape {
            combined,
            shown,
            titled,
            light,
            alone,
            rect: _,
        } = shape;
        (self.0.id, combined, shown, titled, light, alone).hash(&mut like);
        let like = like.finish();
        let mut key = DefaultHasher::new();
        (like, plan.key).hash(&mut key);
        Sheet {
            like,
            key: key.finish(),
            wide: plan.wide,
            high: plan.high,
            deep: plan.deep,
            items: plan.items.clone(),
        }
    }
}

/// How an element shows its numbers: `chart` as a manifest has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Way {
    pub combined: bool,
    /// Those of its lines that are shown, by their ids; `None`: all.
    pub shown: Option<Vec<String>>,
}

/// What a change says of that, each part by itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Named {
    combined: Option<bool>,
    shown: Option<Option<Vec<String>>>,
}

impl Named {
    /// Read `chart` as `element.set` and the manifest have it.
    pub fn read(v: &Value) -> Result<Self, String> {
        let mut out = Self::default();
        for (name, value) in v.as_object().ok_or("chart is not an object")? {
            match name.as_str() {
                "look" => {
                    out.combined = Some(match value.as_str() {
                        Some("panels") => false,
                        Some("combined") => true,
                        _ => return Err("chart.look is not panels or combined".into()),
                    });
                }
                "lines" => {
                    let ids = |all: &Vec<Value>| -> Option<Vec<String>> {
                        all.iter().map(|v| Some(v.as_str()?.to_string())).collect()
                    };
                    out.shown = Some(match value {
                        Value::Null => None,
                        Value::Array(all) if !all.is_empty() => {
                            Some(ids(all).ok_or("chart.lines are not names of lines")?)
                        }
                        _ => return Err("chart.lines is not a list of lines, or null".into()),
                    });
                }
                other => return Err(format!("chart has no {other}")),
            }
        }
        Ok(out)
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn merge(&mut self, over: &Self) {
        self.combined = over.combined.or(self.combined);
        self.shown = over.shown.clone().or(self.shown.take());
    }

    /// What is left of it where `other` has the last word.
    pub fn without(&self, other: &Self) -> Self {
        Self {
            combined: self.combined.filter(|_| other.combined.is_none()),
            shown: self.shown.clone().filter(|_| other.shown.is_none()),
        }
    }

    pub fn on(&self, way: &Way) -> Way {
        Way {
            combined: self.combined.unwrap_or(way.combined),
            shown: self.shown.clone().unwrap_or_else(|| way.shown.clone()),
        }
    }
}

/// How a chart is to be seen: numbers only, so that it is copied as often as
/// need be. Everything of it follows from this and from its file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub combined: bool,
    /// Which of its lines, a bit each.
    pub shown: u16,
    /// What it is about stands over it already: a frame's heading.
    pub titled: bool,
    /// What is under it is light.
    pub light: bool,
    /// Nothing is under it: it has its own ground.
    pub alone: bool,
    /// Where it is, in the frame.
    pub rect: [f32; 4],
}

impl Shape {
    /// Of `data` shown in `way` at `rect`, in a frame that looks like `frame`.
    pub fn of(
        data: &ChartData,
        way: &Way,
        rect: [f32; 4],
        frame: Option<&crate::frame::Shape>,
    ) -> Self {
        let all = data.series.iter().enumerate();
        let bits = |ids: Option<&Vec<String>>| {
            let on = |id: &String| ids.is_none_or(|ids| ids.contains(id));
            all.clone()
                .filter(|(_, s)| on(&s.id))
                .fold(0, |bits, (i, _)| bits | 1u16 << i)
        };
        // Of lines the file does not have, none would be left to see.
        let shown = Some(bits(way.shown.as_ref())).filter(|b| *b != 0);
        let ground = frame.map_or([0.0; 4], |f| f.look.ground);
        Self {
            combined: way.combined,
            shown: shown.unwrap_or_else(|| bits(None)),
            titled: frame.is_some_and(|f| f.plan.heading_size > 0.0),
            light: crate::frame::is_light(ground),
            alone: frame.is_none(),
            rect,
        }
    }

    fn lines(&self) -> Vec<usize> {
        (0..16).filter(|i| self.shown & 1 << i != 0).collect()
    }

    /// The same but for where it is: with it nothing of it changes.
    fn is_like(&self, other: &Self) -> bool {
        let [_, _, w, h] = self.rect;
        let here = Self {
            rect: [other.rect[0], other.rect[1], w, h],
            ..*self
        };
        here == *other
    }

    /// It shows the same, larger or smaller.
    fn shows_the_same(&self, other: &Self) -> bool {
        let here = Self {
            rect: other.rect,
            ..*self
        };
        here == *other
    }
}

/// A chart as it is drawn: there (`part` is 1), or on its way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub from: Shape,
    pub to: Shape,
    pub part: f32,
}

impl Seen {
    pub fn there(shape: Shape) -> Self {
        Self {
            from: shape,
            to: shape,
            part: 1.0,
        }
    }

    /// `part` of the way from one to the other. One that turns round on its
    /// way does so where it is; for a third place it leaves the nearer one.
    pub fn between(from: Option<Self>, to: Option<Self>, part: f32) -> Option<Self> {
        let (Some(a), Some(b)) = (from, to) else {
            return to.or(from);
        };
        let to = b.to;
        let (from, part) = if a.part >= 1.0 || a.to.is_like(&to) && a.from.is_like(&to) {
            (a.to, part)
        } else if a.to.is_like(&to) {
            (a.from, a.part + (1.0 - a.part) * part)
        } else if a.from.is_like(&to) {
            (a.to, 1.0 - a.part * (1.0 - part))
        } else if a.part < 0.5 {
            (a.from, part)
        } else {
            (a.to, part)
        };
        let part = part.clamp(0.0, 1.0);
        Some(Self { from, to, part })
    }
}

/// The house's colours of lines (each next to the one before it can be told
/// apart by everyone who sees fewer colours), on a dark ground and on a light one.
const DARK: [u32; 8] = [
    0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263,
];
const LIGHT: [u32; 8] = [
    0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647,
];
/// Which of them the cases of a line are in: as usual, and what is held
/// against it.
const CASES: [usize; 3] = [1, 0, 2];

/// Under a chart that stands on nothing.
pub const GROUND: [f32; 4] = [0.0667, 0.0980, 0.1255, 1.0];

fn color(light: bool, i: usize) -> [f32; 3] {
    let hex = if light { LIGHT } else { DARK }[i % 8];
    [16, 8, 0].map(|by| (hex >> by & 0xff) as f32 / 255.0)
}

/// What the letters and the axes are drawn in.
#[derive(Clone, Copy)]
struct Inks {
    words: [f32; 4],
    small: [f32; 4],
    rule: [f32; 4],
    base: [f32; 4],
}

impl Inks {
    fn on(light: bool) -> Self {
        let c = if light {
            [0.07, 0.08, 0.1]
        } else {
            [0.96, 0.97, 0.98]
        };
        let with = |a: f32| [c[0], c[1], c[2], a];
        Self {
            words: with(1.0),
            small: with(0.68),
            rule: with(0.13),
            base: with(0.3),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Middle,
    Right,
}

/// One thing in the picture of a chart's letters, in its pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Words {
        text: String,
        at: [f32; 4],
        size: f32,
        weight: u16,
        color: [f32; 4],
        side: Side,
    },
    Fill {
        at: [f32; 4],
        color: [f32; 4],
    },
}

/// The picture of a chart's letters, as it is to be made: `high` pixels of it
/// are the chart's box; what is said beside the dots is under that, a piece
/// each, to be put where its dot is when the line has come there.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    /// The same for the same chart at another size.
    pub like: u64,
    /// Another number for another picture.
    pub key: u64,
    pub wide: u32,
    pub high: u32,
    pub deep: u32,
    pub items: Arc<[Item]>,
}

impl Sheet {
    /// Its pixels, as many as it is wide and deep.
    pub fn raster(&self, book: &mut FontBook) -> Vec<u8> {
        let (w, d) = (self.wide as usize, self.deep as usize);
        let mut out = vec![0u8; w * d * 4];
        for item in self.items.iter() {
            match item {
                Item::Fill {
                    at: [x, y, fw, fh],
                    color,
                } => {
                    let ink = color.map(|c| (c * 255.0).round() as u8);
                    // Whole pixels, and one at least.
                    let ends = |from: f32, long: f32, most: usize| {
                        let a = from.round().max(0.0) as usize;
                        let b = ((from + long).round() as usize).max(a + 1);
                        a.min(most)..b.min(most)
                    };
                    for row in ends(*y, *fh, d) {
                        for col in ends(*x, *fw, w) {
                            over(&mut out[(row * w + col) * 4..][..4], ink);
                        }
                    }
                }
                Item::Words {
                    text,
                    at: [x, y, tw, th],
                    size,
                    weight,
                    color,
                    side,
                } => {
                    // What is not on the left of its place is as wide as it
                    // turns out to be, and is put where it belongs then.
                    let room = match side {
                        Side::Left => 0.0,
                        _ => 2.0 * size,
                    };
                    let spec = TextSpec {
                        text: text.clone(),
                        size_px: *size,
                        color: *color,
                        width_px: (tw + room).ceil().max(1.0) as u32,
                        height_px: th.ceil().max(1.0) as u32 + 1,
                        grow_to_text: false,
                        face: Face::House {
                            weight: *weight,
                            own: false,
                        },
                    };
                    let Some(made) = TextRaster::rasterize(book, &spec) else {
                        continue;
                    };
                    let free = tw - made.text_width as f32;
                    let x = match side {
                        Side::Left => *x,
                        Side::Middle => x + free / 2.0,
                        Side::Right => x + free,
                    };
                    let (x, y) = (x.round() as i64, y.round() as i64);
                    for (i, ink) in made.rgba.as_chunks::<4>().0.iter().enumerate() {
                        let col = x + (i % made.width as usize) as i64;
                        let row = y + (i / made.width as usize) as i64;
                        let inside = (0..w as i64).contains(&col) && (0..d as i64).contains(&row);
                        if ink[3] > 0 && inside {
                            over(&mut out[(row as usize * w + col as usize) * 4..][..4], *ink);
                        }
                    }
                }
            }
        }
        out
    }
}

/// `ink` over what is there; the colours of both have no transparency in them.
fn over(there: &mut [u8], ink: [u8; 4]) {
    if there[3] == 0 {
        there.copy_from_slice(&ink);
        return;
    }
    let a = f32::from(ink[3]) / 255.0;
    let under = f32::from(there[3]) / 255.0 * (1.0 - a);
    let all = a + under;
    for i in 0..3 {
        let c = (f32::from(ink[i]) * a + f32::from(there[i]) * under) / all;
        there[i] = c.round() as u8;
    }
    there[3] = (all * 255.0).round() as u8;
}

/// A line where it is: `place` is what its strip runs across, from its lowest
/// number to its highest, in parts of the box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub series: usize,
    pub case: usize,
    pub place: [f32; 4],
    pub color: [f32; 3],
    /// In pixels.
    pub thick: f32,
    /// How much of it is there where it is broken, and how long a piece and
    /// the gap after it are, in pixels; 1 is a whole line.
    pub on: f32,
    pub every: f32,
    pub alpha: f32,
}

/// The dot on a line, in parts of the box, and what it says: a piece of the
/// sheet, and where that goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    pub series: usize,
    pub case: usize,
    pub at: [f32; 2],
    /// How far along its line it is.
    pub along: f32,
    pub color: [f32; 3],
    /// In pixels, and with the ring round it.
    pub round: f32,
    pub ring: f32,
    pub piece: [f32; 4],
    pub place: [f32; 4],
    pub alpha: f32,
    /// How much of what it says is there, and which of the sheets has it.
    pub said: f32,
    pub sheet: usize,
}

/// What is where in a chart that is there.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub wide: u32,
    pub high: u32,
    pub deep: u32,
    pub items: Arc<[Item]>,
    pub key: u64,
    /// The one that is over the others last.
    pub lines: Vec<Line>,
    pub dots: Vec<Dot>,
}

/// As much of the View's top as a show's clock and logo are in.
const HEAD: f32 = 0.1;
/// The size of the small letters of a whole screen, in pixels; everything goes
/// by them.
const SMALL: f32 = 26.0;
const LEAST: f32 = 20.0;
/// The height of a line for the size of its letters.
const LINE: f32 = 1.25;

/// The sums of one plan as they are made.
struct Draft<'a> {
    data: &'a ChartData,
    shape: Shape,
    shown: Vec<usize>,
    inks: Inks,
    /// The box, and its small letters.
    w: f32,
    h: f32,
    t: f32,
    items: Vec<Item>,
    lines: Vec<Line>,
    dots: Vec<(Dot, String, Side)>,
}

impl Plan {
    pub fn of(data: &ChartData, shape: &Shape) -> Self {
        let w = (shape.rect[2] * VIEW_W as f32).round().clamp(16.0, 4096.0);
        let h = (shape.rect[3] * VIEW_H as f32).round().clamp(16.0, 4096.0);
        let share = w * h / (VIEW_W * VIEW_H) as f32;
        let t = (SMALL * share.powf(0.2)).max(LEAST).min(h / 18.0).max(6.0);
        let mut d = Draft {
            data,
            shape: *shape,
            shown: shape.lines(),
            inks: Inks::on(shape.light),
            w,
            h,
            t,
            items: Vec::new(),
            lines: Vec::new(),
            dots: Vec::new(),
        };
        // One kind of line has no other to be combined with.
        let combined = shape.combined && d.shown.len() > 1;
        let area = d.words_round_it(combined);
        if combined {
            d.combined(area);
        } else {
            d.panels(area);
        }
        d.done()
    }
}

/// The most of `n` things that `room` has place for, `each` wide.
fn fit_in(room: f32, each: f32, least: usize, most: usize) -> usize {
    ((room / each).floor().max(0.0) as usize).clamp(least, most)
}

impl Draft<'_> {
    fn say(
        &mut self,
        text: &str,
        at: [f32; 4],
        (size, weight): (f32, u16),
        color: [f32; 4],
        side: Side,
    ) {
        if !text.is_empty() && at[2] >= 1.0 && at[3] >= 1.0 {
            self.items.push(Item::Words {
                text: text.to_string(),
                at,
                size,
                weight,
                color,
                side,
            });
        }
    }

    fn fill(&mut self, at: [f32; 4], color: [f32; 4]) {
        self.items.push(Item::Fill { at, color });
    }

    /// What it is about, which colour is what, and what must stand under it.
    /// The rest of the box is the lines'.
    fn words_round_it(&mut self, combined: bool) -> [f32; 4] {
        let (w, h, t) = (self.w, self.h, self.t);
        // A whole screen has more air round it than a small box.
        let air = ((w * h / (VIEW_W * VIEW_H) as f32 - 0.2) / 0.6).clamp(0.0, 1.0);
        let (side, end) = (t * (1.0 + 1.7 * air), t * (0.8 + 0.9 * air));
        let across = w - 2.0 * side;
        // One over the whole screen has a clock and a logo over its corners.
        let [_, top, wide, _] = self.shape.rect;
        let head = if wide > 0.9 { HEAD - top } else { 0.0 };
        let mut y = end.max(head * VIEW_H as f32);
        if !self.shape.titled && !self.data.title.is_empty() {
            let mut size = 2.2 * t;
            if lines(&self.data.title, across / size) > 1 {
                size = 1.7 * t;
            }
            let n = lines(&self.data.title, across / size).min(2);
            let high = n as f32 * LINE * size;
            let title = self.data.title.clone();
            self.say(
                &title,
                [side, y, across, high],
                (size, 700),
                self.inks.words,
                Side::Left,
            );
            y += high + 0.35 * t;
        }
        y = self.legend(combined, [side, y, across]);

        let mut under = Vec::new();
        if combined && !self.data.one_unit(&self.shown) {
            under.push(match self.data.cases.len() {
                1 => "Each line is shown as a percentage of its own highest value.",
                2 => "Each line is shown as a percentage of its own highest value in either scenario.",
                _ => "Each line is shown as a percentage of its own highest value in any scenario.",
            }
            .to_string());
        }
        let whole = |s: &str| match s.ends_with(['.', '!', '?']) {
            true => s.to_string(),
            false => format!("{s}."),
        };
        let mut from = Vec::new();
        if !self.data.label.is_empty() {
            from.push(whole(&self.data.label));
        }
        if !self.data.source.is_empty() {
            from.push(whole(&format!("Source: {}", self.data.source)));
        }
        if !from.is_empty() {
            under.push(from.join(" "));
        }
        // Not where a ticker goes: these must be read.
        let deep = (self.shape.rect[1] + self.shape.rect[3] - (1.0 - FOOT)) * VIEW_H as f32;
        let mut low = h - end.max(deep + 0.3 * t);
        for text in under.iter().rev() {
            let n = lines(text, across / t).min(3);
            let high = n as f32 * LINE * t;
            low -= high;
            self.say(
                text,
                [side, low, across, high],
                (t, 400),
                self.inks.small,
                Side::Left,
            );
            low -= 0.15 * t;
        }
        let gap = if under.is_empty() { 0.0 } else { 0.7 * t };
        [side, y, across, (low - gap - y).max(1.0)]
    }

    /// Which line is which. Those of one kind and one case need no telling.
    fn legend(&mut self, combined: bool, [x0, y0, across]: [f32; 3]) -> f32 {
        let light = self.shape.light;
        let ink = self.inks.words;
        let with = |[r, g, b]: [f32; 3]| [r, g, b, 1.0];
        let mut all: Vec<(String, [f32; 4], (f32, f32))> = Vec::new();
        let cases = self.data.cases.len();
        if combined {
            for s in &self.shown {
                let name = self.data.series[*s].name.clone();
                all.push((name, with(color(light, *s)), (1.0, 0.0)));
            }
        }
        if cases > 1 {
            for (i, name) in self.data.cases.iter().enumerate() {
                let own = with(color(light, CASES[i % 3]));
                let how = if combined {
                    dashes(i, cases, 0.17)
                } else {
                    (1.0, 0.0)
                };
                all.push((name.clone(), if combined { ink } else { own }, how));
            }
        }
        if all.is_empty() {
            return y0;
        }
        // A little smaller where that saves a row.
        let rows = |size: f32| {
            let each = all.iter().map(|(name, ..)| (3.6 + wide(name)) * size);
            let (mut rows, mut x) = (1, 0.0);
            for w in each {
                if x > 0.0 && x + w - 1.4 * size > across {
                    (rows, x) = (rows + 1, 0.0);
                }
                x += w;
            }
            rows
        };
        let sizes = [1.25, 1.15, 1.05].map(|by| by * self.t);
        let size = sizes.into_iter().min_by_key(|s| rows(*s)).unwrap_or(self.t);
        for (.., (_, every)) in &mut all {
            *every *= size;
        }
        let (key, gap) = (1.7 * size, 0.5 * size);
        let (mut x, mut y) = (x0, y0);
        let (row, thick) = (1.4 * size, 0.17 * size);
        for (name, color, (on, every)) in all {
            let words = (wide(&name) * size).min(across - key - gap);
            if x > x0 && x + key + gap + words > x0 + across {
                (x, y) = (x0, y + row);
            }
            let middle = y + LINE * size / 2.0;
            let mut at = 0.0;
            while at < key {
                let long = if on < 1.0 { on * every } else { key };
                let piece = [x + at, middle - thick / 2.0, long.min(key - at), thick];
                self.fill(piece, color);
                at += if on < 1.0 { every } else { key };
            }
            let place = [x + key + gap, y, words + size, LINE * size];
            self.say(&name, place, (size, 500), ink, Side::Left);
            x += key + gap + words + 1.4 * size;
        }
        y + row + 0.45 * self.t
    }

    /// The lines across a plot, and the numbers beside them; below it the
    /// places along, when `below`.
    fn axes(
        &mut self,
        plot: [f32; 4],
        rows: &[(f32, String)],
        along: &[(f32, String)],
        below: bool,
    ) {
        let ([x, y, w, h], t) = (plot, self.t);
        let hair = (0.07 * t).max(1.0).round();
        for (at, name) in rows {
            let down = (y + (1.0 - at) * h).round();
            let color = if *at <= 0.0 {
                self.inks.base
            } else {
                self.inks.rule
            };
            self.fill([x, down - hair / 2.0, w, hair], color);
            let place = [0.0, down - LINE * t / 2.0, x - 0.5 * t, LINE * t];
            self.say(name, place, (t, 400), self.inks.small, Side::Right);
        }
        if below {
            for (at, name) in along {
                let words = (wide(name) + 1.0) * t;
                let left = x + at * w - words / 2.0;
                let place = [left, y + h + 0.35 * t, words, LINE * t];
                self.say(name, place, (t, 400), self.inks.small, Side::Middle);
            }
        }
    }

    /// Each kind of line in a panel of its own, with its own numbers.
    fn panels(&mut self, [x0, y0, w, h]: [f32; 4]) {
        let (n, t, data) = (self.shown.len(), self.t, self.data);
        let (gap_x, gap_y) = (1.9 * t, 1.1 * t);
        let size_of = |cols: usize| {
            let rows = n.div_ceil(cols);
            let pw = (w - gap_x * (cols - 1) as f32) / cols as f32;
            let ph = (h - gap_y * (rows - 1) as f32) / rows as f32;
            (pw, ph)
        };
        // The columns that leave each the most, being wider than high.
        let worth = |cols: &usize| {
            let (pw, ph) = size_of(*cols);
            (pw / 1.7).min(ph)
        };
        let cols = (1..=n)
            .max_by(|a, b| worth(a).total_cmp(&worth(b)).then(b.cmp(a)))
            .unwrap_or(1);
        let rows = n.div_ceil(cols);
        let (pw, ph) = size_of(cols);
        // One panel that says what the title says has it once.
        // All of them are as large as the longest can be: one is no more than
        // another.
        let as_large = |size: f32, least: f32, heavy: f32, of: &dyn Fn(&usize) -> f32| {
            let longest = self.shown.iter().map(of).fold(0.0, f32::max) * heavy;
            size.min(pw / longest.max(1e-3)).max(least)
        };
        let head = as_large(1.4 * t, t, 1.05, &|s| wide(&data.series[*s].name));
        let unit = as_large(t, 0.8 * t, 1.02, &|s| wide(&data.series[*s].unit));
        let small = ph < 11.0 * t;
        // A number says little without what it is of: only the least go without.
        let units = ph >= 7.5 * t && self.shown.iter().any(|s| !data.series[*s].unit.is_empty());
        let top = LINE * head + if units { LINE * t } else { 0.0 } + 0.55 * t;
        let foot = 1.65 * t;
        // In small ones the years stand under the last of a column only.
        let once = small && rows > 1;
        let plot_h = if once {
            (h - gap_y * (rows - 1) as f32 - foot) / rows as f32 - top
        } else {
            ph - top - foot
        }
        .max(2.0 * t);
        let ticks = fit_in(plot_h, 2.1 * t, 2, 4);
        let scales: Vec<Scale> = self
            .shown
            .iter()
            .map(|s| data.series[*s].scale(ticks))
            .collect();
        let names: Vec<Vec<(f64, String)>> = scales.iter().map(Scale::lines).collect();
        let widest =
            |all: &mut dyn Iterator<Item = &String>| all.map(|s| wide(s)).fold(0.0, f32::max);
        let left = widest(&mut names.iter().flatten().map(|l| &l.1)) * t + 0.6 * t;
        // What stands beside a line's end needs its room there.
        let last = data.along.at.len() - 1;
        let marks: Vec<Vec<_>> = self
            .shown
            .iter()
            .map(|s| (0..data.cases.len()).map(|c| data.mark(*s, c)).collect())
            .collect();
        let ends = marks.iter().flatten().flatten().filter(|m| m.at == last);
        let beside = widest(&mut ends.map(|m| &m.says)) * 1.05 * t;
        let ends_wide = wide(&data.along.name(data.along.ends().1)) * t / 2.0;
        let right = ends_wide.max(if beside > 0.0 { beside + 0.9 * t } else { 0.0 });
        let plot_w = (pw - left - right).max(2.0 * t);
        let along = self.along(plot_w, 5);
        for (i, s) in self.shown.clone().into_iter().enumerate() {
            let (col, row) = (i % cols, i / cols);
            let x = x0 + col as f32 * (pw + gap_x);
            let y = y0
                + row as f32
                    * (if once {
                        top + plot_h + gap_y
                    } else {
                        ph + gap_y
                    });
            let series = &data.series[s];
            self.say(
                &series.name,
                [x, y, pw, LINE * head],
                (head, 600),
                self.inks.words,
                Side::Left,
            );
            if units {
                let at = [x, y + LINE * head, pw, LINE * t];
                self.say(&series.unit, at, (unit, 400), self.inks.small, Side::Left);
            }
            let plot = [x + left, y + top, plot_w, plot_h];
            let scale = scales[i];
            let part = |v: f64| ((v - scale.from) / (scale.to - scale.from)) as f32;
            let across: Vec<_> = names[i]
                .iter()
                .map(|(v, name)| (part(*v), name.clone()))
                .collect();
            self.axes(plot, &across, &along, !once || i + cols >= n);
            let one = data.cases.len() == 1;
            // The first case is over the others: they come out from under it.
            for case in (0..data.cases.len()).rev() {
                let own = if one { s } else { CASES[case % 3] };
                self.line(
                    (s, case),
                    plot,
                    part,
                    color(self.shape.light, own),
                    (1.0, 0.0),
                );
            }
            self.dots(s, plot, part, &marks[i]);
        }
    }

    /// All of them on one axis: as they are when they are of one thing, else
    /// each in parts of its own highest number.
    fn combined(&mut self, [x0, y0, w, h]: [f32; 4]) {
        let (t, data) = (self.t, self.data);
        let foot = 1.65 * t;
        let one = data.one_unit(&self.shown);
        let unit = if one {
            data.series[self.shown[0]].unit.clone()
        } else {
            String::new()
        };
        let top = if unit.is_empty() {
            0.6 * t
        } else {
            LINE * t + 0.55 * t
        };
        let plot_h = (h - top - foot).max(2.0 * t);
        let ticks = fit_in(plot_h, 2.4 * t, 2, 5);
        let of = |s: usize| data.series[s].ends();
        let largest = |s: usize| {
            let (a, b) = of(s);
            let most = a.abs().max(b.abs());
            if most > 0.0 {
                most
            } else {
                1.0
            }
        };
        let least = |by: &dyn Fn(usize) -> f64| {
            let all = self
                .shown
                .iter()
                .map(|s| (of(*s).0 / by(*s), of(*s).1 / by(*s)));
            all.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), (c, d)| {
                (a.min(c), b.max(d))
            })
        };
        let scale = if one {
            let (low, high) = least(&|_| 1.0);
            Scale::round(low, high, ticks)
        } else {
            let low = least(&|s| largest(s)).0;
            let step = if ticks >= 4 { 25.0 } else { 50.0 };
            let from = if low < 0.0 {
                (low * 100.0 / step).floor() * step
            } else {
                0.0
            };
            Scale {
                from,
                to: 100.0,
                step,
            }
        };
        let mut names = scale.lines();
        if let Some(last) = names.last_mut().filter(|_| !one) {
            last.1.push('%');
        }
        let widest = names.iter().map(|l| wide(&l.1)).fold(0.0, f32::max);
        let left = widest * t + 0.6 * t;
        let right = wide(&data.along.name(data.along.ends().1)) * t / 2.0;
        let plot = [x0 + left, y0 + top, (w - left - right).max(2.0 * t), plot_h];
        self.say(
            &unit,
            [x0, y0, w, LINE * t],
            (t, 400),
            self.inks.small,
            Side::Left,
        );
        let part = |v: f64| ((v - scale.from) / (scale.to - scale.from)) as f32;
        let across: Vec<_> = names.into_iter().map(|(v, name)| (part(v), name)).collect();
        let along = self.along(plot[2], 9);
        self.axes(plot, &across, &along, true);
        let cases = data.cases.len();
        for case in 0..cases {
            for s in self.shown.clone() {
                let by = if one { 1.0 } else { 100.0 / largest(s) };
                let how = dashes(case, cases, 0.19 * t);
                self.line(
                    (s, case),
                    plot,
                    |v| part(v * by),
                    color(self.shape.light, s),
                    how,
                );
            }
        }
    }

    /// The places that are named under a plot this wide.
    fn along(&self, wide_px: f32, most: usize) -> Vec<(f32, String)> {
        let along = &self.data.along;
        let part = |x: f64| along.part(x) as f32;
        let mut n = most;
        loop {
            let all = along.lines(n);
            let widest = all.iter().map(|l| wide(&l.1)).fold(0.0, f32::max) * self.t;
            if n <= 2 || all.len() as f32 * (widest + 0.9 * self.t) <= wide_px + widest {
                return all.into_iter().map(|(x, name)| (part(x), name)).collect();
            }
            n -= 1;
        }
    }

    fn line(
        &mut self,
        (series, case): (usize, usize),
        [x, y, w, h]: [f32; 4],
        part: impl Fn(f64) -> f32,
        color: [f32; 3],
        (on, every): (f32, f32),
    ) {
        let (low, high) = self.data.series[series].ends();
        let (low, high) = (part(low), part(high));
        self.lines.push(Line {
            series,
            case,
            place: [
                x / self.w,
                (y + (1.0 - high) * h) / self.h,
                w / self.w,
                (high - low) * h / self.h,
            ],
            color,
            thick: (0.19 * self.t).max(2.5),
            on,
            every,
            alpha: 1.0,
        });
    }

    /// The dots on the lines of one panel, with what they say where nothing is
    /// under it.
    fn dots(
        &mut self,
        series: usize,
        [x, y, w, h]: [f32; 4],
        part: impl Fn(f64) -> f32,
        marks: &[Option<nbe_core::chart::Mark>],
    ) {
        let (data, t) = (self.data, self.t);
        let size = 1.05 * t;
        let one = data.cases.len() == 1;
        let last = data.along.at.len() - 1;
        let mut all: Vec<_> = marks
            .iter()
            .enumerate()
            .filter_map(|(case, m)| {
                let m = m.as_ref()?;
                let v = data.series[series].values[case][m.at]?;
                let along = data.along.part(data.along.at[m.at]) as f32;
                Some((case, m, along, [x + along * w, y + (1.0 - part(v)) * h]))
            })
            .collect();
        // Along, those on their way: the first says it before it, the last
        // after it, one alone over it.
        all.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.3[1].total_cmp(&b.3[1])));
        // Two that are the same are said once: the one that is over the other.
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.2 * t;
        all.dedup_by(|b, a| a.1.says == b.1.says && near(a.3, b.3));
        let tops = all.iter().filter(|a| a.1.at != last).count();
        // Down, those at the end: each has the height of a line.
        let ends: Vec<f32> = all
            .iter()
            .filter(|a| a.1.at == last)
            .map(|a| a.3[1])
            .collect();
        let mut downs = spread(&ends, 1.1 * size).into_iter();
        for (i, (case, m, along, at)) in all.into_iter().enumerate() {
            // Whole pixels, as they are drawn.
            let words = ((wide(&m.says) + 0.4) * size).ceil();
            let high = (LINE * size).ceil();
            let (side, place) = if m.at == last {
                let down = downs.next().unwrap_or(at[1]);
                (Side::Left, [at[0] + 0.7 * t, down - high / 2.0])
            } else if tops == 1 {
                (Side::Middle, [at[0] - words / 2.0, at[1] - 0.55 * t - high])
            } else if i == 0 && at[0] - words > x {
                (
                    Side::Right,
                    [at[0] - 0.6 * t - words, at[1] - 0.75 * t - high / 2.0],
                )
            } else {
                (Side::Left, [at[0] + 0.6 * t, at[1] - 0.75 * t - high / 2.0])
            };
            let own = if one { series } else { CASES[case % 3] };
            let dot = Dot {
                series,
                case,
                at: [at[0] / self.w, at[1] / self.h],
                along,
                color: color(self.shape.light, own),
                round: 0.34 * t,
                ring: 0.12 * t,
                piece: [0.0; 4],
                place: [place[0], place[1], words, high],
                alpha: 1.0,
                said: 1.0,
                sheet: 0,
            };
            self.dots.push((dot, m.says.clone(), side));
        }
    }

    fn done(mut self) -> Plan {
        let size = 1.05 * self.t;
        // What the dots say lies under the box, one beside the other.
        let (mut x, mut y, row) = (0.0, self.h, (LINE * size).ceil() + 2.0);
        let mut deep = self.h;
        let mut dots = Vec::new();
        for (mut dot, says, side) in std::mem::take(&mut self.dots) {
            let words = dot.place[2].ceil().min(self.w);
            if x + words > self.w {
                (x, y) = (0.0, y + row);
            }
            dot.piece = [x, y, words, dot.place[3]];
            deep = y + row;
            self.say(&says, dot.piece, (size, 600), self.inks.words, side);
            x += words + 2.0;
            let box_ = [self.w, self.h, self.w, self.h];
            dot.place = std::array::from_fn(|i| dot.place[i] / box_[i]);
            dots.push(dot);
        }
        let deep = deep.min(8192.0);
        for dot in &mut dots {
            let all = [self.w, deep, self.w, deep];
            dot.piece = std::array::from_fn(|i| dot.piece[i] / all[i]);
        }
        let mut key = DefaultHasher::new();
        format!("{:?}", self.items).hash(&mut key);
        Plan {
            wide: self.w as u32,
            high: self.h as u32,
            deep: deep as u32,
            items: self.items.into(),
            key: key.finish(),
            lines: self.lines,
            dots,
        }
    }
}

/// How case `i` of `n` is drawn where the colour says something else: the last
/// whole, the first in pieces, one between them in dots.
fn dashes(i: usize, n: usize, thick: f32) -> (f32, f32) {
    match i {
        _ if i + 1 == n => (1.0, 0.0),
        0 => (0.6, 5.6 * thick),
        _ => (0.4, 2.6 * thick),
    }
}

/// `at`, no two of them nearer than `gap`, each as near as can be to where it
/// was; they come from above down.
fn spread(at: &[f32], gap: f32) -> Vec<f32> {
    let mut out = at.to_vec();
    for _ in 0..8 {
        for i in 1..out.len() {
            let more = gap - (out[i] - out[i - 1]);
            if more > 0.0 {
                out[i - 1] -= more / 2.0;
                out[i] += more / 2.0;
            }
        }
    }
    out
}

/// What is drawn of a chart in its box now.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    /// Each plan whose letters are there, what it is of, and how much of them.
    pub sheets: Vec<(Arc<Plan>, Shape, f32)>,
    /// How much of its own ground there is under it.
    pub ground: f32,
    /// How high the box is now that everything is as large as it says in, in
    /// parts of the frame.
    pub high: f32,
    pub lines: Vec<Line>,
    pub dots: Vec<Dot>,
}

/// Something that happens from `a` of the way to `b` of it.
fn when(part: f32, a: f32, b: f32) -> f32 {
    ((part - a) / (b - a)).clamp(0.0, 1.0)
}

fn some(a: f32, b: f32, part: f32) -> f32 {
    if part >= 1.0 {
        b
    } else {
        a + (b - a) * part
    }
}

fn each<const N: usize>(a: [f32; N], b: [f32; N], part: f32) -> [f32; N] {
    std::array::from_fn(|i| some(a[i], b[i], part))
}

impl Seen {
    /// Whether anything but its place changes on its way.
    fn is_there(&self) -> bool {
        self.part >= 1.0 || self.from.is_like(&self.to)
    }

    /// What is seen of it. `plan` has the plan of a shape at hand.
    pub fn drawn(&self, mut plan: impl FnMut(&Shape) -> Arc<Plan>) -> Drawn {
        let to = plan(&self.to);
        if self.is_there() {
            return Drawn {
                lines: to.lines.clone(),
                dots: to.dots.clone(),
                ground: f32::from(u8::from(self.to.alone)),
                high: self.to.rect[3],
                sheets: vec![(to, self.to, 1.0)],
            };
        }
        let (from, p) = (plan(&self.from), self.part);
        // Each goes where it is seen to go: in the frame, not in a box that
        // is another size by then.
        let now = each(self.from.rect, self.to.rect, p);
        let within = |r: [f32; 4]| -> [f32; 4] {
            let size = |i: usize| if now[i] > 0.0 { now[i] } else { 1.0 };
            [
                (r[0] - now[0]) / size(2),
                (r[1] - now[1]) / size(3),
                r[2] / size(2),
                r[3] / size(3),
            ]
        };
        let way = |a: [f32; 4], b: [f32; 4]| {
            within(each(
                part_of(self.from.rect, a),
                part_of(self.to.rect, b),
                p,
            ))
        };
        let same = self.from.shows_the_same(&self.to);
        let (gone, come) = match same {
            true => (1.0 - when(p, 0.35, 0.65), when(p, 0.35, 0.65)),
            false => (1.0 - when(p, 0.0, 0.4), when(p, 0.55, 0.95)),
        };
        let mut lines: Vec<Line> = Vec::new();
        let is = |a: &Line, b: &Line| (a.series, a.case) == (b.series, b.case);
        for a in &from.lines {
            // One that is not there any more goes out where it is.
            if !to.lines.iter().any(|b| is(a, b)) {
                lines.push(Line {
                    place: way(a.place, a.place),
                    alpha: 1.0 - when(p, 0.0, 0.5),
                    ..*a
                });
            }
        }
        for b in &to.lines {
            lines.push(match from.lines.iter().find(|a| is(a, b)) {
                Some(a) => Line {
                    place: way(a.place, b.place),
                    color: each(a.color, b.color, p),
                    thick: some(a.thick, b.thick, p),
                    on: some(a.on, b.on, p),
                    every: some(
                        if a.every > 0.0 { a.every } else { b.every },
                        if b.every > 0.0 { b.every } else { a.every },
                        p,
                    ),
                    ..*b
                },
                None => Line {
                    place: way(b.place, b.place),
                    alpha: when(p, 0.5, 1.0),
                    ..*b
                },
            });
        }
        let point = |a: [f32; 2]| [a[0], a[1], 0.0, 0.0];
        let mut dots = Vec::new();
        let each_way = [(&from, &to, gone), (&to, &from, come)];
        for (sheet, (plan, others, much)) in each_way.into_iter().enumerate() {
            for d in &plan.dots {
                let own = |o: &&Line| (o.series, o.case) == (d.series, d.case);
                let line = lines.iter().find(own);
                let here = plan.lines.iter().find(own);
                // On its line, wherever that is by now.
                let (Some(line), Some(here)) = (line, here) else {
                    continue;
                };
                let on = |i: usize| match here.place[i + 2] {
                    s if s > 0.0 => {
                        line.place[i] + (d.at[i] - here.place[i]) / s * line.place[i + 2]
                    }
                    _ => line.place[i],
                };
                let at = [on(0), on(1)];
                let rect = [self.from.rect, self.to.rect][sheet];
                // As far from its dot as it was, and as large.
                let far =
                    |i: usize| (d.place[i] - point(d.at)[i]) * rect[i + 2] / now[i + 2].max(1e-6);
                let size = |i: usize| d.place[i + 2] * rect[i + 2] / now[i + 2].max(1e-6);
                let stays = others
                    .dots
                    .iter()
                    .any(|o| (o.series, o.case) == (d.series, d.case));
                // A dot that is in both is drawn once.
                let dot = match (stays, sheet) {
                    (true, 1) => 1.0,
                    (true, _) => 0.0,
                    (false, _) => much,
                };
                dots.push(Dot {
                    at,
                    color: if stays { line.color } else { d.color },
                    place: [at[0] + far(0), at[1] + far(1), size(0), size(1)],
                    alpha: dot,
                    said: much,
                    sheet,
                    ..*d
                });
            }
        }
        let own = |s: &Shape| f32::from(u8::from(s.alone));
        Drawn {
            sheets: vec![(from, self.from, gone), (to, self.to, come)],
            ground: some(own(&self.from), own(&self.to), p),
            high: now[3],
            lines,
            dots,
        }
    }
}

/// How high a plot is for its width when its lines are measured: what the
/// pieces of a broken line are as long as.
const FLAT: f32 = 0.37;
/// The most numbers a strip has: more than a View has room for in a line is
/// not seen.
const STRIP_MOST: usize = 1024;
/// How far from a place its lowest and highest are looked for (the shader's
/// own reach).
const NEAR: usize = 8;
/// Where there is no number.
const NONE: u16 = u16::MAX;

/// One line as the shader has it: a texel for each place along, every one as
/// far from the next. In the first row how high it is, from the lowest of its
/// kind to the highest, and how far along itself, two bytes each; in the second
/// how low and how high it is near there.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip {
    pub wide: u32,
    pub texels: Vec<u8>,
    /// How long the line is for how wide it is.
    pub long: f32,
}

pub fn strip(data: &ChartData, series: usize, case: usize) -> Strip {
    let line = &data.series[series].values[case];
    let (low, high) = data.series[series].ends();
    let much = if high > low { high - low } else { 1.0 };
    let points: Vec<(f64, Option<f64>)> = data
        .along
        .at
        .iter()
        .zip(line)
        .map(|(x, v)| (data.along.part(*x), v.map(|v| (v - low) / much)))
        .collect();
    let even = data.along.is_even() && points.len() <= STRIP_MOST;
    let at: Vec<Option<f64>> = if even {
        points.iter().map(|p| p.1).collect()
    } else {
        evenly(&points, STRIP_MOST)
    };
    let n = at.len();
    let mut long = vec![0.0f32; n];
    for i in 1..n {
        let step = match (at[i - 1], at[i]) {
            (Some(a), Some(b)) => (b - a) as f32 * FLAT,
            _ => 0.0,
        };
        long[i] = long[i - 1] + step.hypot(1.0 / (n - 1) as f32);
    }
    let all = long[n - 1];
    let whole = |v: f32, most: u16| (v.clamp(0.0, 1.0) * f32::from(most)).round() as u16;
    let mut texels = Vec::with_capacity(n * 8);
    for i in 0..n {
        let v = at[i].map_or(NONE, |v| whole(v as f32, NONE - 1));
        texels.extend(v.to_be_bytes());
        texels.extend(whole(long[i] / all, u16::MAX).to_be_bytes());
    }
    for i in 0..n {
        let near = &at[i.saturating_sub(NEAR)..(i + NEAR + 1).min(n)];
        let ends = near
            .iter()
            .flatten()
            .fold((1.0, 0.0), |(a, b): (f64, f64), v| (a.min(*v), b.max(*v)));
        let (a, b) = (
            (ends.0 * 255.0).floor() as u8,
            (ends.1 * 255.0).ceil() as u8,
        );
        texels.extend([a, b, 0, 255]);
    }
    Strip {
        wide: n as u32,
        texels,
        long: all,
    }
}

/// The line at `n` places as far from one another: the point there is of it
/// farthest from the last one where there are several, a point on its way
/// where there is none.
fn evenly(points: &[(f64, Option<f64>)], n: usize) -> Vec<Option<f64>> {
    let place = |i: usize| i as f64 / (n - 1) as f64;
    let half = 0.5 / (n - 1) as f64;
    let mut next = 0;
    let mut last: Option<f64> = None;
    (0..n)
        .map(|i| {
            let x = place(i);
            let first = next;
            while next < points.len() && points[next].0 <= x + half {
                next += 1;
            }
            let here = &points[first..next];
            let far = |v: f64| (v - last.unwrap_or(v)).abs();
            let v = if here.is_empty() {
                let (a, b) = (points[first - 1], points[first.min(points.len() - 1)]);
                let way = if b.0 > a.0 {
                    (x - a.0) / (b.0 - a.0)
                } else {
                    0.0
                };
                a.1.zip(b.1).map(|(a, b)| a + (b - a) * way)
            } else {
                let there = here.iter().filter_map(|p| p.1);
                there.max_by(|a, b| far(*a).total_cmp(&far(*b)))
            };
            last = v.or(last);
            v
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ChartData {
        let years: Vec<i32> = (1900..=2100).collect();
        let hill = |top: f64, at: f64| -> Vec<f64> {
            let v = |y: &i32| top * (-((f64::from(*y) - at) / 60.0).powi(2)).exp();
            years.iter().map(v).collect()
        };
        let fall = |from: f64| -> Vec<f64> {
            let v = |y: &i32| from / (1.0 + ((f64::from(*y) - 2030.0) / 18.0).exp());
            years.iter().map(v).collect()
        };
        let series = |id: &str, name: &str, unit: &str, most: f64, a: Vec<f64>, b: Vec<f64>| serde_json::json!({"id": id, "label": name, "unit": unit, "axisMin": 0, "axisMax": most, "values": {"bau": a, "two": b}});
        let v = serde_json::json!({
            "title": "What if the world had twice the resources?",
            "onAirLabel": "Model scenario, not a forecast",
            "sourceLine": "pyWorldX, a World3 computer model",
            "years": years,
            "scenarios": [{"id": "bau", "label": "Business as usual"}, {"id": "two", "label": "Double the resources"}],
            "series": [
                series("population", "World population", "billions of people", 12.0, hill(8.3, 2028.0), hill(9.9, 2050.0)),
                series("industry", "Industry output", "trillions of model dollars a year", 6.0, hill(3.2, 2023.0), hill(5.5, 2044.0)),
                series("left", "Resources left", "business as usual starts at 100", 200.0, fall(100.0), fall(200.0)),
                series("pollution", "Long-lasting pollution", "times the 1970 level", 4.0, hill(2.9, 2034.0), hill(3.5, 2057.0)),
            ],
        });
        ChartData::from_json(&v.to_string()).unwrap()
    }

    fn shape(data: &ChartData, combined: bool, rect: [f32; 4]) -> Shape {
        let way = Way {
            combined,
            shown: None,
        };
        Shape::of(data, &way, rect, None)
    }

    const ALL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    const BOX: [f32; 4] = [0.6, 0.15, 0.36, 0.55];

    fn words(plan: &Plan) -> Vec<(&str, [f32; 4], f32)> {
        plan.items
            .iter()
            .filter_map(|i| match i {
                Item::Words { text, at, size, .. } => Some((text.as_str(), *at, *size)),
                Item::Fill { .. } => None,
            })
            .collect()
    }

    #[test]
    fn what_a_chart_is_asked_for_is_read_part_by_part() {
        let read = |v| Named::read(&v);
        let mut a = read(serde_json::json!({"look": "combined"})).unwrap();
        a.merge(&read(serde_json::json!({"lines": ["left"]})).unwrap());
        let way = a.on(&Way::default());
        assert_eq!(
            (way.combined, way.shown),
            (true, Some(vec!["left".to_string()]))
        );
        a.merge(&read(serde_json::json!({"lines": null})).unwrap());
        assert_eq!(a.on(&Way::default()).shown, None);
        for bad in [
            serde_json::json!({"look": "pie"}),
            serde_json::json!({"lines": []}),
            serde_json::json!({"lines": [1]}),
            serde_json::json!({"color": "#fff"}),
            serde_json::json!(true),
        ] {
            assert!(read(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn of_lines_the_file_does_not_have_all_are_shown() {
        let data = sample();
        let way = |ids: &[&str]| Way {
            combined: false,
            shown: Some(ids.iter().map(|s| s.to_string()).collect()),
        };
        assert_eq!(
            Shape::of(&data, &way(&["industry", "left"]), ALL, None).shown,
            0b0110
        );
        assert_eq!(Shape::of(&data, &way(&["other"]), ALL, None).shown, 0b1111);
    }

    #[test]
    fn nothing_is_out_of_its_box_and_no_words_are_over_others() {
        let data = sample();
        for combined in [false, true] {
            for rect in [ALL, BOX, [0.0, 0.0, 0.5, 1.0], [0.1, 0.1, 0.3, 0.3]] {
                for bits in [0b1111u16, 0b0011, 0b0100] {
                    let shape = Shape {
                        shown: bits,
                        ..shape(&data, combined, rect)
                    };
                    let plan = Plan::of(&data, &shape);
                    let (w, h) = (plan.wide as f32, plan.high as f32);
                    let said = words(&plan);
                    for (text, [x, y, bw, bh], _) in &said {
                        let inside = *x >= -1.0
                            && *y >= -1.0
                            && x + bw <= w + 24.0
                            && y + bh <= plan.deep as f32 + 2.0;
                        assert!(
                            inside,
                            "{combined} {rect:?} {bits:b}: {text} at {:?} of {w}x{h}",
                            [x, y, bw, bh]
                        );
                    }
                    for l in &plan.lines {
                        let [x, y, lw, lh] = l.place;
                        assert!(
                            x > 0.0 && y > 0.0 && x + lw < 1.0 && y + lh < 1.0,
                            "{combined} {rect:?} {bits:b}: {:?}",
                            l.place
                        );
                    }
                    assert_eq!(plan.lines.len(), 2 * bits.count_ones() as usize);
                    let foot = said
                        .iter()
                        .find(|s| s.0.starts_with("Model scenario, not a forecast."));
                    let foot = foot.expect("what must stand under it does").1[1];
                    let lowest = plan
                        .lines
                        .iter()
                        .map(|l| (l.place[1] + l.place[3]) * h)
                        .fold(0.0, f32::max);
                    assert!(
                        foot > lowest,
                        "{combined} {rect:?} {bits:b}: under its lines"
                    );
                }
            }
        }
    }

    #[test]
    fn panels_say_what_they_are_in_letters_of_one_size() {
        let data = sample();
        for rect in [ALL, BOX] {
            let plan = Plan::of(&data, &shape(&data, false, rect));
            let size = |of: &str| {
                let is = |i: &&Item| matches!(i, Item::Words { text, .. } if text == of);
                match plan.items.iter().find(is) {
                    Some(Item::Words { size, .. }) => *size,
                    _ => panic!("{of} is not said"),
                }
            };
            let names: Vec<f32> = data.series.iter().map(|s| size(&s.name)).collect();
            let units: Vec<f32> = data.series.iter().map(|s| size(&s.unit)).collect();
            assert!(names.iter().all(|n| *n == names[0]), "{names:?}");
            assert!(units.iter().all(|n| *n == units[0]), "{units:?}");
            assert!(names[0] > units[0]);
        }
    }

    #[test]
    fn what_must_be_read_is_not_where_a_ticker_goes() {
        let data = sample();
        for combined in [false, true] {
            for rect in [ALL, [0.5, 0.5, 0.5, 0.5]] {
                let plan = Plan::of(&data, &shape(&data, combined, rect));
                let foot = |(says, at, _): &(&str, [f32; 4], f32)| {
                    let low = rect[1] + (at[1] + at[3]) / plan.high as f32 * rect[3];
                    says.starts_with("Model scenario").then_some(low)
                };
                let low = words(&plan).iter().find_map(foot).unwrap();
                assert!(low < 1.0 - FOOT, "{low} in {rect:?}");
            }
            // Nor, over the whole screen, where a clock and a logo are.
            let plan = Plan::of(&data, &shape(&data, combined, ALL));
            let said = words(&plan);
            let first = said.iter().map(|(_, at, _)| at[1]);
            let high = first.fold(f32::MAX, f32::min) / plan.high as f32;
            assert!((HEAD..0.15).contains(&high), "{high}");
        }
    }

    #[test]
    fn two_lines_that_are_highest_at_the_same_place_have_one_dot() {
        let of = |b: &str| {
            let text = format!(
                r#"{{"x": [2000, 2010, 2020], "scenarios": [{{"id": "a", "label": "A"}}, {{"id": "b", "label": "B"}}],
                  "series": [{{"id": "s", "label": "S", "values": {{"a": [0, 9, 0], "b": {b}}}}}]}}"#
            );
            let data = ChartData::from_json(&text).unwrap();
            let plan = Plan::of(&data, &shape(&data, false, ALL));
            plan.dots.iter().map(|d| d.case).collect::<Vec<_>>()
        };
        // That of the line that is over the other.
        assert_eq!(of("[1, 9, 5]"), [0]);
        // As far along, and not as high: both are there.
        assert_eq!(of("[1, 6, 1]").len(), 2);
    }

    #[test]
    fn whatever_the_numbers_are_it_is_laid_out() {
        let all = [0.0, 1e-9, 1.0, 1.000001, -3.0, 1e15, -1e15];
        for a in all {
            for b in all {
                for rect in [ALL, [0.9, 0.9, 0.1, 0.1], [0.0, 0.0, 1e-4, 1.0], [0.0; 4]] {
                    let text = format!(
                        r#"{{"x": [{a:e}, 7], "series": [
                          {{"id": "s", "label": "S", "axisMin": {a:e}, "axisMax": {b:e}, "values": [{a:e}, {b:e}]}},
                          {{"id": "t", "label": "T", "unit": "t", "values": [null, {b:e}]}}]}}"#
                    );
                    let data = ChartData::from_json(&text).unwrap();
                    for combined in [false, true] {
                        let plan = Plan::of(&data, &shape(&data, combined, rect));
                        let there = |l: &Line| l.place.iter().all(|v| v.is_finite());
                        assert!(
                            plan.lines.iter().all(there),
                            "{text} {rect:?}: {:?}",
                            plan.lines
                        );
                        assert!(plan.items.len() < 60);
                    }
                    for (s, _) in data.series.iter().enumerate() {
                        assert!(strip(&data, s, 0).long.is_finite());
                    }
                }
            }
        }
    }

    #[test]
    fn panels_have_their_own_numbers_and_a_dot_where_each_line_is_highest() {
        let data = sample();
        let plan = Plan::of(&data, &shape(&data, false, ALL));
        let said: Vec<&str> = words(&plan).into_iter().map(|w| w.0).collect();
        for word in [
            "World population",
            "billions of people",
            "12",
            "200",
            "1950",
            "2028",
            "2050",
            "Business as usual",
        ] {
            assert!(said.contains(&word), "{word} in {said:?}");
        }
        assert_eq!(plan.dots.len(), 8);
        // Two by two, and the first case over the other.
        let [a, b] = [plan.lines[0], plan.lines[1]];
        assert_eq!([a.case, b.case], [1, 0]);
        assert_eq!((a.color, b.color), (color(false, 0), color(false, 1)));
        let left: Vec<bool> = plan.lines.iter().map(|l| l.place[0] < 0.5).collect();
        assert_eq!(left, [true, true, false, false, true, true, false, false]);
        // With a heading over it, it does not say again what it is about.
        let titled = Plan::of(
            &data,
            &Shape {
                titled: true,
                ..shape(&data, false, ALL)
            },
        );
        assert!(!words(&titled).iter().any(|w| w.0.starts_with("What if")));
    }

    #[test]
    fn combined_each_line_is_in_parts_of_its_highest_and_a_case_in_pieces() {
        let data = sample();
        let plan = Plan::of(&data, &shape(&data, true, ALL));
        let said: Vec<&str> = words(&plan).into_iter().map(|w| w.0).collect();
        assert!(said.contains(&"100%") && said.contains(&"25"), "{said:?}");
        assert!(said
            .iter()
            .any(|w| w.starts_with("Each line is shown as a percentage")));
        // All the highest numbers are on one height.
        let tops: Vec<f32> = plan.lines.iter().map(|l| l.place[1]).collect();
        assert!(tops.iter().all(|t| (t - tops[0]).abs() < 1e-4), "{tops:?}");
        assert!(plan.lines.iter().all(|l| (l.case == 0) == (l.on < 1.0)));
        assert_eq!(
            plan.lines[1].color,
            color(false, 1),
            "a line has its own colour"
        );
        assert!(plan.dots.is_empty());
        // Of one thing, they stand on one axis as they are.
        let one =
            ChartData::from_csv("year,A (votes),B (votes)\n2000,10,20\n2001,30,40\n").unwrap();
        let plan = Plan::of(&one, &shape(&one, true, ALL));
        let said: Vec<&str> = words(&plan).into_iter().map(|w| w.0).collect();
        assert!(
            said.contains(&"votes") && !said.contains(&"100%"),
            "{said:?}"
        );
        assert!(plan.lines[0].place[3] < plan.lines[1].place[3] + 1e-6);
    }

    #[test]
    fn on_its_way_each_line_goes_from_its_panel_to_the_axis() {
        let data = sample();
        let (a, b) = (shape(&data, false, BOX), shape(&data, true, ALL));
        let drawn = |s: Seen| s.drawn(|s| Arc::new(Plan::of(&data, s)));
        let seen = |p| Seen {
            from: a,
            to: b,
            part: p,
        };
        let [start, half, end] = [seen(0.0), seen(0.5), seen(1.0)].map(drawn);
        let there = drawn(Seen::there(b));
        assert_eq!(end, there);
        assert_eq!(half.lines.len(), 8);
        // Where it is seen in the frame, at each time.
        let on = |d: &Drawn, p: f32| {
            let l = d
                .lines
                .iter()
                .find(|l| (l.series, l.case) == (3, 1))
                .unwrap();
            part_of(each(a.rect, b.rect, p), l.place)
        };
        let (s, h, e) = (on(&start, 0.0), on(&half, 0.5), on(&end, 1.0));
        for i in 0..4 {
            assert!(
                (h[i] - (s[i] + e[i]) / 2.0).abs() < 1e-4,
                "{i}: {s:?} {h:?} {e:?}"
            );
        }
        assert_eq!((start.sheets[0].2, start.sheets[1].2), (1.0, 0.0));
        assert_eq!((half.sheets[0].2, half.sheets[1].2), (0.0, 0.0));
    }

    #[test]
    fn it_turns_round_where_it_is() {
        let data = sample();
        let (a, b) = (shape(&data, false, BOX), shape(&data, true, ALL));
        let there = |s| Some(Seen::there(s));
        let out = Seen::between(there(a), there(b), 0.3).unwrap();
        assert_eq!((out.from, out.to, out.part), (a, b, 0.3));
        // Back from there: it begins at the same place, and ends at the first.
        let back = |p| Seen::between(Some(out), there(a), p).unwrap();
        assert_eq!((back(0.0).from, back(0.0).to), (b, a));
        assert!((back(0.0).part - 0.7).abs() < 1e-6 && back(1.0).part == 1.0);
        // On, when it is asked for the same again.
        let on = |p| Seen::between(Some(out), there(b), p).unwrap();
        assert!((on(0.0).part - 0.3).abs() < 1e-6 && on(1.0).part == 1.0);
    }

    #[test]
    fn a_line_as_the_shader_has_it() {
        let data = sample();
        let s = strip(&data, 0, 1);
        assert_eq!((s.wide, s.texels.len()), (201, 201 * 8));
        let v = |i: usize| u16::from_be_bytes([s.texels[4 * i], s.texels[4 * i + 1]]);
        // Its highest is the highest of its kind, at 2050.
        assert_eq!(v(150), NONE - 1);
        let at = |i: usize| {
            let far = [s.texels[4 * i + 2], s.texels[4 * i + 3]];
            u16::from_be_bytes(far)
        };
        assert!((1..201).all(|i| at(i) > at(i - 1)) && at(200) == u16::MAX);
        assert!(s.long > 1.0 && s.long < 1.5, "{}", s.long);
        for i in 0..201 {
            let ends = &s.texels[4 * (201 + i)..];
            let v = f32::from(v(i)) / 65534.0 * 255.0;
            assert!(f32::from(ends[0]) <= v && v <= f32::from(ends[1]));
        }
    }

    #[test]
    fn a_line_with_too_many_points_keeps_its_peaks_and_one_with_a_gap_its_gap() {
        let mut rows = String::from("x,a\n");
        for i in 0..9000 {
            rows += &format!("{i},{}\n", if i == 4321 { 100 } else { i % 2 });
        }
        let s = strip(&ChartData::from_csv(&rows).unwrap(), 0, 0);
        assert_eq!(s.wide as usize, STRIP_MOST);
        let v = |s: &Strip, i: usize| u16::from_be_bytes([s.texels[4 * i], s.texels[4 * i + 1]]);
        assert_eq!((0..STRIP_MOST).filter(|i| v(&s, *i) == NONE - 1).count(), 1);
        let gap = ChartData::from_csv("x,a\n0,1\n1,\n2,3\n3,4\n").unwrap();
        let s = strip(&gap, 0, 0);
        assert_eq!((v(&s, 0), v(&s, 1), v(&s, 3)), (0, NONE, NONE - 1));
        // Not as far from one another: what is between is on its way.
        let far = ChartData::from_csv("x,a\n0,0\n1,10\n10,10\n").unwrap();
        let s = strip(&far, 0, 0);
        let early = f32::from(v(&s, STRIP_MOST / 20)) / 65534.0;
        assert!((early - 0.5).abs() < 0.02, "{early}");
    }
}
