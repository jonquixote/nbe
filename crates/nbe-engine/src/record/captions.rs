//! Caption cues → a WebVTT sidecar beside the take (SPEC §10.6, v0.4.42 row 2;
//! build order B2; the operator's ruling 8 of 2026-12-08).
//!
//! `caption.cue { text, durationMs? }` is stamped on the master clock while a
//! take records, the same discipline as `marker.add` (`markers.rs`): the cue
//! starts on the NEXT frame boundary (`master_frame() + 1`). When the take
//! finishes, the cues are written as `<stem>.vtt` beside `<stem>.mp4`, timed
//! on the take's own timeline: a cue at master frame F reads
//! `(F - base) / fps`, where `base` is the master frame the take's video PTS
//! count from — the same zero a player shows for the file.
//!
//! A cue ends at its start plus its duration, or at the next cue's start if
//! that is sooner: one caption on screen at a time. A take with no cues
//! writes no file. While no take records, a cue is recorded nowhere (the
//! control plane's live sidecar, §10.6, still serves it).
//!
//! Package cues (v0.4.42 row 4): an item's `captions[]` air with the item.
//! Every change of what is on the View is noted in a per-show airing log
//! (a take, a recall, a resync, the operator's fallback, `item.stop`); at the
//! take's finish an item's cue at `atFrame` becomes a cue at
//! `start + atFrame` for each airing of the item that reached it, cut where
//! the airing ended (the next entry) or where a timed item ends, whichever is
//! first. A cue the take never reached (after its last frame) is left out.
//!
//! In the stream (v0.4.46 row 83): the same cues go to the audience inside
//! the stream's pictures (`cea608`), when the operator has them on. The
//! stream thread asks for those [`near`] the picture that leaves. What was
//! said in a stretch the operator dumped is not among them, whenever it is
//! heard of: speech is put in words later than it is said. The take keeps
//! its cues, as it keeps the sound.

use std::collections::{HashMap, VecDeque};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Deserialize;

use super::cea608::{Stand, Timed};
use super::RecordError;
use crate::lock::LockExt;

/// One cue: its text (already validated by the control plane or preflight:
/// at most two lines), the master frame it starts on, how long it stays up,
/// and, for a package cue, the master frame its item left the air (it ends
/// there if that is sooner).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cue {
    pub text: String,
    pub frame: u64,
    pub duration_ms: u64,
    pub until_frame: Option<u64>,
    /// When each of its words was said, where that is known (v0.4.46 row 83).
    pub words: Vec<Word>,
}

/// A word with its time: said from master frame `frame` for `frames`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Word {
    pub word: String,
    pub frame: u64,
    #[serde(default)]
    pub frames: u64,
}

/// One caption of a package item (`Item.captions`, v0.4.42 row 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageCue {
    pub at_frame: u64,
    pub text: String,
    pub duration_frames: Option<u64>,
}

/// An item's captions and, for a timed item, its length in frames.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemCaptions {
    pub cues: Vec<PackageCue>,
    pub item_duration_frames: Option<u64>,
}

/// One change of what is on the View: from master frame `from`, `item` is on
/// air on a timeline that started at `start` (a take: `start == from`; a
/// resync that puts an item back: its original start), or no item (`None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Airing {
    pub from: u64,
    pub item: Option<String>,
    pub start: u64,
}

/// Airings retained per show; past the cap the oldest sheds.
pub const MAX_AIRINGS: usize = 4096;

/// Cues retained per take; past the cap the oldest sheds (as markers do).
/// 4096 cues is over three hours at one cue every three seconds.
pub const MAX_CUES: usize = 4096;

static STORE: Mutex<Vec<Cue>> = Mutex::new(Vec::new());
static AIRINGS: Mutex<Vec<Airing>> = Mutex::new(Vec::new());
static PACKAGE: Mutex<Option<HashMap<String, ItemCaptions>>> = Mutex::new(None);

/// Record one cue for the current take, shedding the oldest past [`MAX_CUES`].
pub fn add(cue: Cue) {
    let mut guard = STORE.locked();
    if guard.len() >= MAX_CUES {
        guard.remove(0);
    }
    guard.push(cue);
}

/// Snapshot the take's cues, in arrival order.
pub fn list() -> Vec<Cue> {
    STORE.locked().clone()
}

