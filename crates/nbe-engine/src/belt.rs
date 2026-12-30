//! What a ticker has on (§6.5, §16.7a, v0.4.46 row 71): its items, one after
//! another on a belt that goes by behind its box, or one at a time.
//!
//! A ticker was one picture of all its words, twice. More than a few headlines
//! did not fit into a picture, and any change of them began it anew in the
//! middle of a word. Here each item is a picture of its own, made shortly
//! before it comes on and let go when it has gone by. A list that changes is
//! taken up behind what is on: no word that a viewer is reading moves or goes,
//! unless the operator took that very item out.
//!
//! Nothing here draws or waits. A picture that is not made yet is asked for,
//! and joins the belt past the box's edge.

use crate::text::{Face, TextSpec};
use std::collections::VecDeque;
use std::sync::Arc;

/// One thing a ticker says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What it is known by over a change of the list; its words when it came
    /// with no id.
    pub id: String,
    pub text: String,
    /// It has a red BREAKING before it.
    pub breaking: bool,
}

impl Item {
    pub fn plain(text: &str) -> Self {
        let text = as_much(text);
        Self {
            id: text.to_string(),
            text: text.to_string(),
            breaking: false,
        }
    }
}

/// How the items come: all in a row that goes by, or one, then the next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Way {
    #[default]
    Scroll,
    Flip,
}

/// What the control plane says of the ticker. It says the items as they are to
/// go: whose they are, and which are left out, is its own affair (§5.9.1).
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    /// None: each ticker shows the words the show gives it.
    pub items: Arc<[Item]>,
    /// Goes up when what is on and no longer in the list is to go at once.
    pub at_once: u64,
    /// Pixels a frame; none: the show's own.
    pub speed: Option<f32>,
    pub paused: bool,
    pub way: Way,
    /// Where the items are from, for the render node's report.
    pub source: String,
}

impl Default for Told {
    fn default() -> Self {
        Self {
            items: Arc::new([]),
            at_once: 0,
            speed: None,
            paused: false,
            way: Way::Scroll,
            source: "manual".into(),
        }
    }
}

/// A made picture of some words, and how wide the words are in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip<T> {
    pub tex: T,
    pub wide: f32,
    /// How much of the picture's width the words are.
    pub part: f32,
}

/// Something to draw, in pixels of the box.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen<T> {
    pub at: [f32; 4],
    pub what: What<T>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What<T> {
    /// A picture, and the part of it that is in the box.
    Words { tex: T, uv: [f32; 4] },
    /// A colour with round corners; `whole` is its place, the box aside.
    Fill {
        color: [f32; 4],
        whole: [f32; 4],
        round: f32,
    },
}

/// A ticker's box, and its letters' colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub wide: f32,
    pub high: f32,
    pub color: [f32; 4],
}

impl Band {
    /// That of a box in parts of a View `size` pixels large.
    pub fn of(rect: [f32; 4], color: [f32; 4], size: [u32; 2]) -> Self {
        let px = |part: f32, of: u32| (part * of as f32).round().max(8.0);
        Self {
            wide: px(rect[2], size[0]),
            high: px(rect[3], size[1]),
            color,
        }
    }
}

/// No picture holds more letters than this: a longer text is several, cut
/// between words.
const LETTERS: usize = 120;
/// And no item has more pictures: what a show brings may be a book. What is
/// after them is not said.
const PARTS: usize = 16;
/// The most items there are on it, whatever their size.
const ON_IT: usize = 256;
/// The fastest it goes, in pixels a frame.
pub const FASTEST: f32 = 64.0;
/// The most pixels a letter takes for its size, and the widest picture asked
/// for. A line of the widest letters is smaller rather than none.
const LETTER_MOST: f32 = 1.05;
const WIDE_MOST: f32 = 8000.0;
/// The letters' size for the box's height.
const SIZE: f32 = 0.72;
/// Between two items, on either side of the dot; between the showings of one
/// that is alone; between two pictures of one text. For the letters' size.
const APART: f32 = 0.95;
const ALONE: f32 = 2.2;
const SPACE: f32 = 0.26;
/// The dot's size, for the letters'.
const DOT: f32 = 0.24;
/// The word before what is breaking: its size and its room for the box's height.
const BREAKING: &str = "BREAKING";
const CHIP_SIZE: f32 = 0.46;
const CHIP_HIGH: f32 = 0.72;
const CHIP_RED: [f32; 4] = [0.80, 0.05, 0.09, 1.0];
/// A ticker that was off the air this many frames goes on where it was: what
/// nobody saw has not gone by.
const UNSEEN: u64 = 60;
/// How long one item is there before the next, in seconds: at the least, and
/// for each of its letters; and how long the change takes.
const READ_LEAST: f32 = 3.5;
const READ_EACH: f32 = 0.055;
const TURN: f32 = 0.4;
/// One that is wider than the box stands still this long before and after it
/// goes by.
const STILL: f32 = 1.4;

