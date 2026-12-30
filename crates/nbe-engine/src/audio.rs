//! The audio graph (Prompt 06, SPEC §8).
//!
//! The graph is **offline-renderable**: `AudioGraph::render` fills a buffer
//! with no device present. That is not a testing convenience, it is the
//! design — every §8 acceptance criterion is a measurement over samples
//! (AC-13 latency, AC-18 isolation, AC-19 click-free), and a graph that only
//! works with a device open cannot be measured. The device is one consumer of
//! this graph, never its owner.
//!
//! Clock discipline (SPEC §8.9): there is one clock. A source is read at the
//! sample offset its item's position implies —
//! `(F - t0) * sampleRate / houseFrameRate` — never from a cursor that
//! advances on its own, so a frame and its audio cannot disagree.
//!
//! Real-time discipline (SPEC §8.9, §7.13): `render` allocates nothing and
//! locks nothing, so it is safe to call from a device callback.

use std::collections::BTreeMap;

use crate::record::PartOf;

pub const SAMPLE_RATE: u32 = 48_000;
/// Interleaved stereo throughout.
pub const CHANNELS: usize = 2;

/// SPEC §8.7.1: no gain change is a sample step.
pub const MIN_RAMP_MS: f32 = 5.0;
pub const DEFAULT_RAMP_MS: f32 = 10.0;
pub const MAX_RAMP_MS: f32 = 50.0;
/// The longest a level fade runs (v0.4.46 row 17): a level that moves with a
/// transition takes the transition's length, which a click-free ramp's
/// window ([`MAX_RAMP_MS`]) is far too short for. Content never changes
/// during a fade, so its length is a matter of taste, not of clicks.
pub const MAX_FADE_MS: f32 = 10_000.0;

/// The whole show's mute, as it is when this block begins, on what is written
/// down of a part of it: the captions' microphone, or its track in the take. A
/// show that is muted gives nothing, whichever way its sound is kept.
fn hush(part: &mut [f32], mut open: Ramp) {
    if open.value() == 1.0 && open.target == 1.0 {
        return;
    }
    for frame in part.as_chunks_mut::<CHANNELS>().0 {
        let g = open.advance();
        frame.iter_mut().for_each(|v| *v *= g);
    }
}

/// SPEC §8.1's bus table. The names are the wire names the control plane
/// validates in `audio.bus.set`; a second spelling of `guestReturn` would be a
/// bug that only shows up on air.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BusId {
    Mic,
    Clip,
    Music,
    Sfx,
    Guest,
    Master,
    GuestReturn,
    Ifb,
}

impl BusId {
    pub const ALL: &'static [BusId] = &[
        BusId::Mic,
        BusId::Clip,
        BusId::Music,
        BusId::Sfx,
        BusId::Guest,
        BusId::Master,
        BusId::GuestReturn,
        BusId::Ifb,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            BusId::Mic => "mic",
            BusId::Clip => "clip",
            BusId::Music => "music",
            BusId::Sfx => "sfx",
            BusId::Guest => "guest",
            BusId::Master => "master",
            BusId::GuestReturn => "guestReturn",
            BusId::Ifb => "ifb",
        }
    }

    /// Not `FromStr`: the failure mode is "not a bus name", which is an
    /// `Option`, not an error type worth defining.
    pub fn parse(s: &str) -> Option<BusId> {
        BusId::ALL.iter().copied().find(|b| b.as_str() == s)
    }

    /// Buses that carry program audio into the master mix. `guestReturn` and
    /// `ifb` are outputs, not contributors — routing them into master is how
    /// feedback loops get built.
    fn feeds_master(&self) -> bool {
        matches!(
            self,
            BusId::Mic | BusId::Clip | BusId::Music | BusId::Sfx | BusId::Guest
        )
    }
}

/// A gain that moves to its target over a ramp instead of stepping (§8.7.1).
#[derive(Debug, Clone, Copy)]
pub struct Ramp {
    current: f32,
    target: f32,
    step: f32,
}

impl Ramp {
    pub fn new(value: f32) -> Self {
        Self {
            current: value,
            target: value,
            step: 0.0,
        }
    }

    /// Move toward `target` over `ms`, clamped to the §8.7.1 window.
    pub fn to(&mut self, target: f32, ms: f32) {
        let ms = ms.clamp(MIN_RAMP_MS, MAX_RAMP_MS);
        let frames = (ms / 1000.0 * SAMPLE_RATE as f32).max(1.0);
        self.target = target;
        self.step = (target - self.current) / frames;
    }

    /// Move toward `target` over `ms`, up to [`MAX_FADE_MS`]: a level fade,
    /// not a click-free ramp (v0.4.46 row 17). Never shorter than the ramp
    /// floor.
    pub fn fade(&mut self, target: f32, ms: f32) {
        let ms = ms.clamp(MIN_RAMP_MS, MAX_FADE_MS);
        let frames = (ms / 1000.0 * SAMPLE_RATE as f32).max(1.0);
        self.target = target;
        self.step = (target - self.current) / frames;
    }

    /// Advance one sample frame and return the gain to apply.
    #[inline]
    pub fn advance(&mut self) -> f32 {
        if (self.target - self.current).abs() <= self.step.abs() {
            self.current = self.target;
            self.step = 0.0;
        } else {
            self.current += self.step;
        }
        self.current
    }

    pub fn value(&self) -> f32 {
        self.current
    }

    /// Be where it was going.
    fn settle(&mut self) {
        self.current = self.target;
        self.step = 0.0;
    }
}

/// Who talkback talks to (v0.4.46 row 11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TalkTarget {
    All,
    Guest(String),
}

impl TalkTarget {
    fn hears(&self, guest_id: &str) -> bool {
        match self {
            TalkTarget::All => true,
            TalkTarget::Guest(g) => g == guest_id,
        }
    }
}

pub fn db_to_linear(db: f32) -> f32 {
    if db <= -60.0 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

pub fn linear_to_db(v: f32) -> f32 {
    if v <= 0.000_001 {
        -120.0
    } else {
        20.0 * v.log10()
    }
}

/// What the microphone hears while it is muted, among the levels
/// ([`AudioGraph::bus_peaks`], SPEC §10.1): so that somebody who talks into it
/// can be told that nobody hears them.
pub const MIC_IN: &str = "micIn";

/// The same of a guest who is muted or backstage, before their id: so that the
/// operator sees that their voice arrives.
pub const GUEST_IN: &str = "guestIn:";

/// One bus: gain, mute, and metering (§8.2).
#[derive(Debug)]
pub struct Bus {
    pub id: BusId,
    gain: Ramp,
    mute: Ramp,
    /// Of a guest's bus (v0.4.46 row 92): shut while they are backstage. Not
    /// the mute, which is the operator's and stays as it was set.
    door: Ramp,
    peak: f32,
    rms_accum: f64,
    rms_count: u64,
    /// The level the operator set (`audio.bus.set`, §16.8), 0 dB until then.
    /// A take swaps an element bus back to it (D4): a take sets the clip
    /// bus's gain from its audio mode, and must not reset an operator's music
    /// or sfx level.
    operator_db: f32,
    /// The level the item on the View sets for this bus (v0.4.46 row 17:
    /// the library's level in that scene), over the operator's while that
    /// item is on air. `None`: the operator's level holds.
    scene_db: Option<f32>,
    /// The per-frame gain of the last program render, so a guest's
    /// mix-minus return (rendered after it, for the same samples) applies
    /// the gains the program applied without advancing the ramps a second
    /// time. `trace_len` frames are valid.
    trace: Vec<f32>,
    trace_len: usize,
    /// The peak before the gain and the mute, of the microphone's bus or a
    /// guest's while it is shut (v0.4.46 rows 53, 92): what nobody hears.
    unheard: f32,
    /// Of a voice's bus (v0.4.46 row 55): whether somebody speaks on it.
    talker: Option<Box<crate::under_voice::Talker>>,
    /// What the last program render had of it: the sum of the squares.
    power: f64,
}

impl Bus {
    fn new(id: BusId) -> Self {
        let speaks = matches!(id, BusId::Mic | BusId::Guest);
        Self {
            talker: speaks.then(|| Box::new(crate::under_voice::Talker::default())),
            power: 0.0,
            id,
            gain: Ramp::new(1.0),
            mute: Ramp::new(1.0),
            door: Ramp::new(1.0),
            peak: 0.0,
            rms_accum: 0.0,
            rms_count: 0,
            operator_db: 0.0,
            scene_db: None,
            trace: Vec::new(),
            trace_len: 0,
            unheard: 0.0,
        }
    }

    /// Whether nobody hears it: muted, or its guest is backstage.
    fn is_shut(&self) -> bool {
        self.mute.target == 0.0 || self.door.target == 0.0
    }

    /// The gain to apply at frame `f` of a return render: the program's
    /// traced gain when the program rendered this block, else the next ramp
    /// step (a return rendered on its own, as the graph tests do).
    fn return_gain(&mut self, f: usize, frames: usize) -> f32 {
        if self.trace_len >= frames {
            self.trace[f]
        } else {
            self.next_gain()
        }
    }

    /// The operator's level (`audio.bus.set`): the level a take returns this
    /// bus to, and its gain now unless the item on the View sets its own
    /// (v0.4.46 row 17). Applied through [`AudioGraph::set_bus_operator_db`],
    /// which keeps a swap in flight whole.
    fn set_operator_db(&mut self, db: f32) {
        self.operator_db = db.clamp(-60.0, 12.0);
    }

    pub fn operator_gain_db(&self) -> f32 {
        self.operator_db
    }

    /// The View item's own level for this bus (v0.4.46 row 17), or `None`.
    pub fn scene_gain_db(&self) -> Option<f32> {
        self.scene_db
    }

    /// Record the View item's own level without moving the gain: a take
    /// whose swap brings the bus up to [`Self::effective_gain_db`].
    pub fn set_scene_db_only(&mut self, db: Option<f32>) {
        self.scene_db = db.map(|d| d.clamp(-60.0, 12.0));
    }

    /// The level this bus plays at: the View item's own, else the operator's.
    pub fn effective_gain_db(&self) -> f32 {
        self.scene_db.unwrap_or(self.operator_db)
    }

    /// The gain applied now (after the mute), in dB: what a ramp has reached.
    pub fn gain_now_db(&self) -> f32 {
        linear_to_db(self.gain.value() * self.mute.value() * self.door.value())
    }

    /// SPEC §8.2: −60 dB to +12 dB.
    pub fn set_gain_db(&mut self, db: f32, ramp_ms: f32) {
        self.gain.to(db_to_linear(db.clamp(-60.0, 12.0)), ramp_ms);
    }

    pub fn set_muted(&mut self, muted: bool, ramp_ms: f32) {
        self.mute.to(if muted { 0.0 } else { 1.0 }, ramp_ms);
    }

    #[inline]
    fn next_gain(&mut self) -> f32 {
        self.gain.advance() * self.mute.advance() * self.door.advance()
    }

    /// Advance the ramps for `frames` without contributing signal.
    ///
    /// A bus's gain is state, not signal: skipping the ramp because the bus
    /// happens to have no source freezes a fade half-way, and a swap waiting
    /// for silence then waits forever.
    fn advance_silent(&mut self, frames: usize) {
        self.trace_len = 0;
        for _ in 0..frames {
            self.next_gain();
        }
    }

    fn observe(&mut self, sample: f32) {
        let a = sample.abs();
        if a > self.peak {
            self.peak = a;
        }
        self.rms_accum += (sample as f64) * (sample as f64);
        self.rms_count += 1;
    }

    pub fn peak_dbfs(&self) -> f32 {
        linear_to_db(self.peak)
    }

    pub fn rms_dbfs(&self) -> f32 {
        if self.rms_count == 0 {
            return -120.0;
        }
        linear_to_db(((self.rms_accum / self.rms_count as f64).sqrt()) as f32)
    }

    pub fn reset_meters(&mut self) {
        self.peak = 0.0;
        self.unheard = 0.0;
        self.rms_accum = 0.0;
        self.rms_count = 0;
    }
}

/// How loud a source is, linear; one that is changed gets there in 30 ms. It
/// is worked out from the place in the show, not counted: the program and each
/// guest's return play the same source, and have it alike.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    from: f32,
    to: f32,
    /// The sample it starts from `from` at.
    since: i64,
}

