//! Captions inside the stream's own pictures (SPEC §10.6, v0.4.46 row 83):
//! CEA-608, channel CC1, in every picture's SEI user data. It is the one form
//! both YouTube ("Embedded 608/708") and Twitch read, and it needs no second
//! connection: the captions go out in the frame they belong to.
//!
//! What the receivers are strict about, and other senders get wrong:
//! - every picture carries caption data, in silence too, at the rate the
//!   standard has: one pair of characters of CC1 for each 1/30 s, never a
//!   sentence at once;
//! - every byte has odd parity, every code of two bytes is sent twice;
//! - a caption is loaded where nobody sees it, then shown whole (pop-on), and
//!   it is erased at its end: what is never erased stays for ever.
//!
//! [`Captioner`] is what one receiver has been told. It runs on the frames
//! that LEAVE for it, after the stream's delay: with a delay longer than it
//! takes to load a caption, the caption is on the picture it belongs to.

use std::collections::VecDeque;

/// Two bytes of CC1, their parity on.
pub type Pair = [u8; 2];

/// Nothing to say.
const NONE: Pair = [0x80, 0x80];

/// A row holds 32 letters, and a caption four rows.
pub const COLUMNS: usize = 32;
pub const ROWS: usize = 4;

const LOAD: Pair = [0x14, 0x20];
const ERASE_LOADED: Pair = [0x14, 0x2E];
const ERASE_SHOWN: Pair = [0x14, 0x2C];
const SHOW: Pair = [0x14, 0x2F];

/// Where the captions stand: at the foot, or at the top, clear of a lower
/// third and a ticker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stand {
    #[default]
    Foot,
    Top,
}

/// One caption with its time: on the screen from master frame `frame` for
/// `frames`, but never past `cut` (its scene left the air there); `n` tells
/// two on the same frame apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timed {
    pub frame: u64,
    pub n: u64,
    pub frames: u64,
    pub cut: Option<u64>,
    pub text: String,
}

impl Timed {
    fn key(&self) -> (u64, u64) {
        (self.frame, self.n)
    }
}

fn odd(b: u8) -> u8 {
    if b.count_ones().is_multiple_of(2) {
        b | 0x80
    } else {
        b
    }
}

fn parity(p: Pair) -> Pair {
    [odd(p[0]), odd(p[1])]
}

