//! A picture in a frame (SPEC §7.19, v0.4.46 row 69): a box with an edge, a
//! ground, and words of its own, over a shoulder or over the whole screen.
//!
//! The box is the element's. What is where in it follows from its shape and
//! from what it has to show: a tall one has the picture over its words, a wide
//! one beside them. So the same thing is in place at every size, and between
//! two of them each part goes from where it was to where it will be.
//!
//! Everything here is a sum on numbers and words: the render loop draws it
//! (`render.rs`), from words that were shaped beforehand ([`Line`]).

use std::sync::Arc;

/// The words of a frame. A change of an element is copied often, its words not.
pub type Words = Arc<str>;

/// What a manifest and `element.set` name of a frame, all of them.
const NAMES: [&str; 11] = [
    "color", "width", "corners", "panel", "opacity", "accent", "shadow", "heading", "text",
    "whole", "font",
];

/// The most letters of a heading, and of a text.
pub const HEADING_MOST: usize = 160;
pub const TEXT_MOST: usize = 800;

/// How wide the frame is for its height: the house picture's shape.
const SHAPE: f32 = 16.0 / 9.0;
/// An edge at its widest, in parts of the frame's height.
const EDGE_MOST: f32 = 0.02;
/// How far a shadow reaches at its most, and how far down it lies.
const SHADOW_FAR: f32 = 0.06;
const SHADOW_DOWN: f32 = 0.012;
const SHADOW_DARK: f32 = 0.6;
/// The height of a line for the size of its letters (`text::line_of`).
const LINE: f32 = 1.25;
/// A text's letters for its heading's, and as large as they get where there is
/// room for them.
const TEXT: f32 = 0.68;
const TEXT_MOST_OF: f32 = 0.95;
/// As much of the View's foot as no words are put in: a ticker's place. What
/// they are on goes on to the box's own foot.
pub const FOOT: f32 = 0.08;
/// The least width for its height of a box that has its words beside its picture.
const WIDE: f32 = 1.45;

/// How a frame looks: numbers only, so that one can become another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// The edge's colour, and how wide it is, of the most.
    pub edge: [f32; 4],
    /// The colour of the ground, and how much of it there is.
    pub ground: [f32; 4],
    /// The same of the band the heading is on.
    pub band: [f32; 4],
    /// How round the corners are, of the most.
    pub round: f32,
    pub shadow: f32,
    /// 1: all of the picture is seen; 0: it fills its place.
    pub whole: f32,
}

impl Look {
    pub const NONE: Self = Self {
        edge: [1.0, 1.0, 1.0, 0.0],
        ground: [0.043, 0.055, 0.075, 0.0],
        band: [0.0; 4],
        round: 0.0,
        shadow: 0.0,
        whole: 0.0,
    };

    /// Nothing of it, in its colours: what it comes out of. Its band has no
    /// height there, and so is as much of one as long as there is any of it.
    fn gone(self) -> Self {
        let none = |[r, g, b, _]: [f32; 4]| [r, g, b, 0.0];
        Self {
            edge: none(self.edge),
            ground: none(self.ground),
            band: self.band,
            round: 0.0,
            shadow: 0.0,
            whole: self.whole,
        }
    }

    fn toward(self, to: Self, part: f32) -> Self {
        Self {
            edge: all(self.edge, to.edge, part),
            ground: all(self.ground, to.ground, part),
            band: all(self.band, to.band, part),
            round: some(self.round, to.round, part),
            shadow: some(self.shadow, to.shadow, part),
            whole: some(self.whole, to.whole, part),
        }
    }

    /// How wide the edge of a box is, in parts of the frame's height.
    pub fn edge_wide(&self, rect: [f32; 4]) -> f32 {
        (self.edge[3] * EDGE_MOST).min(least_side(rect) / 2.0)
    }

    /// The radius of its corners, in the same.
    pub fn radius(&self, rect: [f32; 4]) -> f32 {
        self.round * least_side(rect) / 2.0
    }

    /// Where its shadow is, how soft, and how dark; `None` for none.
    pub fn shade(&self, rect: [f32; 4]) -> Option<([f32; 4], f32, f32)> {
        let soft = self.shadow * SHADOW_FAR;
        let [x, y, w, h] = rect;
        let down = self.shadow * SHADOW_DOWN;
        (soft > 0.0).then_some(([x, y + down, w, h], soft, SHADOW_DARK * self.shadow))
    }
}

fn least_side(rect: [f32; 4]) -> f32 {
    (rect[2] * SHAPE).min(rect[3]).max(0.0)
}

/// `a` at 0 and `b` at 1, each to the last bit: what has arrived is there, and
/// what stays does not move.
fn some(a: f32, b: f32, part: f32) -> f32 {
    if part >= 1.0 {
        b
    } else {
        a + (b - a) * part
    }
}

fn all(a: [f32; 4], b: [f32; 4], part: f32) -> [f32; 4] {
    std::array::from_fn(|i| some(a[i], b[i], part))
}

/// `part` of `of`, both `[x, y, w, h]`, the part in 0..1 of it.
pub fn part_of(of: [f32; 4], part: [f32; 4]) -> [f32; 4] {
    [
        of[0] + part[0] * of[2],
        of[1] + part[1] * of[3],
        part[2] * of[2],
        part[3] * of[3],
    ]
}