/// The words of one picture.
fn strip_of(words: &str, band: Band) -> TextSpec {
    let letters = words.chars().count().max(1) as f32;
    TextSpec {
        text: words.to_string(),
        size_px: (band.high * SIZE).min(WIDE_MOST / (letters * LETTER_MOST)),
        color: band.color,
        width_px: 8,
        height_px: band.high as u32,
        grow_to_text: true,
        face: Face::Show,
    }
}

fn chip_of(band: Band) -> TextSpec {
    let size_px = band.high * CHIP_SIZE;
    TextSpec {
        text: BREAKING.into(),
        size_px,
        color: [1.0; 4],
        width_px: 8,
        height_px: (size_px * 1.25).ceil().max(8.0) as u32,
        grow_to_text: true,
        face: Face::House {
            weight: 800,
            own: false,
        },
    }
}

/// As much of a text as can be said. Nothing here goes through more of it.
fn as_much(text: &str) -> &str {
    let end = text.char_indices().nth(PARTS * (LETTERS + 1));
    end.map_or(text, |(at, _)| &text[..at])
}

/// `text` in as many parts as it needs, cut between words where it has any.
fn parts_of(text: &str) -> Vec<String> {
    let text = as_much(text);
    let mut parts: Vec<String> = Vec::new();
    let mut now = String::new();
    let mut letters = 0;
    for word in text.split_whitespace() {
        let n = word.chars().count();
        if letters > 0 && letters + 1 + n > LETTERS {
            parts.push(std::mem::take(&mut now));
            letters = 0;
        }
        if letters > 0 {
            now.push(' ');
            letters += 1;
        }
        for c in word.chars() {
            if letters == LETTERS {
                parts.push(std::mem::take(&mut now));
                letters = 0;
            }
            now.push(c);
            letters += 1;
        }
    }
    parts.push(now);
    parts.retain(|p| !p.is_empty());
    parts.truncate(PARTS);
    parts
}

/// The pictures the first items need, as many as fill the box: what a command
/// has made before it is answered, so that they are there when they are due.
pub fn first(items: &[Item], band: Band) -> Vec<TextSpec> {
    let mut specs: Vec<TextSpec> = Vec::new();
    let mut wide = 0.0;
    for item in items {
        if wide > band.wide {
            break;
        }
        if item.breaking {
            specs.push(chip_of(band));
        }
        for part in parts_of(&item.text) {
            // A letter is about half as wide as it is high.
            wide += part.chars().count() as f32 * band.high * SIZE * 0.4;
            specs.push(strip_of(&part, band));
        }
    }
    specs.dedup();
    specs
}

/// Whether text is read from the right, by its first letter that says so.
fn from_the_right(text: &str) -> bool {
    let is = |c: char| matches!(c as u32, 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfefe | 0x1_0800..=0x1_0fff | 0x1_e800..=0x1_efff);
    text.chars().find(|c| c.is_alphabetic()).is_some_and(is)
}

/// An item laid out: its pictures by their places from its own start.
#[derive(Debug, Clone)]
struct Piece<T> {
    item: Item,
    x: f64,
    /// What it takes on the belt, and what of that is its own.
    takes: f64,
    wide: f32,
    laid: Vec<Laid<T>>,
}

#[derive(Debug, Clone)]
enum Laid<T> {
    Words {
        spec: TextSpec,
        strip: Strip<T>,
        at: [f32; 4],
    },
    Fill {
        color: [f32; 4],
        at: [f32; 4],
        round: f32,
    },
}

/// One ticker's belt.
#[derive(Debug, Clone)]
pub struct Belt<T> {
    items: Arc<[Item]>,
    at_once: u64,
    way: Way,
    /// Which of the items comes next, and those that are new and come before it.
    next: usize,
    new: VecDeque<Item>,
    /// What is on the belt, and where on it the box begins.
    line: VecDeque<Piece<T>>,
    x: f64,
    /// Something has been on it since it was begun. What comes on then comes
    /// from the edge, though the box may have run empty.
    begun: bool,
    /// One at a time: the one there is, the one that goes, and for how many
    /// frames the first has been there.
    now: Option<Piece<T>>,
    gone: Option<Piece<T>>,
    there: f64,
    /// Pictures of the one that comes next, handed out and not on yet: whoever
    /// made them has them no more.
    held: Vec<(TextSpec, Strip<T>)>,
    /// It is read from the right, and goes the other way.
    mirrored: bool,
    /// The frame it was last moved at.
    at: Option<u64>,
}

