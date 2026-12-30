//! The stream's delay line (spec v0.4.46 row 14; sheet 4 A8: "delay + dump:
//! seconds up to the user, coder picks a reasonable maximum, not always on").
//!
//! Every payload the stream thread hands the RTMP publisher passes through
//! here first. With no delay it goes straight through, as before. With a
//! delay, each payload waits until the delay has passed since it was made,
//! then goes, in the order made. The recording never passes through here:
//! only the audience is behind.
//!
//! DUMP drops what has not gone out yet (the operator's "that must not
//! air") and keeps the delay. Each held video unit is dropped; each held
//! audio packet is replaced, in place, by a silent one carrying its own
//! timestamp. The audience hears silence over the last picture for as long
//! as was held, the audio timeline has no hole, and the next picture is a
//! keyframe: video made after the dump waits for one (the stream thread asks
//! the encoder for one), so the audience's decoder never sees a frame whose
//! reference was dropped. Sequence headers are never dropped.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The longest delay the operator may set: a minute holds about 45 MB at the
/// stream's 6 Mb/s, and is far past the seven to ten seconds a news delay
/// runs.
pub const MAX_DELAY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
}

/// One payload, made at `due - delay`, to go out at `due`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub kind: Kind,
    /// Shared: every place the stream goes to holds the same bytes.
    pub payload: Arc<Vec<u8>>,
    pub ts_ms: u32,
    pub due: Instant,
}

/// What a dump did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dumped {
    pub video_dropped: u64,
    pub audio_silenced: u64,
    /// Audio dropped because no silent packet was at hand (a stream with no
    /// AAC encoder carries no audio to silence).
    pub audio_dropped: u64,
}

pub struct DelayLine {
    delay: Duration,
    held: VecDeque<Held>,
    /// Since a dump: video waits for a keyframe.
    await_key: bool,
    /// Video units made after a dump and dropped before its keyframe.
    pub video_dropped_awaiting_key: u64,
}

/// An FLV video tag that is a sequence header (`0x17 0x00`).
fn is_video_header(p: &[u8]) -> bool {
    p.len() >= 2 && p[0] == 0x17 && p[1] == 0x00
}

/// An FLV video tag that is a keyframe (`0x17`, an AVC NALU or header).
fn is_keyframe(p: &[u8]) -> bool {
    !p.is_empty() && p[0] == 0x17
}

/// An FLV audio tag that is the AAC sequence header (`0xAF 0x00`).
fn is_audio_header(p: &[u8]) -> bool {
    p.len() >= 2 && p[0] == 0xAF && p[1] == 0x00
}

impl DelayLine {
    /// A line `delay` long, at most [`MAX_DELAY`].
    pub fn new(delay: Duration) -> Self {
        Self {
            delay: delay.min(MAX_DELAY),
            held: VecDeque::new(),
            await_key: false,
            video_dropped_awaiting_key: 0,
        }
    }

    /// The line of a place the stream comes to while it runs (v0.4.46 row 42):
    /// its first picture is a keyframe.
    pub fn from_a_keyframe(delay: Duration) -> Self {
        Self {
            await_key: true,
            ..Self::new(delay)
        }
    }

    pub fn delay(&self) -> Duration {
        self.delay
    }

    /// Payloads held, not yet out.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Takes one payload made `now`. A video unit made after a dump and
    /// before the next keyframe is dropped here (false); everything else is
    /// held until its time (true).
    pub fn push(
        &mut self,
        kind: Kind,
        payload: impl Into<Arc<Vec<u8>>>,
        ts_ms: u32,
        now: Instant,
    ) -> bool {
        let payload = payload.into();
        if kind == Kind::Video && self.await_key {
            if is_keyframe(&payload) {
                self.await_key = false;
            } else {
                self.video_dropped_awaiting_key += 1;
                return false;
            }
        }
        self.held.push_back(Held {
            kind,
            payload,
            ts_ms,
            due: now + self.delay,
        });
        true
    }

    /// The timestamp of the first payload held.
    pub fn first_ts(&self) -> Option<u32> {
        self.held.front().map(|h| h.ts_ms)
    }