impl From<f32> for Level {
    fn from(gain: f32) -> Self {
        Self {
            from: gain,
            to: gain,
            since: 0,
        }
    }
}

impl Level {
    const SAMPLES: i64 = SAMPLE_RATE as i64 * 30 / 1000;

    #[inline]
    fn at(self, sample: i64) -> f32 {
        let gone = (sample - self.since).clamp(0, Self::SAMPLES);
        self.from + (self.to - self.from) * gone as f32 / Self::SAMPLES as f32
    }

    /// From where it is at `sample`, to `to`.
    fn go(&mut self, to: f32, sample: i64) {
        if to != self.to {
            *self = Self {
                from: self.at(sample),
                to,
                since: sample,
            };
        }
    }
}

/// What a bus is fed by. Sources are pre-rendered or generated; nothing here
/// reads a file (SPEC §8.9's rule: decode happens at load/arm, elsewhere).
#[derive(Debug, Clone)]
pub enum Source {
    /// Interleaved stereo PCM, read at a master-clock-derived offset.
    Pcm {
        samples: std::sync::Arc<Vec<f32>>,
        /// The master frame this source went on air (SPEC §12.1's `t0`).
        t0: u64,
        /// After how many samples it begins again; `None`: it plays once.
        round: Option<u64>,
        /// Linear gain: the element's `audio.gainDb` (the device-audio design
        /// record, D4; U2), or the one its scene was given (v0.4.46 row 67).
        /// 1.0 for a source no element declares.
        gain: Level,
    },
    /// A test tone, for the synthetic guest bus and the acceptance tests.
    Tone { hz: f32, amplitude: f32 },
    /// A live input (a camera's mic, sprint PR C): whatever the device
    /// delivered since the last block, read from its ring (`live.rs`).
    Live {
        input: std::sync::Arc<crate::live::LiveAudio>,
        gain: f32,
    },
}

impl Source {
    /// A live input at unity.
    fn open(input: &std::sync::Arc<crate::live::LiveAudio>) -> Self {
        Source::Live {
            input: input.clone(),
            gain: 1.0,
        }
    }

    /// Whether `next` is this same live input at this same level, so that it
    /// can play on. A clip starts anew with its item.
    fn goes_on_as(&self, next: &Self) -> bool {
        matches!(
            (self, next),
            (
                Source::Live { input: a, gain: x },
                Source::Live { input: b, gain: y },
            ) if std::sync::Arc::ptr_eq(a, b) && x == y
        )
    }

    /// Whether `next` is this same file from the same moment on, or this same
    /// live input at its level: at most how loud it is differs.
    fn is_same_as(&self, next: &Self) -> bool {
        match (self, next) {
            (
                Source::Pcm {
                    samples: a,
                    t0: from_a,
                    round: round_a,
                    ..
                },
                Source::Pcm {
                    samples: b,
                    t0: from_b,
                    round: round_b,
                    ..
                },
            ) => std::sync::Arc::ptr_eq(a, b) && from_a == from_b && round_a == round_b,
            _ => self.goes_on_as(next),
        }
    }

    /// Whether this Mac plays it by itself, beside the show.
    fn is_heard_here(&self) -> bool {
        matches!(self, Source::Live { input, .. } if input.is_heard_here())
    }
}

/// A content swap waiting for its bus to reach silence (§8.7.1).
#[derive(Debug)]
struct PendingSwap {
    bus: BusId,
    sources: Option<Vec<Source>>,
    target_db: f32,
    ramp_ms: f32,
}

/// A soundboard voice: RAM-resident, triggered, plays once (§8.4).
#[derive(Debug)]
struct Voice {
    samples: std::sync::Arc<Vec<f32>>,
    position: usize,
    playback_id: u64,
    asset_id: String,
    gain: Ramp,
    stopping: bool,
    /// Step 6's voice line (a draft, the user's ruling of 2026-11-20 19:55):
    /// the loudest sample this voice put into the sfx sum (after its own
    /// gain, linear), the master sample it fell on, and the sfx bus's level
    /// after the bus's gain at that same sample. `peak_idx` is where in the
    /// current block the voice's peak fell, until the bus's level there is
    /// read.
    peak: f32,
    peak_sample: i64,
    bus_at_peak: f32,
    peak_idx: Option<usize>,
    /// The master sample its first sample falls on, when it was asked to
    /// start at a frame (a sting's audio, v0.4.43 row 2); `None` once it has
    /// started, or for a trigger, which starts at once.
    start_sample: Option<i64>,
    /// Long enough to be spoken over: it goes under a voice as music does
    /// (v0.4.46 row 55).
    bed: bool,
}

/// Why a soundboard voice ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceEnd {
    /// It played to its last sample.
    Finished,
    /// A stop ramped it to zero (`soundboard.stop`, or every voice stopped).
    Stopped,
}

impl VoiceEnd {
    pub fn as_str(self) -> &'static str {
        match self {
            VoiceEnd::Finished => "finished",
            VoiceEnd::Stopped => "stopped",
        }
    }
}

/// A soundboard voice that ended, as the render left it: read off the audio
/// thread by [`AudioGraph::take_ended_voices`], so the render itself never
/// logs (prompt06's allocation gate measures it).
#[derive(Debug, Clone)]
pub struct EndedVoice {
    pub playback_id: u64,
    pub asset_id: String,
    /// Frames (stereo pairs) the voice rendered, of `frames_total`.
    pub frames_rendered: u64,
    pub frames_total: u64,
    /// The voice's own peak in dBFS, after its gain; -120 when it was silent.
    pub peak_dbfs: f32,
    /// The master sample the peak fell on.
    pub peak_sample: i64,
    /// The sfx bus's level at that sample, after the bus's gain, in dBFS.
    pub bus_at_peak_dbfs: f32,
    pub reason: VoiceEnd,
}

/// Ducking state for the music bus (§8.3).
#[derive(Debug)]
pub struct Ducker {
    pub enabled: bool,
    pub depth_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    gain: Ramp,
}

impl Default for Ducker {
    fn default() -> Self {
        Self {
            enabled: false,
            depth_db: -6.0,
            attack_ms: 10.0,
            release_ms: 250.0,
            gain: Ramp::new(1.0),
        }
    }
}

/// The anchor's own monitor (SPEC §8.6.4: "program mix - anchor mic"), which
/// is what this Mac plays (v0.4.46 row 38): a voice played back beside its own
/// microphone comes round again, and late. So does an app of this Mac that the
/// show has the window of (row 50): it is heard here from the app itself. The
/// master chain's gains are the program's, frame for frame, so the rest sounds
/// as it does on the air; the limiter is its own, since its delay line holds
/// this mix.
struct Ifb {
    block: Vec<f32>,
    /// What a bus has in it that this Mac plays by itself.
    here: Vec<f32>,
    limiter: crate::limiter::MasterLimiter,
}