/// What is where in the box, each in parts of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub picture: [f32; 4],
    /// The band the heading is on, and the heading's place on it.
    pub band: [f32; 4],
    pub heading: [f32; 4],
    pub text: [f32; 4],
    /// The size of the letters of each, in parts of the box's height.
    pub heading_size: f32,
    pub text_size: f32,
}

impl Plan {
    /// Of a picture that has no frame: all of the box.
    pub const BARE: Self = Self {
        picture: [0.0, 0.0, 1.0, 1.0],
        band: [0.0, 1.0, 1.0, 0.0],
        heading: [0.0, 1.0, 1.0, 0.0],
        text: [0.0, 1.0, 1.0, 0.0],
        heading_size: 0.0,
        text_size: 0.0,
    };

    /// `part` of the way of a box from `boxes.0` to `boxes.1`. The box itself
    /// is half way at a half; a place in it is so where it is seen, and not in
    /// parts of a box that has another size by then.
    fn toward(self, to: Self, boxes: Boxes, part: f32) -> Self {
        let share = |i: usize| {
            let (a, b) = (boxes.0[i] * (1.0 - part), boxes.1[i] * part);
            if part < 1.0 && a + b > 0.0 {
                b / (a + b)
            } else {
                part
            }
        };
        let (across, down) = (share(2), share(3));
        let place = |a: [f32; 4], b: [f32; 4]| {
            std::array::from_fn(|i| some(a[i], b[i], if i % 2 == 0 { across } else { down }))
        };
        // Words that were not there come in their own size, and stay in it.
        let size = |a: f32, b: f32| match (a > 0.0, b > 0.0) {
            (true, true) => some(a, b, down),
            _ => a.max(b),
        };
        Self {
            picture: place(self.picture, to.picture),
            band: place(self.band, to.band),
            heading: place(self.heading, to.heading),
            text: place(self.text, to.text),
            heading_size: size(self.heading_size, to.heading_size),
            text_size: size(self.text_size, to.text_size),
        }
    }

    /// Of a box at `rect`, with an edge `edge` wide, of what there is in it.
    fn of(rect: [f32; 4], edge: f32, picture: bool, heading: &str, text: &str) -> Self {
        // In parts of the frame's height, both ways.
        let (w, h) = (rect[2] * SHAPE, rect[3]);
        if !(w > 0.0 && h > 0.0) {
            return Self::BARE;
        }
        let (iw, ih) = ((w - 2.0 * edge).max(0.0), (h - 2.0 * edge).max(0.0));
        // How far its inside reaches into the View's foot, and what is over that.
        let foot = match heading.is_empty() && text.is_empty() {
            true => 0.0,
            false => (rect[1] + h - edge - (1.0 - FOOT)).clamp(0.0, ih / 2.0),
        };
        let over = ih - foot;
        // Letters grow with their box, and slower than it does.
        let mut size = (0.059 * (w * h).powf(0.25)).min(0.2 * h);
        let alone = !picture && text.is_empty();
        if alone {
            size *= 1.5;
        }
        let pad = 0.6 * size;
        let beside = picture && !text.is_empty() && iw > WIDE * ih;
        // Where the words are: all of it, or what the picture leaves.
        let left = if beside { 0.55 * iw } else { 0.0 };
        let column = iw - left;
        let wide = (column - 2.0 * pad).max(size);
        let high = |words: &str, size: f32| lines(words, wide / size) as f32 * LINE * size;
        let band = match heading.is_empty() {
            true => 0.0,
            false => high(heading, size) + pad,
        };
        let body = |size: f32| match text.is_empty() {
            true => 0.0,
            false => high(text, size) + 1.4 * pad,
        };
        let mut small = size * TEXT;
        let under = picture && !beside;
        // Under a picture there is as much room as they need, and never so
        // much that the picture is the least of it.
        let room = if under {
            (band + body(small)).min(0.62 * over)
        } else {
            over
        };
        let band = match text.is_empty() {
            true if under || alone => room,
            _ => band.min(room * 0.7),
        };
        if !under {
            // As large as the place has room for.
            let largest = size * TEXT_MOST_OF;
            let step = (largest - small) / 16.0;
            let sizes = (0..=16).map(|n| largest - step * n as f32);
            small = sizes
                .into_iter()
                .find(|s| body(*s) <= room - band)
                .unwrap_or(small);
        }
        let top = if under { over - room } else { 0.0 };
        let body = (room - band).max(0.0);
        // The band goes on to the box's foot where nothing is under it.
        let long = match text.is_empty() && (under || alone) {
            true => band + foot,
            false => band,
        };
        let place = |x: f32, y: f32, wide: f32, high: f32| {
            [
                (edge + x) / w,
                (edge + y) / h,
                wide.max(0.0) / w,
                high.max(0.0) / h,
            ]
        };
        // In the middle of its place, and no higher than it is.
        let middle = |words: &str, size: f32, y: f32, room: f32, gap: f32| {
            let most = (room - gap).max(0.0);
            let used = high(words, size).min(most);
            let above = if alone || (heading.is_empty() && !picture) || beside && band == 0.0 {
                (room - used) / 2.0
            } else {
                (gap / 2.0).min((room - used).max(0.0))
            };
            place(left + pad, y + above, wide, used)
        };
        Self {
            picture: match (picture, beside) {
                (false, _) => place(0.0, 0.0, iw, 0.0),
                (true, true) => place(0.0, 0.0, left, ih),
                (true, false) => place(0.0, 0.0, iw, top),
            },
            band: match heading.is_empty() {
                true => place(left, top, column, 0.0),
                false => place(left, top, column, long),
            },
            heading: middle(heading, size, top, band, pad),
            text: middle(text, small, top + long, body, 1.4 * pad),
            heading_size: if heading.is_empty() { 0.0 } else { size / h },
            text_size: if text.is_empty() { 0.0 } else { small / h },
        }
    }
}