impl<T: Clone> Default for Belt<T> {
    fn default() -> Self {
        Self {
            items: Arc::new([]),
            at_once: 0,
            way: Way::Scroll,
            next: 0,
            new: VecDeque::new(),
            line: VecDeque::new(),
            x: 0.0,
            begun: false,
            now: None,
            gone: None,
            there: 0.0,
            held: Vec::new(),
            mirrored: false,
            at: None,
        }
    }
}

/// When it is, for a belt.
#[derive(Debug, Clone, Copy)]
pub struct Time {
    pub frame: u64,
    /// Frames a second.
    pub rate: u32,
    /// Pixels a frame, when nothing else is said.
    pub speed: f32,
}

impl<T: Clone> Belt<T> {
    /// Whether nothing is on it yet.
    pub fn is_empty(&self) -> bool {
        self.line.is_empty() && self.now.is_none()
    }

    /// What is in the box at this frame. `items` is what `told` has, or the
    /// show's own words for it. `make` hands over the picture of some
    /// words, once, or asks for it.
    pub fn show(
        &mut self,
        told: &Told,
        items: &Arc<[Item]>,
        band: Band,
        time: Time,
        make: &mut dyn FnMut(&TextSpec) -> Made<Strip<T>>,
    ) -> Vec<Seen<T>> {
        self.take_in(told, items, band);
        // The show's own is anything a file can hold.
        let sane = |s: &f32| s.is_finite();
        let speed = told.speed.or(Some(time.speed)).filter(sane);
        let speed = f64::from(speed.unwrap_or(0.0).clamp(0.0, FASTEST));
        let gone_by = self.at.map_or(0, |at| time.frame.saturating_sub(at));
        let gone_by = if gone_by > UNSEEN { 0 } else { gone_by } as f64;
        self.at = Some(time.frame);
        match self.way {
            Way::Scroll => {
                if !told.paused {
                    self.x += gone_by * speed;
                }
                self.fill(band, make);
                self.row(band)
            }
            Way::Flip => {
                let turn = f64::from(TURN) * f64::from(time.rate);
                // One that is on its way is there first.
                if !told.paused || self.there < turn {
                    self.there += gone_by;
                }
                self.flip(band, time, speed, make);
                self.one(band, time, speed)
            }
        }
    }

    /// The items on it now, those that can be seen.
    fn on(&self, band: Band) -> Vec<&Item> {
        let edge = self.x + f64::from(band.wide);
        let on = self.line.iter().filter(|p| p.x < edge);
        on.chain(&self.now).map(|p| &p.item).collect()
    }

    /// Takes up a list that is not the one it has.
    fn take_in(&mut self, told: &Told, items: &Arc<[Item]>, band: Band) {
        let other = !Arc::ptr_eq(&self.items, items) && self.items != *items;
        let at_once = self.at_once != told.at_once;
        if !other && !at_once && self.way == told.way {
            return;
        }
        let there = |i: &Item| items.iter().any(|o| o == i);
        let on = self.on(band);
        // Where it goes on: after the last that is on, by the list there was,
        // with the first of those that the new one has too.
        let from = |i: &Item| self.items.iter().position(|o| o.id == i.id);
        let next_after = |start: usize| {
            let n = self.items.len();
            (0..n)
                .map(|k| &self.items[(start + k) % n])
                .find_map(|was| items.iter().position(|o| o.id == was.id))
        };
        let cut = told.way != self.way || (at_once && !on.iter().all(|i| there(i)));
        let next = if cut {
            // The first that is on and stays is the first again.
            on.first().and_then(|i| from(i)).and_then(next_after)
        } else {
            on.last()
                .and_then(|i| from(i))
                .and_then(|i| next_after(i + 1))
        };
        // What was not there before comes first of all.
        let known = |i: &Item| self.items.iter().any(|o| o.id == i.id);
        let new = match self.items.is_empty() || at_once {
            true => VecDeque::new(),
            false => items.iter().filter(|i| !known(i)).cloned().collect(),
        };
        let edge = self.x + f64::from(band.wide);
        self.held.clear();
        self.new = new;
        self.next = next.unwrap_or(0);
        self.items = items.clone();
        self.at_once = told.at_once;
        self.way = told.way;
        if cut || items.is_empty() {
            self.line.clear();
            self.begun = false;
            (self.now, self.gone, self.there) = (None, None, 0.0);
        } else {
            self.line.retain(|p| p.x < edge);
        }
        if self.is_empty() {
            let right = items.iter().filter(|i| from_the_right(&i.text)).count();
            self.mirrored = right * 2 > items.len();
        }
    }