    /// When the next payload came due, if it has.
    pub fn next_due(&self, now: Instant) -> Option<Instant> {
        self.held.front().map(|h| h.due).filter(|due| *due <= now)
    }

    /// The next payload whose time has come, in the order made.
    pub fn pop_due(&mut self, now: Instant) -> Option<Held> {
        if self.held.front().is_some_and(|h| h.due <= now) {
            self.held.pop_front()
        } else {
            None
        }
    }

    /// DUMP: drop every held video unit and silence every held audio packet
    /// (`silent_audio`, a whole FLV audio tag, or drop them when there is
    /// none), each keeping its place and its time; sequence headers stay.
    /// Video made from now on waits for a keyframe.
    pub fn dump(&mut self, silent_audio: Option<&[u8]>) -> Dumped {
        let mut d = Dumped::default();
        let held = std::mem::take(&mut self.held);
        for mut h in held {
            match h.kind {
                Kind::Video if is_video_header(&h.payload) => self.held.push_back(h),
                Kind::Video => d.video_dropped += 1,
                Kind::Audio if is_audio_header(&h.payload) => self.held.push_back(h),
                Kind::Audio => match silent_audio {
                    Some(s) => {
                        h.payload = Arc::new(s.to_vec());
                        d.audio_silenced += 1;
                        self.held.push_back(h);
                    }
                    None => d.audio_dropped += 1,
                },
            }
        }
        self.await_key = true;
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 3] = [0x17, 0x01, 0xAA];
    const INTER: [u8; 3] = [0x27, 0x01, 0xBB];
    const VSEQ: [u8; 3] = [0x17, 0x00, 0x01];
    const AAC: [u8; 3] = [0xAF, 0x01, 0xCC];
    const ASEQ: [u8; 3] = [0xAF, 0x00, 0x12];
    const SILENT: [u8; 3] = [0xAF, 0x01, 0x00];

    fn drain(line: &mut DelayLine, now: Instant) -> Vec<Held> {
        std::iter::from_fn(|| line.pop_due(now)).collect()
    }

    #[test]
    fn with_no_delay_each_payload_goes_at_once_in_order() {
        let t0 = Instant::now();
        let mut line = DelayLine::new(Duration::ZERO);
        line.push(Kind::Video, KEY.to_vec(), 0, t0);
        line.push(Kind::Audio, AAC.to_vec(), 0, t0);
        let out = drain(&mut line, t0);
        assert_eq!(
            out.iter().map(|h| h.kind).collect::<Vec<_>>(),
            [Kind::Video, Kind::Audio]
        );
        assert_eq!(line.held(), 0);
    }

    #[test]
    fn a_delayed_payload_waits_its_delay_then_goes_in_the_order_made() {
        let t0 = Instant::now();
        let d = Duration::from_secs(7);
        let mut line = DelayLine::new(d);
        line.push(Kind::Video, KEY.to_vec(), 0, t0);
        line.push(Kind::Audio, AAC.to_vec(), 0, t0 + Duration::from_millis(20));
        assert!(
            drain(&mut line, t0 + d - Duration::from_millis(1)).is_empty(),
            "not before its time"
        );
        let first = drain(&mut line, t0 + d);
        assert_eq!(
            first.len(),
            1,
            "the first, made at t0, is due at t0 + 7 s; the second 20 ms later"
        );
        assert_eq!(first[0].kind, Kind::Video);
        assert_eq!(
            drain(&mut line, t0 + d + Duration::from_millis(20)).len(),
            1
        );
    }

    #[test]
    fn the_longest_delay_is_a_minute() {
        assert_eq!(DelayLine::new(Duration::from_secs(600)).delay(), MAX_DELAY);
        assert_eq!(
            DelayLine::new(Duration::from_secs(10)).delay(),
            Duration::from_secs(10)
        );
    }

