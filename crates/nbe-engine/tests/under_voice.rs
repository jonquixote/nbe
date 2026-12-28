//! Music goes under a voice by itself (SPEC §8.3, v0.4.46 row 55), heard on
//! the graph's own buses. The voice is made here: a buzz through the
//! resonances of a mouth, in syllables.

use std::sync::Arc;

use nbe_engine::audio::{AudioGraph, BusId, Source, TalkTarget, CHANNELS, SAMPLE_RATE};
use nbe_engine::under_voice::{BED_SECONDS, DEPTH_DB};

const RATE: usize = SAMPLE_RATE as usize;
/// A device's block; a hundredth of a second does not fit into it evenly.
const BLOCK: usize = 512;

/// `seconds` of somebody speaking, with a breath after every sixth syllable.
fn speech(seconds: usize) -> Vec<f32> {
    let vowels = [
        [700.0, 1200.0, 2600.0],
        [300.0, 2300.0, 3000.0],
        [450.0, 800.0, 2500.0],
        [500.0, 1800.0, 2500.0],
        [350.0, 700.0, 2400.0],
    ];
    let (mut out, mut cycle) = (Vec::with_capacity(seconds * RATE), 0.0f32);
    for k in 0..seconds * 5 {
        let mut mouth = vowels[k % 5].map(|hz: f32| {
            let r = (-std::f32::consts::PI * 100.0 / RATE as f32).exp();
            let w = 2.0 * std::f32::consts::PI * hz / RATE as f32;
            (2.0 * r * w.cos(), -r * r, 1.0 - r, 0.0f32, 0.0f32)
        });
        let pitch = 125.0 + 25.0 * (k as f32 * 1.7).sin();
        for i in 0..RATE / 5 {
            let t = i as f32 / (RATE / 5) as f32;
            cycle += pitch / RATE as f32;
            let buzz = if cycle >= 1.0 { 1.0 } else { 0.0 };
            cycle -= buzz;
            let mut v = 0.0;
            for (a, b, g, y1, y2) in &mut mouth {
                let y = *g * buzz + *a * *y1 + *b * *y2;
                (*y2, *y1) = (*y1, y);
                v += y;
            }
            let open = if k % 7 == 6 {
                0.0
            } else {
                (std::f32::consts::PI * t).sin()
            };
            out.push(v * open);
        }
    }
    let peak = out.iter().fold(0.0f32, |p, v| p.max(v.abs()));
    out.iter().map(|v| v / peak * 0.4).collect()
}

/// A held chord with a pulse in it, as a bed of news music has.
fn music(seconds: usize) -> Vec<f32> {
    let part = |i: usize, hz: f32| (2.0 * std::f32::consts::PI * hz * i as f32 / RATE as f32).sin();
    (0..seconds * RATE)
        .map(|i| {
            let beat = 0.8 + 0.2 * part(i, 2.0);
            beat * (0.15 * part(i, 440.0) + 0.05 * part(i, 277.2) + 0.05 * part(i, 659.3))
        })
        .collect()
}

fn hiss(seconds: usize, level: f32) -> Vec<f32> {
    let mut s = 1u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s as f32 / u32::MAX as f32 * 2.0 - 1.0) * level
    };
    (0..seconds * RATE).map(|_| next()).collect()
}

fn plus(a: &[f32], b: &[f32], by: f32) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b * by).collect()
}

fn both_sides(mono: &[f32]) -> Arc<Vec<f32>> {
    Arc::new(mono.iter().flat_map(|v| [*v; CHANNELS]).collect())
}

/// It plays from now on.
struct Show {
    graph: AudioGraph,
    at: i64,
    /// Where it should be, in seconds: a block goes over it by a little, and
    /// that does not add up.
    seconds: f32,
}

impl Show {
    fn new() -> Self {
        let mut graph = AudioGraph::new(30);
        graph.set_under_voice(DEPTH_DB);
        Self {
            graph,
            at: 0,
            seconds: 0.0,
        }
    }