    fn coming(&self) -> Option<&Item> {
        self.new.front().or_else(|| self.items.get(self.next))
    }

    fn went(&mut self) {
        self.held.clear();
        if self.new.pop_front().is_none() && !self.items.is_empty() {
            self.next = (self.next + 1) % self.items.len();
        }
    }

    /// Lets go of what has gone by, and puts on what comes, as far as the box
    /// is wide beyond its edge: there it is made before it is seen.
    fn fill(&mut self, band: Band, make: &mut dyn FnMut(&TextSpec) -> Made<Strip<T>>) {
        while self.line.front().is_some_and(|p| p.x + p.takes <= self.x) {
            self.line.pop_front();
        }
        let edge = self.x + f64::from(band.wide);
        // One pass over the list at the most: none of them may have a picture.
        let mut left = self.items.len() + self.new.len();
        let begins = !self.begun;
        while left > 0 {
            let end = self.line.back().map_or(self.x, |p| p.x + p.takes);
            if end > edge + f64::from(band.wide) || self.line.len() >= ON_IT {
                break;
            }
            let Some(item) = self.coming().cloned() else {
                break;
            };
            let alone = self.items.len() == 1 && !self.new.iter().any(|n| *n != item);
            match self.lay(&item, band, Some(alone), make) {
                Made::Yes(mut piece) => {
                    // One that comes late does not appear among what is read.
                    let late = !begins && end < edge;
                    piece.x = if late { edge.ceil() } else { end };
                    self.line.push_back(piece);
                    self.begun = true;
                    self.went();
                    left = self.items.len();
                }
                Made::Never => {
                    self.went();
                    left -= 1;
                }
                Made::NotYet => break,
            }
        }
    }

    /// One item's pictures, side by side; for a row (`Some`) with what is after
    /// it, which depends on whether it is `alone`.
    fn lay(
        &mut self,
        item: &Item,
        band: Band,
        row: Option<bool>,
        make: &mut dyn FnMut(&TextSpec) -> Made<Strip<T>>,
    ) -> Made<Piece<T>> {
        let size = band.high * SIZE;
        let mut laid = Vec::new();
        let mut x = 0.0_f32;
        // One that is there has its pictures already.
        let (line, now, gone, held) = (&self.line, &self.now, &self.gone, &mut self.held);
        let mut have = |spec: &TextSpec| {
            let all = line.iter().chain(now).chain(gone).flat_map(|p| &p.laid);
            let on = all.filter_map(|l| match l {
                Laid::Words { spec, strip, .. } => Some((spec, strip)),
                Laid::Fill { .. } => None,
            });
            let mut there = on.chain(held.iter().map(|(spec, strip)| (spec, strip)));
            if let Some((_, strip)) = there.find(|(s, _)| *s == spec) {
                return Made::Yes(strip.clone());
            }
            let made = make(spec);
            if let Made::Yes(strip) = &made {
                held.push((spec.clone(), strip.clone()));
            }
            made
        };
        let mut late = false;
        if item.breaking {
            let spec = chip_of(band);
            match have(&spec) {
                Made::Yes(strip) => {
                    let (high, pad) = (band.high * CHIP_HIGH, band.high * 0.2);
                    let wide = strip.wide + 2.0 * pad;
                    laid.push(Laid::Fill {
                        color: CHIP_RED,
                        at: [0.0, (band.high - high) / 2.0, wide.ceil(), high],
                        round: band.high * 0.08,
                    });
                    let h = spec.height_px as f32;
                    let at = [pad.round(), ((band.high - h) / 2.0).round(), strip.wide, h];
                    laid.push(Laid::Words { spec, strip, at });
                    x = (wide + size * 0.4).ceil();
                }
                Made::NotYet => late = true,
                Made::Never => {}
            }
        }
        let mut said = false;
        for part in parts_of(&item.text) {
            let spec = strip_of(&part, band);
            match have(&spec) {
                Made::Yes(strip) => {
                    if said {
                        x += (size * SPACE).round();
                    }
                    let (wide, high) = (strip.wide, spec.height_px as f32);
                    let at = [x, 0.0, wide, high];
                    laid.push(Laid::Words { spec, strip, at });
                    x += wide.ceil();
                    said = true;
                }
                // The rest is asked for too.
                Made::NotYet => late = true,
                Made::Never => {}
            }
        }
        if late {
            return Made::NotYet;
        }
        if !said {
            return Made::Never;
        }
        let wide = x;
        match row {
            Some(true) => x += (size * ALONE).round(),
            Some(false) => {
                let (apart, dot) = ((size * APART).round(), (size * DOT).round().max(2.0));
                laid.push(Laid::Fill {
                    color: band.color,
                    at: [x + apart, ((band.high - dot) / 2.0).round(), dot, dot],
                    round: dot / 2.0,
                });
                x += 2.0 * apart + dot;
            }
            None => {}
        }
        Made::Yes(Piece {
            item: item.clone(),
            x: 0.0,
            takes: f64::from(x),
            wide,
            laid,
        })
    }