/// The audio graph.
pub struct AudioGraph {
    buses: BTreeMap<BusId, Bus>,
    /// Program sources by bus.
    sources: BTreeMap<BusId, Vec<Source>>,
    /// The show's microphone (v0.4.46 row 38): on the mic bus with every item,
    /// from the show's load until it is closed.
    mic: Option<std::sync::Arc<crate::live::LiveAudio>>,
    /// What this Mac plays when it is not the program itself.
    ifb: Option<Ifb>,
    /// Per-guest buses, keyed by guest id (§8.6).
    guests: BTreeMap<String, (Bus, Vec<Source>)>,
    voices: Vec<Voice>,
    next_playback_id: u64,
    pub ducker: Ducker,
    /// Music goes under a voice by itself (v0.4.46 row 55).
    under_voice: crate::under_voice::UnderVoice,
    /// Both of these per frame of the block being rendered: what is music is
    /// turned down by it.
    under_trace: Vec<f32>,
    house_frame_rate: u32,
    /// Samples rendered since the graph started, for drift measurement.
    rendered_samples: u64,
    /// The number of the block being rendered. A live input is read by it: its
    /// place in the show says nothing before START, when every block is due at
    /// the same one.
    block: u64,
    underruns: u64,
    /// Content swaps waiting for silence (§8.7.1).
    pending_swaps: Vec<PendingSwap>,
    /// Scratch buffers, allocated once so `render` allocates nothing.
    scratch: Vec<f32>,
    guest_scratch: BTreeMap<String, Vec<f32>>,
    /// The guests with no track of their own in the take, together (row 91).
    others_scratch: Vec<f32>,
    /// Per-guest return feeds, their scratch, and each return's peak (linear)
    /// since the meters were last reset (PR D; the guest return's meter, the
    /// user's ruling of 2026-11-15 17:30, item 7a).
    returns: BTreeMap<String, (crate::audio_ring::RingProducer, Vec<f32>, f32)>,
    /// Each guest's return level (`audio.bus.set {bus: "guestReturn",
    /// guestId}`, §16.8): a gain and a mute on what that guest hears, applied
    /// last, after the mix-minus. Its own, so it never touches the guest's
    /// bus into the program. 0 dB, open, from each connect.
    return_levels: BTreeMap<String, Bus>,
    /// Talkback (v0.4.46 row 11): who the operator's microphone is talking
    /// to, kept while the ramp falls so the voice fades out of their return.
    talk_to: Option<TalkTarget>,
    /// Talkback's share, 0 (off) to 1 (talking), ramped per frame: the mic
    /// leaves the program and every other return by it and enters the
    /// talked-to returns by it.
    talk: Ramp,
    /// `talk` per frame of the block `render_at` last mixed, so each return
    /// reads the values the program used (as the buses' `trace`).
    talk_trace: Vec<f32>,
    talk_trace_len: usize,
    /// The soundboard voices' sum for the block `render_at` last mixed, before
    /// the sfx bus's gain, so each guest's return adds the same samples to its
    /// sfx share without advancing the voices a second time (item 7b).
    /// Allocated like `scratch`; `voice_block` is how much of it holds that
    /// block (0: no voice sounded), and `voice_base` where the block began.
    voice_scratch: Vec<f32>,
    voice_block: usize,
    voice_base: i64,
    /// The sample after the last program block, where a level begins to move.
    next_sample: i64,
    /// Voices that ended since the last [`AudioGraph::take_ended_voices`].
    /// Allocated once (32): the render pushes only while there is room, and
    /// counts the rest in `ended_overflow`, so it never allocates.
    ended: Vec<EndedVoice>,
    ended_overflow: u64,
    /// Where a guest's voice goes as it comes in, whatever the show makes of
    /// it: their own file, while there is a take (v0.4.46 row 94). By their
    /// id, so that one who calls again goes on in the same.
    guest_taps: BTreeMap<String, std::sync::Arc<crate::record::AudioTap>>,
    /// Master-bus record tap (WU34, SPSC rewrite): `None` until `set_record_tap`. When
    /// present, `render` pushes a copy of the post-master mix into it via the
    /// tap's lock-free `push` (atomic head publish, preallocated ring, no
    /// file I/O, no allocation on the audio thread). No deadline change: the
    /// steady-state cost is one bounded memcpy.
    record_tap: Option<std::sync::Arc<crate::record::AudioTap>>,
    /// Master-bus stream tap (Prompt 10 repair round): the record tap's
    /// discipline, for the live stream. Same post-master mix, same lock-free
    /// push; a take and a stream each drain their own ring.
    stream_tap: Option<std::sync::Arc<crate::record::AudioTap>>,
    /// The microphone's bus as it goes on the air (v0.4.46 row 85), in the
    /// same way: what is said is written down from it.
    voice_tap: Option<std::sync::Arc<crate::record::AudioTap>>,
    /// The master auto-level (SPEC §8.2 #3, U7), before the compressor. Off
    /// until `show.load`.
    auto_level: crate::autolevel::AutoLevel,
    /// The master-bus compressor (SPEC §8.2 #1, U6), before the limiter.
    /// The bypass until `show.load` sets the show's or the default preset.
    compressor: crate::compressor::MasterCompressor,
    /// The master-bus limiter (SPEC §8.2; R26: this was a clamp).
    limiter: crate::limiter::MasterLimiter,
    /// The program's loudness and true peak, read on what leaves the limiter
    /// (SPEC §8.2 #3 and #4; U7's meter).
    program_meter: crate::loudness::ProgramMeter,
    /// The master frame of the next output sample: where the last block that
    /// left the limiter ended. `render_silence` pushes its block here, so the
    /// taps see one contiguous master timeline whether a block was mixed or
    /// filled with the catch-up's silence.
    next_out_pos: i64,
}

impl AudioGraph {
    pub fn new(house_frame_rate: u32) -> Self {
        let mut buses = BTreeMap::new();
        for id in BusId::ALL {
            buses.insert(*id, Bus::new(*id));
        }
        Self {
            buses,
            sources: BTreeMap::new(),
            mic: None,
            ifb: None,
            guests: BTreeMap::new(),
            voices: Vec::with_capacity(32),
            next_playback_id: 1,
            ducker: Ducker::default(),
            under_voice: crate::under_voice::UnderVoice::default(),
            under_trace: Vec::new(),
            house_frame_rate,
            rendered_samples: 0,
            block: 0,
            underruns: 0,
            pending_swaps: Vec::with_capacity(8),
            scratch: vec![0.0; 8192],
            voice_scratch: vec![0.0; 8192],
            others_scratch: vec![0.0; 8192],
            voice_block: 0,
            voice_base: 0,
            next_sample: 0,
            ended: Vec::with_capacity(32),
            ended_overflow: 0,
            guest_scratch: BTreeMap::new(),
            returns: BTreeMap::new(),
            return_levels: BTreeMap::new(),
            talk_to: None,
            talk: Ramp::new(0.0),
            talk_trace: Vec::new(),
            talk_trace_len: 0,
            guest_taps: BTreeMap::new(),
            record_tap: None,
            stream_tap: None,
            voice_tap: None,
            auto_level: crate::autolevel::AutoLevel::new(),
            compressor: crate::compressor::MasterCompressor::new(
                crate::compressor::preset("off").expect("off is a preset"),
            ),
            limiter: crate::limiter::MasterLimiter::new(crate::limiter::DEFAULT_CEILING_DBTP),
            program_meter: crate::loudness::ProgramMeter::new(),
            next_out_pos: 0,
        }
    }

    /// The delay the master limiter's lookahead puts on every sample that
    /// leaves the graph (§8.2's note; L3: 5 ms plus the true-peak filter's
    /// delay). Program out, the record tap and the stream tap all carry it.
    pub fn latency_frames(&self) -> usize {
        self.limiter.latency_frames()
    }

    /// Set the master limiter's ceiling: the show's `truePeakDbtp`, at
    /// `show.load` (L1).
    pub fn set_limiter_ceiling_dbtp(&mut self, dbtp: f64) {
        self.limiter.set_ceiling_dbtp(dbtp);
        if let Some(ifb) = &mut self.ifb {
            ifb.limiter.set_ceiling_dbtp(dbtp);
        }
    }

    /// The master limiter's ceiling in force, in dBTP.
    pub fn limiter_ceiling_dbtp(&self) -> f64 {
        self.limiter.ceiling_dbtp()
    }

    /// Set the master auto-level (`show.load`: off unless the show turns it
    /// on, toward the show's `loudnessTargetLufs`; v0.4.31).
    pub fn set_auto_level(&mut self, enabled: bool, target_lufs: f64) {
        self.auto_level.set(enabled, target_lufs);
    }

    /// The master auto-level in force.
    pub fn auto_level(&self) -> &crate::autolevel::AutoLevel {
        &self.auto_level
    }

    /// Set the master compressor (`show.load`: the show's, or `gentle`).
    /// A load starts from the show's settings, so it clears a bypass.
    pub fn set_compressor(&mut self, settings: crate::compressor::CompressorSettings) {
        self.compressor.set(settings);
        self.compressor.set_bypassed(false);
    }

    /// The operator's runtime change (`audio.compressor.set`, v0.4.34): new
    /// settings over those in force. Unlike a load it keeps a bypass, and the
    /// detector and reduction carry on, so the change ramps.
    pub fn adjust_compressor(&mut self, adjust: &crate::compressor::CompressorAdjust) {
        let s = adjust.apply_to(self.compressor.settings());
        self.compressor.set(s);
    }

    /// The operator's one-click bypass of the master compressor (v0.4.32).
    pub fn set_compressor_bypassed(&mut self, bypassed: bool) {
        self.compressor.set_bypassed(bypassed);
    }

    /// Whether the master compressor is bypassed by the operator.
    pub fn compressor_bypassed(&self) -> bool {
        self.compressor.bypassed()
    }

    /// The operator's one-click auto-level on/off (v0.4.32): the show's
    /// target stays; off ramps the gain back to 0 dB over one block.
    pub fn set_auto_level_active(&mut self, active: bool) {
        self.auto_level.set_active(active);
    }

    /// The master compressor's settings in force.
    pub fn compressor_settings(&self) -> &crate::compressor::CompressorSettings {
        self.compressor.settings()
    }

    /// The master compressor's most gain reduction since the last call, dB.
    pub fn take_compressor_reduction_db(&mut self) -> f64 {
        self.compressor.take_max_reduction_db()
    }

    /// The program's latest momentary, short-term and integrated loudness.
    pub fn program_loudness(&self) -> crate::loudness::LoudnessReading {
        self.program_meter.reading()
    }

    /// The program's highest true peak since the last call, in dBTP.
    pub fn take_program_true_peak_dbtp(&mut self) -> f64 {
        self.program_meter.take_true_peak()
    }