/// How wide a letter is for its height, near enough to count lines by: the
/// words are made to fit when they are shaped (`text::fit`).
fn letter(c: char) -> f32 {
    match c {
        ' ' => 0.28,
        'i' | 'l' | 'j' | '.' | ',' | ':' | ';' | '\'' | '’' | '|' | '!' => 0.29,
        'f' | 't' | 'r' | 'I' | '(' | ')' | '-' | '"' => 0.41,
        'm' | 'w' | 'M' | 'W' | '%' | '@' | '—' => 0.92,
        c if c.is_uppercase() => 0.71,
        c if ('\u{2e80}'..='\u{ffef}').contains(&c) => 1.0,
        _ => 0.62,
    }
}

/// How wide `words` are on one line, for the height of their letters.
pub(crate) fn wide(words: &str) -> f32 {
    words.chars().map(letter).sum()
}

/// How many lines `words` are, on lines as wide as `room` letters are high.
pub(crate) fn lines(words: &str, room: f32) -> usize {
    let mut count = 0;
    for line in words.lines() {
        count += 1;
        let mut at = 0.0;
        for word in line.split_whitespace() {
            let wide: f32 = word.chars().map(letter).sum();
            let gap = if at > 0.0 { letter(' ') } else { 0.0 };
            if at > 0.0 && at + gap + wide > room {
                count += 1;
                at = 0.0;
            } else {
                at += gap;
            }
            // A word that is longer than a line is broken over them.
            at += wide;
            while at > room && room > 0.0 {
                count += 1;
                at -= room;
            }
        }
    }
    count
}

/// How a frame looks, and what is where in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub look: Look,
    pub plan: Plan,
}

/// Where a box was, and where it is to be.
pub type Boxes = ([f32; 4], [f32; 4]);

impl Shape {
    fn toward(self, to: Self, boxes: Boxes, part: f32) -> Self {
        Self {
            look: self.look.toward(to.look, part),
            plan: self.plan.toward(to.plan, boxes, part),
        }
    }

    /// What it comes out of, and goes back into: its picture without a frame.
    fn gone(self) -> Self {
        Self {
            look: self.look.gone(),
            plan: Plan::BARE,
        }
    }

    /// `part` of the way from one to the other; `None` when neither is there.
    pub fn between(from: Option<Self>, to: Option<Self>, boxes: Boxes, part: f32) -> Option<Self> {
        let (from, to) = match (from, to) {
            (None, None) => return None,
            (Some(a), b) => (a, b.unwrap_or(a.gone())),
            (None, Some(b)) => (b.gone(), b),
        };
        Some(from.toward(to, boxes, part))
    }
}

/// An element's frame, as the manifest has it and a hand changed it.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub look: Look,
    pub heading: Words,
    pub text: Words,
    /// Its words are in the show's own letters, not in the house's.
    pub own_font: bool,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            look: Look::NONE,
            heading: "".into(),
            text: "".into(),
            own_font: false,
        }
    }
}

impl Frame {
    /// Read `frame` as the manifest has it: what it does not name is not
    /// there.
    pub fn read(v: &serde_json::Value) -> Result<Self, String> {
        Ok(Named::read(v)?.on(&Self::default()))
    }

    /// Whether there is anything of it to see.
    pub fn is_there(&self) -> bool {
        let look = &self.look;
        look.edge[3] > 0.0
            || look.ground[3] > 0.0
            || look.shadow > 0.0
            || !self.heading.is_empty()
            || !self.text.is_empty()
    }

    /// How it is on a box at `rect`, round a picture or round words alone;
    /// `None` when there is nothing of it, and round words that are not said
    /// yet: a box with nothing in it is never on the air.
    pub fn on(&self, rect: [f32; 4], picture: bool) -> Option<Shape> {
        let words = !self.heading.is_empty() || !self.text.is_empty();
        (self.is_there() && (picture || words)).then(|| Shape {
            look: self.look,
            plan: Plan::of(
                rect,
                self.look.edge_wide(rect),
                picture,
                &self.heading,
                &self.text,
            ),
        })
    }