    fn row(&self, band: Band) -> Vec<Seen<T>> {
        let mut seen = Vec::new();
        for p in &self.line {
            let x = (p.x - self.x) as f32;
            if x >= band.wide {
                break;
            }
            self.put(p, [x, 0.0], band, &mut seen);
        }
        seen
    }

    /// How long one is there before the next, in frames.
    fn stays(p: &Piece<T>, band: Band, time: Time, speed: f64) -> f64 {
        let rate = f64::from(time.rate);
        let letters = p.item.text.chars().count() as f32;
        let read = f64::from((letters * READ_EACH + 1.0).max(READ_LEAST) + TURN) * rate;
        let over = f64::from(p.wide - band.wide);
        if over <= 0.0 {
            return read;
        }
        let goes = over / speed.max(1.0) + f64::from(2.0 * STILL + TURN) * rate;
        read.max(goes)
    }

    fn flip(
        &mut self,
        band: Band,
        time: Time,
        speed: f64,
        make: &mut dyn FnMut(&TextSpec) -> Made<Strip<T>>,
    ) {
        if self.there >= f64::from(TURN) * f64::from(time.rate) {
            self.gone = None;
        }
        let mut left = self.items.len() + self.new.len();
        while left > 0 {
            left -= 1;
            let Some(item) = self.coming().cloned() else {
                return;
            };
            // One that is alone and all there has nothing to make way for.
            let same = self.now.as_ref().is_some_and(|p| p.item == item);
            if same && self.now.as_ref().is_some_and(|p| p.wide <= band.wide) {
                return;
            }
            match self.lay(&item, band, None, make) {
                Made::NotYet => return,
                Made::Never => self.went(),
                Made::Yes(piece) => {
                    let due = |p: &Piece<T>| self.there >= Self::stays(p, band, time, speed);
                    if !self.now.as_ref().is_none_or(due) {
                        return;
                    }
                    self.gone = self.now.replace(piece);
                    // The first of all is there at once.
                    self.there = match self.gone {
                        Some(_) => 0.0,
                        None => f64::from(TURN) * f64::from(time.rate),
                    };
                    self.went();
                    return;
                }
            }
        }
    }

    fn one(&self, band: Band, time: Time, speed: f64) -> Vec<Seen<T>> {
        let mut seen = Vec::new();
        let rate = f64::from(time.rate);
        let over = |p: &Piece<T>| (p.wide - band.wide).max(0.0);
        let way = (self.there / (f64::from(TURN) * rate)).clamp(0.0, 1.0) as f32;
        let up = way * way * (3.0 - 2.0 * way);
        if let Some(p) = &self.gone {
            self.put(p, [-over(p), -up * band.high], band, &mut seen);
        }
        if let Some(p) = &self.now {
            let from = f64::from(TURN + STILL) * rate;
            let x = ((self.there - from).max(0.0) * speed).min(f64::from(over(p)));
            self.put(p, [-(x as f32), (1.0 - up) * band.high], band, &mut seen);
        }
        seen
    }

    /// What of a piece is in the box.
    fn put(&self, p: &Piece<T>, [dx, dy]: [f32; 2], band: Band, seen: &mut Vec<Seen<T>>) {
        for l in &p.laid {
            let (Laid::Words { at, .. } | Laid::Fill { at, .. }) = l;
            let [x, y, w, h] = [at[0] + dx, at[1] + dy, at[2], at[3]];
            let x = if self.mirrored { band.wide - x - w } else { x };
            let (l0, r0) = (x.max(0.0), (x + w).min(band.wide));
            let (t0, b0) = (y.max(0.0), (y + h).min(band.high));
            if l0 >= r0 || t0 >= b0 {
                continue;
            }
            let what = match l {
                Laid::Words { strip, .. } => What::Words {
                    tex: strip.tex.clone(),
                    uv: [
                        (l0 - x) / w * strip.part,
                        (t0 - y) / h,
                        (r0 - l0) / w * strip.part,
                        (b0 - t0) / h,
                    ],
                },
                Laid::Fill { color, round, .. } => What::Fill {
                    color: *color,
                    whole: [x, y, w, h],
                    round: *round,
                },
            };
            seen.push(Seen {
                at: [l0, t0, r0 - l0, b0 - t0],
                what,
            });
        }
    }
}