    #[test]
    fn a_dump_drops_held_video_and_silences_held_audio_in_place_keeping_their_times() {
        let t0 = Instant::now();
        let d = Duration::from_secs(5);
        let mut line = DelayLine::new(d);
        line.push(Kind::Video, VSEQ.to_vec(), 0, t0);
        line.push(Kind::Audio, ASEQ.to_vec(), 0, t0);
        line.push(Kind::Video, KEY.to_vec(), 0, t0);
        line.push(
            Kind::Audio,
            AAC.to_vec(),
            21,
            t0 + Duration::from_millis(21),
        );
        line.push(
            Kind::Video,
            INTER.to_vec(),
            33,
            t0 + Duration::from_millis(33),
        );
        line.push(
            Kind::Audio,
            AAC.to_vec(),
            43,
            t0 + Duration::from_millis(43),
        );
        let dumped = line.dump(Some(&SILENT));
        assert_eq!(
            dumped,
            Dumped {
                video_dropped: 2,
                audio_silenced: 2,
                audio_dropped: 0
            }
        );
        let out = drain(&mut line, t0 + d + Duration::from_secs(1));
        assert_eq!(
            out.iter()
                .map(|h| (h.kind, h.payload.to_vec(), h.ts_ms))
                .collect::<Vec<_>>(),
            [
                (Kind::Video, VSEQ.to_vec(), 0),
                (Kind::Audio, ASEQ.to_vec(), 0),
                (Kind::Audio, SILENT.to_vec(), 21),
                (Kind::Audio, SILENT.to_vec(), 43),
            ],
            "headers stay; the audio keeps its times as silence; no held picture airs"
        );
    }

    #[test]
    fn a_dump_keeps_the_delay_silence_goes_out_when_the_audio_would_have() {
        let t0 = Instant::now();
        let d = Duration::from_secs(5);
        let mut line = DelayLine::new(d);
        line.push(Kind::Audio, AAC.to_vec(), 0, t0);
        line.push(
            Kind::Audio,
            AAC.to_vec(),
            21,
            t0 + Duration::from_millis(21),
        );
        line.dump(Some(&SILENT));
        assert!(
            drain(&mut line, t0 + d - Duration::from_millis(1)).is_empty(),
            "the silence is still behind by the delay"
        );
        assert_eq!(drain(&mut line, t0 + d).len(), 1);
        let after = t0 + Duration::from_secs(1);
        line.push(Kind::Video, KEY.to_vec(), 1000, after);
        assert!(drain(&mut line, after + d - Duration::from_millis(1))
            .iter()
            .all(|h| h.kind == Kind::Audio));
        assert_eq!(
            drain(&mut line, after + d).len(),
            1,
            "what is made after the dump is behind by the delay too"
        );
    }

    #[test]
    fn after_a_dump_video_waits_for_a_keyframe() {
        let t0 = Instant::now();
        let mut line = DelayLine::new(Duration::ZERO);
        line.dump(Some(&SILENT));
        assert!(
            !line.push(Kind::Video, INTER.to_vec(), 33, t0),
            "an inter frame whose reference was dumped"
        );
        assert!(
            line.push(Kind::Audio, AAC.to_vec(), 40, t0),
            "audio does not wait"
        );
        assert!(line.push(Kind::Video, KEY.to_vec(), 66, t0), "the keyframe");
        assert!(
            line.push(Kind::Video, INTER.to_vec(), 100, t0),
            "and what follows it"
        );
        assert_eq!(line.video_dropped_awaiting_key, 1);
        assert_eq!(
            drain(&mut line, t0)
                .iter()
                .map(|h| h.ts_ms)
                .collect::<Vec<_>>(),
            [40, 66, 100]
        );
    }

    #[test]
    fn with_no_silent_packet_a_dump_drops_the_held_audio_too() {
        let t0 = Instant::now();
        let mut line = DelayLine::new(Duration::from_secs(3));
        line.push(Kind::Audio, ASEQ.to_vec(), 0, t0);
        line.push(Kind::Audio, AAC.to_vec(), 21, t0);
        assert_eq!(
            line.dump(None),
            Dumped {
                video_dropped: 0,
                audio_silenced: 0,
                audio_dropped: 1
            }
        );
        assert_eq!(line.held(), 1, "the header stays");
    }
}
