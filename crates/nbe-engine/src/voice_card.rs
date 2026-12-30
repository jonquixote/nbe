//! A guest without a camera (v0.4.46 row 90): what the viewers see of them.
//! Their name, and bars that go with their voice, so it is plain who is
//! talking. It is a live picture like any other, so everything a guest's
//! picture has (its box, its frame, being here and being lost) it has too.

use crate::guest::{GUEST_H, GUEST_W};
use crate::live::{Feed, FramePixels, LiveFrame};
use crate::lock::LockExt;
use crate::text::{Face, FontBook, TextRaster, TextSpec};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const W: usize = GUEST_W as usize;
const H: usize = GUEST_H as usize;
/// Blue, green, red, as the frame has them.
type Bgr = [u8; 3];
const TOP: Bgr = [46, 38, 34];
const FOOT: Bgr = [22, 18, 16];
const BAR: Bgr = [76, 176, 240];

const BARS: usize = 9;
const BAR_W: usize = 22;
const BAR_GAP: usize = 18;
/// The bars' middle, how high they are in silence, and at the loudest.
const BARS_AT: usize = 270;
const LEAST: f32 = 11.0;
const MOST: f32 = 105.0;

/// Where the picture may be cut by its box and still has it all: the bars and
/// the name are in the middle, no wider than a square of its height.
const NAME: (usize, usize, usize, usize) = (W / 2 - 330, 410, 660, 170);

/// The card without its bars, as the frames begin.
pub struct Card {
    still: Vec<u8>,
}

impl Card {
    pub fn new(name: &str) -> Self {
        let mut still = vec![0u8; W * H * 4];
        for (y, row) in still.as_chunks_mut::<{ W * 4 }>().0.iter_mut().enumerate() {
            let down = y as f32 / H as f32;
            let of = |i: usize| {
                (f32::from(TOP[i]) + (f32::from(FOOT[i]) - f32::from(TOP[i])) * down) as u8
            };
            let px = [of(0), of(1), of(2), 255];
            for p in row.as_chunks_mut::<4>().0 {
                *p = px;
            }
        }
        let spec = TextSpec {
            text: name.trim().chars().take(80).collect(),
            size_px: 74.0,
            color: [1.0; 4],
            width_px: NAME.2 as u32,
            height_px: NAME.3 as u32,
            grow_to_text: false,
            face: Face::House {
                weight: 600,
                own: false,
            },
        };
        let mut book = FontBook::from_packaged(Vec::new());
        if let Some(words) = TextRaster::centred(&mut book, &spec) {
            lay(&mut still, &words);
        }
        Self { still }
    }

    /// The card while the voice is as loud as `level`, 0 to 1.
    pub fn at(&self, level: f32) -> Vec<u8> {
        let mut px = self.still.clone();
        let left = (W - BARS * BAR_W - (BARS - 1) * BAR_GAP) / 2;
        for n in 0..BARS {
            let half = height(n, level) as usize;
            let x = left + n * (BAR_W + BAR_GAP);
            for y in BARS_AT - half..BARS_AT + half {
                for p in px[(y * W + x) * 4..][..BAR_W * 4].as_chunks_mut::<4>().0 {
                    [p[0], p[1], p[2]] = BAR;
                }
            }
        }
        px
    }
}

/// Half a bar's height: the middle ones are the highest.
fn height(n: usize, level: f32) -> f32 {
    let off = (n as f32 - (BARS / 2) as f32) / (BARS / 2) as f32;
    LEAST + (MOST - LEAST) * level.clamp(0.0, 1.0) * (1.0 - 0.75 * off * off)
}

/// The words in their place, over the card.
fn lay(card: &mut [u8], words: &TextRaster) {
    let (w, h) = (words.width as usize, words.height as usize);
    for y in 0..h {
        let row = &mut card[((NAME.1 + y) * W + NAME.0) * 4..][..w * 4];
        let from = &words.rgba[y * w * 4..][..w * 4];
        for (to, from) in row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(from.as_chunks::<4>().0)
        {
            let a = u32::from(from[3]);
            for (i, c) in [from[2], from[1], from[0]].into_iter().enumerate() {
                to[i] = ((u32::from(c) * a + u32::from(to[i]) * (255 - a)) / 255) as u8;
            }
        }
    }
}