    /// The program's integrated loudness starts again (`show.load`,
    /// `record.start`).
    pub fn reset_program_loudness(&mut self) {
        self.program_meter.reset_integrated();
    }

    /// Attach the master-bus record tap (WU34). Called on the control thread,
    /// never the audio thread; `render` only clones the `Arc` contents by
    /// reference and pushes through the tap's non-blocking path.
    pub fn set_record_tap(&mut self, tap: std::sync::Arc<crate::record::AudioTap>) {
        self.record_tap = Some(tap);
    }

    /// Detach the record tap.
    /// The take is over: no guest's file takes any more. See
    /// [`Self::tap_guest`].
    pub fn clear_guest_taps(&mut self) {
        self.guest_taps.clear();
    }

    /// Guest G's voice, before the show's fader, mute and door, goes here too.
    pub fn tap_guest(&mut self, guest_id: &str, tap: std::sync::Arc<crate::record::AudioTap>) {
        self.guest_taps.insert(guest_id.to_string(), tap);
    }

    pub fn clear_record_tap(&mut self) {
        self.record_tap = None;
    }

    /// Attach the master-bus stream tap. Control thread only, like
    /// [`Self::set_record_tap`].
    pub fn set_stream_tap(&mut self, tap: std::sync::Arc<crate::record::AudioTap>) {
        self.stream_tap = Some(tap);
    }

    /// Where the microphone goes to be written down, or nowhere. Control
    /// thread only, like [`Self::set_record_tap`].
    pub fn set_voice_tap(&mut self, tap: Option<std::sync::Arc<crate::record::AudioTap>>) {
        self.voice_tap = tap;
    }

    /// Detach the stream tap.
    pub fn clear_stream_tap(&mut self) {
        self.stream_tap = None;
    }

    pub fn house_frame_rate(&self) -> u32 {
        self.house_frame_rate
    }

    pub fn bus_mut(&mut self, id: BusId) -> &mut Bus {
        self.buses.get_mut(&id).expect("every BusId has a Bus")
    }

    pub fn bus(&self, id: BusId) -> &Bus {
        self.buses.get(&id).expect("every BusId has a Bus")
    }

    /// Whether `id` has a source installed (D4: a take leaves an element bus
    /// alone when neither the old item nor the new one feeds it).
    pub fn has_sources(&self, id: BusId) -> bool {
        self.sources.get(&id).is_some_and(|v| !v.is_empty())
    }

    pub fn set_source(&mut self, id: BusId, sources: Vec<Source>) {
        self.sources.insert(id, sources);
    }