/// Whether there is one yet: a picture of some words, an item with all of its.
#[derive(Debug, Clone, PartialEq)]
pub enum Made<M> {
    Yes(M),
    /// It has been asked for.
    NotYet,
    /// There will be none.
    Never,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    const BAND: Band = Band {
        wide: 1000.0,
        high: 50.0,
        color: [1.0; 4],
    };

    /// Makes a picture `after` askings, 10 pixels a letter, and has it no more
    /// when it has given it.
    #[derive(Default)]
    struct Maker {
        after: u32,
        never: HashSet<String>,
        asked: HashMap<String, u32>,
        made: Vec<String>,
    }

    impl Maker {
        fn make(&mut self, spec: &TextSpec) -> Made<Strip<String>> {
            if self.never.contains(&spec.text) {
                return Made::Never;
            }
            let asked = self.asked.entry(spec.text.clone()).or_default();
            *asked += 1;
            if *asked <= self.after {
                return Made::NotYet;
            }
            *asked = 0;
            self.made.push(spec.text.clone());
            Made::Yes(Strip {
                tex: spec.text.clone(),
                wide: spec.text.chars().count() as f32 * 10.0,
                part: 1.0,
            })
        }
    }

    struct Desk {
        belt: Belt<String>,
        told: Told,
        maker: Maker,
        frame: u64,
    }

    impl Desk {
        fn with(texts: &[&str]) -> Self {
            let mut desk = Self {
                belt: Belt::default(),
                told: Told::default(),
                maker: Maker::default(),
                frame: 100,
            };
            desk.tell(texts, true);
            desk
        }

        fn tell(&mut self, texts: &[&str], at_once: bool) {
            self.told.items = texts.iter().map(|t| Item::plain(t)).collect();
            self.told.at_once += u64::from(at_once);
        }

        /// What is seen `frames` later: the words with the place of their left
        /// edge, those that stick out of the box included.
        fn after(&mut self, frames: u64) -> Vec<(String, i32)> {
            let mut seen = Vec::new();
            for _ in 0..frames.max(1) {
                self.frame += u64::from(frames > 0);
                let time = Time {
                    frame: self.frame,
                    rate: 30,
                    speed: 4.0,
                };
                let (told, maker) = (&self.told, &mut self.maker);
                let items = told.items.clone();
                seen = self
                    .belt
                    .show(told, &items, BAND, time, &mut |s| maker.make(s));
            }
            let words = seen.into_iter().filter_map(|s| match s.what {
                What::Words { tex, uv } => {
                    let wide = tex.chars().count() as f32 * 10.0;
                    Some((tex, (s.at[0] - uv[0] * wide).round() as i32))
                }
                What::Fill { .. } => None,
            });
            words.collect()
        }
    }

    fn texts(seen: &[(String, i32)]) -> Vec<&str> {
        seen.iter().map(|(t, _)| t.as_str()).collect()
    }

    /// `n` headlines of 30 letters: each takes 300 pixels and what is between.
    fn headlines(n: usize) -> Vec<String> {
        (0..n)
            .map(|i| format!("{i:03}{}", "x".repeat(27)))
            .collect()
    }

    fn all(list: &[String]) -> Vec<&str> {
        list.iter().map(String::as_str).collect()
    }

    #[test]
    fn a_long_list_goes_by_in_order_and_begins_again() {
        let list = headlines(40);
        let mut desk = Desk::with(&all(&list));
        let first = desk.after(0);
        assert_eq!(first[0], (list[0].clone(), 0));
        assert_eq!(texts(&first), all(&list[..3]));
        // It goes to the left by its speed, all of it together.
        let then = desk.after(10);
        for ((a, x), (b, y)) in first.iter().zip(&then) {
            assert_eq!((a, *x - 40), (b, *y));
        }
        // The dots between, and every one of them in turn.
        let mut came: Vec<String> = Vec::new();
        for _ in 0..4500 {
            for (t, _) in desk.after(1) {
                if came.last() != Some(&t) && !came.iter().rev().take(4).any(|c| *c == t) {
                    came.push(t);
                }
            }
        }
        assert!(came.len() > 41, "{} came", came.len());
        for (i, t) in came.iter().enumerate() {
            assert_eq!(*t, list[i % 40]);
        }
        // No more on it than it needs.
        assert!(desk.belt.line.len() < 9, "{}", desk.belt.line.len());
    }