/// How loud these samples are on the card: nothing under -50 dBFS, all of it
/// at -10.
pub fn loudness(samples: &[f32]) -> f32 {
    let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
    ((20.0 * peak.max(1e-6).log10() + 50.0) / 40.0).clamp(0.0, 1.0)
}

/// So often it is drawn: bars that move ten times a second go with a voice.
pub const EVERY: Duration = Duration::from_millis(100);
/// How much of its height a bar keeps from one picture to the next.
const FALLS: f32 = 0.6;

/// What the guest's sound says to the card, from the thread that reads it.
#[derive(Debug, Default)]
pub struct Heard {
    /// The loudest since the card last looked: a float's bits, which are in
    /// the order of the floats that are not below nothing.
    loudest: AtomicU32,
    blocks: AtomicU64,
}

impl Heard {
    pub fn block(&self, samples: &[f32]) {
        self.loudest
            .fetch_max(loudness(samples).to_bits(), Ordering::Relaxed);
        self.blocks.fetch_add(1, Ordering::Relaxed);
    }
}

/// The card as it goes out. It is drawn on a thread of its own: the one that
/// reads the guest's sound has nothing to wait for.
pub struct Showing {
    feed: Arc<Feed>,
    /// What the viewers read, which may be changed.
    name: Arc<Mutex<String>>,
    drawn: Option<(String, Card)>,
    seq: u64,
    level: f32,
    blocks: u64,
}

impl Showing {
    pub fn new(name: Arc<Mutex<String>>, feed: Arc<Feed>) -> Self {
        Self {
            feed,
            name,
            drawn: None,
            seq: 0,
            level: 0.0,
            blocks: 0,
        }
    }