    /// Its words as they are laid out in a box at `rect` that is as `shape`
    /// has it. `id` is the element's, in its scene.
    pub fn lines(&self, id: &str, rect: [f32; 4], shape: &Shape) -> Vec<Line> {
        let (look, plan) = (&shape.look, &shape.plan);
        let ground = |over: [f32; 4]| if over[3] >= 0.5 { over } else { look.ground };
        let line = |part: Part, words: &Words, on: [f32; 4]| {
            let place = part_of(rect, plan.place(part));
            let size = plan.size(part) * rect[3];
            let there = !words.is_empty() && place[2] > 0.0 && place[3] > 0.0 && size > 0.0;
            there.then(|| Line {
                id: format!("{id}#{}", part.name()),
                part,
                words: words.clone(),
                wide: place[2] * SHAPE,
                high: place[3],
                size,
                color: read_on(on),
                own_font: self.own_font,
                alpha: 1.0,
            })
        };
        let heading = line(Part::Heading, &self.heading, ground(look.band));
        let text = line(Part::Text, &self.text, look.ground);
        heading.into_iter().chain(text).collect()
    }
}

/// Whether what is read on this ground is to be dark.
pub(crate) fn is_light([r, g, b, much]: [f32; 4]) -> bool {
    (0.2126 * r + 0.7152 * g + 0.0722 * b) * much > 0.55
}

/// White, or near black where the ground under it is light.
fn read_on(ground: [f32; 4]) -> [f32; 4] {
    if is_light(ground) {
        [0.05, 0.06, 0.08, 1.0]
    } else {
        [1.0; 4]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Heading,
    Text,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Self::Heading => "heading",
            Self::Text => "text",
        }
    }
}

impl Plan {
    pub fn place(&self, part: Part) -> [f32; 4] {
        match part {
            Part::Heading => self.heading,
            Part::Text => self.text,
        }
    }

    pub fn size(&self, part: Part) -> f32 {
        match part {
            Part::Heading => self.heading_size,
            Part::Text => self.text_size,
        }
    }
}

/// The heading or the text, as it is shaped: its place and its letters, in
/// parts of the frame's height. It is drawn larger or smaller on its way.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub id: String,
    pub part: Part,
    pub words: Words,
    pub wide: f32,
    pub high: f32,
    pub size: f32,
    pub color: [f32; 4],
    pub own_font: bool,
    pub alpha: f32,
}

impl Line {
    /// The scene its element is in; none for one that is in an overlay.
    pub fn scene(&self) -> &str {
        self.id.split_once('/').map_or("", |(scene, _)| scene)
    }

    /// How it is shaped for a View this many pixels wide and high.
    pub fn spec(&self, (_, high): (u32, u32)) -> crate::text::TextSpec {
        let px = |v: f32| v * high as f32;
        // A pixel more than its lines need: what is cut off a height must not
        // make its letters smaller.
        let whole = |v: f32, most: f32| px(v).ceil().clamp(8.0, most) as u32 + 1;
        crate::text::TextSpec {
            text: self.words.to_string(),
            size_px: px(self.size).max(6.0),
            color: self.color,
            width_px: whole(self.wide, 4095.0),
            height_px: whole(self.high, 4095.0),
            grow_to_text: false,
            face: crate::text::Face::House {
                weight: match self.part {
                    Part::Heading => 700,
                    Part::Text => 500,
                },
                own: self.own_font,
            },
        }
    }

    /// The same words, broken into the same lines: the one is the other at
    /// another size.
    fn is_like(&self, other: &Self) -> bool {
        let shape = |l: &Self| [l.wide / l.size, l.high / l.size];
        let near = shape(self)
            .iter()
            .zip(shape(other))
            .all(|(a, b)| (a - b).abs() <= 0.02 * a.max(b));
        near && self.words == other.words
            && self.color == other.color
            && self.own_font == other.own_font
    }
}

/// A frame that is drawn, on its way from one to another or there.
#[derive(Debug, Clone, PartialEq)]
pub struct Framed {
    pub shape: Shape,
    pub lines: Vec<Line>,
}

impl Framed {
    /// `part` of the way from one to the other; without a frame a picture is
    /// all of its box. `None` when neither has one.
    pub fn between(
        from: Option<&Self>,
        to: Option<&Self>,
        boxes: Boxes,
        part: f32,
    ) -> Option<Self> {
        let words = |f: Option<&Self>| f.map_or(Vec::new(), |f| f.lines.clone());
        Some(Self {
            shape: Shape::between(from.map(|f| f.shape), to.map(|f| f.shape), boxes, part)?,
            lines: passing(words(from), words(to), part),
        })
    }
}

/// The words of two frames while the one becomes the other: those that are
/// broken into other lines go before the new ones come, so that the two are
/// never read over one another.
pub fn passing(from: Vec<Line>, to: Vec<Line>, part: f32) -> Vec<Line> {
    let going = (1.0 - part / 0.45).max(0.0);
    let coming = (1.0 - (1.0 - part) / 0.45).max(0.0);
    let stays = |l: &Line| to.iter().any(|t| t.part == l.part && t.is_like(l));
    let goes = from.iter().filter(|l| !stays(l)).map(|l| Line {
        alpha: l.alpha * going,
        ..l.clone()
    });
    let comes = to.iter().map(|t| {
        let was = from.iter().any(|l| l.part == t.part && t.is_like(l));
        Line {
            alpha: t.alpha * if was { 1.0 } else { coming },
            ..t.clone()
        }
    });
    goes.chain(comes).filter(|l| l.alpha > 0.0).collect()
}