/// Drop all cues (take boundary, show load and stop, test seam).
pub fn clear() {
    STORE.locked().clear();
}

/// The loaded package's item captions (`show.load`); `None` forgets them
/// (`show.unload`). Either way the airing log starts over.
pub fn set_package(captions: Option<HashMap<String, ItemCaptions>>) {
    IN_STREAM.locked().forget();
    *PACKAGE.locked() = captions;
    AIRINGS.locked().clear();
}

/// The items' captions as they are now, an item added to the show or removed
/// (v0.4.46 row 30): what has aired stays aired.
pub fn set_items(captions: HashMap<String, ItemCaptions>) {
    *PACKAGE.locked() = Some(captions);
}

/// Note a change of what is on the View. The same airing noted again (a
/// resync that leaves the item where it is) adds nothing.
pub fn note_airing(item: Option<&str>, start: u64, from: u64) {
    push_airing(&mut AIRINGS.locked(), item, start, from);
}

fn push_airing(log: &mut Vec<Airing>, item: Option<&str>, start: u64, from: u64) {
    if let Some(last) = log.last() {
        let same_item = last.item.as_deref() == item;
        if same_item && (item.is_none() || last.start == start) {
            return;
        }
    }
    if log.len() >= MAX_AIRINGS {
        log.remove(0);
    }
    log.push(Airing {
        from,
        item: item.map(str::to_string),
        start,
    });
}

/// The show's airing log, oldest first.
pub fn airings() -> Vec<Airing> {
    AIRINGS.locked().clone()
}

/// The package cues that aired up to master frame `now`, from the loaded
/// package's captions and the airing log.
pub fn aired_package_cues(fps: u32, now: u64) -> Vec<Cue> {
    let package = PACKAGE.locked();
    let Some(captions) = package.as_ref() else {
        return Vec::new();
    };
    package_cues(&airings(), captions, fps, now)
}

/// Each airing's item cues as master-frame cues: a cue at `start + atFrame`
/// is kept when it falls in the airing (`from` up to the next entry, and
/// before a timed item's end) and no later than `now`; it carries the
/// airing's end as `until_frame`. A cue's own length is its
/// `durationFrames`, or four seconds.
pub fn package_cues(
    airings: &[Airing],
    captions: &HashMap<String, ItemCaptions>,
    fps: u32,
    now: u64,
) -> Vec<Cue> {
    package_cues_in(airings, captions, fps, 0..=now)
}

fn package_cues_in(
    airings: &[Airing],
    captions: &HashMap<String, ItemCaptions>,
    fps: u32,
    when: RangeInclusive<u64>,
) -> Vec<Cue> {
    let fps = u64::from(fps.max(1));
    let mut out = Vec::new();
    for (i, airing) in airings.iter().enumerate() {
        let Some(item) = airing.item.as_deref() else {
            continue;
        };
        let Some(ic) = captions.get(item) else {
            continue;
        };
        let next = airings.get(i + 1).map(|n| n.from);
        let item_end = ic.item_duration_frames.map(|d| airing.start + d);
        let until = match (next, item_end) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        for c in &ic.cues {
            let frame = airing.start + c.at_frame;
            if frame < airing.from || !when.contains(&frame) || until.is_some_and(|u| frame >= u) {
                continue;
            }
            out.push(Cue {
                text: c.text.clone(),
                frame,
                duration_ms: c.duration_frames.map(|d| d * 1000 / fps).unwrap_or(4000),
                until_frame: until,
                words: Vec::new(),
            });
        }
    }
    out
}

/// Whether the captions go out inside the stream, and where they stand there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct InStream {
    pub on: bool,
    #[serde(default)]
    pub at: Stand,
    /// What the operator says is written down (v0.4.46 row 85).
    #[serde(default)]
    pub hear: bool,
}

/// The stream's side of the store.
struct Live {
    how: InStream,
    /// The cues sent while the stream runs, each with its number.
    cues: VecDeque<(u64, Cue)>,
    sent: u64,
    dumped: VecDeque<Stretch>,
}

/// Frames that never reached the audience: from the first up to the second.
type Stretch = (u64, u64);

static IN_STREAM: Mutex<Live> = Mutex::new(Live::new());