    #[test]
    fn news_does_not_move_what_is_being_read() {
        let list = headlines(6);
        let mut desk = Desk::with(&all(&list));
        let before = desk.after(20);
        assert_eq!(texts(&before), all(&list[..3]));
        // The second is gone from the feed, and there is a new one.
        desk.tell(
            &["new", &list[0], &list[2], &list[3], &list[4], &list[5]],
            false,
        );
        let after = desk.after(0);
        assert_eq!(before, after);
        // What is new comes next, then the list from where it was.
        let mut came: Vec<String> = Vec::new();
        for _ in 0..700 {
            for (t, _) in desk.after(1) {
                if !came.contains(&t) {
                    came.push(t);
                }
            }
        }
        let want = [
            &list[0], &list[1], &list[2], "new", &list[3], &list[4], &list[5],
        ];
        assert_eq!(all(&came), want);
        // And its picture was not made before all was asked for again.
        assert_eq!(desk.maker.made.iter().filter(|m| *m == "new").count(), 1);
    }

    #[test]
    fn what_the_operator_takes_out_goes_at_once() {
        let list = headlines(5);
        let mut desk = Desk::with(&all(&list));
        desk.after(20);
        // One that is not on: nothing is to be seen of it.
        let was = desk.after(0);
        desk.tell(&all(&list[..4]), true);
        assert_eq!(desk.after(0), was);
        // One that is.
        desk.tell(&[&list[0], &list[2], &list[3]], true);
        let now = desk.after(0);
        assert_eq!(now[0], (list[0].clone(), 0), "the first that stays");
        assert_eq!(now[1].0, list[2]);
        // The one that was first.
        desk.tell(&[&list[2], &list[3]], true);
        assert_eq!(desk.after(0)[0], (list[2].clone(), 0));
        // And all of it.
        desk.tell(&[], true);
        assert!(desk.after(0).is_empty());
    }

    #[test]
    fn a_picture_that_is_late_joins_past_the_edge() {
        let mut desk = Desk::with(&["one", "two"]);
        assert!(desk.after(0).len() > 4);
        // The box is run through in 250 frames: at the second it is empty.
        for (askings, late) in [(100, "late"), (400, "later")] {
            desk.maker.after = askings;
            desk.tell(&["one", "two", late], false);
            let mut seen_at = None;
            for _ in 0..1500 {
                if let Some((_, x)) = desk.after(1).iter().find(|(t, _)| t == late) {
                    seen_at = Some(*x);
                    break;
                }
            }
            let x = seen_at.expect("it comes");
            assert!((990..=1000).contains(&x), "{late}: first seen at {x}");
        }
    }

    #[test]
    fn an_item_of_several_pictures_waits_for_all_and_loses_none() {
        // Two pictures and the word before them, each there after another time.
        let long = "word ".repeat(30);
        let mut desk = Desk::with(&[]);
        desk.maker.after = 3;
        desk.told.items = [Item {
            id: "a".into(),
            text: long.clone(),
            breaking: true,
        }]
        .into();
        desk.told.at_once += 1;
        assert!(desk.after(3).is_empty(), "nothing by halves");
        let seen = desk.after(1);
        assert_eq!(seen[0].0, BREAKING);
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert!(seen[1].1 > seen[0].1 + 80);
        assert_eq!(desk.maker.made.len(), 3, "{:?}", desk.maker.made);
        // It is alone: the same pictures go by again and again.
        desk.after(2000);
        assert_eq!(desk.maker.made.len(), 3);
    }

    #[test]
    fn what_has_no_picture_is_left_out() {
        let mut desk = Desk::with(&["one", "bad", "two"]);
        desk.maker.never.insert("bad".into());
        assert_eq!(texts(&desk.after(0))[..3], ["one", "two", "one"]);
        desk.tell(&["bad"], true);
        assert!(desk.after(5).is_empty());
        desk.told.way = Way::Flip;
        assert!(desk.after(5).is_empty());
    }

    #[test]
    fn it_stands_still_on_a_pause_and_goes_at_the_operators_speed() {
        let mut desk = Desk::with(&["one", "two"]);
        desk.after(5);
        desk.told.paused = true;
        let was = desk.after(1);
        assert_eq!(desk.after(50), was);
        desk.told.paused = false;
        desk.told.speed = Some(9.0);
        assert_eq!(desk.after(1)[0].1, was[0].1 - 9);
    }