/// What a change says of a frame: each part by itself, so that a heading is
/// changed on the air and nothing else of it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Named {
    color: Option<[f32; 3]>,
    width: Option<f32>,
    corners: Option<f32>,
    panel: Option<[f32; 3]>,
    opacity: Option<f32>,
    /// `Some(None)`: the heading is on no band of its own.
    accent: Option<Option<[f32; 3]>>,
    shadow: Option<f32>,
    heading: Option<Words>,
    text: Option<Words>,
    whole: Option<bool>,
    own_font: Option<bool>,
}

impl Named {
    /// Read `frame` as `element.set` has it.
    pub fn read(v: &serde_json::Value) -> Result<Self, String> {
        let fields = v.as_object().ok_or("frame is not an object")?;
        if let Some(other) = fields.keys().find(|k| !NAMES.contains(&k.as_str())) {
            return Err(format!("frame names `{other}`"));
        }
        let color = |name: &str| match fields.get(name) {
            None => Ok(None),
            Some(v) => v
                .as_str()
                .and_then(crate::scene::parse_hex_rgb)
                .map(|[r, g, b, _]| Some([r, g, b]))
                .ok_or_else(|| format!("frame.{name} is not a colour, #RRGGBB")),
        };
        let much = |name: &str| match fields.get(name) {
            None => Ok(None),
            Some(v) => v
                .as_f64()
                .filter(|v| (0.0..=1.0).contains(v))
                .map(|v| Some(v as f32))
                .ok_or_else(|| format!("frame.{name} is not a number from 0 to 1")),
        };
        let words = |name: &str, most: usize| match fields.get(name) {
            None => Ok(None),
            Some(v) => v
                .as_str()
                .filter(|w| w.chars().count() <= most)
                .map(|w| Some(Words::from(w.trim())))
                .ok_or_else(|| format!("frame.{name} is not a text of at most {most} letters")),
        };
        Ok(Self {
            color: color("color")?,
            width: much("width")?,
            corners: much("corners")?,
            panel: color("panel")?,
            opacity: much("opacity")?,
            accent: match fields.get("accent") {
                Some(serde_json::Value::Null) => Some(None),
                _ => color("accent")?.map(Some),
            },
            shadow: much("shadow")?,
            heading: words("heading", HEADING_MOST)?,
            text: words("text", TEXT_MOST)?,
            whole: match fields.get("whole") {
                None => None,
                Some(v) => Some(v.as_bool().ok_or("frame.whole is not true or false")?),
            },
            own_font: match fields.get("font").map(|f| f.as_str()) {
                None => None,
                Some(Some("show")) => Some(true),
                Some(Some("house")) => Some(false),
                Some(_) => return Err("frame.font is not show or house".into()),
            },
        })
    }

    /// This change with `over` laid on it.
    pub fn with(self, over: &Self) -> Self {
        let over = over.clone();
        Self {
            color: over.color.or(self.color),
            width: over.width.or(self.width),
            corners: over.corners.or(self.corners),
            panel: over.panel.or(self.panel),
            opacity: over.opacity.or(self.opacity),
            accent: over.accent.or(self.accent),
            shadow: over.shadow.or(self.shadow),
            heading: over.heading.or(self.heading),
            text: over.text.or(self.text),
            whole: over.whole.or(self.whole),
            own_font: over.own_font.or(self.own_font),
        }
    }

