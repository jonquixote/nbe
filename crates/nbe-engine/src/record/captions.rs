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

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::RecordError;

/// One cue: its text (already validated by the control plane: at most two
/// lines), the master frame it starts on, and how long it stays up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    pub text: String,
    pub frame: u64,
    pub duration_ms: u64,
}

/// Cues retained per take; past the cap the oldest sheds (as markers do).
/// 4096 cues is over three hours at one cue every three seconds.
pub const MAX_CUES: usize = 4096;

static STORE: Mutex<Vec<Cue>> = Mutex::new(Vec::new());

/// Record one cue for the current take, shedding the oldest past [`MAX_CUES`].
pub fn add(cue: Cue) {
    let mut guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= MAX_CUES {
        guard.remove(0);
    }
    guard.push(cue);
}

/// Snapshot the take's cues, in arrival order.
pub fn list() -> Vec<Cue> {
    STORE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Drop all cues (take boundary, show load and stop, test seam).
pub fn clear() {
    STORE.lock().unwrap_or_else(|e| e.into_inner()).clear();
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
            (start, start + c.duration_ms, payload(&c.text))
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
        }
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