/// How a letter is sent.
enum Letter {
    One(u8),
    /// A letter of the second set, a code of its own.
    Two(u8, u8),
    /// Several plain ones in its place.
    As(&'static str),
    Nothing,
}

fn letter(c: char) -> Letter {
    use Letter::{As, Nothing, One, Two};
    match c {
        // Where the set has an accented letter, the plain sign is not there.
        '*' => As("-"),
        '\\' | '|' => As("/"),
        '^' | '`' => As("'"),
        '_' | '~' => As("-"),
        '{' => As("("),
        '}' => As(")"),
        ' '..='}' => One(c as u8),
        'á' => One(0x2A),
        'é' => One(0x5C),
        'í' => One(0x5E),
        'ó' => One(0x5F),
        'ú' => One(0x60),
        'ç' => One(0x7B),
        '÷' => One(0x7C),
        'Ñ' => One(0x7D),
        'ñ' => One(0x7E),
        '®' => Two(0x11, 0x30),
        '°' => Two(0x11, 0x31),
        '½' => Two(0x11, 0x32),
        '¿' => Two(0x11, 0x33),
        '™' => Two(0x11, 0x34),
        '¢' => Two(0x11, 0x35),
        '£' => Two(0x11, 0x36),
        '♪' | '♫' => Two(0x11, 0x37),
        'à' => Two(0x11, 0x38),
        'è' => Two(0x11, 0x3A),
        'â' => Two(0x11, 0x3B),
        'ê' => Two(0x11, 0x3C),
        'î' => Two(0x11, 0x3D),
        'ô' => Two(0x11, 0x3E),
        'û' => Two(0x11, 0x3F),
        '‘' | '’' | '‚' | '′' => As("'"),
        '“' | '”' | '„' | '«' | '»' | '″' => As("\""),
        '–' | '—' | '−' | '‐' | '‑' | '•' => As("-"),
        '…' => As("..."),
        '€' => As("EUR "),
        '×' => As("x"),
        'ß' => As("ss"),
        'æ' => As("ae"),
        'Æ' => As("AE"),
        'œ' => As("oe"),
        'Œ' => As("OE"),
        'ø' => As("o"),
        'Ø' => As("O"),
        'ł' => As("l"),
        'Ł' => As("L"),
        'đ' | 'ð' => As("d"),
        'Đ' | 'Ð' => As("D"),
        'þ' => As("th"),
        'Þ' => As("Th"),
        'ı' => As("i"),
        'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => As("a"),
        'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' | 'Ā' | 'Ă' | 'Ą' => As("A"),
        'ć' | 'č' => As("c"),
        'Ç' | 'Ć' | 'Č' => As("C"),
        'ď' => As("d"),
        'Ď' => As("D"),
        'ë' | 'ē' | 'ė' | 'ę' | 'ě' => As("e"),
        'É' | 'È' | 'Ê' | 'Ë' | 'Ē' | 'Ė' | 'Ę' | 'Ě' => As("E"),
        'ğ' => As("g"),
        'Ğ' => As("G"),
        'ì' | 'ï' | 'ī' | 'į' => As("i"),
        'Í' | 'Ì' | 'Î' | 'Ï' | 'Ī' | 'İ' | 'Į' => As("I"),
        'ń' | 'ň' => As("n"),
        'Ń' | 'Ň' => As("N"),
        'ò' | 'ö' | 'õ' | 'ō' | 'ő' => As("o"),
        'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' | 'Ō' | 'Ő' => As("O"),
        'ř' => As("r"),
        'Ř' => As("R"),
        'ś' | 'š' | 'ş' | 'ș' => As("s"),
        'Ś' | 'Š' | 'Ş' | 'Ș' => As("S"),
        'ť' | 'ţ' | 'ț' => As("t"),
        'Ť' | 'Ţ' | 'Ț' => As("T"),
        'ù' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => As("u"),
        'Ú' | 'Ù' | 'Û' | 'Ü' | 'Ū' | 'Ů' | 'Ű' | 'Ų' => As("U"),
        'ý' | 'ÿ' => As("y"),
        'Ý' | 'Ÿ' => As("Y"),
        'ź' | 'ż' | 'ž' => As("z"),
        'Ź' | 'Ż' | 'Ž' => As("Z"),
        c if c.is_whitespace() => As(" "),
        _ => Nothing,
    }
}

/// The words as the set can say them, in rows of [`COLUMNS`] letters; what is
/// past [`ROWS`] rows is not shown. The breaks of the source are its own: a
/// caption is as wide here as here is room.
fn rows(text: &str) -> Vec<String> {
    let mut plain = String::with_capacity(text.len());
    for c in text.chars() {
        match letter(c) {
            Letter::One(_) => plain.push(c),
            // Two alike in a row are one to a receiver, which takes the
            // second for the first sent twice.
            Letter::Two(..) if plain.ends_with(c) => {}
            Letter::Two(..) => plain.push(c),
            Letter::As(s) => plain.push_str(s),
            Letter::Nothing => {}
        }
    }
    let mut rows: Vec<String> = Vec::new();
    for word in plain.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        while !word.is_empty() {
            let has = rows.last().map_or(0, |r| r.chars().count());
            if has > 0 && has + 1 + word.len() <= COLUMNS {
                let row = rows.last_mut().expect("a row");
                row.push(' ');
                row.extend(word.drain(..));
            } else {
                // One that is wider than a row goes on in the next.
                let n = word.len().min(COLUMNS);
                rows.push(word.drain(..n).collect());
            }
        }
    }
    rows.truncate(ROWS);
    rows
}

/// The code that puts what follows on `row` (1 to 15) from `column` on, in
/// white: to the nearest four, and the rest by a tab.
fn at(row: usize, column: usize) -> (Pair, Option<Pair>) {
    const FIRST: [(u8, u8); 15] = [
        (0x11, 0x40),
        (0x11, 0x60),
        (0x12, 0x40),
        (0x12, 0x60),
        (0x15, 0x40),
        (0x15, 0x60),
        (0x16, 0x40),
        (0x16, 0x60),
        (0x17, 0x40),
        (0x17, 0x60),
        (0x10, 0x40),
        (0x13, 0x40),
        (0x13, 0x60),
        (0x14, 0x40),
        (0x14, 0x60),
    ];
    let (a, b) = FIRST[row.clamp(1, 15) - 1];
    let column = column.min(COLUMNS - 1);
    let tab = (column % 4) as u8;
    (
        [a, b + 0x10 + (column / 4) as u8 * 2],
        (tab > 0).then_some([0x17, 0x20 + tab]),
    )
}