    fn to_be_heard(&self, mono: &[f32]) -> Vec<Source> {
        // A source is read from a frame of the show on; what is left to the
        // next one is silence.
        let frame = (self.at as usize).div_ceil(1_600);
        let samples = both_sides(mono);
        vec![Source::Pcm {
            samples,
            t0: frame as u64,
            looping: false,
            gain: 1.0.into(),
        }]
    }

    fn says(&mut self, bus: BusId, mono: &[f32]) {
        let sources = self.to_be_heard(mono);
        self.graph.set_source(bus, sources);
    }

    /// `seconds` go by; the level of `bus` in the last tenth of a second.
    fn after(&mut self, seconds: f32, bus: BusId) -> f32 {
        self.goes(seconds - 0.1);
        self.graph.reset_meters();
        self.goes(0.1);
        self.graph.bus(bus).rms_dbfs()
    }

    fn goes(&mut self, seconds: f32) {
        let mut out = [0.0; BLOCK * CHANNELS];
        self.seconds += seconds;
        while self.at < (self.seconds * RATE as f32) as i64 {
            self.graph.render_at(&mut out, self.at);
            self.at += BLOCK as i64;
        }
    }

    fn down(&self) -> f32 {
        self.graph.under_voice_db().1
    }

    /// The furthest down the music was within `seconds`.
    fn lowest(&mut self, seconds: f32) -> f32 {
        let mut lowest = 0.0f32;
        for _ in 0..(seconds * 20.0) as usize {
            self.goes(0.05);
            lowest = lowest.min(self.down());
        }
        lowest
    }
}

#[test]
fn music_and_a_long_sound_go_under_a_voice_and_come_back_and_a_hit_does_not() {
    let mut show = Show::new();
    show.says(BusId::Music, &music(20));
    show.graph
        .trigger("bed", both_sides(&music(BED_SECONDS)), 0.0);
    // The microphone is open, in a quiet room, before anybody speaks.
    show.says(BusId::Mic, &hiss(2, 0.0003));
    let (alone, bed) = (
        show.after(1.5, BusId::Music),
        show.graph.bus(BusId::Sfx).rms_dbfs(),
    );
    assert_eq!(show.down(), 0.0, "nobody speaks");

    show.says(BusId::Mic, &speech(5));
    show.goes(0.5);
    assert!(
        (show.down() - DEPTH_DB).abs() < 0.1,
        "down before the third syllable: {}",
        show.down()
    );
    // It stays through the breaths, and the same moment of the beat is heard.
    let under = show.after(3.5, BusId::Music);
    assert!(
        (under - alone - DEPTH_DB).abs() < 0.5,
        "{alone:.1} -> {under:.1}"
    );
    let bed_under = show.graph.bus(BusId::Sfx).rms_dbfs();
    assert!(
        (bed_under - bed - DEPTH_DB).abs() < 0.5,
        "the long sound: {bed:.1} -> {bed_under:.1}"
    );

    // Silent for a second it still waits; then it comes back.
    show.goes(1.8);
    assert!(
        show.down() < -12.0,
        "a pause is not the end: {}",
        show.down()
    );
    show.goes(1.7);
    assert_eq!(show.down(), 0.0, "back");

    // A hit over a voice is heard in full.
    let mut show = Show::new();
    show.says(BusId::Mic, &speech(5));
    show.goes(1.0);
    assert!(show.down() < -13.9);
    show.graph
        .trigger("hit", both_sides(&music(BED_SECONDS - 1)), 0.0);
    let hit = show.after(1.0, BusId::Sfx);
    assert!((hit - bed).abs() < 0.5, "{bed:.1} -> {hit:.1}");
}