    /// This change without what `other` names.
    pub fn without(&self, other: &Self) -> Self {
        fn left<T: Clone>(own: &Option<T>, other: &Option<T>) -> Option<T> {
            own.clone().filter(|_| other.is_none())
        }
        Self {
            color: left(&self.color, &other.color),
            width: left(&self.width, &other.width),
            corners: left(&self.corners, &other.corners),
            panel: left(&self.panel, &other.panel),
            opacity: left(&self.opacity, &other.opacity),
            accent: left(&self.accent, &other.accent),
            shadow: left(&self.shadow, &other.shadow),
            heading: left(&self.heading, &other.heading),
            text: left(&self.text, &other.text),
            whole: left(&self.whole, &other.whole),
            own_font: left(&self.own_font, &other.own_font),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// What this change makes of `was`.
    pub fn on(&self, was: &Frame) -> Frame {
        let colored = |[r, g, b, much]: [f32; 4], color: Option<[f32; 3]>, now: Option<f32>| {
            let [r, g, b] = color.unwrap_or([r, g, b]);
            [r, g, b, now.unwrap_or(much)]
        };
        Frame {
            look: Look {
                edge: colored(was.look.edge, self.color, self.width),
                ground: colored(was.look.ground, self.panel, self.opacity),
                band: match self.accent {
                    None => was.look.band,
                    Some(None) => [0.0; 4],
                    Some(Some([r, g, b])) => [r, g, b, 1.0],
                },
                round: self.corners.unwrap_or(was.look.round),
                shadow: self.shadow.unwrap_or(was.look.shadow),
                whole: self
                    .whole
                    .map_or(was.look.whole, |w| if w { 1.0 } else { 0.0 }),
            },
            heading: self.heading.clone().unwrap_or(was.heading.clone()),
            text: self.text.clone().unwrap_or(was.text.clone()),
            own_font: self.own_font.unwrap_or(was.own_font),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Over a shoulder, and over the whole screen.
    const SHOULDER: [f32; 4] = [0.64, 0.08, 0.30, 0.56];
    const SCREEN: [f32; 4] = [0.05, 0.07, 0.90, 0.86];

    fn frame(v: serde_json::Value) -> Frame {
        Frame::read(&v).unwrap()
    }

    fn whole() -> Frame {
        frame(json!({
            "color": "#ffcc00", "width": 0.5, "corners": 0.1, "panel": "#101820", "opacity": 0.9,
            "accent": "#aa0000", "shadow": 0.5, "heading": "The river rises",
            "text": "Three towns are without power this morning."
        }))
    }

    /// Whether `a` is all in `b`, near enough.
    fn inside(a: [f32; 4], b: [f32; 4]) -> bool {
        let e = 1e-4;
        a[0] >= b[0] - e
            && a[1] >= b[1] - e
            && a[0] + a[2] <= b[0] + b[2] + e
            && a[1] + a[3] <= b[1] + b[3] + e
    }

    fn apart(a: [f32; 4], b: [f32; 4]) -> bool {
        let e = 1e-4;
        a[0] + a[2] <= b[0] + e
            || b[0] + b[2] <= a[0] + e
            || a[1] + a[3] <= b[1] + e
            || b[1] + b[3] <= a[1] + e
    }

    #[test]
    fn it_is_read_as_the_manifest_has_it() {
        let none = frame(json!({}));
        assert!(!none.is_there());
        assert_eq!(none.on(SHOULDER, true), None);
        let f = whole();
        assert!(f.is_there());
        assert_eq!(f.look.edge, [1.0, 0.8, 0.0, 0.5]);
        assert_eq!(f.look.band[3], 1.0);
        assert_eq!(&*f.heading, "The river rises");
        // Each of these alone is something to see.
        for one in [
            json!({ "width": 0.1 }),
            json!({ "opacity": 0.1 }),
            json!({ "shadow": 0.1 }),
            json!({ "heading": "Now" }),
            json!({ "text": "Now" }),
        ] {
            assert!(frame(one.clone()).is_there(), "{one}");
        }
        for nothing in [
            json!({ "color": "#ffffff", "panel": "#000000", "accent": "#ff0000", "corners": 1 }),
            json!({ "heading": "  " }),
        ] {
            assert!(!frame(nothing.clone()).is_there(), "{nothing}");
        }
        for (bad, why) in [
            (json!([]), "frame is not an object"),
            (json!({ "glow": 1 }), "frame names `glow`"),
            (
                json!({ "color": "red" }),
                "frame.color is not a colour, #RRGGBB",
            ),
            (
                json!({ "width": 2 }),
                "frame.width is not a number from 0 to 1",
            ),
            (json!({ "whole": 1 }), "frame.whole is not true or false"),
            (
                json!({ "font": "Arial" }),
                "frame.font is not show or house",
            ),
            (
                json!({ "heading": "a".repeat(HEADING_MOST + 1) }),
                "frame.heading is not a text of at most 160 letters",
            ),
        ] {
            assert_eq!(Frame::read(&bad), Err(why.to_string()));
        }
    }

    #[test]
    fn a_change_says_nothing_of_what_it_does_not_name() {
        let read = |v| Named::read(&v).unwrap();
        let heading = read(json!({ "heading": "The river falls" }));
        let now = heading.on(&whole());
        assert_eq!(&*now.heading, "The river falls");
        assert_eq!((now.look, now.text), (whole().look, whole().text));
        let both = heading.clone().with(&read(json!({ "width": 0.1 })));
        assert_eq!(both.on(&whole()).look.edge, [1.0, 0.8, 0.0, 0.1]);
        assert_eq!(both.without(&heading), read(json!({ "width": 0.1 })));
        assert!(heading.without(&heading).is_empty());
        // No band is one thing, and no word of it another.
        let bare = read(json!({ "accent": null }));
        assert_eq!(bare.on(&whole()).look.band[3], 0.0);
        assert!(!bare.is_empty());
    }

    #[test]
    fn everything_has_its_place_in_the_box_and_nothing_is_over_anything() {
        let long = "Ten thousand people were told to leave their homes before dawn".to_string();
        for rect in [
            SHOULDER,
            SCREEN,
            [0.6, 0.1, 0.36, 0.36],
            [0.0, 0.0, 1.0, 1.0],
            [0.8, 0.0, 0.15, 0.9],
            [0.1, 0.8, 0.8, 0.12],
        ] {
            for picture in [true, false] {
                for (heading, text) in [
                    ("", ""),
                    ("Rain", ""),
                    ("", "Rain in the north."),
                    ("Rain", "Rain in the north."),
                    (&long, &long.repeat(3)),
                ] {
                    let f = Frame {
                        heading: heading.into(),
                        text: text.into(),
                        ..whole()
                    };
                    let words = usize::from(!heading.is_empty()) + usize::from(!text.is_empty());
                    let Some(shape) = f.on(rect, picture) else {
                        assert!(!picture && words == 0, "a box with nothing in it");
                        continue;
                    };
                    assert!(picture || words > 0, "nothing in a box is not on the air");
                    let p = shape.plan;
                    let what = format!("{rect:?} {picture} {heading:?} {text:?}: {p:?}");
                    let all = [0.0, 0.0, 1.0, 1.0];
                    for part in [p.picture, p.band, p.heading, p.text] {
                        assert!(inside(part, all), "{what}");
                    }
                    assert_eq!(p.picture[3] > 0.0, picture, "{what}");
                    assert!(apart(p.picture, p.band), "{what}");
                    assert!(apart(p.picture, p.text), "{what}");
                    assert!(apart(p.band, p.text), "{what}");
                    assert_eq!(p.heading_size > 0.0, !heading.is_empty(), "{what}");
                    let lines = f.lines("e", rect, &shape);
                    assert_eq!(lines.len(), words, "{what}");
                    if !heading.is_empty() {
                        assert!(inside(p.heading, p.band), "{what}");
                    }
                }
            }
        }
    }

    /// A heading alone is on a band to the foot of its box; its words and the
    /// text's begin at one line; and where there is room the text is larger,
    /// never as large as its heading.
    #[test]
    fn it_is_laid_out_as_a_hand_would() {
        let plan = |rect, picture, heading: &str, text: &str| {
            let words = Frame {
                heading: heading.into(),
                text: text.into(),
                ..whole()
            };
            words.on(rect, picture).unwrap().plan
        };
        let foot = |[_, y, _, h]: [f32; 4]| y + h;
        let p = plan(SHOULDER, true, "Rain", "");
        let edge = whole().look.edge_wide(SHOULDER) / SHOULDER[3];
        assert!((foot(p.band) - (1.0 - edge)).abs() < 1e-5, "{p:?}");
        for (rect, picture) in [(SHOULDER, true), (SCREEN, true), (SHOULDER, false)] {
            let p = plan(rect, picture, "Rain", "In the north.");
            assert_eq!(p.heading[0], p.text[0], "{rect:?} {picture}");
        }
        let few = plan(SCREEN, true, "Rain", "In the north.");
        let many = plan(SCREEN, true, "Rain", &"Rain in the north. ".repeat(30));
        let of = |p: &Plan| p.text_size / p.heading_size;
        assert!((of(&few) - TEXT_MOST_OF).abs() < 1e-3, "{}", of(&few));
        assert!((of(&many) - TEXT).abs() < 1e-3, "{}", of(&many));
    }

    #[test]
    fn a_tall_box_has_its_words_under_the_picture_and_a_wide_one_beside_it() {
        let tall = whole().on(SHOULDER, true).unwrap().plan;
        assert!(tall.text[1] > tall.band[1] && tall.band[1] >= tall.picture[1] + tall.picture[3]);
        assert!(tall.picture[2] > 0.95);
        let wide = whole().on(SCREEN, true).unwrap().plan;
        assert!(wide.band[0] >= wide.picture[0] + wide.picture[2] - 1e-4);
        assert!(wide.picture[3] > 0.95);
        // A heading alone is a strip under any picture.
        let strip = Frame {
            text: "".into(),
            ..whole()
        };
        let strip = strip.on(SCREEN, true).unwrap().plan;
        assert!(
            strip.picture[2] > 0.95 && strip.picture[3] > 0.8,
            "{strip:?}"
        );
        // As large on the screen as one can read from a chair, and not three
        // times as large in a box three times as large.
        let size = |rect: [f32; 4]| {
            let shape = whole().on(rect, true).unwrap();
            1080.0 * shape.plan.heading_size * rect[3]
        };
        assert!((38.0..50.0).contains(&size(SHOULDER)), "{}", size(SHOULDER));
        assert!((60.0..76.0).contains(&size(SCREEN)), "{}", size(SCREEN));
    }

    #[test]
    fn no_word_lies_where_a_ticker_goes() {
        let full = [0.0, 0.0, 1.0, 1.0];
        let low = [0.6, 0.5, 0.4, 0.48];
        let words = |heading: &str, text: &str| {
            frame(json!({ "accent": "#aa0000", "opacity": 1, "heading": heading, "text": text }))
        };
        for rect in [full, low] {
            for (heading, text) in [("All ships are in", ""), ("", "Now"), ("Ships", "All in.")] {
                for picture in [true, false] {
                    let plan = words(heading, text).on(rect, picture).unwrap().plan;
                    for place in [plan.heading, plan.text] {
                        let [_, y, _, h] = part_of(rect, place);
                        assert!(h == 0.0 || y + h <= 0.9201, "{heading}/{text}: {}", y + h);
                    }
                    assert!(inside(plan.picture, full) && inside(plan.band, full));
                }
            }
        }
        // A picture with no words goes on to the foot itself.
        assert_eq!(words("", "").on(full, true).unwrap().plan.picture, full);
        // What the words are on goes on to the foot of the box, and over a
        // shoulder there is nothing to keep clear of.
        let foot = |rect| {
            let plan = words("All ships are in", "").on(rect, true).unwrap().plan;
            (plan.band[1] + plan.band[3], plan.band[3])
        };
        assert!((foot(full).0 - 1.0).abs() < 1e-4);
        let up = [0.0, -0.08, 1.0, 1.0];
        assert!((foot(full).1 - foot(up).1 - FOOT).abs() < 1e-4);
        assert_eq!(foot(SHOULDER), foot([0.64, 0.3, 0.30, 0.56]));
    }

    #[test]
    fn a_long_heading_has_more_lines_and_a_longer_word_than_a_line_too() {
        assert_eq!(lines("", 10.0), 0);
        assert_eq!(lines("Rain", 10.0), 1);
        assert_eq!(lines("Rain\nWind", 10.0), 2);
        assert_eq!(lines("Rain and wind and snow and more", 10.0), 2);
        assert_eq!(lines(&"o".repeat(33), 10.0), 3);
        // No room at all is no reason to go on for ever.
        assert!(lines("Rain and wind", 0.0) >= 1);
    }

    #[test]
    fn words_are_dark_on_a_light_ground() {
        let on = |v: serde_json::Value| {
            let f = frame(v);
            let shape = f.on(SHOULDER, true).unwrap();
            let light = |l: &Line| l.color[0] > 0.5;
            f.lines("e", SHOULDER, &shape)
                .iter()
                .map(light)
                .collect::<Vec<_>>()
        };
        let words = |more: serde_json::Value| {
            let mut v = json!({ "heading": "Now", "text": "And then" });
            v.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            v
        };
        assert_eq!(on(words(json!({}))), [true, true]);
        assert_eq!(on(words(json!({ "accent": "#ffd040" }))), [false, true]);
        let paper = json!({ "panel": "#f4f4f0", "opacity": 0.95, "accent": "#802020" });
        assert_eq!(on(words(paper)), [true, false]);
    }

    #[test]
    fn between_two_places_every_part_is_on_its_way() {
        let of = |rect| {
            let shape = whole().on(rect, true).unwrap();
            Framed {
                shape,
                lines: whole().lines("e", rect, &shape),
            }
        };
        let (a, b) = (of(SHOULDER), of(SCREEN));
        let way = (SHOULDER, SCREEN);
        // Half way it is seen in the middle of where it was and will be, and
        // meets its edge as it does in both.
        let half = Framed::between(Some(&a), Some(&b), way, 0.5).unwrap();
        let seen = |rect, f: &Framed| {
            let plan = f.shape.plan;
            [plan.picture, plan.band, plan.text].map(|p| part_of(rect, p))
        };
        let on_the_way = all(SHOULDER, SCREEN, 0.5);
        let (was, will) = (seen(SHOULDER, &a), seen(SCREEN, &b));
        for (i, now) in seen(on_the_way, &half).into_iter().enumerate() {
            for (now, mid) in now.iter().zip(all(was[i], will[i], 0.5)) {
                assert!((now - mid).abs() < 1e-5, "{i}: {now} {mid}");
            }
        }
        // The text is broken into other lines: the one has gone before the
        // other comes, and there are never two.
        let mut most = (0.0f32, 0.0f32);
        for n in 1..20 {
            let part = n as f32 / 20.0;
            let on = Framed::between(Some(&a), Some(&b), way, part).unwrap();
            let texts = on.lines.iter().filter(|l| l.part == Part::Text);
            let texts: Vec<_> = texts.collect();
            assert!(texts.len() < 2, "at {part}: {texts:?}");
            for l in texts {
                let was = l.wide == a.lines[1].wide;
                let most = if was { &mut most.0 } else { &mut most.1 };
                *most = most.max(l.alpha);
            }
        }
        assert!(most.0 > 0.8 && most.1 > 0.8, "{most:?}");
        // There it is itself, and out of its scene nothing of it was changed.
        assert_eq!(Framed::between(Some(&a), Some(&b), way, 1.0).unwrap(), b);
        assert_eq!(Framed::between(Some(&a), Some(&b), way, 0.0).unwrap(), a);
        let still = (SHOULDER, SHOULDER);
        assert_eq!(Framed::between(Some(&a), Some(&a), still, 0.3).unwrap(), a);
        assert_eq!(Framed::between(None, None, still, 0.5), None);
    }

    #[test]
    fn a_picture_without_a_frame_grows_one() {
        let shape = whole().on(SHOULDER, true).unwrap();
        let b = Framed {
            shape,
            lines: whole().lines("e", SHOULDER, &shape),
        };
        let start = Framed::between(None, Some(&b), (SHOULDER, SHOULDER), 0.0).unwrap();
        assert_eq!(start.shape.plan.picture, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(start.shape.look.edge, [1.0, 0.8, 0.0, 0.0]);
        assert!(start.lines.is_empty());
        let end = Framed::between(Some(&b), None, (SHOULDER, SHOULDER), 1.0).unwrap();
        assert_eq!(end.shape.look.ground[3], 0.0);
        assert!(end.lines.is_empty());
    }
}