/// A pair on its way, and whether the one after it must follow at once: the
/// second of a code that is sent twice.
type Queued = (Pair, bool);

fn twice(out: &mut Vec<Queued>, code: Pair) {
    out.push((parity(code), true));
    out.push((parity(code), false));
}

/// Everything that puts `text` where nobody sees it yet; empty when the set
/// has none of its letters.
fn load(text: &str, stand: Stand) -> Vec<Queued> {
    let rows = rows(text);
    let mut out = Vec::new();
    if rows.is_empty() {
        return out;
    }
    twice(&mut out, LOAD);
    twice(&mut out, ERASE_LOADED);
    let first = match stand {
        Stand::Foot => 16 - rows.len(),
        Stand::Top => 2,
    };
    for (i, row) in rows.iter().enumerate() {
        let (place, tab) = at(first + i, (COLUMNS - row.chars().count()) / 2);
        twice(&mut out, place);
        if let Some(tab) = tab {
            twice(&mut out, tab);
        }
        let mut half: Option<u8> = None;
        for c in row.chars() {
            match letter(c) {
                Letter::One(b) => match half.take() {
                    Some(a) => out.push((parity([a, b]), false)),
                    None => half = Some(b),
                },
                Letter::Two(a, b) => {
                    if let Some(h) = half.take() {
                        out.push((parity([h, 0]), false));
                    }
                    twice(&mut out, [a, b]);
                }
                Letter::As(_) | Letter::Nothing => {}
            }
        }
        if let Some(h) = half {
            out.push((parity([h, 0]), false));
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Waiting {
    key: (u64, u64),
    frame: u64,
    frames: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    key: (u64, u64),
    until: u64,
}

/// A caption this much past its time is not shown any more.
const STALE_SECONDS: u64 = 10;
/// How many of those that have been are remembered: more than can be in
/// [`STALE_SECONDS`].
const REMEMBERED: usize = 64;

/// What one receiver has been told so far, and what it is told next: a pair
/// with each picture that leaves for it.
#[derive(Clone, Debug, Default)]
pub struct Captioner {
    queue: VecDeque<Queued>,
    /// The next one: being loaded, or loaded and waiting for its picture.
    next: Option<Waiting>,
    shown: Option<Shown>,
    /// Those that have been, or never will be.
    done: VecDeque<(u64, u64)>,
    /// The second of a code must follow.
    held_together: bool,
    /// The stream's last picture: nothing is left on it.
    ends: Option<u64>,
}

impl Captioner {
    /// The pair that goes with the picture of master frame `at`, `frames` of
    /// them to a pair (1 at 30 a second, 2 at 60).
    pub fn pair(&mut self, at: u64, fps: u32, cues: &[Timed], stand: Stand) -> Pair {
        let per_pair = u64::from(pictures_to_a_pair(fps));
        if !self.held_together {
            self.keep_time(at, u64::from(fps), per_pair, cues, stand);
        }
        let Some((pair, together)) = self.queue.pop_front() else {
            self.held_together = false;
            return NONE;
        };
        self.held_together = together;
        pair
    }

    fn keep_time(&mut self, at: u64, fps: u64, per_pair: u64, cues: &[Timed], stand: Stand) {
        let over = self.ends.is_some_and(|e| at + 4 * per_pair > e);
        let cut = |key| {
            let of = cues.iter().find(|c| c.key() == key);
            of.and_then(|c| c.cut).is_some_and(|cut| at >= cut)
        };
        if let Some(s) = &self.shown {
            if at >= s.until || over || cut(s.key) {
                self.shown = None;
                self.first(ERASE_SHOWN);
                return;
            }
        }
        if over {
            return;
        }
        if let Some(n) = &self.next {
            if !self.queue.is_empty() || at < n.frame {
                return;
            }
            // Late, it stays as long as it would have.
            let (key, until, gone) = (n.key, at + n.frames, cut(n.key));
            self.next = None;
            self.forget(key);
            if !gone {
                self.shown = Some(Shown { key, until });
                self.first(SHOW);
            }
            return;
        }
        let Some(c) = cues
            .iter()
            .filter(|c| {
                c.frames > 0
                    && c.cut.is_none_or(|cut| cut > at.max(c.frame))
                    && at <= c.frame + STALE_SECONDS * fps
                    && !self.done.contains(&c.key())
            })
            .min_by_key(|c| c.key())
        else {
            return;
        };
        let pairs = load(&c.text, stand);
        if pairs.is_empty() {
            return self.forget(c.key());
        }
        // Begun in time for its picture, and for the one before it to be
        // erased while it loads.
        if at + (pairs.len() as u64 + 4) * per_pair < c.frame {
            return;
        }
        self.next = Some(Waiting {
            key: c.key(),
            frame: c.frame,
            frames: c.frames,
        });
        self.queue.extend(pairs);
    }

    /// Before all that waits.
    fn first(&mut self, code: Pair) {
        self.queue.push_front((parity(code), false));
        self.queue.push_front((parity(code), true));
    }

    fn forget(&mut self, key: (u64, u64)) {
        if self.done.len() == REMEMBERED {
            self.done.pop_front();
        }
        self.done.push_back(key);
    }

    /// DUMP, or off: nothing that was begun is finished, and the screen is
    /// cleared with the next pictures.
    pub fn clear(&mut self) {
        // One that is still to be sent, too.
        let erase = parity(ERASE_SHOWN);
        let shown = self.shown.take().is_some() | self.queue.iter().any(|(p, _)| *p == erase);
        if let Some(n) = self.next.take() {
            self.forget(n.key);
        }
        self.queue.clear();
        self.held_together = false;
        if shown {
            self.first(ERASE_SHOWN);
        }
    }

    /// The stream's last picture is that of `frame`.
    pub fn ends(&mut self, frame: u64) {
        self.ends = Some(frame);
    }

    /// There is nothing left to say: it can be put away.
    pub fn is_quiet(&self) -> bool {
        self.queue.is_empty() && self.next.is_none() && self.shown.is_none()
    }
}

/// A pair for each 1/30 s: with more pictures than that, every second one
/// carries CC1 and the others the second field.
pub fn pictures_to_a_pair(fps: u32) -> u32 {
    if fps > 31 {
        2
    } else {
        1
    }
}

/// The caption data of one picture as an SEI NAL unit (ATSC A/53): the
/// standard's share for the rate (600 entries of three bytes a second),
/// `cc1` in the first; `None`: this picture has the second field's turn.
pub fn sei(cc1: Option<Pair>, fps: u32) -> Vec<u8> {
    let count = (600 / fps.max(1)).clamp(2, 31) as usize;
    let mut body = vec![
        0xB5,
        0x00,
        0x31, // the United States, ATSC
        b'G',
        b'A',
        b'9',
        b'4',
        0x03,
        0xC0 | count as u8, // caption data, so many entries
        0xFF,
    ];
    let first: [[u8; 3]; 2] = match cc1 {
        Some([a, b]) if pictures_to_a_pair(fps) == 1 => [[0xFC, a, b], [0xFD, 0x80, 0x80]],
        Some([a, b]) => [[0xFC, a, b], [0xFA, 0, 0]],
        None => [[0xFD, 0x80, 0x80], [0xFA, 0, 0]],
    };
    for entry in first {
        body.extend_from_slice(&entry);
    }
    for _ in 2..count {
        body.extend_from_slice(&[0xFA, 0, 0]);
    }
    body.push(0xFF);
    let mut nal = vec![0x06, 0x04, body.len() as u8];
    // No start code may appear inside a unit.
    let mut zeros = 0;
    for b in body {
        if zeros >= 2 && b <= 3 {
            nal.push(3);
            zeros = 0;
        }
        nal.push(b);
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
    nal.push(0x80);
    nal
}

/// An FLV video tag's payload with `sei` before its first slice; as it was
/// when it is not one of whole units with four-byte lengths.
pub fn with_sei(tag: &[u8], sei: &[u8]) -> Vec<u8> {
    let mut at = 5;
    while at + 5 <= tag.len() {
        let len = u32::from_be_bytes([tag[at], tag[at + 1], tag[at + 2], tag[at + 3]]) as usize;
        if (1..=5).contains(&(tag[at + 4] & 0x1F)) {
            let mut out = Vec::with_capacity(tag.len() + 4 + sei.len());
            out.extend_from_slice(&tag[..at]);
            out.extend_from_slice(&(sei.len() as u32).to_be_bytes());
            out.extend_from_slice(sei);
            out.extend_from_slice(&tag[at..]);
            return out;
        }
        at += 4 + len;
    }
    tag.to_vec()
}

/// A television's side of it, for the tests here and those of the stream.
#[cfg(test)]
#[path = "../../tests/common/cea608_receiver.rs"]
mod cea608_receiver;

#[cfg(test)]
mod tests {
    use super::cea608_receiver::Screen;
    use super::*;

    fn cue(frame: u64, frames: u64, text: &str) -> Timed {
        Timed {
            frame,
            n: 0,
            frames,
            cut: None,
            text: text.into(),
        }
    }

    /// The frames on which what is on the screen changes, and to what.
    fn seen(c: &mut Captioner, cues: &[Timed], frames: std::ops::Range<u64>) -> Vec<(u64, String)> {
        let (mut s, mut out) = (Screen::default(), Vec::new());
        for at in frames {
            let was = s.words();
            s.hear(c.pair(at, 30, cues, Stand::Foot));
            if s.words() != was {
                out.push((at, s.words()));
            }
        }
        out
    }

    #[test]
    fn a_caption_known_ahead_is_on_its_own_picture_and_goes_at_its_end() {
        let cues = [
            cue(100, 60, "Good evening."),
            cue(
                200,
                30,
                "Storm closes the coast road until Friday, the port says",
            ),
        ];
        assert_eq!(
            seen(&mut Captioner::default(), &cues, 0..400),
            [
                (100, "Good evening.".into()),
                (160, String::new()),
                (
                    200,
                    "Storm closes the coast road / until Friday, the port says".into()
                ),
                (230, String::new()),
            ]
        );
    }

    #[test]
    fn one_that_follows_at_once_takes_its_place_with_nothing_between() {
        let cues = [cue(100, 100, "One"), cue(150, 50, "Two")];
        assert_eq!(
            seen(&mut Captioner::default(), &cues, 0..300),
            [
                (100, "One".into()),
                (150, "Two".into()),
                (200, String::new())
            ]
        );
    }

    #[test]
    fn a_late_one_is_shown_as_soon_as_it_can_be_for_as_long_as_it_would_have() {
        let mut c = Captioner::default();
        let seen = seen(&mut c, &[cue(100, 60, "Late")], 130..400);
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert!((135..=140).contains(&seen[0].0), "{seen:?}");
        assert_eq!(seen[1].0 - seen[0].0, 60);
        assert!(c.is_quiet());
        // Ten seconds late it is not shown at all.
        let none = self::seen(&mut Captioner::default(), &[cue(100, 60, "Late")], 401..600);
        assert_eq!(none, []);
    }

    #[test]
    fn it_goes_with_its_scene() {
        let mut cues = [cue(100, 300, "Of a scene")];
        let mut c = Captioner::default();
        let mut s = Screen::default();
        for at in 0..150 {
            s.hear(c.pair(at, 30, &cues, Stand::Foot));
        }
        assert_eq!(s.words(), "Of a scene");
        cues[0].cut = Some(150);
        s.hear(c.pair(150, 30, &cues, Stand::Foot));
        assert_eq!(s.words(), "");
        // Cut before it came up: never seen.
        let cut = [Timed {
            cut: Some(100),
            ..cue(100, 60, "Never")
        }];
        assert_eq!(seen(&mut Captioner::default(), &cut, 0..200), []);
    }

    /// DUMP: what was on the screen goes with the next pictures, and what was
    /// being loaded is never seen; pressed twice, it still goes.
    #[test]
    fn a_dump_takes_the_captions_too() {
        let mut c = Captioner::default();
        let mut s = Screen::default();
        let mut cues = vec![cue(100, 300, "Before"), cue(170, 60, "the bad word")];
        for at in 0..160 {
            s.hear(c.pair(at, 30, &cues, Stand::Foot));
        }
        assert_eq!(s.words(), "Before");
        // The source has no more of what was said before it.
        c.clear();
        cues.clear();
        c.clear();
        cues.push(cue(460, 60, "After"));
        let mut said = Vec::new();
        for at in 401..600 {
            s.hear(c.pair(at, 30, &cues, Stand::Foot));
            if said.last() != Some(&s.words()) {
                said.push(s.words());
            }
        }
        assert_eq!(
            said,
            ["Before", "", "After", ""][1..],
            "gone with the first picture"
        );
    }

    #[test]
    fn the_last_picture_has_nothing_on_it() {
        let mut c = Captioner::default();
        let mut s = Screen::default();
        let cues = [cue(100, 300, "Good night."), cue(190, 300, "And more")];
        c.ends(200);
        for at in 0..=200 {
            s.hear(c.pair(at, 30, &cues, Stand::Foot));
        }
        assert_eq!(s.words(), "");
        assert!(c.is_quiet());
    }

    #[test]
    fn rows_are_as_wide_as_a_receiver_has_them() {
        assert_eq!(
            rows("one\ntwo   three"),
            ["one two three"],
            "the source's own breaks are for its own width"
        );
        assert_eq!(
            rows(&"x".repeat(70))
                .iter()
                .map(String::len)
                .collect::<Vec<_>>(),
            [32, 32, 6]
        );
        assert_eq!(rows(&"word ".repeat(60)).len(), ROWS);
        assert_eq!(rows("It’s “fine” — 5 € …"), ["It's \"fine\" - 5 EUR ..."]);
        assert_eq!(rows("你好 🎉"), Vec::<String>::new());
        assert!(load("🎉", Stand::Foot).is_empty());
    }

    #[test]
    fn letters_of_both_sets_come_out_as_they_went_in() {
        let mut c = Captioner::default();
        let cues = [cue(100, 60, "♪♪ Señor à la carte ½, résumé, ♪ x")];
        let seen = seen(&mut c, &cues, 0..130);
        assert_eq!(seen, [(100, "♪ Señor à la carte ½, résumé, ♪ / x".into())]);
    }

    #[test]
    fn it_stands_at_the_foot_or_clear_of_what_is_there() {
        for (stand, rows) in [(Stand::Foot, [14, 15]), (Stand::Top, [2, 3])] {
            let mut c = Captioner::default();
            let mut s = Screen::default();
            let cues = [cue(100, 60, "Storm closes the coast road until Friday")];
            for at in 0..130 {
                s.hear(c.pair(at, 30, &cues, stand));
            }
            assert_eq!(s.rows(), rows);
        }
    }

    #[test]
    fn a_picture_carries_the_standards_share_for_its_rate() {
        for (fps, entries) in [(24, 25), (25, 24), (30, 20), (50, 12), (60, 10)] {
            let nal = sei(Some(NONE), fps);
            assert_eq!(nal[0..2], [6, 4]);
            assert_eq!(nal[2] as usize, 11 + 3 * entries, "{fps}");
            assert_eq!(nal[11] & 0x1F, entries as u8);
            assert_eq!(nal.last(), Some(&0x80));
            assert!(
                !nal.windows(3).any(|w| w[0] == 0 && w[1] == 0 && w[2] <= 3),
                "no start code in it"
            );
        }
        assert_eq!(
            sei(Some([0x94, 0x20]), 30)[13..19],
            [0xFC, 0x94, 0x20, 0xFD, 0x80, 0x80]
        );
        assert_eq!(
            sei(None, 60)[13..16],
            [0xFD, 0x80, 0x80],
            "the second field's turn"
        );
    }

    #[test]
    fn it_stands_before_the_first_slice_and_after_what_is_before_it() {
        // An access unit: its delimiter, then a slice.
        let tag = [
            0x27, 1, 0, 0, 0, 0, 0, 0, 2, 9, 0xF0, 0, 0, 0, 3, 0x41, 7, 8,
        ];
        let out = with_sei(&tag, &[6, 4, 0x80]);
        assert_eq!(
            out,
            [
                0x27, 1, 0, 0, 0, 0, 0, 0, 2, 9, 0xF0, 0, 0, 0, 3, 6, 4, 0x80, 0, 0, 0, 3, 0x41, 7,
                8
            ]
        );
        assert_eq!(
            with_sei(&[0x17, 0, 0, 0, 0, 1], &[6]),
            [0x17, 0, 0, 0, 0, 1],
            "a header has none"
        );
        assert_eq!(
            with_sei(&[0x27, 1, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 6], &[6]).len(),
            10,
            "a length past the end"
        );
    }
}