#[test]
fn only_a_voice_that_viewers_hear_takes_the_music_down() {
    let lowest = |set: fn(&mut Show)| {
        let mut show = Show::new();
        show.says(BusId::Music, &music(20));
        show.goes(0.5);
        set(&mut show);
        show.lowest(3.0)
    };
    let speaks = |show: &mut Show| show.says(BusId::Mic, &speech(5));
    assert!(lowest(speaks) < -13.9);
    assert_eq!(
        lowest(|s| s.says(BusId::Mic, &hiss(5, 0.03))),
        0.0,
        "an amplifier's hiss"
    );
    assert_eq!(
        lowest(|s| {
            s.graph.bus_mut(BusId::Mic).set_muted(true, 10.0);
            s.says(BusId::Mic, &speech(5));
        }),
        0.0,
        "a muted microphone"
    );
    assert_eq!(
        lowest(|s| {
            s.graph.set_talkback(Some(TalkTarget::All));
            s.goes(0.1);
            s.says(BusId::Mic, &speech(5));
        }),
        0.0,
        "a word to the guests"
    );
    assert_eq!(
        lowest(|s| s.says(BusId::Clip, &speech(5))),
        0.0,
        "a film with somebody in it"
    );
    let guest = |s: &mut Show| {
        let voice = s.to_be_heard(&speech(5));
        s.graph.upsert_guest("ana", voice);
    };
    assert!(lowest(guest) < -13.9, "a guest");
    assert_eq!(
        lowest(|s| {
            let voice = s.to_be_heard(&speech(5));
            s.graph.upsert_guest("ana", voice);
            s.graph.guest_bus_mut("ana").unwrap().set_muted(true, 10.0);
        }),
        0.0,
        "a muted guest"
    );
}

/// A microphone in a room with loudspeakers has the music in it, and the
/// network takes music for a voice.
#[test]
fn music_that_the_microphone_hears_does_not_take_itself_down() {
    let mut show = Show::new();
    let bed = music(60);
    show.says(BusId::Music, &bed);
    let room = plus(&hiss(60, 0.002), &bed, 0.1);
    show.says(BusId::Mic, &room);
    assert_eq!(show.lowest(12.0), 0.0, "nobody speaks");

    // Somebody does, over it. What the microphone has of the music goes down
    // with the music, which here it does not: all the harder.
    let said = plus(&speech(6), &room[..6 * RATE], 1.0);
    show.says(BusId::Mic, &said);
    show.goes(1.0);
    assert!(show.down() < -13.9, "{}", show.down());
    show.goes(4.0);
    assert!(show.down() < -13.9, "still speaking: {}", show.down());

    // They stop; the music comes back, louder in the room as it does, and
    // stays.
    show.says(BusId::Mic, &room);
    show.goes(4.5);
    assert_eq!(show.lowest(10.0), 0.0, "it does not go down for itself");
}

/// Somebody who speaks as the music begins is not taken for the room.
#[test]
fn music_that_begins_under_a_voice_goes_down_at_once() {
    let mut show = Show::new();
    show.says(BusId::Mic, &speech(20));
    show.goes(1.0);
    show.says(BusId::Music, &music(20));
    for _ in 0..180 {
        show.goes(0.1);
        assert!(
            show.down() < -13.9,
            "{} at {:.1} s",
            show.down(),
            show.at as f32 / RATE as f32
        );
    }
}

#[test]
fn off_it_comes_back_and_stays_and_another_depth_is_gone_to() {
    let mut show = Show::new();
    show.says(BusId::Mic, &speech(20));
    show.goes(1.0);
    show.graph.set_under_voice(-8.0);
    show.goes(0.5);
    assert!((show.down() + 8.0).abs() < 0.1, "{}", show.down());
    show.graph.set_under_voice(0.0);
    show.goes(1.1);
    assert_eq!(show.lowest(2.0), 0.0);
    assert_eq!(show.graph.under_voice_db(), (0.0, 0.0));
    show.graph.set_under_voice(DEPTH_DB);
    show.goes(1.0);
    assert!(show.down() < -13.9, "and on again");
}