    /// The show's microphone is opened, another one takes its place, or it is
    /// closed (`None`). It is on the mic bus from here on, whatever is on the
    /// air; an item that has it on a bus of its own keeps it there.
    pub fn set_mic(&mut self, input: Option<std::sync::Arc<crate::live::LiveAudio>>) {
        if match (&self.mic, &input) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        } {
            return;
        }
        let old = std::mem::replace(&mut self.mic, input);
        let is = |s: &Source, mic: &Option<std::sync::Arc<crate::live::LiveAudio>>| matches!((s, mic), (Source::Live { input, .. }, Some(m)) if std::sync::Arc::ptr_eq(input, m));
        // The old one's place in a feed goes to the new one, at the level it
        // had there; with no new one it goes.
        let renew = |feed: &mut Vec<Source>| {
            feed.retain_mut(|s| {
                if !is(s, &old) {
                    return true;
                }
                if let (Source::Live { input, .. }, Some(new)) = (s, &self.mic) {
                    *input = new.clone();
                    return true;
                }
                false
            });
        };
        let mut feed = self.sources.get(&BusId::Mic).cloned().unwrap_or_default();
        if feed.is_empty() {
            // A ramp on a bus that plays nothing has no click to prevent, and
            // the microphone would come in under a mute still on its way.
            let bus = self.buses.get_mut(&BusId::Mic).expect("bus");
            bus.gain.settle();
            bus.mute.settle();
        }
        renew(&mut feed);
        for (bus, other) in &mut self.sources {
            if *bus != BusId::Mic {
                renew(other);
            }
        }
        for coming in self
            .pending_swaps
            .iter_mut()
            .filter_map(|p| p.sources.as_mut())
        {
            renew(coming);
        }
        let there = BusId::ALL.iter().any(|bus| {
            let coming = self.pending_swaps.iter().rev().find(|p| p.bus == *bus);
            let plays = match coming {
                Some(p) => p.sources.as_ref(),
                None if *bus == BusId::Mic => Some(&feed),
                None => self.sources.get(bus),
            };
            plays.is_some_and(|f| f.iter().any(|s| is(s, &self.mic)))
        });
        let open = self.mic.as_ref().filter(|_| !there).map(Source::open);
        let mut coming = self.pending_swaps.iter_mut().rev();
        if let Some(p) = coming.find(|p| p.bus == BusId::Mic) {
            // A take is under way: it comes up with what follows the fade.
            p.sources.get_or_insert_default().extend(open);
            return;
        }
        feed.extend(open);
        let level = linear_to_db(self.bus(BusId::Mic).gain.target);
        self.swap_source_through_silence(BusId::Mic, feed, level, DEFAULT_RAMP_MS);
    }

    pub fn has_mic(&self) -> bool {
        self.mic.is_some()
    }

    /// The show's microphone at unity, unless one of an item's own sources is
    /// that microphone.
    pub fn mic_beside(&self, own: &[Source]) -> Option<Source> {
        let mic = self.mic.as_ref()?;
        let has = |s: &Source| matches!(s, Source::Live { input, .. } if std::sync::Arc::ptr_eq(input, mic));
        (!own.iter().any(has)).then(|| Source::open(mic))
    }

    /// Whether bus `id` plays these live inputs at these levels already, or
    /// will when the swap under way is through: a take from one scene to
    /// another with the same microphone has nothing to swap, so the voice goes
    /// on through it.
    pub fn plays(&self, id: BusId, feed: &[Source]) -> bool {
        let now = match self.pending_swaps.iter().rev().find(|p| p.bus == id) {
            Some(p) => p.sources.as_ref(),
            None => self.sources.get(&id),
        };
        now.map_or(feed.is_empty(), |now| {
            now.len() == feed.len() && now.iter().zip(feed).all(|(a, b)| a.goes_on_as(b))
        })
    }

    /// Bring what bus `id` plays to the levels `feed` has, when it plays those
    /// very sources: a level under the hand is no swap, thirty times a second.
    /// `false`, and nothing done, when it plays anything else.
    pub fn move_levels(&mut self, id: BusId, feed: &[Source]) -> bool {
        let next = self.next_sample;
        let now = match self.pending_swaps.iter_mut().rev().find(|p| p.bus == id) {
            Some(p) => p.sources.as_mut(),
            None => self.sources.get_mut(&id),
        };
        let Some(now) = now.filter(|now| {
            !feed.is_empty()
                && now.len() == feed.len()
                && now.iter().zip(feed).all(|(a, b)| a.is_same_as(b))
        }) else {
            return false;
        };
        for (is, to) in now.iter_mut().zip(feed) {
            if let (Source::Pcm { gain, .. }, Source::Pcm { gain: to, .. }) = (is, to) {
                gain.go(to.to, next);
            }
        }
        true
    }

    /// Whether something in the program is not for this Mac to play: the
    /// operator's own voice, or an app of this Mac.
    pub fn leaves_out_here(&self) -> bool {
        self.has_mic() || self.sources.values().flatten().any(Source::is_heard_here)
    }

    /// Whether to mix the anchor's monitor beside the program. With nothing
    /// to leave out they are the same, and it is not needed.
    pub fn set_ifb(&mut self, on: bool) {
        if on != self.ifb.is_some() {
            self.ifb = on.then(|| Ifb {
                block: vec![0.0; self.scratch.len()],
                here: vec![0.0; self.scratch.len()],
                limiter: crate::limiter::MasterLimiter::new(self.limiter.ceiling_dbtp()),
            });
        }
    }

    /// The last block of the anchor's monitor, when it is mixed.
    pub fn ifb_mix(&self, samples: usize) -> Option<&[f32]> {
        self.ifb.as_ref().map(|ifb| &ifb.block[..samples])
    }

    /// Swap a bus's content **through silence** (SPEC §8.7.1).
    ///
    /// Ramping the gain is not enough when the content itself changes: a take
    /// re-reads the clip from a new `t0`, so the waveform jumps mid-ramp and
    /// the jump is audible at whatever level the ramp had reached. The swap is
    /// therefore deferred — fade out, exchange at zero, fade back in — which is
    /// what "at least a 5 ms ramp at any boundary" (§8.7.6) is asking for.
    pub fn swap_source_through_silence(
        &mut self,
        id: BusId,
        sources: Vec<Source>,
        target_db: f32,
        ramp_ms: f32,
    ) {
        let half = (ramp_ms / 2.0).max(MIN_RAMP_MS);
        // If the bus is already silent there is nothing to fade out of.
        let bus = self.buses.get_mut(&id).expect("every BusId has a Bus");
        if bus.gain.value() <= 0.000_01 {
            self.sources.insert(id, sources);
            self.buses
                .get_mut(&id)
                .expect("bus")
                .set_gain_db(target_db, half);
            return;
        }
        bus.gain.to(0.0, half);
        self.pending_swaps.push(PendingSwap {
            bus: id,
            sources: Some(sources),
            target_db,
            ramp_ms: half,
        });
    }

    /// Move bus `id` to `db` over `ramp_ms`, keeping a swap in flight whole:
    /// while the bus fades to silence for a new source, a ramp back up would
    /// keep it from ever reaching silence, so the swap would wait forever and
    /// the new source never play. A pending swap takes `db` as the level it
    /// comes back up to instead.
    pub fn set_bus_level(&mut self, id: BusId, db: f32, ramp_ms: f32) {
        if let Some(p) = self.pending_swaps.iter_mut().rev().find(|p| p.bus == id) {
            p.target_db = db.clamp(-60.0, 12.0);
            return;
        }
        self.bus_mut(id)
            .gain
            .fade(db_to_linear(db.clamp(-60.0, 12.0)), ramp_ms);
    }

    /// The operator's level for bus `id` (`audio.bus.set`): kept as the level
    /// a take returns the bus to, and heard now unless the item on the View
    /// sets its own (v0.4.46 row 17).
    pub fn set_bus_operator_db(&mut self, id: BusId, db: f32, ramp_ms: f32) {
        let bus = self.bus_mut(id);
        bus.set_operator_db(db);
        if bus.scene_gain_db().is_none() {
            let to = bus.effective_gain_db();
            self.set_bus_level(id, to, ramp_ms);
        }
    }

    /// The View item's own level for bus `id` (v0.4.46 row 17), or `None` for
    /// the operator's, heard over `ramp_ms`: at a take, the transition's
    /// length; on a change to the item on air, a fader's ramp.
    pub fn set_bus_scene_db(&mut self, id: BusId, db: Option<f32>, ramp_ms: f32) {
        let bus = self.bus_mut(id);
        bus.scene_db = db.map(|d| d.clamp(-60.0, 12.0));
        let to = bus.effective_gain_db();
        self.set_bus_level(id, to, ramp_ms);
    }

    /// Complete any swap whose fade-out has reached silence. Called once per
    /// block, before rendering.
    fn service_pending_swaps(&mut self) {
        let mut i = 0;
        while i < self.pending_swaps.len() {
            let ready = {
                let p = &self.pending_swaps[i];
                self.buses
                    .get(&p.bus)
                    .map(|b| b.gain.value() <= 0.000_01)
                    .unwrap_or(true)
            };
            if ready {
                let mut p = self.pending_swaps.remove(i);
                if let Some(sources) = p.sources.take() {
                    self.sources.insert(p.bus, sources);
                }
                if let Some(bus) = self.buses.get_mut(&p.bus) {
                    bus.set_gain_db(p.target_db, p.ramp_ms);
                }
            } else {
                i += 1;
            }
        }
    }

    /// Add or replace a guest's bus (§8.6). Guests are separate buses because
    /// mix-minus needs to subtract exactly one of them.
    pub fn upsert_guest(&mut self, guest_id: &str, sources: Vec<Source>) {
        let bus = Bus::new(BusId::Guest);
        self.guests.insert(guest_id.to_string(), (bus, sources));
        self.return_levels
            .insert(guest_id.to_string(), Bus::new(BusId::GuestReturn));
        let width = self.scratch.len();
        self.guest_scratch
            .insert(guest_id.to_string(), vec![0.0; width]);
    }

    /// Guest G's own bus: their voice in the program and in every other
    /// guest's return (`guest.mute`; `audio.bus.set {bus: "guest", guestId}`).
    pub fn guest_bus_mut(&mut self, guest_id: &str) -> Option<&mut Bus> {
        self.guests.get_mut(guest_id).map(|(b, _)| b)
    }

    /// Guest G's return level: what G hears, and nothing else
    /// (`audio.bus.set {bus: "guestReturn", guestId}`).
    pub fn guest_return_level_mut(&mut self, guest_id: &str) -> Option<&mut Bus> {
        self.return_levels.get_mut(guest_id)
    }

    /// The viewers and the other guests hear guest G from now on, or no longer
    /// (v0.4.46 row 92). What G hears, and G's own mute, stay as they are.
    pub fn let_guest_in(&mut self, guest_id: &str, in_show: bool, ramp_ms: f32) {
        if let Some(bus) = self.guest_bus_mut(guest_id) {
            bus.door.fade(f32::from(u8::from(in_show)), ramp_ms);
        }
    }

    /// Guest G has just joined, and nobody has heard them yet.
    pub fn begin_backstage(&mut self, guest_id: &str) {
        if let Some(bus) = self.guest_bus_mut(guest_id) {
            bus.door = Ramp::new(0.0);
        }
    }

    pub fn guest_ids(&self) -> Vec<String> {
        self.guests.keys().cloned().collect()
    }

    /// Trigger a soundboard sample (§8.4). Returns its playback id.
    ///
    /// The samples are already resident; this only starts a voice, which is
    /// why AC-13's 20 ms budget is achievable.
    pub fn trigger(
        &mut self,
        asset_id: &str,
        samples: std::sync::Arc<Vec<f32>>,
        gain_db: f32,
    ) -> u64 {
        self.trigger_at(asset_id, samples, gain_db, None)
    }

    /// [`trigger`](Self::trigger), with its first sample on master frame
    /// `t0` when given (a sting's audio, v0.4.43 row 2): silent and unramped
    /// until then, and if `t0` has already passed it starts where it would
    /// be by now, so it stays in step with the picture.
    pub fn trigger_at(
        &mut self,
        asset_id: &str,
        samples: std::sync::Arc<Vec<f32>>,
        gain_db: f32,
        t0: Option<u64>,
    ) -> u64 {
        let start_sample =
            t0.map(|f| f as i64 * SAMPLE_RATE as i64 / self.house_frame_rate.max(1) as i64);
        let id = self.next_playback_id;
        self.next_playback_id += 1;
        let mut gain = Ramp::new(0.0);
        // Even a trigger ramps in: a sample that starts at full scale on a
        // non-zero first sample is a click (§8.7.1).
        gain.to(db_to_linear(gain_db.clamp(-60.0, 12.0)), MIN_RAMP_MS);
        self.voices.push(Voice {
            bed: samples.len() >= crate::under_voice::BED_SECONDS * SAMPLE_RATE as usize * CHANNELS,
            samples,
            position: 0,
            playback_id: id,
            asset_id: asset_id.to_string(),
            gain,
            stopping: false,
            peak: 0.0,
            peak_sample: 0,
            bus_at_peak: 0.0,
            peak_idx: None,
            start_sample,
        });
        id
    }

    /// Stop one voice, or all voices for an asset, with a ramp (§8.7.1).
    pub fn stop_voice(&mut self, playback_id: Option<u64>, asset_id: Option<&str>) -> usize {
        let mut stopped = 0;
        for v in self.voices.iter_mut() {
            let matches = match (playback_id, asset_id) {
                (Some(id), _) => v.playback_id == id,
                (None, Some(a)) => v.asset_id == a,
                (None, None) => false,
            };
            if matches && !v.stopping {
                v.gain.to(0.0, DEFAULT_RAMP_MS);
                v.stopping = true;
                stopped += 1;
            }
        }
        stopped
    }

    pub fn stop_all_voices(&mut self) -> usize {
        let mut stopped = 0;
        for v in self.voices.iter_mut() {
            if !v.stopping {
                v.gain.to(0.0, DEFAULT_RAMP_MS);
                v.stopping = true;
                stopped += 1;
            }
        }
        stopped
    }

    pub fn active_voices(&self) -> usize {
        self.voices.len()
    }

    /// The voices playing now, oldest first, as the tick reports them (the
    /// board's "sound playing" state, 2026-12-04). Read off the render.
    pub fn voice_lines(&self) -> Vec<nbe_protocol::SoundboardVoiceLine> {
        let ms = |frames: usize| (frames as u64 * 1000) / crate::audio::SAMPLE_RATE as u64;
        self.voices
            .iter()
            .map(|v| nbe_protocol::SoundboardVoiceLine {
                playback_id: v.playback_id,
                asset_id: v.asset_id.clone(),
                elapsed_ms: ms(v.position.min(v.samples.len()) / CHANNELS),
                duration_ms: ms(v.samples.len() / CHANNELS),
            })
            .collect()
    }

    /// Whether `lines` still names the voices playing now, in order: the
    /// driver republishes only on a change (or on the meter window's
    /// boundary, for the elapsed time).
    pub fn voices_match(&self, lines: &[nbe_protocol::SoundboardVoiceLine]) -> bool {
        self.voices.len() == lines.len()
            && self
                .voices
                .iter()
                .zip(lines)
                .all(|(v, l)| v.playback_id == l.playback_id)
    }

    /// Hand each voice that ended since the last call to `f`, oldest first,
    /// and forget it; return how many ended past `ended`'s room unrecorded.
    /// Called off the render (the driver's publish), so `f` may log.
    pub fn take_ended_voices(&mut self, mut f: impl FnMut(&EndedVoice)) -> u64 {
        for e in self.ended.drain(..) {
            f(&e);
        }
        std::mem::take(&mut self.ended_overflow)
    }

    /// Set ducking (§8.3). Ducking touches `music` only.
    pub fn set_duck(
        &mut self,
        enabled: bool,
        depth_db: Option<f32>,
        attack_ms: Option<f32>,
        release_ms: Option<f32>,
    ) {
        if let Some(d) = depth_db {
            self.ducker.depth_db = d;
        }
        if let Some(a) = attack_ms {
            self.ducker.attack_ms = a;
        }
        if let Some(r) = release_ms {
            self.ducker.release_ms = r;
        }
        self.ducker.enabled = enabled;
        let (target, ms) = if enabled {
            (db_to_linear(self.ducker.depth_db), self.ducker.attack_ms)
        } else {
            (1.0, self.ducker.release_ms)
        };
        self.ducker.gain.to(target, ms);
    }

    /// While somebody speaks, music is this much quieter by itself (v0.4.46
    /// row 55); 0 is off.
    pub fn set_under_voice(&mut self, depth_db: f32) {
        self.under_voice.set(depth_db);
    }

    /// How far down music goes under a voice, and how far down it is now, dB.
    pub fn under_voice_db(&self) -> (f32, f32) {
        (self.under_voice.depth_db(), self.under_voice.now_db())
    }

    /// The sample offset a source is read at for a master frame (SPEC §8.9).
    pub fn sample_for_master_frame(&self, frame: u64, t0: u64) -> i64 {
        let elapsed = frame as i64 - t0 as i64;
        elapsed * SAMPLE_RATE as i64 / self.house_frame_rate as i64
    }

    /// The master sample where master frame `frame` begins, for a frame that
    /// may be before the clock's epoch (negative). Equal to
    /// [`sample_for_master_frame`](Self::sample_for_master_frame) from frame 0 on.
    pub fn sample_for_signed_frame(&self, frame: i64) -> i64 {
        (frame * SAMPLE_RATE as i64).div_euclid(self.house_frame_rate.max(1) as i64)
    }

    /// Ensure the scratch buffers cover a block of `samples`.
    ///
    /// Called when the block size changes — at setup, or the first time a
    /// device hands over a larger buffer. A device does not change its block
    /// size mid-stream, so the steady state allocates nothing.
    pub fn reserve(&mut self, samples: usize) {
        if self.scratch.len() < samples {
            self.scratch.resize(samples, 0.0);
        }
        if self.voice_scratch.len() < samples {
            self.voice_scratch.resize(samples, 0.0);
        }
        if self.others_scratch.len() < samples {
            self.others_scratch.resize(samples, 0.0);
        }
        if let Some(ifb) = &mut self.ifb {
            if ifb.block.len() < samples {
                ifb.block.resize(samples, 0.0);
                ifb.here.resize(samples, 0.0);
            }
        }
        // `values_mut` rather than collecting keys: this runs on the callback's
        // path, and cloning a key per guest per block is exactly the kind of
        // allocation §8.9 forbids.
        for buf in self.guest_scratch.values_mut() {
            if buf.len() < samples {
                buf.resize(samples, 0.0);
            }
        }
        let frames = samples / CHANNELS;
        if self.talk_trace.len() < frames {
            self.talk_trace.resize(frames, 0.0);
            self.under_trace.resize(frames, 0.0);
        }
        for bus in self
            .buses
            .values_mut()
            .chain(self.guests.values_mut().map(|(b, _)| b))
        {
            if bus.trace.len() < frames {
                bus.trace.resize(frames, 0.0);
            }
        }
        for (_, buf, _) in self.returns.values_mut() {
            if buf.len() < samples {
                buf.resize(samples, 0.0);
            }
        }
    }

    /// Render `out.len() / CHANNELS` sample frames for the master frame that
    /// begins this buffer.
    ///
    /// Allocation-free and lock-free in the steady state: safe to call from a
    /// device callback once `reserve` has covered the block size.
    pub fn render(&mut self, out: &mut [f32], master_frame: u64) {
        let base = self.sample_for_master_frame(master_frame, 0);
        self.render_at(out, base);
    }

    /// Render starting at master sample `base`, which need not fall on a frame
    /// boundary. A device sink renders from its own cursor (device-audio
    /// design D2): the block it renders is the one due when the device will
    /// play it, so its start is wherever the latency puts it. `render` is this
    /// at a frame's first sample.
    pub fn render_at(&mut self, out: &mut [f32], base: i64) {
        self.reserve(out.len());
        self.service_pending_swaps();
        out.fill(0.0);
        let frames = out.len() / CHANNELS;
        self.block += 1;
        let block = self.block;

        // Destructured so each field is borrowed independently. The previous
        // version collected key vectors and cloned source lists every call,
        // which made the module's allocation-free claim false — and this
        // function is meant to be callable from a device callback (§8.9).
        let Self {
            buses,
            sources,
            guests,
            voices,
            ducker,
            under_voice,
            under_trace,
            scratch,
            voice_scratch,
            voice_block,
            voice_base,
            ended,
            ended_overflow,
            guest_scratch,
            others_scratch,
            house_frame_rate,
            rendered_samples,
            guest_taps,
            record_tap,
            stream_tap,
            voice_tap,
            auto_level,
            compressor,
            limiter,
            program_meter,
            next_out_pos,
            next_sample,
            talk,
            talk_to,
            talk_trace,
            talk_trace_len,
            ifb,
            ..
        } = self;
        let scratch = &mut scratch[..out.len()];
        let mut ifb = ifb.as_mut().map(|l| {
            let here = &mut l.here[..out.len()];
            (&mut l.block[..out.len()], &mut l.limiter, here)
        });
        if let Some((mix, _, _)) = &mut ifb {
            mix.fill(0.0);
        }
        *voice_block = 0;
        *voice_base = base;
        *next_sample = base + frames as i64;
        // Talkback's share per frame, advanced once here; the mic's program
        // share below and each return read these values.
        for t in talk_trace[..frames].iter_mut() {
            *t = talk.advance();
        }
        *talk_trace_len = frames;
        for u in under_trace[..frames].iter_mut() {
            *u = ducker.gain.advance() * under_voice.advance();
        }
        let listening = under_voice.is_on();
        // The block leaves the limiter `latency_frames` behind where its
        // sources were read: its first output sample is master frame
        // `base - latency`. The taps place it there.
        let out_pos = base - limiter.latency_frames() as i64;

        // Program buses, in the fixed §8.1 order — no key collection needed.
        //
        // `sfx` carries two feeds: its element sources (D4) and the soundboard
        // voices. Both sum into one buffer before the bus's gain, so the bus's
        // ramps advance once a frame. (§2c, found by reading in the
        // device-audio build: the voices had their own pass after this loop,
        // which advanced the sfx ramps a second time on every frame a voice
        // sounded, so an sfx fade or mute ran at twice its duration's speed.)
        let open = buses[&BusId::Master].mute;
        for id in BusId::ALL {
            if !id.feeds_master() {
                continue;
            }
            let bus_sources = sources.get(id);
            let with_voices = *id == BusId::Sfx && !voices.is_empty();
            let written = voice_tap.as_ref().filter(|_| *id == BusId::Mic);
            // v0.4.46 row 91: its track in the take. One that gives nothing
            // sends nothing: the take has silence there.
            let part = record_tap.as_ref().and_then(|t| t.of(&PartOf::Bus(*id)));
            if bus_sources.is_none() && !with_voices {
                // No source, but the ramps still advance.
                if let Some(bus) = buses.get_mut(id) {
                    bus.advance_silent(frames);
                    bus.power = 0.0;
                }
                if let Some(tap) = written {
                    scratch.fill(0.0);
                    tap.push_at(scratch, base);
                }
                continue;
            }
            scratch.fill(0.0);
            let mut plays_here = false;
            if let Some(bus_sources) = bus_sources {
                render_sources(bus_sources, scratch, base, block, *house_frame_rate);
                if let Some((_, _, here)) = &mut ifb {
                    // The same block again: a live input gives the same
                    // samples to all who read it.
                    for s in bus_sources.iter().filter(|s| s.is_heard_here()) {
                        if !plays_here {
                            here.fill(0.0);
                            plays_here = true;
                        }
                        let one = std::slice::from_ref(s);
                        render_sources(one, here, base, block, *house_frame_rate);
                    }
                }
            }
            if with_voices {
                // The voices' sum, kept for the guests' returns
                // (`render_guest_return_at`): they advance here, once.
                let vsum = &mut voice_scratch[..out.len()];
                vsum.fill(0.0);
                for v in voices.iter_mut() {
                    // A voice asked to start at a frame (v0.4.43 row 2):
                    // nothing before its first sample; late, it starts where
                    // it would be by now.
                    let lead = match v.start_sample {
                        Some(s) if s >= base + frames as i64 => continue,
                        Some(s) if s >= base => (s - base) as usize,
                        Some(s) => {
                            v.position += (base - s) as usize * CHANNELS;
                            0
                        }
                        None => 0,
                    };
                    v.start_sample = None;
                    for f in lead..frames {
                        let g = v.gain.advance() * if v.bed { under_trace[f] } else { 1.0 };
                        for c in 0..CHANNELS {
                            let idx = v.position + (f - lead) * CHANNELS + c;
                            if idx < v.samples.len() {
                                let x = v.samples[idx] * g;
                                vsum[f * CHANNELS + c] += x;
                                if x.abs() > v.peak {
                                    v.peak = x.abs();
                                    v.peak_sample = base + f as i64;
                                    v.peak_idx = Some(f * CHANNELS + c);
                                }
                            }
                        }
                    }
                    v.position += (frames - lead) * CHANNELS;
                }
                for (s, v) in scratch.iter_mut().zip(vsum.iter()) {
                    *s += *v;
                }
                *voice_block = out.len();
            }

            let ducking = *id == BusId::Music;
            let talking = *id == BusId::Mic;
            let bus = buses.get_mut(id).expect("every BusId has a Bus");
            if talking && bus.is_shut() {
                bus.unheard = scratch.iter().fold(bus.unheard, |p, v| p.max(v.abs()));
            }
            if let (true, Some(talker)) = (listening, &mut bus.talker) {
                talker.hear(scratch);
            }
            bus.power = 0.0;
            let traced = bus.trace.len() >= frames;
            for f in 0..frames {
                let g = bus.next_gain();
                let duck = if ducking { under_trace[f] } else { 1.0 };
                // Talkback takes the mic off the air (v0.4.46 row 11).
                let duck = if talking {
                    duck * (1.0 - talk_trace[f])
                } else {
                    duck
                };
                if traced {
                    bus.trace[f] = g * duck;
                }
                for c in 0..CHANNELS {
                    let v = scratch[f * CHANNELS + c] * g * duck;
                    bus.observe(v);
                    bus.power += f64::from(v * v);
                    out[f * CHANNELS + c] += v;
                    if let (Some((mix, _, here)), false) = (&mut ifb, talking) {
                        let i = f * CHANNELS + c;
                        mix[i] += if plays_here {
                            v - here[i] * g * duck
                        } else {
                            v
                        };
                    }
                    if with_voices || written.is_some() || part.is_some() {
                        // The bus's level after its gain, kept in place for
                        // the voices' line below and for what is written down
                        // (scratch is refilled by the next bus).
                        scratch[f * CHANNELS + c] = v;
                    }
                }
            }
            bus.trace_len = if traced { frames } else { 0 };

            if with_voices {
                // Each voice that peaked in this block: the bus's level at
                // that same sample.
                for v in voices.iter_mut() {
                    if let Some(i) = v.peak_idx.take() {
                        v.bus_at_peak = scratch[i].abs();
                    }
                }
                // A voice is done when it runs out or its stop ramp reached
                // zero. In order, as `retain` kept it; an ended voice is moved
                // (never cloned) into `ended` while it has room.
                for v in voices.extract_if(.., |v| {
                    v.position >= v.samples.len() || (v.stopping && v.gain.value() <= 0.0)
                }) {
                    if ended.len() < ended.capacity() {
                        let finished = v.position >= v.samples.len();
                        ended.push(EndedVoice {
                            playback_id: v.playback_id,
                            frames_rendered: (v.position.min(v.samples.len()) / CHANNELS) as u64,
                            frames_total: (v.samples.len() / CHANNELS) as u64,
                            peak_dbfs: linear_to_db(v.peak),
                            peak_sample: v.peak_sample,
                            bus_at_peak_dbfs: linear_to_db(v.bus_at_peak),
                            reason: if finished {
                                VoiceEnd::Finished
                            } else {
                                VoiceEnd::Stopped
                            },
                            asset_id: v.asset_id,
                        });
                    } else {
                        *ended_overflow += 1;
                    }
                }
            }
            if written.is_some() || part.is_some() {
                hush(scratch, open);
            }
            for tap in written.map(|t| &**t).into_iter().chain(part) {
                tap.push_at(scratch, base);
            }
        }

        // Guest buses sum into the program mix. `guests` and `guest_scratch`
        // are separate fields, so each guest's buffer is reachable without
        // cloning its id or its sources.
        let others = record_tap.as_ref().and_then(|t| t.of(&PartOf::OtherGuests));
        let others_mix = &mut others_scratch[..out.len()];
        let mut others_here = false;
        for (gid, (bus, guest_sources)) in guests.iter_mut() {
            let Some(buf) = guest_scratch.get_mut(gid) else {
                continue;
            };
            let buf = &mut buf[..out.len()];
            buf.fill(0.0);
            render_sources(guest_sources, buf, base, block, *house_frame_rate);
            if let Some(own) = guest_taps.get(gid) {
                own.push_at(buf, base);
            }
            if let (true, Some(talker)) = (listening, &mut bus.talker) {
                talker.hear(buf);
            }
            bus.power = 0.0;
            if bus.is_shut() {
                bus.unheard = buf.iter().fold(bus.unheard, |p, v| p.max(v.abs()));
            }
            // v0.4.46 row 92: whom the operator talks to off the air, the
            // operator hears, whoever else does not.
            let aside = talk_to.as_ref().is_some_and(|t| t.hears(gid));
            let traced = bus.trace.len() >= frames;
            // `buf` stays as it came in: the others' returns read it.
            let part = record_tap.as_ref().and_then(|t| t.of_guest(gid));
            let among_others = part.is_none() && others.is_some();
            if among_others && !others_here {
                others_mix.fill(0.0);
                others_here = true;
            }
            for f in 0..frames {
                let g = bus.next_gain();
                if traced {
                    bus.trace[f] = g;
                }
                for c in 0..CHANNELS {
                    let v = buf[f * CHANNELS + c] * g;
                    bus.observe(v);
                    bus.power += f64::from(v * v);
                    out[f * CHANNELS + c] += v;
                    if let Some((mix, _, _)) = &mut ifb {
                        let raw = buf[f * CHANNELS + c] * bus.gain.value();
                        let ear = if aside { talk_trace[f] } else { 0.0 };
                        mix[f * CHANNELS + c] += v + (raw - v) * ear;
                    }
                    if part.is_some() {
                        scratch[f * CHANNELS + c] = v;
                    } else if among_others {
                        others_mix[f * CHANNELS + c] += v;
                    }
                }
            }
            bus.trace_len = if traced { frames } else { 0 };
            if let Some(tap) = part {
                hush(scratch, open);
                tap.push_at(scratch, base);
            }
        }
        if let (Some(tap), true) = (others, others_here) {
            hush(others_mix, open);
            tap.push_at(others_mix, base);
        }

        // Who spoke, for the music in the next block (v0.4.46 row 55).
        if listening {
            // Both sides of the show's sound were added up; a talker's own
            // power is of one.
            let sides = CHANNELS as f64;
            let whole = buses.values().map(|b| b.power).sum::<f64>()
                + guests.values().map(|(b, _)| b.power).sum::<f64>();
            let talk = talk.value();
            let mic = buses.get_mut(&BusId::Mic).expect("mic");
            let all = std::iter::once((mic, 1.0 - talk))
                .chain(guests.values_mut().map(|(b, _)| (b, 1.0)))
                .filter_map(|(b, on_air)| {
                    let gain = b.gain.value() * b.mute.value() * b.door.value() * on_air;
                    Some((b.talker.as_deref_mut()?, b.power / sides, gain))
                });
            under_voice.after(all, whole / sides, frames);
        }

        // The §8.2 auto-level (U7) and master gain, then the compressor (U6)
        // and limiter, then the meter on what leaves.
        // R26: this stage was `.clamp(-1.0, 1.0)`, a clipper that flat-topped
        // every sample past full scale under a comment calling it a limiter.
        // U7's auto-level first: one step of its loop on the meter's latest
        // short-term reading, ramped across the block.
        let to = auto_level.update(
            program_meter.reading().short_term_lufs,
            frames as f64 / SAMPLE_RATE as f64,
        );
        let beside = ifb.as_mut().map(|(mix, _, _)| &mut mix[..]);
        auto_level.apply_beside(&mut out[..frames * CHANNELS], beside, CHANNELS, to);
        let master = buses.get_mut(&BusId::Master).expect("master");
        for f in 0..frames {
            let g = master.next_gain();
            let idx = f * CHANNELS;
            let (cl, cr) = compressor.process(out[idx] * g, out[idx + 1] * g);
            let (l, r) = limiter.process(cl, cr);
            master.observe(l);
            master.observe(r);
            program_meter.process(l, r);
            out[idx] = l;
            out[idx + 1] = r;
            if let Some((mix, limiter, _)) = &mut ifb {
                // In the compressor's own order and precision: what is in both
                // mixes is the same samples in both.
                let held = |x: f32| ((x * g) as f64 * compressor.gain()) as f32;
                let (l, r) = limiter.process(held(mix[idx]), held(mix[idx + 1]));
                mix[idx] = l;
                mix[idx + 1] = r;
            }
        }

        // Master-bus record tap (WU34, SPSC rewrite): post-render copy into
        // the lock-free ring. The tap's `push` is non-blocking (atomic
        // head publish, preallocated ring, no file I/O, no locks at all —
        // the old try_lock shed whole blocks under contention), so the
        // render-loop deadline does not change. Each block is placed on the
        // master clock (`push_at`), so a take can be cut to its video's span.
        if let Some(tap) = record_tap {
            tap.push_at(out, out_pos);
        }
        if let Some(tap) = stream_tap {
            tap.push_at(out, out_pos);
        }
        *next_out_pos = out_pos + frames as i64;

        *rendered_samples += frames as u64;
    }

    /// A block of silence for the outputs, in place of one nothing renders:
    /// the null sink's catch-up gives the rest of a late wake's gap past its
    /// cap to this (`audio_driver::render_due`). `out` is zeroed and pushed
    /// to the record and stream taps, and counted as rendered, so the outputs
    /// keep the master clock's length. Nothing is mixed: a copy, not a
    /// render, so it costs no more on a slow machine. The buses' ramps, the
    /// voices and the limiter do not advance through it, as they did not when
    /// the gap was skipped.
    pub fn render_silence(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        // The gap's silence sits where the next block would have: the taps'
        // master timeline stays contiguous across a catch-up past the cap.
        let pos = self.next_out_pos;
        if let Some(tap) = &self.record_tap {
            tap.push_at(out, pos);
        }
        if let Some(tap) = &self.stream_tap {
            tap.push_at(out, pos);
        }
        self.next_out_pos = pos + (out.len() / CHANNELS) as i64;
        self.rendered_samples += (out.len() / CHANNELS) as u64;
        // A block no live input was read for: what came in it is not heard
        // late.
        self.block += 1;
    }

    /// Render guest G's mix-minus return (SPEC §8.6).
    ///
    /// The isolation is structural: this function has no path that reads
    /// guest G's own bus, so no check can be forgotten and no configuration
    /// can route it back. That is what AC-18 measures.
    pub fn render_guest_return(&mut self, guest_id: &str, out: &mut [f32], master_frame: u64) {
        let base = self.sample_for_master_frame(master_frame, 0);
        self.reserve(out.len());
        self.render_guest_return_at(guest_id, out, base);
    }

    /// [`Self::render_guest_return`] at an explicit sample position: the
    /// position the program block was just rendered at, so the buses apply
    /// the gains the program traced. A live input gives what that block had
    /// of it (`live::LiveAudio`'s block cache).
    pub fn render_guest_return_at(&mut self, guest_id: &str, out: &mut [f32], base: i64) {
        out.fill(0.0);
        let frames = out.len() / CHANNELS;
        let block = self.block;

        let Self {
            buses,
            sources,
            guests,
            scratch,
            voice_scratch,
            voice_block,
            voice_base,
            guest_scratch,
            house_frame_rate,
            return_levels,
            talk,
            talk_to,
            talk_trace,
            talk_trace_len,
            ..
        } = self;
        let scratch = &mut scratch[..out.len()];
        // Talkback (v0.4.46 row 11): this guest hears the mic by talkback's
        // share if it is talked to, and loses it by that share if not. The
        // program block at this position traced the share; a return rendered
        // anywhere else reads the share as it stands.
        let talked_to = talk_to.as_ref().is_some_and(|t| t.hears(guest_id));
        let talk_traced = *talk_trace_len >= frames;
        let talk_now = talk.value();
        // The soundboard voices sounded in the program block rendered at this
        // same position: their sum joins the sfx share (item 7b). A return
        // rendered anywhere else has none.
        let voices =
            (*voice_block == out.len() && *voice_base == base).then(|| &voice_scratch[..out.len()]);

        // Program contributions. Ramps advance per sample here too: applying a
        // bus's gain once per buffer means a mute landing mid-buffer steps, and
        // the IFB path is the one output AC-18's own test does not listen to.
        for id in [BusId::Mic, BusId::Clip, BusId::Music, BusId::Sfx] {
            let bus_sources = sources.get(&id);
            let with_voices = id == BusId::Sfx && voices.is_some();
            if bus_sources.is_none() && !with_voices {
                continue;
            }
            scratch.fill(0.0);
            if let Some(bus_sources) = bus_sources {
                render_sources(bus_sources, scratch, base, block, *house_frame_rate);
            }
            if let (true, Some(vsum)) = (with_voices, voices) {
                for (s, v) in scratch.iter_mut().zip(vsum.iter()) {
                    *s += *v;
                }
            }
            let bus = buses.get_mut(&id).expect("every BusId has a Bus");
            let mic = id == BusId::Mic;
            // The program's trace of the mic already took it off the air by
            // talkback's share (`render_at`); a gain read without one has not.
            let mic_traced = bus.trace_len >= frames;
            for f in 0..frames {
                let mut g = bus.return_gain(f, frames);
                if mic {
                    let t = if talk_traced { talk_trace[f] } else { talk_now };
                    if !mic_traced {
                        g *= 1.0 - t;
                    }
                    // To a talked-to guest at full level, even with the mic
                    // muted on air.
                    if talked_to {
                        g += t;
                    }
                }
                for c in 0..CHANNELS {
                    out[f * CHANNELS + c] += scratch[f * CHANNELS + c] * g;
                }
            }
        }

        // Every guest EXCEPT this one. The exclusion is the whole point: this
        // function has no path that reads guest G's own bus, so no check can be
        // forgotten and no configuration can route it back (SPEC §8.6).
        for (gid, (bus, guest_sources)) in guests.iter_mut() {
            if gid == guest_id {
                continue;
            }
            let Some(buf) = guest_scratch.get_mut(gid) else {
                continue;
            };
            let buf = &mut buf[..out.len()];
            buf.fill(0.0);
            render_sources(guest_sources, buf, base, block, *house_frame_rate);
            for f in 0..frames {
                let g = bus.return_gain(f, frames);
                for c in 0..CHANNELS {
                    out[f * CHANNELS + c] += buf[f * CHANNELS + c] * g;
                }
            }
        }

        // Last, the return's own level: what this guest hears, ramped per
        // frame like every bus. It reads nothing, so the isolation above holds.
        if let Some(level) = return_levels.get_mut(guest_id) {
            for f in 0..frames {
                let g = level.next_gain();
                for c in 0..CHANNELS {
                    out[f * CHANNELS + c] *= g;
                }
            }
        }
    }

    /// A guest's return feed (PR D): after each program block, that guest's
    /// mix-minus is rendered and pushed here, lock-free; the guest session's
    /// writer thread sends it on. Replaces any earlier one.
    pub fn set_guest_return(&mut self, guest_id: &str, producer: crate::audio_ring::RingProducer) {
        let width = self.scratch.len();
        self.returns
            .insert(guest_id.to_string(), (producer, vec![0.0; width], 0.0));
    }

    /// Remove a guest: its bus, its sources and its return feed.
    pub fn remove_guest(&mut self, guest_id: &str) {
        self.guests.remove(guest_id);
        self.guest_scratch.remove(guest_id);
        self.returns.remove(guest_id);
        self.return_levels.remove(guest_id);
        // Talking to a guest who left: the mic returns to the program.
        if matches!(&self.talk_to, Some(TalkTarget::Guest(g)) if g == guest_id) {
            self.talk.to(0.0, DEFAULT_RAMP_MS);
        }
    }

    /// Talkback (v0.4.46 row 11): the operator's microphone talks to one
    /// guest (`Some(Guest)`), to every guest (`Some(All)`), or goes back to
    /// the program (`None`). While it talks, the mic leaves the program and
    /// every return but the talked-to ones, which hear it even with the mic
    /// muted on air; each change ramps over `DEFAULT_RAMP_MS`.
    pub fn set_talkback(&mut self, to: Option<TalkTarget>) {
        match to {
            Some(t) => {
                self.talk_to = Some(t);
                self.talk.to(1.0, DEFAULT_RAMP_MS);
            }
            None => self.talk.to(0.0, DEFAULT_RAMP_MS),
        }
    }

    /// Who the mic is talking to, while it is (the ramp above 0).
    pub fn talkback(&self) -> Option<&TalkTarget> {
        if self.talk.value() > 0.0 || self.talk.target > 0.0 {
            self.talk_to.as_ref()
        } else {
            None
        }
    }

    /// Render every guest's return for the block just rendered at `base`
    /// and push it to its feed. A feed with no room drops the block (its
    /// reader stalled) rather than wait.
    pub fn render_returns(&mut self, base: i64, samples: usize) {
        if self.returns.is_empty() {
            return;
        }
        let mut returns = std::mem::take(&mut self.returns);
        for (gid, (producer, buf, peak)) in returns.iter_mut() {
            if buf.len() < samples {
                continue;
            }
            let out = &mut buf[..samples];
            self.render_guest_return_at(gid, out, base);
            // The return's meter, as rendered (item 7a): what the guest hears.
            for s in out.iter() {
                let a = s.abs();
                if a > *peak {
                    *peak = a;
                }
            }
            producer.push(out);
        }
        self.returns = returns;
    }

    /// Count a callback the graph could not fill in time (SPEC §8.10).
    pub fn note_underrun(&mut self) {
        self.underruns += 1;
    }

    pub fn underruns(&self) -> u64 {
        self.underruns
    }

    pub fn rendered_samples(&self) -> u64 {
        self.rendered_samples
    }

    /// Audio-to-master drift in milliseconds (SPEC §8.9): the difference
    /// between the samples actually rendered and the samples the master clock
    /// implies.
    pub fn drift_ms(&self, master_frame: u64) -> f64 {
        let expected = master_frame as i64 * SAMPLE_RATE as i64 / self.house_frame_rate as i64;
        let delta = self.rendered_samples as i64 - expected;
        delta as f64 * 1000.0 / SAMPLE_RATE as f64
    }

    /// Per-bus peak levels for telemetry (SPEC §10.1).
    pub fn bus_peaks(&self) -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for (id, bus) in &self.buses {
            out.insert(id.as_str().to_string(), bus.peak_dbfs() as f64);
            if *id == BusId::Mic && bus.is_shut() {
                out.insert(MIC_IN.to_string(), linear_to_db(bus.unheard) as f64);
            }
        }
        for (gid, (bus, _)) in &self.guests {
            out.insert(format!("guest:{gid}"), bus.peak_dbfs() as f64);
            if bus.is_shut() {
                out.insert(format!("{GUEST_IN}{gid}"), linear_to_db(bus.unheard) as f64);
            }
        }
        // Each guest's return as rendered (item 7a), and `guestReturn` the
        // loudest of them. With no return feed, `guestReturn` stays the bus's
        // own reading, as before.
        let mut loudest: Option<f32> = None;
        for (gid, (_, _, peak)) in &self.returns {
            out.insert(format!("guestReturn:{gid}"), linear_to_db(*peak) as f64);
            loudest = Some(loudest.map_or(*peak, |l| l.max(*peak)));
        }
        if let Some(l) = loudest {
            out.insert(
                BusId::GuestReturn.as_str().to_string(),
                linear_to_db(l) as f64,
            );
        }
        out
    }

    pub fn reset_meters(&mut self) {
        for bus in self.buses.values_mut() {
            bus.reset_meters();
        }
        for (bus, _) in self.guests.values_mut() {
            bus.reset_meters();
        }
        for (_, _, peak) in self.returns.values_mut() {
            *peak = 0.0;
        }
    }
}