    /// One look, every [`EVERY`]. A card goes out only while their sound
    /// comes: who sends nothing any more is not here.
    pub fn look(&mut self, alone: bool, heard: &Heard) {
        let blocks = heard.blocks.load(Ordering::Relaxed);
        let came = std::mem::replace(&mut self.blocks, blocks) != blocks;
        let loudest = f32::from_bits(heard.loudest.swap(0, Ordering::Relaxed));
        if !alone {
            self.drawn = None;
            return;
        }
        if !came {
            return;
        }
        let name = self.name.locked().clone();
        if self.drawn.is_none() {
            self.feed.let_in();
            self.level = 0.0;
        }
        if self.drawn.as_ref().is_none_or(|(n, _)| *n != name) {
            let card = Card::new(&name);
            self.drawn = Some((name, card));
        }
        let Some((_, card)) = &self.drawn else {
            return;
        };
        self.level = (self.level * FALLS).max(loudest);
        self.seq += 1;
        self.feed.publish(LiveFrame {
            width: GUEST_W,
            height: GUEST_H,
            pixels: FramePixels::Packed(card.at(self.level)),
            seq: self.seq,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::FrameMailbox;

    fn at(px: &[u8], x: usize, y: usize) -> Bgr {
        let p = &px[(y * W + x) * 4..][..3];
        [p[0], p[1], p[2]]
    }

    #[test]
    fn the_bars_go_with_the_voice_and_the_name_is_in_the_middle() {
        let card = Card::new("Ana Ruiz");
        let (still, loud) = (card.at(0.0), card.at(1.0));
        assert_eq!(still.len(), W * H * 4);
        let middle = W / 2;
        assert_eq!(at(&still, middle, BARS_AT), BAR);
        assert_ne!(at(&still, middle, BARS_AT - 60), BAR);
        assert_eq!(at(&loud, middle, BARS_AT - 60), BAR);
        // Bright letters, as far to the left of the middle as to the right.
        let bright: Vec<usize> = (0..W)
            .filter(|&x| (NAME.1..NAME.1 + NAME.3).any(|y| at(&still, x, y)[0] > 200))
            .collect();
        let (first, last) = (bright[0], bright[bright.len() - 1]);
        assert!(last - first > 200, "{first}..{last}");
        assert!(
            (middle - first).abs_diff(last - middle) <= 4,
            "{first}..{last}"
        );
        // A name on two lines has each of them in the middle.
        let two = Card::new("Ana Maria de la Cruz").at(0.0);
        for part in [0, 1] {
            let rows = NAME.1 + part * NAME.3 / 2..NAME.1 + (part + 1) * NAME.3 / 2;
            let lit = |x: &usize| rows.clone().any(|y| at(&two, *x, y)[0] > 200);
            let (left, right) = ((0..W).find(lit).unwrap(), (0..W).rev().find(lit).unwrap());
            assert!(
                (middle - left).abs_diff(right - middle) <= 8,
                "{left}..{right}"
            );
        }
        // All of it is seen in a square box.
        assert!(first >= (W - H) / 2 && last <= (W + H) / 2);
        assert!(still.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn a_name_that_is_long_or_none_is_no_harm() {
        for name in [
            "",
            "   ",
            &"Bartholomew ".repeat(40),
            "\u{1F468}\u{200D}\u{1F469}",
        ] {
            assert_eq!(Card::new(name).at(0.5).len(), W * H * 4, "{name:?}");
        }
    }

    #[test]
    fn a_whisper_moves_them_a_little_and_a_room_does_not() {
        assert_eq!(loudness(&[0.001, -0.002]), 0.0);
        assert!((loudness(&[0.03, -0.0316]) - 0.5).abs() < 0.01);
        assert_eq!(loudness(&[0.0, -0.9]), 1.0);
        assert_eq!(loudness(&[]), 0.0);
    }

    #[test]
    fn it_goes_out_while_sound_comes_and_says_the_name_they_have_now() {
        let mailbox = Arc::new(FrameMailbox::default());
        let camera = Feed::new(mailbox.clone());
        camera.let_in();
        let (name, heard) = (Arc::new(Mutex::new("Ana".to_string())), Heard::default());
        let mut showing = Showing::new(name.clone(), Feed::new(mailbox.clone()));
        let mut look = |alone, sound: Option<f32>| {
            if let Some(s) = sound {
                heard.block(&[s; 960]);
            }
            showing.look(alone, &heard);
            let taken = mailbox.take(Duration::ZERO)?;
            let FramePixels::Packed(px) = taken.pixels else {
                panic!("a card is packed");
            };
            Some((taken.seq, px))
        };
        let words = |px: &[u8]| {
            let place = &px[NAME.1 * W * 4..(NAME.1 + NAME.3) * W * 4];
            place
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 200)
                .count()
        };
        assert!(look(false, Some(0.5)).is_none(), "their picture is there");
        assert!(look(true, None).is_none(), "nothing comes from them");
        let (_, loud) = look(true, Some(0.5)).expect("the card");
        let (_, after) = look(true, Some(0.0)).expect("the card");
        let high = |px: &[u8]| (0..BARS_AT).find(|&y| at(px, W / 2, y) == BAR).unwrap();
        assert!(
            high(&loud) < high(&after) && high(&after) < BARS_AT - 11,
            "they fall, not drop"
        );
        *name.locked() = "Ana Maria de la Cruz".into();
        let (seq, longer) = look(true, Some(0.0)).expect("the card");
        assert!(words(&longer) > words(&after) * 2, "the name they have now");
        // Their camera comes after all: its pictures are what is seen.
        camera.let_in();
        assert!(look(false, Some(0.5)).is_none());
        camera.publish(LiveFrame {
            width: 1,
            height: 1,
            pixels: FramePixels::Packed(vec![0; 4]),
            seq: 1,
        });
        assert!(mailbox.take(Duration::ZERO).expect("the camera").seq > seq);
    }
}