/// Cues kept for the stream: more than are put up in [`BEHIND_SECONDS`].
const MAX_LIVE: usize = 256;
/// Dumps remembered: speech is in words long before so many more.
const MAX_DUMPED: usize = 16;
/// A caption is asked for so long after it began: longer than one stays.
const BEHIND_SECONDS: u64 = 60;
/// And so long before: longer than the longest takes to be sent.
const AHEAD_SECONDS: u64 = 5;

impl Live {
    const fn new() -> Self {
        Self {
            how: InStream {
                on: false,
                at: Stand::Foot,
                hear: false,
            },
            cues: VecDeque::new(),
            sent: 0,
            dumped: VecDeque::new(),
        }
    }

    /// Another show: what was said is of the last one, how it goes out is the
    /// operator's.
    fn forget(&mut self) {
        self.cues.clear();
        self.dumped.clear();
    }

    fn add(&mut self, cue: Cue) {
        if self.cues.len() == MAX_LIVE {
            self.cues.pop_front();
        }
        self.sent += 1;
        self.cues.push_back((self.sent, cue));
    }

    /// Half a second more on each side: a word's time is not exact.
    fn dump(&mut self, (from, until): Stretch, fps: u32) {
        let more = u64::from(fps / 2);
        if self.dumped.len() == MAX_DUMPED {
            self.dumped.pop_front();
        }
        self.dumped
            .push_back((from.saturating_sub(more), until + more));
    }

    fn near(
        &self,
        at: u64,
        fps: u32,
        airings: &[Airing],
        package: Option<&HashMap<String, ItemCaptions>>,
    ) -> Vec<Timed> {
        let second = u64::from(fps.max(1));
        let when = at.saturating_sub(BEHIND_SECONDS * second)..=at + AHEAD_SECONDS * second;
        // Of the show's own: the airings that reach into that time.
        let first = airings.partition_point(|a| a.from < *when.start());
        let of_the_show = package.map_or_else(Vec::new, |p| {
            package_cues_in(&airings[first.saturating_sub(1)..], p, fps, when.clone())
        });
        let of_the_show = of_the_show.into_iter().zip(1u64 << 32..);
        let sent = self.cues.iter().filter(|(_, c)| when.contains(&c.frame));
        sent.map(|(n, c)| (c.clone(), *n))
            .chain(of_the_show)
            .filter(|(c, _)| !self.dumped.iter().any(|d| said_in(c, *d, second)))
            .map(|(c, n)| Timed {
                frame: c.frame,
                n,
                frames: c.duration_ms * second / 1000,
                cut: c.until_frame,
                text: c.text,
            })
            .collect()
    }
}

/// Whether any of it was said in the stretch: by its words' times, or, with
/// none, while it would have been on the screen.
fn said_in(c: &Cue, (from, until): Stretch, fps: u64) -> bool {
    let touches = |frame: u64, frames: u64| frame < until && frame + frames.max(1) > from;
    if c.words.is_empty() {
        touches(c.frame, c.duration_ms * fps / 1000)
    } else {
        c.words.iter().any(|w| touches(w.frame, w.frames))
    }
}

/// `captions.set`.
pub fn set_in_stream(how: InStream) {
    IN_STREAM.locked().how = how;
}

pub fn in_stream() -> InStream {
    IN_STREAM.locked().how
}

/// A cue sent while the stream runs.
pub fn say_in_stream(cue: Cue) {
    IN_STREAM.locked().add(cue);
}

/// DUMP: what was said from master frame `from` up to `until` is not shown.
pub fn dump(from: u64, until: u64, fps: u32) {
    IN_STREAM.locked().dump((from, until), fps);
}

/// The captions around master frame `at`, the picture that leaves now: those
/// that may be up, and those that come up soon enough to be loaded. With a
/// delayed stream these are known; of a stream with none, the show's own are.
pub fn near(at: u64, fps: u32) -> Vec<Timed> {
    let package = PACKAGE.locked();
    let airings = AIRINGS.locked();
    IN_STREAM.locked().near(at, fps, &airings, package.as_ref())
}

/// `<stem>.vtt` beside the recording.
pub fn sidecar_path(video_path: &Path) -> PathBuf {
    video_path.with_extension("vtt")
}