    #[test]
    fn a_shows_own_speed_can_be_anything() {
        for speed in [f32::INFINITY, f32::NAN, -5.0, 1e30] {
            let mut desk = Desk::with(&["one", "two"]);
            let show = |desk: &mut Desk| {
                desk.frame += 1;
                let (frame, rate) = (desk.frame, 30);
                let (told, maker) = (&desk.told, &mut desk.maker);
                let items = told.items.clone();
                let time = Time { frame, rate, speed };
                let make = &mut |s: &TextSpec| maker.make(s);
                desk.belt.show(told, &items, BAND, time, make).len()
            };
            for _ in 0..500 {
                assert!(show(&mut desk) > 0, "{speed}");
            }
            assert!(desk.belt.x <= 501.0 * f64::from(FASTEST), "{speed}");
        }
        // Nor is there no end to it where nothing takes any room.
        let mut desk = Desk::with(&["."]);
        let tiny = Band { wide: 1e6, ..BAND };
        let (told, maker) = (&desk.told, &mut desk.maker);
        let (frame, rate, speed) = (1, 30, 4.0);
        let time = Time { frame, rate, speed };
        let make = &mut |s: &TextSpec| maker.make(s);
        desk.belt.show(told, &told.items.clone(), tiny, time, make);
        assert_eq!(desk.belt.line.len(), ON_IT);
    }

    #[test]
    fn what_nobody_saw_has_not_gone_by() {
        let mut desk = Desk::with(&all(&headlines(5)));
        let was = desk.after(5);
        desk.frame += 5000;
        assert_eq!(desk.after(0), was);
        // A few that were not drawn are not such: it is where it would be.
        desk.frame += 10;
        assert_eq!(desk.after(0)[0].1, was[0].1 - 40);
    }

    #[test]
    fn one_at_a_time_each_is_there_long_enough_to_read() {
        let mut desk = Desk::with(&["one", "two", "three"]);
        desk.told.way = Way::Flip;
        assert_eq!(desk.after(0), [("one".to_string(), 0)]);
        // 3.5 seconds and the change.
        assert_eq!(texts(&desk.after(100)), ["one"]);
        let both = desk.after(10);
        assert_eq!(texts(&both), ["one", "two"], "one makes way for the other");
        assert_eq!(desk.after(20), [("two".to_string(), 0)]);
        assert_eq!(texts(&desk.after(130)), ["three"]);
        assert_eq!(texts(&desk.after(130)), ["one"]);
        // Each picture was made once for each time it came, no more.
        assert!(desk.maker.made.len() <= 6, "{:?}", desk.maker.made);
        // It waits when it is told to.
        desk.told.paused = true;
        assert_eq!(texts(&desk.after(900)), ["one"]);
    }

    #[test]
    fn one_that_is_wider_than_the_box_goes_by_before_the_next() {
        let wide = "w".repeat(110);
        let mut desk = Desk::with(&[&wide, "two"]);
        desk.told.way = Way::Flip;
        assert_eq!(desk.after(30)[0].1, 0, "it stands still at first");
        let mut last = 0;
        for _ in 0..400 {
            let seen = desk.after(1);
            if seen.iter().any(|(t, _)| t == "two") {
                break;
            }
            assert!(seen[0].1 <= last);
            last = seen[0].1;
        }
        assert_eq!(last, -100, "its end was seen");
    }

    #[test]
    fn a_line_read_from_the_right_goes_the_other_way() {
        let mut desk = Desk::with(&["أخبار الميناء", "السفن"]);
        let was = desk.after(0);
        assert_eq!(was[0].1, 1000 - 130, "it begins at the right edge");
        assert!(was[1].1 < was[0].1);
        assert_eq!(desk.after(1)[0].1, was[0].1 + 4);
    }

    #[test]
    fn a_long_text_is_cut_between_words() {
        assert_eq!(parts_of("  one   two "), ["one two"]);
        assert!(parts_of(" ").is_empty());
        let long: String = (100..175).map(|n| format!("{n} ")).collect();
        let parts = parts_of(&long);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.chars().count() <= LETTERS));
        assert_eq!(parts.join(" "), long.trim());
        // One without any is cut all the same, and none of it is lost.
        let one = "é".repeat(300);
        assert_eq!(parts_of(&one).concat(), one);
        // But a book is not read out, and not gone through.
        assert_eq!(parts_of(&"word ".repeat(100_000)).len(), PARTS);
        assert_eq!(parts_of(&"é".repeat(100_000)).len(), PARTS);
        let most = PARTS * (LETTERS + 1);
        assert_eq!(Item::plain(&"é".repeat(100_000)).text.chars().count(), most);
        // What a command has made is what the belt will ask for.
        let items = [Item::plain(&long), Item::plain("next")];
        let first = first(&items, BAND);
        assert_eq!(first[0], strip_of(&parts[0], BAND));
        assert_eq!(first.len(), 3, "as many as fill the box");
    }
}