/// Sum a bus's sources into `out`, reading each at its master-clock offset,
/// and a live input by the block's number.
fn render_sources(
    sources: &[Source],
    out: &mut [f32],
    base_sample: i64,
    block: u64,
    house_rate: u32,
) {
    let frames = out.len() / CHANNELS;
    for source in sources {
        match source {
            Source::Pcm {
                samples,
                t0,
                round,
                gain,
            } => {
                // SPEC §8.9: the read offset comes from the master clock and
                // the source's own start, never from a private cursor. The
                // house rate is configuration — a literal 30 here silently
                // mis-times every 25 fps show.
                let t0_samples = *t0 as i64 * SAMPLE_RATE as i64 / house_rate.max(1) as i64;
                let start = base_sample - t0_samples;
                let total = samples.len() as i64;
                if total == 0 || *round == Some(0) {
                    continue;
                }
                for f in 0..frames {
                    let pos = start + f as i64;
                    let pos = round.map_or(pos, |n| pos.rem_euclid(n as i64));
                    let idx = pos * CHANNELS as i64;
                    if !(0..total).contains(&idx) {
                        continue;
                    }
                    let gain = gain.at(base_sample + f as i64);
                    for c in 0..CHANNELS {
                        let i = (idx + c as i64) as usize % samples.len();
                        out[f * CHANNELS + c] += samples[i] * gain;
                    }
                }
            }
            Source::Live { input, gain } => input.mix_into(out, *gain, block),
            Source::Tone { hz, amplitude } => {
                for f in 0..frames {
                    let n = base_sample + f as i64;
                    let v = amplitude
                        * (2.0 * std::f32::consts::PI * hz * n as f32 / SAMPLE_RATE as f32).sin();
                    for c in 0..CHANNELS {
                        out[f * CHANNELS + c] += v;
                    }
                }
            }
        }
    }
}

/// The largest sample-to-sample jump in a buffer, in dBFS.
///
/// AC-19 is measured, not asserted: a click is a discontinuity, and this is
/// the number that says how big one was.
pub fn worst_discontinuity_dbfs(buf: &[f32]) -> f32 {
    let mut worst = 0.0f32;
    let frames = buf.as_chunks::<CHANNELS>().0;
    for w in frames.windows(2) {
        for (a, b) in w[0].iter().zip(w[1].iter()) {
            let d = (b - a).abs();
            if d > worst {
                worst = d;
            }
        }
    }
    linear_to_db(worst)
}