/// `HH:MM:SS.mmm`, WebVTT's cue timestamp (hours always present).
fn timestamp(ms: u64) -> String {
    let (h, rest) = (ms / 3_600_000, ms % 3_600_000);
    let (m, rest) = (rest / 60_000, rest % 60_000);
    let (s, milli) = (rest / 1000, rest % 1000);
    format!("{h:02}:{m:02}:{s:02}.{milli:03}")
}

/// A cue's text made safe for a WebVTT payload: `&`, `<` and `>` escaped
/// (WebVTT reads them as markup), and no line that would read as a cue
/// timing (`-->`) or end the cue (a blank line).
fn payload(text: &str) -> String {
    text.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(|l| {
            l.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The WebVTT document for `cues` on a take whose video counts from master
/// frame `base` at `fps`. `None` when no cue lands in the take (no cues, or
/// all before its first frame).
pub fn render(cues: &[Cue], base: u64, fps: u32) -> Option<String> {
    let fps = u64::from(fps.max(1));
    let mut timed: Vec<(u64, u64, String)> = cues
        .iter()
        .filter(|c| c.frame >= base)
        .map(|c| {
            let start = (c.frame - base) * 1000 / fps;
            let mut end = start + c.duration_ms;
            if let Some(until) = c.until_frame {
                end = end.min(until.saturating_sub(base) * 1000 / fps);
            }
            (start, end, payload(&c.text))
        })
        .filter(|(_, _, t)| !t.is_empty())
        .collect();
    timed.sort_by_key(|(start, _, _)| *start);
    if timed.is_empty() {
        return None;
    }
    let mut out = String::from("WEBVTT\n");
    let mut shown = 0;
    for i in 0..timed.len() {
        let (start, mut end, ref text) = timed[i];
        if let Some((next, _, _)) = timed.get(i + 1) {
            end = end.min(*next);
        }
        if end <= start {
            continue; // a cue replaced on the frame it began: never shown
        }
        shown += 1;
        out.push_str(&format!(
            "\n{}\n{} --> {}\n{}\n",
            shown,
            timestamp(start),
            timestamp(end),
            text
        ));
    }
    Some(out)
}

/// Write `<stem>.vtt` beside the take when it has cues. A write failure is
/// `E_DISK`, as the markers sidecar's is.
pub fn write_sidecar(
    video_path: &Path,
    cues: &[Cue],
    base: u64,
    fps: u32,
) -> Result<Option<PathBuf>, RecordError> {
    let Some(body) = render(cues, base, fps) else {
        return Ok(None);
    };
    let path = sidecar_path(video_path);
    std::fs::write(&path, body).map_err(|e| RecordError::Disk(format!("caption sidecar: {e}")))?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(text: &str, frame: u64, duration_ms: u64) -> Cue {
        Cue {
            text: text.into(),
            frame,
            duration_ms,
            ..Cue::default()
        }
    }

    fn said(text: &str, words: &[u64]) -> Cue {
        Cue {
            words: words
                .iter()
                .map(|frame| Word {
                    word: "word".into(),
                    frame: *frame,
                    frames: 5,
                })
                .collect(),
            ..cue(text, words[0], 1000)
        }
    }

    fn texts(live: &Live, at: u64) -> Vec<String> {
        let near = live.near(at, 30, &[], None);
        near.into_iter().map(|c| c.text).collect()
    }

    /// v0.4.46 row 83: speech is in words later than it is said, so what was
    /// dumped is asked of each word's time, whenever the caption comes.
    #[test]
    fn a_dump_takes_what_was_said_in_it_and_nothing_else() {
        let mut live = Live::new();
        live.add(said("before", &[600]));
        live.add(said("held", &[950]));
        live.add(cue("typed, and up still", 850, 4000));
        live.dump((900, 1000), 30);
        live.add(said("heard late", &[980]));
        live.add(said("ends in it", &[800, 890]));
        live.add(said("goes on after it", &[1010, 1050]));
        live.add(said("after", &[1016]));
        live.add(cue("typed after", 1016, 4000));
        assert_eq!(texts(&live, 1000), ["before", "after", "typed after"]);
        live.forget();
        live.add(said("of another show", &[950]));
        assert_eq!(texts(&live, 1000), ["of another show"]);
    }

    /// The show's own are known before they come up, so they are on time in a
    /// stream that is not behind; and each is cut where its item left the air.
    #[test]
    fn the_shows_own_are_told_of_ahead_and_cut_where_their_item_left() {
        let items = HashMap::from([(
            "a".to_string(),
            ItemCaptions {
                cues: [(10, "first"), (100, "second"), (2000, "far off")]
                    .map(|(at_frame, text)| PackageCue {
                        at_frame,
                        text: text.into(),
                        duration_frames: Some(60),
                    })
                    .into(),
                item_duration_frames: None,
            },
        )]);
        let airing = |from, item: Option<&str>| Airing {
            from,
            item: item.map(Into::into),
            start: from,
        };
        let near = |airings: &[Airing]| -> Vec<_> {
            let cues = Live::new().near(1000, 30, airings, Some(&items));
            let of = |c: Timed| (c.frame, c.frames, c.cut, c.text);
            cues.into_iter().map(of).collect()
        };
        assert_eq!(
            near(&[airing(1000, Some("a"))]),
            [
                (1010, 60, None, "first".into()),
                (1100, 60, None, "second".into())
            ]
        );
        assert_eq!(
            near(&[airing(1000, Some("a")), airing(1050, None)]),
            [(1010, 60, Some(1050), "first".into())]
        );
    }

    #[test]
    fn timestamps_are_webvtt_with_hours() {
        assert_eq!(timestamp(0), "00:00:00.000");
        assert_eq!(timestamp(61_005), "00:01:01.005");
        assert_eq!(timestamp(3_723_456), "01:02:03.456");
    }

    #[test]
    fn cues_are_timed_from_the_takes_first_frame_and_clipped_to_the_next() {
        // base 300 at 30 fps: frame 330 is 1 s into the take.
        let vtt = render(
            &[
                cue("first", 330, 4000),
                cue("second", 390, 4000),
                cue("last", 600, 1500),
            ],
            300,
            30,
        )
        .expect("cues");
        assert_eq!(
            vtt,
            "WEBVTT\n\n1\n00:00:01.000 --> 00:00:03.000\nfirst\n\n2\n00:00:03.000 --> 00:00:07.000\nsecond\n\n3\n00:00:10.000 --> 00:00:11.500\nlast\n"
        );
    }

    #[test]
    fn arrival_order_does_not_matter_and_a_cue_before_the_take_is_dropped() {
        let vtt = render(
            &[
                cue("b", 60, 1000),
                cue("a", 30, 1000),
                cue("early", 10, 1000),
            ],
            30,
            30,
        )
        .expect("cues");
        assert!(vtt.contains("00:00:00.000 --> 00:00:01.000\na\n"), "{vtt}");
        assert!(vtt.contains("00:00:01.000 --> 00:00:02.000\nb\n"), "{vtt}");
        assert!(!vtt.contains("early"), "{vtt}");
    }

    #[test]
    fn a_cue_replaced_on_its_own_frame_is_never_shown_and_numbering_stays_whole() {
        let vtt = render(
            &[
                cue("gone", 30, 4000),
                cue("kept", 30, 1000),
                cue("next", 60, 1000),
            ],
            0,
            30,
        )
        .expect("cues");
        assert!(!vtt.contains("gone"), "{vtt}");
        assert!(
            vtt.contains("\n1\n00:00:01.000 --> 00:00:02.000\nkept\n"),
            "{vtt}"
        );
        assert!(
            vtt.contains("\n2\n00:00:02.000 --> 00:00:03.000\nnext\n"),
            "{vtt}"
        );
    }

    #[test]
    fn text_cannot_break_out_of_its_cue() {
        let vtt = render(
            &[cue("a <b> & c\n\n--> 00:00:09.000\n  two  ", 0, 1000)],
            0,
            30,
        )
        .expect("cue");
        assert!(
            vtt.contains("a &lt;b&gt; &amp; c\n--&gt; 00:00:09.000\ntwo\n"),
            "{vtt}"
        );
        assert_eq!(vtt.matches(" --> ").count(), 1, "one timing line: {vtt}");
    }

    fn pc(at_frame: u64, text: &str, duration_frames: Option<u64>) -> PackageCue {
        PackageCue {
            at_frame,
            text: text.into(),
            duration_frames,
        }
    }

    fn airing(from: u64, item: Option<&str>, start: u64) -> Airing {
        Airing {
            from,
            item: item.map(str::to_string),
            start,
        }
    }

    #[test]
    fn package_cues_follow_each_airing_and_end_with_it() {
        let mut captions = HashMap::new();
        captions.insert(
            "a".to_string(),
            ItemCaptions {
                cues: vec![
                    pc(0, "a0", None),
                    pc(60, "a60", Some(15)),
                    pc(150, "a150", None),
                ],
                item_duration_frames: None,
            },
        );
        captions.insert(
            "timed".to_string(),
            ItemCaptions {
                cues: vec![pc(10, "t10", None), pc(40, "t40", None)],
                item_duration_frames: Some(40),
            },
        );
        // a on air 100..200, timed 200..(open), a again from 400 (a re-take).
        let log = [
            airing(100, Some("a"), 100),
            airing(200, Some("timed"), 200),
            airing(400, Some("a"), 400),
        ];
        let cues = package_cues(&log, &captions, 30, 10_000);
        let got: Vec<(&str, u64, u64, Option<u64>)> = cues
            .iter()
            .map(|c| (c.text.as_str(), c.frame, c.duration_ms, c.until_frame))
            .collect();
        assert_eq!(
            got,
            vec![
                ("a0", 100, 4000, Some(200)),
                ("a60", 160, 500, Some(200)),
                // a150 at 250: a had left the air at 200
                ("t10", 210, 4000, Some(240)),
                // t40 at 240: the timed item ended at 240
                ("a0", 400, 4000, None),
                ("a60", 460, 500, None),
                ("a150", 550, 4000, None),
            ]
        );
        // `now` bounds what aired: nothing after frame 459.
        let early = package_cues(&log, &captions, 30, 459);
        assert_eq!(early.last().map(|c| c.frame), Some(400));
    }

    #[test]
    fn an_item_put_back_mid_run_keeps_its_timeline_and_skips_what_it_missed() {
        let mut captions = HashMap::new();
        captions.insert(
            "a".to_string(),
            ItemCaptions {
                cues: vec![pc(10, "x", None), pc(100, "y", None)],
                item_duration_frames: None,
            },
        );
        // a taken at 0, the fallback at 50, a put back at 80 on its old timeline.
        let log = [
            airing(0, Some("a"), 0),
            airing(50, None, 50),
            airing(80, Some("a"), 0),
        ];
        let frames: Vec<u64> = package_cues(&log, &captions, 30, 1000)
            .iter()
            .map(|c| c.frame)
            .collect();
        assert_eq!(frames, vec![10, 100]);
    }

    #[test]
    fn the_airing_log_drops_repeats_and_a_render_cuts_at_the_airings_end() {
        let mut log = Vec::new();
        push_airing(&mut log, Some("a"), 10, 10);
        push_airing(&mut log, Some("a"), 10, 40); // a resync leaving a where it is
        push_airing(&mut log, None, 50, 50);
        push_airing(&mut log, None, 60, 60);
        push_airing(&mut log, Some("a"), 70, 70); // a re-take of the same item
        assert_eq!(
            log,
            vec![
                airing(10, Some("a"), 10),
                airing(50, None, 50),
                airing(70, Some("a"), 70)
            ]
        );
        // A cue of 4 s whose item left after 1 s ends at 1 s.
        let vtt = render(
            &[Cue {
                text: "cut".into(),
                frame: 30,
                duration_ms: 4000,
                until_frame: Some(60),
                ..Cue::default()
            }],
            0,
            30,
        )
        .expect("cue");
        assert!(
            vtt.contains("00:00:01.000 --> 00:00:02.000\ncut\n"),
            "{vtt}"
        );
    }

    #[test]
    fn no_cues_no_file() {
        assert_eq!(render(&[], 0, 30), None);
        assert_eq!(render(&[cue("before", 5, 1000)], 10, 30), None);
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("show_ep_x.mp4");
        assert_eq!(write_sidecar(&video, &[], 0, 30).expect("ok"), None);
        assert!(!dir.path().join("show_ep_x.vtt").exists());
        let written = write_sidecar(&video, &[cue("hi", 0, 1000)], 0, 30)
            .expect("ok")
            .expect("written");
        assert_eq!(written, dir.path().join("show_ep_x.vtt"));
        assert!(std::fs::read_to_string(written)
            .expect("read")
            .starts_with("WEBVTT\n"));
    }
}
