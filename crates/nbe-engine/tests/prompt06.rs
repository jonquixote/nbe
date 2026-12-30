//! Prompt 06 — the audio graph, measured offline.
//!
//! Every test renders samples and measures a number. No audio device is
//! opened, and none is needed: SPEC §8's acceptance criteria are all
//! measurements over samples, and a graph that needs hardware to be tested is
//! a graph that cannot be tested in CI.
//!
//! Each test names the production path it covers and fails when that path is
//! removed (Standards §2a).

use nbe_engine::audio::{
    db_to_linear, linear_to_db, worst_discontinuity_dbfs, AudioGraph, BusId, EndedVoice, Source,
    VoiceEnd, CHANNELS, MIN_RAMP_MS, SAMPLE_RATE,
};
use nbe_engine::audio_control::{apply, AudioCommand};
use std::collections::BTreeMap;
use std::sync::Arc;

#[allow(unsafe_code)]
mod alloc_probe {
    //! A counting global allocator, for the §8.9 allocation gate.
    //!
    //! `unsafe impl GlobalAlloc` is unavoidable here. This is a test binary —
    //! the allocator never ships — and the CI gate that confines unsafe scopes
    //! itself to `src/` for exactly this reason.
    //!
    //! The counters are THREAD-LOCAL. A global counter counts every thread's
    //! allocations, and `cargo test` runs tests in parallel, so the first
    //! version of this gate reported whatever the rest of the suite happened to
    //! be doing. Both cells are const-initialized so touching them cannot
    //! itself allocate.
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static ALLOCS: Cell<usize> = const { Cell::new(0) };
        static ARMED: Cell<bool> = const { Cell::new(false) };
    }

    pub struct CountingAlloc;

    unsafe impl GlobalAlloc for CountingAlloc {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            note();
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            note();
            unsafe { System.realloc(ptr, layout, new_size) }
        }
    }

    fn note() {
        // `try_with`: during thread teardown the TLS may be gone, and an
        // allocator must never panic.
        let _ = ARMED.try_with(|armed| {
            if armed.get() {
                let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
            }
        });
    }

    /// Run `f` with counting armed on THIS thread, returning the count.
    pub fn allocations_during(f: impl FnOnce()) -> usize {
        ALLOCS.with(|n| n.set(0));
        ARMED.with(|a| a.set(true));
        f();
        ARMED.with(|a| a.set(false));
        ALLOCS.with(|n| n.get())
    }
}

use alloc_probe::{allocations_during, CountingAlloc};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// A take's source: one `clip` element on the clip bus at 0 dB (D4's shape).
fn clip_element(asset: &str) -> nbe_engine::scene::ElementAudio {
    nbe_engine::scene::ElementAudio {
        element_id: "main".into(),
        asset_id: asset.into(),
        bus: "clip".into(),
        gain_db: 0.0,
        looping: false,
        ..Default::default()
    }
}

const HOUSE_RATE: u32 = 30;

/// One master frame's worth of sample frames at the house rate. Rendering in
/// exact master-frame blocks keeps a tone's phase continuous across blocks, so
/// a discontinuity in the output is the graph's doing and not the harness's.
const BLOCK: usize = SAMPLE_RATE as usize / HOUSE_RATE as usize;

fn buffer(frames: usize) -> Vec<f32> {
    vec![0.0; frames * CHANNELS]
}

/// A stereo tone, as soundboard material.
fn tone_samples(hz: f32, amplitude: f32, frames: usize) -> Arc<Vec<f32>> {
    let mut v = Vec::with_capacity(frames * CHANNELS);
    for n in 0..frames {
        let s = amplitude * (2.0 * std::f32::consts::PI * hz * n as f32 / SAMPLE_RATE as f32).sin();
        for _ in 0..CHANNELS {
            v.push(s);
        }
    }
    Arc::new(v)
}

/// Peak level of a buffer in dBFS.
fn peak_dbfs(buf: &[f32]) -> f32 {
    linear_to_db(buf.iter().fold(0.0f32, |m, s| m.max(s.abs())))
}

/// Peak of the final quarter of a buffer.
///
/// A ramping change is settled by then, so this measures the value the change
/// moved TO. Peak over a whole buffer measures the value it moved FROM, which
/// is what made the first version of the ducking test read 0.9 dB.
fn settled_peak_dbfs(buf: &[f32]) -> f32 {
    let tail = buf.len() / 4 * 3;
    peak_dbfs(&buf[tail..])
}

/// Render two consecutive master frames into ONE contiguous buffer, applying
/// `change` at the join.
///
/// This is the only honest way to measure AC-19. Measuring within a single
/// buffer misses the case that matters: an instant gain change lands exactly
/// at a buffer boundary, and a within-buffer measurement cannot see it. The
/// first version of these tests had that hole, and a falsification pass that
/// deleted ramping entirely still showed them green.
fn render_across_change(
    g: &mut AudioGraph,
    first_frame: u64,
    change: impl FnOnce(&mut AudioGraph),
) -> Vec<f32> {
    let mut buf = buffer(BLOCK * 2);
    let (a, b) = buf.split_at_mut(BLOCK * CHANNELS);
    g.render(a, first_frame);
    change(g);
    g.render(b, first_frame + 1);
    buf
}

// ---------------------------------------------------------------------------
// AC-19 — click-free (SPEC §8.7.1). Path: Ramp + Bus::set_muted/set_gain_db.
// ---------------------------------------------------------------------------

#[test]
fn muting_a_bus_ramps_instead_of_stepping() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Mic,
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: 0.5,
        }],
    );

    // The master limiter's lookahead delays the output (§8.2's note, v0.4.8
    // row 14). The first `lat` frames of each pair belong to the render
    // before it, so each pair is measured from `lat` on; the join sits at
    // `BLOCK + lat`. The claim is unchanged.
    let lat = g.latency_frames();

    // Baseline: two blocks with no change, so the tone's own slope is known.
    let base_buf = render_across_change(&mut g, 0, |_| {});
    let present = peak_dbfs(&base_buf);
    assert!(
        present > -20.0,
        "precondition: the bus must be audible before muting it means \
         anything, got {present:.1} dBFS"
    );
    let baseline = worst_discontinuity_dbfs(&base_buf[lat * CHANNELS..]);

    // The same two blocks with a mute at the join.
    let muted = worst_discontinuity_dbfs(
        &render_across_change(&mut g, 10, |g| {
            g.bus_mut(BusId::Mic).set_muted(true, 10.0);
        })[lat * CHANNELS..],
    );

    assert!(
        muted <= baseline + 1.0,
        "muting must not add a discontinuity: baseline {baseline:.1} dBFS, \
         muting {muted:.1} dBFS"
    );
    // And the mute must have happened. Comparing discontinuities alone, a
    // `set_muted` that does nothing is indistinguishable from one that ramps.
    let settled = settled_peak_dbfs(&render_across_change(&mut g, 12, |_| {}));
    assert!(
        settled < -60.0,
        "the bus must actually be muted; still at {settled:.1} dBFS"
    );
    println!("mute: baseline {baseline:.1} dBFS, during mute {muted:.1} dBFS");
}

#[test]
fn a_gain_change_of_60_db_never_steps() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    // DC-ish source: any step shows up directly as a discontinuity.
    g.set_source(
        BusId::Clip,
        vec![Source::Tone {
            hz: 1.0,
            amplitude: 0.9,
        }],
    );
    // A 1 Hz source is near-DC, so its own slope is negligible and any jump in
    // the output is the gain change's doing. A step would move the full 0.9 in
    // one sample (about -1 dBFS); a 5 ms ramp of the same size is far below.
    let before = settled_peak_dbfs(&render_across_change(&mut g, 0, |_| {}));
    let worst = worst_discontinuity_dbfs(&render_across_change(&mut g, 2, |g| {
        g.bus_mut(BusId::Clip).set_gain_db(-60.0, 5.0);
    }));
    assert!(
        worst < -40.0,
        "a -60 dB gain change must ramp, not step; worst jump was {worst:.1} dBFS"
    );
    // And the gain must have moved. Without this a `set_gain_db` that does
    // nothing passes the discontinuity bar trivially.
    let after = settled_peak_dbfs(&render_across_change(&mut g, 4, |_| {}));
    assert!(
        before - after > 50.0,
        "the gain change must land: {before:.1} -> {after:.1} dBFS"
    );
    println!("60 dB change over 5 ms: worst jump {worst:.1} dBFS");
}

#[test]
fn stopping_a_soundboard_voice_ramps_it_out() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    // 442.5 Hz, not 440. The stop lands at the join of the SECOND pair of
    // blocks, which is sample 4800 of the voice — and 440 Hz completes exactly
    // 44 cycles there. That is a zero crossing: the waveform is at 0, so a
    // full cut and a ramp produce the identical number and the test cannot
    // tell them apart. It could not: replacing the stop ramp with an instant
    // cut left this test green. 442.5 Hz puts sample 4800 a quarter cycle
    // later, at the peak — maximum step for a cut, minimum slope for the
    // baseline, which is the only place the two are distinguishable.
    const HZ: f32 = 442.5;
    const AMPLITUDE: f32 = 0.8;
    let samples = tone_samples(HZ, AMPLITUDE, SAMPLE_RATE as usize);
    let id = g.trigger("stab", samples, 0.0);
    // The master limiter's lookahead delays the output (§8.2's note, v0.4.8
    // row 14): each pair is measured from `lat` on, and the join is at
    // `BLOCK + lat`. The claim is unchanged.
    let lat = g.latency_frames();

    // Baseline: the voice running, no change at the join. The tone's own slope
    // is the floor, so the bar is "the stop adds nothing on top of that".
    let base_buf = render_across_change(&mut g, 0, |_| {});
    assert!(peak_dbfs(&base_buf) > -20.0, "the voice should be audible");
    let baseline = worst_discontinuity_dbfs(&base_buf[lat * CHANNELS..]);

    let buf = render_across_change(&mut g, 2, |g| {
        g.stop_voice(Some(id), None);
    });
    // Guard the test's own power, by MEASUREMENT rather than arithmetic. The
    // discrimination exists only because the join lands near a waveform peak:
    // at a zero crossing a full cut and a ramp produce the same number. The
    // previous guard recomputed the phase from a hard-coded "3 preceding
    // blocks", so adding a render moved the real join to a zero crossing while
    // the guard still read 0.25 and passed. This reads the actual last sample
    // before the join, so nothing can move it without failing here.
    let at_join = buf[(BLOCK + lat) * CHANNELS - 1].abs();
    assert!(
        at_join > AMPLITUDE * 0.75,
        "this test only tells a cut from a ramp when the join sits near a \
         waveform peak; the sample there is {at_join:.3} of {AMPLITUDE}"
    );

    let worst = worst_discontinuity_dbfs(&buf[lat * CHANNELS..]);
    assert!(
        worst <= baseline + 1.0,
        "stopping a voice must ramp, not cut: baseline {baseline:.1} dBFS, \
         during stop {worst:.1} dBFS"
    );

    // And the stop must actually finish. Without this, a `stop_voice` that
    // does nothing at all also clears the discontinuity bar — the ramp
    // assertion alone cannot tell "ramped out" from "never stopped".
    let settled = settled_peak_dbfs(&buf[BLOCK * CHANNELS..]);
    assert!(
        settled < -60.0,
        "a 10 ms stop must be silent long before a 33 ms block ends; the \
         voice is still at {settled:.1} dBFS"
    );
    println!(
        "voice stop: baseline {baseline:.1} dBFS, during stop {worst:.1} dBFS, \
         settled {settled:.1} dBFS"
    );
}

// ---------------------------------------------------------------------------
// AC-18 — mix-minus isolation (SPEC §8.6). Path: render_guest_return.
// ---------------------------------------------------------------------------

#[test]
fn a_guests_own_audio_is_absent_from_its_return_and_present_in_others() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    // -20 dBFS 1 kHz on guest G only; nothing else in the show.
    g.upsert_guest(
        "G",
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: db_to_linear(-20.0),
        }],
    );
    g.upsert_guest("H", vec![]);

    let mut own = buffer(4096);
    g.render_guest_return("G", &mut own, 0);
    let leaked = peak_dbfs(&own);
    assert!(
        leaked <= -80.0,
        "AC-18: guest G's own tone must be at or below -80 dBFS in its own \
         return, measured {leaked:.1} dBFS"
    );

    // And the isolation is specific, not a silent graph: H hears G.
    let mut other = buffer(4096);
    g.render_guest_return("H", &mut other, 0);
    let heard = peak_dbfs(&other);
    assert!(
        heard > -30.0,
        "guest H must hear guest G; measured {heard:.1} dBFS"
    );
}

/// One channel's level at `hz`, in dBFS of a full-scale sine (Goertzel over
/// the whole buffer): what a return carries of one tone among others.
fn tone_dbfs(buf: &[f32], hz: f32) -> f32 {
    let n = buf.len() / CHANNELS;
    let w = 2.0 * std::f64::consts::PI * hz as f64 / SAMPLE_RATE as f64;
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for i in 0..n {
        let s0 = buf[i * CHANNELS] as f64 + 2.0 * w.cos() * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let power = s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2;
    linear_to_db((2.0 * power.sqrt() / n as f64) as f32)
}

/// A guest with a return feed, rendered the way the audio driver does: each
/// program block, then every return for the same position. Returns the
/// program and the guest's return, concatenated over `blocks` blocks.
fn program_and_return(g: &mut AudioGraph, gid: &str, blocks: u64) -> (Vec<f32>, Vec<f32>) {
    let (producer, mut consumer) = nbe_engine::audio_ring::ring(BLOCK * 64);
    g.set_guest_return(gid, producer);
    let (mut program, mut ret) = (Vec::new(), Vec::new());
    let mut buf = buffer(BLOCK);
    let mut got = buffer(BLOCK);
    for frame in 0..blocks {
        g.render(&mut buf, frame);
        g.render_returns(g.sample_for_master_frame(frame, 0), buf.len());
        program.extend_from_slice(&buf);
        let n = consumer.pop_into(&mut got);
        ret.extend_from_slice(&got[..n]);
    }
    (program, ret)
}

/// The guest return carries the soundboard (the user's ruling of 2026-11-15
/// 17:30, item 7b): a stab on the program's sfx bus is in the guest's return
/// at the program's level, while the guest's own tone still is not (AC-18).
/// And the voices advance once: the program a graph with a return feed
/// renders is the same, sample for sample, as one without.
#[test]
fn a_soundboard_voice_is_in_the_guests_return_once_and_the_guest_is_not() {
    let setup = || {
        let mut g = AudioGraph::new(HOUSE_RATE);
        g.upsert_guest(
            "G",
            vec![Source::Tone {
                hz: 1000.0,
                amplitude: db_to_linear(-20.0),
            }],
        );
        g.trigger("stab", tone_samples(440.0, 0.5, SAMPLE_RATE as usize), 0.0);
        g
    };
    let mut with_return = setup();
    let (program, ret) = program_and_return(&mut with_return, "G", 8);
    assert_eq!(
        ret.len(),
        program.len(),
        "a return block for every program block"
    );
    // Past the trigger's ramp-in: blocks 2 to 7.
    let settled = |b: &[f32]| b[2 * BLOCK * CHANNELS..].to_vec();
    let stab_in_return = tone_dbfs(&settled(&ret), 440.0);
    let stab_in_program = tone_dbfs(&settled(&program), 440.0);
    let guest_in_return = tone_dbfs(&settled(&ret), 1000.0);
    println!(
        "item 7b: stab 440 Hz in the program {stab_in_program:.2} dBFS, in G's return {stab_in_return:.2} dBFS; G's own 1 kHz in its return {guest_in_return:.2} dBFS"
    );
    assert!(
        (stab_in_return - stab_in_program).abs() < 0.5,
        "the return holds the stab at the program's level: {stab_in_return:.2} vs {stab_in_program:.2} dBFS"
    );
    assert!(
        stab_in_return > -10.0,
        "the stab is there: {stab_in_return:.2} dBFS"
    );
    assert!(
        guest_in_return <= -80.0,
        "AC-18: the guest's own tone at most -80 dBFS in its return: {guest_in_return:.1} dBFS"
    );

    // Voices advance once: rendering returns changes nothing in the program.
    let mut without = setup();
    let mut buf = buffer(BLOCK);
    let mut alone = Vec::new();
    for frame in 0..8 {
        without.render(&mut buf, frame);
        alone.extend_from_slice(&buf);
    }
    assert!(
        alone == program,
        "the program is identical with and without a return feed: the voices advanced once"
    );
}

/// The guest return is metered (item 7a): each return as rendered, under
/// `guestReturn:<id>`, and `guestReturn` the loudest. A return carrying only
/// the host mic's tone reads that tone's level, within 1 dB.
#[test]
fn each_guest_return_is_metered_and_guest_return_is_the_loudest() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Mic,
        vec![Source::Tone {
            hz: 440.0,
            amplitude: db_to_linear(-20.0),
        }],
    );
    g.upsert_guest(
        "G",
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: db_to_linear(-12.0),
        }],
    );
    g.upsert_guest("H", vec![]);
    let (p_g, mut c_g) = nbe_engine::audio_ring::ring(BLOCK * 8);
    let (p_h, mut c_h) = nbe_engine::audio_ring::ring(BLOCK * 8);
    g.set_guest_return("G", p_g);
    g.set_guest_return("H", p_h);
    let mut buf = buffer(BLOCK);
    let mut sink = buffer(BLOCK);
    for frame in 0..4 {
        g.reset_meters();
        g.render(&mut buf, frame);
        g.render_returns(g.sample_for_master_frame(frame, 0), buf.len());
        c_g.pop_into(&mut sink);
        c_h.pop_into(&mut sink);
    }
    let peaks = g.bus_peaks();
    let (rg, rh, loudest) = (
        peaks["guestReturn:G"],
        peaks["guestReturn:H"],
        peaks["guestReturn"],
    );
    println!("item 7a: guestReturn:G {rg:.2}, guestReturn:H {rh:.2}, guestReturn {loudest:.2} dBFS (host mic tone -20)");
    assert!(
        (rg + 20.0).abs() <= 1.0,
        "G's return is the host mic only: {rg:.2} dBFS, within 1 dB of -20"
    );
    assert!(
        rh > rg + 3.0,
        "H's return also carries G (-12 dBFS): {rh:.2} vs {rg:.2}"
    );
    assert_eq!(loudest, rh.max(rg), "guestReturn is the loudest return");
}

/// Item 7b's buffer is preallocated: the program and every return, with a
/// voice sounding, allocate nothing in the steady state (SPEC §8.9).
#[test]
fn the_returns_with_a_voice_allocate_nothing() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.upsert_guest("G", vec![]);
    g.trigger("stab", tone_samples(880.0, 0.5, 48_000), 0.0);
    let (producer, mut consumer) = nbe_engine::audio_ring::ring(BLOCK * 8);
    g.set_guest_return("G", producer);
    let mut buf = buffer(BLOCK);
    let mut sink = buffer(BLOCK);
    g.render(&mut buf, 0);
    g.render_returns(g.sample_for_master_frame(0, 0), buf.len());
    consumer.pop_into(&mut sink);
    let base = g.sample_for_master_frame(1, 0);
    let allocs = allocations_during(|| {
        g.render(&mut buf, 1);
        g.render_returns(base, buf.len());
    });
    assert_eq!(
        allocs, 0,
        "a voice in the program and the return allocates nothing; it made {allocs}"
    );
}

// ---------------------------------------------------------------------------
// AC-13 — soundboard latency (SPEC §8.4). Path: AudioGraph::trigger.
// ---------------------------------------------------------------------------

#[test]
fn a_soundboard_trigger_is_audible_within_20ms() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let samples = tone_samples(1000.0, 0.7, SAMPLE_RATE as usize);
    g.trigger("stab", samples, 0.0);

    // 20 ms at 48 kHz.
    let budget_frames = (SAMPLE_RATE as usize * 20) / 1000;
    let mut buf = buffer(budget_frames);
    g.render(&mut buf, 0);
    // The master limiter's lookahead delays everything that leaves the graph
    // (§8.2's note, v0.4.8 row 14): this test's indices are re-based on it,
    // and its claims are unchanged.
    let lat = g.latency_frames();

    // `position` cannot exceed the buffer, so `first_audible < budget_frames`
    // was tautological — the `expect` was doing all the work. Assert the AC's
    // real bar instead: audible within a couple of samples of the trigger.
    let first_audible = buf
        .as_chunks::<CHANNELS>()
        .0
        .iter()
        .position(|f| f.iter().any(|s| s.abs() > 0.001))
        .expect("the trigger must produce output inside the 20 ms budget");
    assert!(
        first_audible <= lat + 2,
        "AC-13: a trigger is audible immediately after the limiter's \
         {lat}-sample lookahead, not {first_audible} samples in"
    );
    assert!(
        (first_audible as f32) * 1000.0 / (SAMPLE_RATE as f32) < 20.0,
        "AC-13's own bar: audible within 20 ms, not {first_audible} samples"
    );
    // Immediate, but not a click: §8.7.1 ramps the voice in over the 5 ms
    // floor. Starting a voice at full scale — the click the code comment names
    // — left 116/116 green, since it is audible even sooner.
    // Measured over a window, not at sample 0: buf[0] of a 1 kHz tone is
    // sin(0) = 0 whatever the gain does, which is how the first version of
    // this assertion passed with the ramp deleted.
    let peak = buf.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(
        peak > 0.5,
        "precondition: the stab must reach full level, got {peak:.3}"
    );
    let win = (SAMPLE_RATE as f32 * MIN_RAMP_MS / 1000.0) as usize / 5;
    let early = buf[lat * CHANNELS..(lat + win) * CHANNELS]
        .iter()
        .fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(
        early < peak * 0.3,
        "a trigger must ramp in, not start at full scale: the first {win} \
         samples reach {early:.3} against a settled peak of {peak:.3}"
    );
    // Report the measured number, which is what the AC is about.
    println!(
        "AC-13 trigger latency: {first_audible} samples ({:.2} ms)",
        first_audible as f32 * 1000.0 / SAMPLE_RATE as f32
    );
}

// ---------------------------------------------------------------------------
// Ducking (SPEC §8.3). Path: AudioGraph::set_duck + the music bus.
// ---------------------------------------------------------------------------

#[test]
fn ducking_attenuates_music_by_its_depth_and_recovers() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 220.0,
            amplitude: 0.5,
        }],
    );

    let mut buf = buffer(4096);
    g.render(&mut buf, 0);
    let unducked = settled_peak_dbfs(&buf);

    // Duck 6 dB with a 10 ms attack, then measure once the attack has settled.
    g.set_duck(true, Some(-6.0), Some(10.0), Some(250.0));
    let mut buf = buffer(4096);
    g.render(&mut buf, 4);
    let ducked = settled_peak_dbfs(&buf);

    let attenuation = unducked - ducked;
    assert!(
        (attenuation - 6.0).abs() < 1.5,
        "ducking must attenuate by ~6 dB, measured {attenuation:.1} dB \
         (unducked {unducked:.1}, ducked {ducked:.1})"
    );

    // Release recovers.
    g.set_duck(false, None, None, Some(50.0));
    let mut buf = buffer(8192);
    g.render(&mut buf, 8);
    let recovered = settled_peak_dbfs(&buf);
    assert!(
        (recovered - unducked).abs() < 1.5,
        "music must recover after release: {recovered:.1} vs {unducked:.1}"
    );
}

#[test]
fn ducking_leaves_mic_and_guest_alone() {
    // `settled_peak_dbfs`, not `peak_dbfs`. Measured over the whole buffer the
    // head is the level from before the 10 ms attack lands, so a bus wrongly
    // ducked still reports its old peak: ducking every program bus in
    // violation of §8.3 moved the whole-buffer number by 0.38 dB and left this
    // test green, while the settled tail moved the full 6.00 dB. The helper's
    // own doc comment warns about exactly this trap; it was fixed in the music
    // test and left here.
    let mic_before = mic_settled_level(false);
    let mic_after = mic_settled_level(true);
    // Absolute guard first. `linear_to_db` floors at -120 rather than -inf, so
    // silence-vs-silence reads as a delta of 0.0 and passes every relative
    // assertion below: deleting the guest summing loop from `render()`
    // entirely — no remote guest ever heard on the program mix — left the
    // whole suite green. A delta is only evidence if the signal is there.
    assert!(
        mic_before > -20.0,
        "precondition: the mic must be audible in the program mix, got {mic_before:.1} dBFS"
    );
    assert!(
        (mic_before - mic_after).abs() < 0.5,
        "SPEC §8.3: ducking must not touch the mic bus ({mic_before:.1} -> {mic_after:.1})"
    );

    // And the guest half of the name, which was never tested at all — no guest
    // bus was ever created here.
    let guest_before = guest_settled_level(false);
    let guest_after = guest_settled_level(true);
    assert!(
        guest_before > -20.0,
        "precondition: a guest must be audible in the program mix, got \
         {guest_before:.1} dBFS — SPEC §8.1 sums guest buses into master"
    );
    assert!(
        (guest_before - guest_after).abs() < 0.5,
        "SPEC §8.3: ducking must not touch a guest bus ({guest_before:.1} -> {guest_after:.1})"
    );
    println!(
        "duck isolation: mic {mic_before:.1} -> {mic_after:.1} dBFS, \
         guest {guest_before:.1} -> {guest_after:.1} dBFS"
    );
}

/// The mic bus alone, measured after any ramp has settled. `duck` engages the
/// ducker; nothing else differs between the two runs.
fn mic_settled_level(duck: bool) -> f32 {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Mic,
        vec![Source::Tone {
            hz: 300.0,
            amplitude: 0.5,
        }],
    );
    if duck {
        g.set_duck(true, Some(-6.0), Some(10.0), Some(250.0));
    }
    let mut buf = buffer(4096);
    g.render(&mut buf, if duck { 4 } else { 0 });
    settled_peak_dbfs(&buf)
}

/// One guest bus alone, same shape.
fn guest_settled_level(duck: bool) -> f32 {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.upsert_guest(
        "G",
        vec![Source::Tone {
            hz: 700.0,
            amplitude: 0.5,
        }],
    );
    if duck {
        g.set_duck(true, Some(-6.0), Some(10.0), Some(250.0));
    }
    let mut buf = buffer(4096);
    g.render(&mut buf, if duck { 4 } else { 0 });
    settled_peak_dbfs(&buf)
}

// ---------------------------------------------------------------------------
// SPEC §8.9 — audio follows the master clock, and there is only one clock.
// ---------------------------------------------------------------------------

#[test]
fn a_sources_read_offset_comes_from_the_master_clock() {
    let g = AudioGraph::new(HOUSE_RATE);
    // One second of show time is one second of samples.
    assert_eq!(g.sample_for_master_frame(30, 0), SAMPLE_RATE as i64);
    // An item that went on air at frame 30 is at its own sample 0 there.
    assert_eq!(g.sample_for_master_frame(30, 30), 0);
    // And 15 frames later, half a second in.
    assert_eq!(g.sample_for_master_frame(45, 30), SAMPLE_RATE as i64 / 2);
}

#[test]
fn the_house_rate_is_configuration_not_a_constant() {
    // SPEC §8.9: sampleForMasterFrame(F) = (F - t0) * sampleRate / houseRate.
    // A literal 30 in that arithmetic gives 40000 here, and mis-times every
    // frame of a 25 fps show.
    let g25 = AudioGraph::new(25);
    assert_eq!(
        g25.sample_for_master_frame(25, 0),
        SAMPLE_RATE as i64,
        "one second of show time at 25 fps is one second of samples"
    );
    assert_eq!(g25.sample_for_master_frame(50, 25), SAMPLE_RATE as i64);

    // And a source's own t0 offset uses the same rate: an item taken at frame
    // 25 of a 25 fps show is at its own sample 0 one second in.
    let mut g = AudioGraph::new(25);
    let samples: Arc<Vec<f32>> = tone_samples(1000.0, 0.5, SAMPLE_RATE as usize);
    g.set_source(
        BusId::Clip,
        vec![Source::Pcm {
            samples,
            t0: 25,
            round: None,
            gain: 1.0.into(),
        }],
    );
    let mut buf = buffer(512);
    g.render(&mut buf, 25);
    // At its own frame 0 the tone starts at zero and rises; if the offset were
    // computed with a literal 30 the read would land 8000 samples away and the
    // first sample would not be near zero.
    // Not just "quiet": an all-zero buffer satisfies a low-side bound, so
    // assert the signal exists elsewhere in the buffer first.
    let alive = peak_dbfs(&buf);
    assert!(
        alive > -20.0,
        "precondition: the source must be audible, got {alive:.1} dBFS"
    );
    assert!(
        buf[0].abs() < 0.01,
        "a 25 fps item at its own t0 must start at its first sample, got {}",
        buf[0]
    );
}

#[test]
fn drift_is_measured_against_the_master_clock() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    // Render exactly one second of audio.
    let mut buf = buffer(SAMPLE_RATE as usize);
    g.render(&mut buf, 0);
    // At master frame 30 the clock also implies one second: no drift.
    let drift = g.drift_ms(30);
    assert!(drift.abs() < 0.001, "expected no drift, got {drift} ms");

    // If the clock has moved on but audio has not, the drift is negative and
    // measured — SPEC §11.5.1's ±1 frame budget is 33 ms at 30 fps.
    let behind = g.drift_ms(60);
    assert!(
        behind < -900.0 && behind > -1100.0,
        "a second behind should measure about -1000 ms, got {behind}"
    );
}

// ---------------------------------------------------------------------------
// SPEC §8.10 — underruns are counted, and they are NOT a video fault.
// ---------------------------------------------------------------------------

#[test]
fn an_underrun_is_counted_and_never_blacks_the_view() {
    use nbe_engine::state::EngineState;
    let state = Arc::new(EngineState::new(HOUSE_RATE));

    // Drive the underruns through the production path. The first version of
    // this test built a bare `AudioGraph`, which holds no state handle, and
    // stored the count into a fresh `EngineState` by hand — so `fallback_active`
    // was a field nothing in the test could ever set, and the §10.3 assertion
    // below could not fail. Making `AudioDriver::cycle` raise the fallback on
    // an underrun left it green. Now the sink refuses every block and the
    // driver owns the state, so the assertion is reachable.
    struct DeadSink;
    impl nbe_engine::audio_driver::AudioSink for DeadSink {
        fn write(&mut self, _block: &[f32]) -> bool {
            false
        }
        fn block_frames(&self) -> usize {
            BLOCK
        }
    }
    let mut driver = AudioDriver::new(state.clone(), Box::new(DeadSink), HOUSE_RATE);
    for frame in 0..5 {
        driver.cycle(frame);
    }

    assert_eq!(
        state
            .audio_underruns_total
            .load(std::sync::atomic::Ordering::SeqCst),
        5
    );
    // SPEC §10.3 is a *video* watchdog: an audio fault must not put the
    // fallback slate on air. Cutting the picture because audio glitched turns
    // a small fault into a visible one.
    assert!(
        !state.fallback_active(),
        "an audio underrun must not activate the video fallback"
    );

    let nbe_protocol::EngineFrame::EngineTelemetry { fields, .. } =
        nbe_engine::telemetry::build_tick(&state)
    else {
        panic!("expected EngineTelemetry");
    };
    assert_eq!(fields.audio_underruns_total, 5, "underruns reach telemetry");
}

// ---------------------------------------------------------------------------
// Metering and the bus enum (SPEC §8.1, §8.2, §10.1).
// ---------------------------------------------------------------------------

#[test]
fn bus_peaks_are_metered_per_bus() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Mic,
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: db_to_linear(-6.0),
        }],
    );
    let mut buf = buffer(4096);
    g.render(&mut buf, 0);

    let peaks = g.bus_peaks();
    let mic = peaks.get("mic").copied().expect("mic bus is metered");
    assert!(
        (mic - -6.0).abs() < 1.0,
        "mic peak should be about -6 dBFS, measured {mic:.1}"
    );
    assert!(peaks.contains_key("master"), "master bus is metered");
}

#[test]
fn bus_names_match_the_spec_table_and_the_control_planes_enum() {
    // SPEC §8.1's bus table.
    let spec_buses = [
        "mic",
        "clip",
        "music",
        "sfx",
        "guest",
        "master",
        "guestReturn",
        "ifb",
    ];
    let ours: Vec<&str> = BusId::ALL.iter().map(|b| b.as_str()).collect();
    assert_eq!(ours, spec_buses, "bus names must match SPEC §8.1");

    // And the control plane's `audio.bus.set` enum, which validates these
    // names before they ever reach the engine. Two spellings of guestReturn
    // is a bug that only shows up on air.
    let ts = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packages/control-plane/src/protocol.ts"
    ))
    .expect("control-plane protocol is readable");
    let start = ts
        .find("bus: z.enum([")
        .expect("audio.bus.set enum present");
    let end = ts[start..].find("])").expect("enum terminates") + start;
    for name in spec_buses {
        assert!(
            ts[start..end].contains(&format!("\"{name}\"")),
            "the control plane's audio.bus.set enum is missing {name}"
        );
    }
}

// ---------------------------------------------------------------------------
// The directive path (SPEC §16.8): intents cross as data, not as calls.
// ---------------------------------------------------------------------------

#[test]
fn audio_directives_parse_into_intents_and_apply_to_the_graph() {
    use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
    let frame = |command: &str, payload: serde_json::Value| DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: 0,
        state_version: 1,
        command: command.into(),
        target: serde_json::json!({}),
        payload,
    };

    let cmd = AudioCommand::from_directive(&frame(
        "audio.bus.set",
        serde_json::json!({ "bus": "music", "gainDb": -12.0 }),
    ))
    .unwrap();
    assert_eq!(
        cmd,
        AudioCommand::BusSet {
            bus: "music".into(),
            guest_id: None,
            gain_db: Some(-12.0),
            muted: None
        }
    );

    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 220.0,
            amplitude: 0.5,
        }],
    );
    let mut before = buffer(4096);
    g.render(&mut before, 0);
    let loud = settled_peak_dbfs(&before);

    apply(&mut g, vec![cmd], &BTreeMap::new());
    let mut after = buffer(8192);
    g.render(&mut after, 4);
    let quiet = settled_peak_dbfs(&after);

    assert!(
        loud - quiet > 8.0,
        "a -12 dB bus set must be audible in the output: {loud:.1} -> {quiet:.1}"
    );
}

#[test]
fn soundboard_play_uses_only_resident_samples() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let mut library = BTreeMap::new();
    library.insert("stab".to_string(), tone_samples(880.0, 0.6, 4800));

    // An asset that is not resident produces no voice and no panic: the
    // engine never reads from disk here (SPEC §8.9).
    apply(
        &mut g,
        vec![AudioCommand::Play {
            asset_id: "missing".into(),
            gain_db: 0.0,
        }],
        &library,
    );
    assert_eq!(g.active_voices(), 0);

    apply(
        &mut g,
        vec![AudioCommand::Play {
            asset_id: "stab".into(),
            gain_db: 0.0,
        }],
        &library,
    );
    assert_eq!(g.active_voices(), 1);
}

#[path = "common/capture.rs"]
mod capture;

/// Step 6 (the user's ruling of 2026-11-19 23:30, log-only): each soundboard
/// trigger applied writes one INFO line naming the asset, its voice and the
/// graph's sample at the start, so a dress run whose sfx meter never rose can
/// tell a stab that never played from a peak no tick read. A trigger whose
/// asset is not resident writes its warning, not this line.
#[tokio::test]
async fn a_soundboard_trigger_applied_writes_one_line() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let mut library = BTreeMap::new();
    library.insert("stab".to_string(), tone_samples(880.0, 0.6, 4800));
    let ((), log) = capture::captured(async {
        apply(
            &mut g,
            vec![
                AudioCommand::Play {
                    asset_id: "missing".into(),
                    gain_db: 0.0,
                },
                AudioCommand::Play {
                    asset_id: "stab".into(),
                    gain_db: -6.0,
                },
            ],
            &library,
        );
    })
    .await;
    let lines: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("soundboard trigger applied"))
        .collect();
    assert_eq!(
        lines.len(),
        1,
        "one line per voice started, none for an asset not resident:\n{log}"
    );
    for want in ["asset=stab", "playback_id=", "gain_db=-6", "at_sample=0"] {
        assert!(
            lines[0].contains(want),
            "the line names {want}: {}",
            lines[0]
        );
    }
    assert_eq!(g.active_voices(), 1);
}

// ---------------------------------------------------------------------------
// SPEC §8.9 — the callback allocates nothing. The gate, not the comment.
// ---------------------------------------------------------------------------

#[test]
fn rendering_a_block_allocates_nothing() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Mic,
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: 0.3,
        }],
    );
    g.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 220.0,
            amplitude: 0.3,
        }],
    );
    g.upsert_guest(
        "G",
        vec![Source::Tone {
            hz: 500.0,
            amplitude: 0.2,
        }],
    );
    g.upsert_guest("H", vec![]);
    g.trigger("stab", tone_samples(880.0, 0.5, 48_000), 0.0);

    let mut buf = buffer(BLOCK);
    // Warm up: `reserve` may grow the scratch buffers the first time it sees
    // this block size, which is setup, not steady state.
    g.render(&mut buf, 0);

    let allocs = allocations_during(|| {
        g.render(&mut buf, 1);
    });
    assert_eq!(
        allocs, 0,
        "AudioGraph::render must allocate nothing in the steady state \
         (SPEC §8.9); it made {allocs} allocations"
    );

    let mut ret = buffer(BLOCK);
    let allocs = allocations_during(|| {
        g.render_guest_return("G", &mut ret, 1);
    });
    assert_eq!(
        allocs, 0,
        "render_guest_return must allocate nothing either; it made {allocs}"
    );
}

/// The master limiter (§8.2's note) runs inside `render`, so its reduction
/// path is under the same gate: a master hot enough that the limiter is
/// reducing on every block allocates nothing either (the limiter plan's F8).
#[test]
fn a_limiting_master_allocates_nothing() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    for id in [BusId::Mic, BusId::Clip, BusId::Music, BusId::Guest] {
        g.set_source(
            id,
            vec![Source::Tone {
                hz: 220.0,
                amplitude: 0.8,
            }],
        );
    }
    let mut buf = buffer(BLOCK);
    // Warm up, then into the reduction: the gain is well under unity.
    for frame in 0..4 {
        g.render(&mut buf, frame);
    }
    let peak = buf.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(
        peak > 0.5 && peak < 0.85,
        "precondition: the limiter is reducing a 3.2 sum, peak {peak:.3}"
    );
    let allocs = allocations_during(|| {
        g.render(&mut buf, 4);
    });
    assert_eq!(
        allocs, 0,
        "the limiting master must allocate nothing (SPEC §8.9); it made {allocs}"
    );
}

/// The operator's microphone with all there is to its sound, chosen while it is
/// heard and let go of again (v0.4.46 row 56).
#[test]
fn a_microphones_sound_allocates_nothing() {
    use nbe_protocol::{Even, Tone, VoiceSound};
    let (mic, mut producer) = nbe_engine::live::LiveAudio::new();
    let hum: Vec<f32> = (0..48_000)
        .flat_map(|i| [(i as f32 * 0.05).sin() * 0.2; CHANNELS])
        .collect();
    producer.push(&hum);
    let mut buf = buffer(480);
    let mut n = 0;
    let mut hear = |blocks: u64| {
        for _ in 0..blocks {
            buf.fill(0.0);
            mic.mix_into(&mut buf, 1.0, n);
            n += 1;
        }
        buf[0].abs().max(buf[1].abs())
    };
    hear(2);
    mic.sounds(VoiceSound {
        hiss_off: true,
        tone: Tone::Warm,
        even: Even::Firm,
    });
    // The network's tables are made at its first step on a thread.
    hear(2);
    let allocs = allocations_during(|| {
        hear(30);
    });
    assert_eq!(allocs, 0, "SPEC §8.9; it made {allocs}");
    assert!((0..3).any(|_| hear(1) > 0.0), "precondition: it is heard");
}

/// Listening for a voice, the operator's and a guest's, and taking the music
/// down for it (v0.4.46 row 55).
#[test]
fn music_going_under_a_voice_allocates_nothing() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_under_voice(-14.0);
    let hum = |hz: f32, amplitude: f32| vec![Source::Tone { hz, amplitude }];
    g.set_source(BusId::Mic, hum(440.0, 0.3));
    // A guest who says nothing is listened to all the same.
    g.upsert_guest("G", hum(330.0, 0.001));
    let mut buf = buffer(BLOCK);
    for frame in 0..4 {
        g.render(&mut buf, frame);
    }
    let down = allocations_during(|| {
        for frame in 4..60 {
            g.render(&mut buf, frame);
        }
    });
    assert!(
        g.under_voice_db().1 < -13.0,
        "precondition: a hum in the microphone is taken for a voice: {:?}",
        g.under_voice_db()
    );
    // And with music under it, whose way round the room is being learnt.
    g.set_source(BusId::Music, hum(220.0, 0.3));
    g.render(&mut buf, 60);
    let under = allocations_during(|| {
        for frame in 61..130 {
            g.render(&mut buf, frame);
        }
    });
    assert_eq!((down, under), (0, 0), "SPEC §8.9");
}

// ---------------------------------------------------------------------------
// SPEC §8.6/§8.7.1 — a change landing mid-buffer must ramp in the IFB path.
// ---------------------------------------------------------------------------

#[test]
fn a_mute_mid_buffer_ramps_in_the_guest_return() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Mic,
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: 0.5,
        }],
    );
    g.upsert_guest("G", vec![]);

    // Two consecutive blocks with the mic muted at the join. Applying the
    // gain once per buffer would step here.
    let mut buf = buffer(BLOCK * 2);
    let (a, b) = buf.split_at_mut(BLOCK * CHANNELS);
    g.render_guest_return("G", a, 0);
    // Precondition: the mic must actually be IN the return. Deleting the whole
    // program-bus loop of `render_guest_return` — so no guest ever hears the
    // host mic, clips, music or SFX in their IFB — left 116/116 green, because
    // every assertion here is a delta and `linear_to_db` floors at -120.0, so
    // silence-vs-silence compares equal.
    let present = peak_dbfs(a);
    assert!(
        present > -20.0,
        "SPEC §8.6: the program mix must be present in a guest's return, \
         measured {present:.1} dBFS"
    );
    let baseline = worst_discontinuity_dbfs(a);
    g.bus_mut(BusId::Mic).set_muted(true, 10.0);
    g.render_guest_return("G", b, 1);

    let worst = worst_discontinuity_dbfs(&buf);
    assert!(
        worst <= baseline + 1.0,
        "a mute landing mid-stream must ramp in the guest return too: \
         baseline {baseline:.1} dBFS, with mute {worst:.1} dBFS"
    );

    // And the ramp must actually RUN. A gain applied once per buffer advances
    // the ramp one sample per block, so a 10 ms mute would take 240 blocks to
    // land — no step to measure, and the mic still audible in the IFB long
    // after the operator muted it.
    let settled = settled_peak_dbfs(&buf[BLOCK * CHANNELS..]);
    assert!(
        settled < -60.0,
        "a 10 ms mute must be complete within a 33 ms block; the guest return \
         still carries the mic at {settled:.1} dBFS"
    );
    println!(
        "guest-return mid-buffer mute: baseline {baseline:.1} dBFS, with mute \
         {worst:.1} dBFS, settled {settled:.1} dBFS"
    );
}

#[test]
fn a_guest_mute_mid_buffer_ramps_in_every_other_return() {
    // The test above covers the program-bus loop of `render_guest_return`.
    // This covers the guest-bus loop, which is the same code shape and had
    // nothing watching it: hoisting `next_gain()` out of its per-frame loop
    // left the whole suite green. `guest.mute` and
    // `audio.bus.set{bus:"guest", guestId}` both land on `guest_bus_mut`
    // (v0.4.46 row 8; `guestReturn` has its own level since), so a guest
    // muted mid-block would step in every other guest's IFB.
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.upsert_guest("G", vec![]); // the listener
    g.upsert_guest(
        "H",
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: 0.5,
        }],
    );

    let mut buf = buffer(BLOCK * 2);
    let (a, b) = buf.split_at_mut(BLOCK * CHANNELS);
    g.render_guest_return("G", a, 0);
    let present = peak_dbfs(a);
    assert!(
        present > -20.0,
        "precondition: G must hear H before muting H means anything, got \
         {present:.1} dBFS"
    );
    let baseline = worst_discontinuity_dbfs(a);
    g.guest_bus_mut("H")
        .expect("guest H exists")
        .set_muted(true, 10.0);
    g.render_guest_return("G", b, 1);

    let worst = worst_discontinuity_dbfs(&buf);
    assert!(
        worst <= baseline + 1.0,
        "muting a guest must ramp in the other guests' returns: baseline \
         {baseline:.1} dBFS, with mute {worst:.1} dBFS"
    );

    let settled = settled_peak_dbfs(&buf[BLOCK * CHANNELS..]);
    assert!(
        settled < -60.0,
        "a 10 ms guest mute must be complete within a 33 ms block; G still \
         hears H at {settled:.1} dBFS"
    );
    println!(
        "guest-bus mid-buffer mute: baseline {baseline:.1} dBFS, with mute \
         {worst:.1} dBFS, settled {settled:.1} dBFS"
    );
}

// ---------------------------------------------------------------------------
// Step 2 — the driver. Path: AudioDriver::cycle -> drain -> render -> publish.
// A graph nothing drives is a mechanism test; these cover the driving.
// ---------------------------------------------------------------------------

use nbe_engine::audio_driver::{AudioDriver, NullSink};
use nbe_engine::state::EngineState;

fn driver_with_null_sink(state: Arc<EngineState>) -> AudioDriver {
    AudioDriver::new(state, Box::new(NullSink::new(BLOCK)), HOUSE_RATE)
}

#[test]
fn the_driver_drains_intents_and_they_reach_the_graph() {
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    let mut driver = driver_with_null_sink(state.clone());
    driver.graph.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 220.0,
            amplitude: 0.5,
        }],
    );

    // A directive-side publish, exactly as `on_audio` does it.
    state
        .audio_commands
        .lock()
        .unwrap()
        .push(AudioCommand::BusSet {
            bus: "music".into(),
            guest_id: None,
            gain_db: Some(-40.0),
            muted: None,
        });

    // Before the cycle, the queue is full and nothing has been applied.
    assert_eq!(state.audio_commands.lock().unwrap().len(), 1);
    driver.cycle(0);
    assert!(
        state.audio_commands.lock().unwrap().is_empty(),
        "the driver must drain what the directive path publishes"
    );

    // And the change is audible: render past the ramp, then read what the
    // driver PUBLISHED. Reading the graph's own meters here would read them
    // after `publish` reset them — always silence, and a test that passes
    // whether or not the intent was ever applied.
    // One block per window, so every cycle publishes: this test is about the
    // gain reaching the graph, not about the meter's window.
    driver.set_meter_window(driver.block_duration());
    for f in 1..8 {
        driver.cycle(f);
    }
    let music = state
        .bus_peaks
        .lock()
        .unwrap()
        .get("music")
        .copied()
        .expect("music is metered");
    assert!(
        music < -30.0,
        "a -40 dB bus set must reach the graph; music peaked at {music:.1} dBFS"
    );
    // Not vacuous: without the gain change this bus is loud. Read the
    // PUBLISHED peaks here too — the graph's own meters are reset by publish.
    let fresh_state = Arc::new(EngineState::new(HOUSE_RATE));
    let mut fresh = driver_with_null_sink(fresh_state.clone());
    fresh.set_meter_window(fresh.block_duration());
    fresh.graph.set_source(
        BusId::Music,
        vec![Source::Tone {
            hz: 220.0,
            amplitude: 0.5,
        }],
    );
    fresh.cycle(0);
    let loud = fresh_state
        .bus_peaks
        .lock()
        .unwrap()
        .get("music")
        .copied()
        .unwrap_or(-120.0);
    assert!(
        loud > -30.0,
        "the unchanged bus must be loud, else the assertion above proves nothing"
    );
}

#[test]
fn the_driver_publishes_the_v0_3_3_telemetry_fields() {
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    let mut driver = driver_with_null_sink(state.clone());
    // One block per meter window: this test is about the published fields
    // being real, not about R2's windowing.
    driver.set_meter_window(driver.block_duration());
    driver.graph.set_source(
        BusId::Mic,
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: db_to_linear(-6.0),
        }],
    );

    driver.cycle(0);

    // Production wrote these, not a test.
    let nbe_protocol::EngineFrame::EngineTelemetry { fields, .. } =
        nbe_engine::telemetry::build_tick(&state)
    else {
        panic!("expected EngineTelemetry");
    };
    let mic = fields
        .bus_peak_dbfs
        .get("mic")
        .copied()
        .expect("busPeakDbfs must carry the mic bus");
    assert!(
        (mic - -6.0).abs() < 1.5,
        "the driver must publish real peaks; mic reported {mic:.1} dBFS"
    );
    assert_eq!(fields.audio_underruns_total, 0);
    assert!(
        fields.audio_drift_ms.abs() < 40.0,
        "one block in, drift should be under a frame: {} ms",
        fields.audio_drift_ms
    );

    // And drift must be MEASURED, not defaulted. `< 40.0` is satisfied by the
    // 0.0 of a field nobody wrote: deleting the drift store from `publish`
    // left 116/116 green. Cycling three times against a standing master frame
    // means the graph has rendered three blocks the clock did not ask for, so
    // real drift is 3 blocks = 100 ms.
    for _ in 0..3 {
        driver.cycle(0);
    }
    let nbe_protocol::EngineFrame::EngineTelemetry { fields, .. } =
        nbe_engine::telemetry::build_tick(&state)
    else {
        panic!("expected EngineTelemetry");
    };
    let expected = driver.graph.drift_ms(0);
    assert!(
        expected > 90.0,
        "the fixture must actually produce drift, got {expected:.1} ms"
    );
    assert!(
        (fields.audio_drift_ms - expected).abs() < 0.001,
        "the driver must publish the graph's measured drift: telemetry {} ms \
         vs graph {expected} ms",
        fields.audio_drift_ms
    );
}

#[test]
fn the_master_stage_limits_instead_of_clipping() {
    // SPEC §8.2: master gain and metering, and a limiter rather than a
    // clipper. None of it was tested — deleting the entire master stage from
    // `render()` left 116/116 green, because the only assertion touching it
    // was `peaks.contains_key("master")`, which the bus map satisfies whether
    // the stage runs or not.
    let mut g = AudioGraph::new(HOUSE_RATE);
    // Four buses at 0.8 sum to 3.2 — well past full scale.
    for id in [BusId::Mic, BusId::Clip, BusId::Music, BusId::Guest] {
        g.set_source(
            id,
            vec![Source::Tone {
                hz: 220.0,
                amplitude: 0.8,
            }],
        );
    }
    let mut buf = buffer(BLOCK);
    g.render(&mut buf, 0);

    let peak = buf.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(
        peak > 0.5,
        "precondition: the sum must actually be loud, got {peak:.3}"
    );
    // R26: this asserted `peak <= 1.0`, which the old `.clamp(-1.0, 1.0)`
    // satisfied while flat-topping every sample past full scale. The limiter's
    // ceiling is the show's true peak, −1.5 dBTP by default (§8.2's note), and
    // a flat top is the clamp's signature whatever level it clamps at.
    let ceiling = 10f32.powf(-1.5 / 20.0);
    assert!(
        peak <= ceiling * (1.0 + 1e-6),
        "the master stage must limit to the −1.5 dBTP ceiling: a sample \
         reached {peak:.3}, against {ceiling:.3}"
    );
    let left: Vec<f32> = buf.iter().step_by(CHANNELS).copied().collect();
    let flat = left
        .windows(3)
        .filter(|w| w[0].abs() > 0.01 && w[0].abs() == w[1].abs() && w[1].abs() == w[2].abs())
        .count();
    assert_eq!(
        flat, 0,
        "the master stage flat-tops: {flat} runs of three samples at one \
         magnitude, and hard clipping is a click generator"
    );
    let metered = g
        .bus_peaks()
        .get("master")
        .copied()
        .expect("master metered");
    assert!(
        metered > -20.0,
        "the master bus must meter what it passed, got {metered:.1} dBFS"
    );

    // And master gain must actually apply.
    g.bus_mut(BusId::Master).set_gain_db(-40.0, 5.0);
    let quiet = settled_peak_dbfs(&render_across_change(&mut g, 1, |_| {}));
    assert!(
        quiet < -20.0,
        "master gain must reach the output; still at {quiet:.1} dBFS"
    );
}

#[test]
fn a_ramp_shorter_than_the_floor_is_still_a_ramp() {
    // SPEC §8.7.1/§8.7.6: `Ramp` enforces a 5 ms floor, which is what makes
    // "a cut still ramps" true. Deleting the clamp from `Ramp::to` left
    // 116/116 green even though a sibling test asserts the rule in prose.
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.set_source(
        BusId::Clip,
        vec![Source::Tone {
            hz: 1.0,
            amplitude: 0.9,
        }],
    );
    // A 1 Hz source is near-DC: any step is the gain change's doing.
    let worst = worst_discontinuity_dbfs(&render_across_change(&mut g, 0, |g| {
        g.bus_mut(BusId::Clip).set_gain_db(-60.0, 0.0);
    }));
    assert!(
        worst < -40.0,
        "a 0 ms ramp must still take the {MIN_RAMP_MS} ms floor, not step; \
         worst jump {worst:.1} dBFS"
    );
    let settled = settled_peak_dbfs(&render_across_change(&mut g, 2, |_| {}));
    assert!(
        settled < -40.0,
        "and the change must land: {settled:.1} dBFS"
    );
}

#[test]
fn peaks_are_windowed_so_a_meter_falls_again() {
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    let mut driver = driver_with_null_sink(state.clone());
    // A window of two blocks. Peaks are held across a window and published on
    // its boundary — R2: they used to be published and reset every block, so a
    // tick covering one second reported one 33 ms block of it, about 3%, and a
    // 0.4 s soundboard stab was a coin toss. Two blocks keeps this test fast
    // while still making it cross a real boundary rather than a per-block reset.
    driver.set_meter_window(driver.block_duration() * 2);
    driver.graph.set_source(
        BusId::Mic,
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: 0.9,
        }],
    );
    driver.cycle(0);
    driver.cycle(1);
    let loud = state.bus_peaks.lock().unwrap().get("mic").copied().unwrap();

    // Silence the source; the next window must report silence, not the
    // loudest moment since the show began.
    driver.graph.set_source(BusId::Mic, Vec::new());
    driver.cycle(2);
    driver.cycle(3);
    let quiet = state.bus_peaks.lock().unwrap().get("mic").copied().unwrap();

    assert!(
        loud > -3.0,
        "the tone should have peaked hot, got {loud:.1}"
    );
    assert!(
        quiet < -60.0,
        "peaks are per-interval; a meter that never falls tells an operator \
         nothing after the first transient (got {quiet:.1} dBFS)"
    );
}

#[test]
fn a_sink_that_cannot_take_a_block_is_an_underrun_and_not_a_video_fault() {
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    let mut sink = NullSink::new(BLOCK);
    sink.fail_next = true;
    let mut driver = AudioDriver::new(state.clone(), Box::new(sink), HOUSE_RATE);

    driver.cycle(0);

    assert_eq!(
        state
            .audio_underruns_total
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "a block the sink refused is an underrun (SPEC §8.10)"
    );
    assert!(
        !state.fallback_active(),
        "SPEC §10.3: an audio fault must never put the fallback slate on air"
    );
}

#[tokio::test]
async fn the_spawned_driver_runs_without_anyone_pumping_it() {
    // `spawn` is the production entry point. This proves the task it creates
    // actually cycles: intents queued before it starts get drained by it and
    // telemetry appears, with nobody calling `cycle` by hand.
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    state
        .audio_commands
        .lock()
        .unwrap()
        .push(AudioCommand::StopAll);

    let handle = nbe_engine::audio_driver::spawn(state.clone(), HOUSE_RATE);
    let mut drained = false;
    // 600 x 10 ms = 6 s. The assertion is liveness — "the driver runs without
    // anyone pumping it" — and the budget is not part of the claim: a driver
    // that never runs fails at any budget.
    //
    // It was 2 s, which was ~2x the ~1 s this takes locally (peaks only publish
    // on the meter-window boundary, and DEFAULT_METER_WINDOW_MS is 1000). That
    // margin vanished when `spawn` moved the driver onto a dedicated OS thread:
    // on the macos-14 runner — 3 arm64 cores, with cargo running suites in
    // parallel — a fresh thread is not scheduled as promptly as a task on the
    // test's own runtime was, and this went red on CI while passing 8/8 here.
    // The thread does run there: the same CI run's dress rehearsal recorded
    // 83-120 underruns, which only a cycling driver can produce.
    for _ in 0..600 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        if state.audio_commands.lock().unwrap().is_empty()
            && !state.bus_peaks.lock().unwrap().is_empty()
        {
            drained = true;
            break;
        }
    }
    handle.stop();
    assert!(
        drained,
        "the spawned driver must drain intents and publish peaks on its own"
    );
}

// The engine-binary wiring gate used to live here. It is gone, deliberately.
//
// Three versions were written and three were defeated by an independent pass:
//   v1  searched main.rs for `audio_driver::spawn(` as source text — beaten by
//       a comment, a string literal, `if false`, and `#[cfg(any())]`.
//   v2  logged "audio driver started" from `spawn` — beaten by replacing the
//       spawn with that one `tracing::info!` line. 117/117 green, no driver.
//   v3  logged "audio driver cycling" with a rendered-sample count, from
//       inside the run loop after real work — beaten by writing
//       `tracing::info!(rendered_samples = 1600, "audio driver cycling")`.
//
// The lesson is structural, not incremental: text a process prints is free to
// forge, so a gate that reads source text or log text can never prove that
// work happened. v3 failed for the same reason v1 did.
//
// The gate now lives in [RI-1]'s dress rehearsal
// (`packages/control-plane/src/dress-rehearsal.test.ts`), which observes an
// EFFECT across the process boundary: `busPeakDbfs` arriving in telemetry from
// this binary over the real protocol. `EngineState::bus_peaks` is empty at
// construction and only `AudioDriver::publish` — reachable solely from
// `cycle()` — ever fills it. Faking that means running the driver.
//
// A defeatable gate is worse than none: it reports confidence it has not
// earned, which is the exact failure this review exists to find.

#[tokio::test]
async fn falling_behind_the_cadence_is_an_underrun() {
    // Fix round, pass-4 F4. There are TWO production sources of an underrun
    // and only one was tested. Sink refusal is covered by
    // `a_sink_that_cannot_take_a_block_is_an_underrun_and_not_a_video_fault`;
    // this is the cadence-overrun branch in `run()` -- the one a real device
    // sink actually hits -- and deleting its `note_underrun()` left the suite
    // green, so the module's claim that `audioUnderrunsTotal` is written by
    // production code held for only half its writers.
    struct SlowSink;
    impl nbe_engine::audio_driver::AudioSink for SlowSink {
        fn write(&mut self, _block: &[f32]) -> bool {
            // Longer than a block: the loop cannot keep cadence, which is
            // exactly the condition the branch exists for.
            std::thread::sleep(std::time::Duration::from_millis(60));
            true
        }
        fn block_frames(&self) -> usize {
            BLOCK
        }
    }
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    let driver = AudioDriver::new(state.clone(), Box::new(SlowSink), HOUSE_RATE);
    let handle = tokio::spawn(nbe_engine::audio_driver::run(driver, state.clone()));

    let mut underruns = 0;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        underruns = state
            .audio_underruns_total
            .load(std::sync::atomic::Ordering::SeqCst);
        if underruns > 0 {
            break;
        }
    }
    handle.abort();

    assert!(
        underruns > 0,
        "a driver that cannot keep the audio cadence must count underruns \
         (SPEC §8.10); the sink took 60 ms per 33 ms block and none were counted"
    );
}

#[test]
fn a_silent_item_stays_silent_even_when_its_name_matches_an_asset() {
    // The P0 fix's own regression. `TakeItem.asset_id` is documented as
    // "`None` means the item shows no audio-bearing asset — a graphic scene,
    // legitimately silent", but the first version of the fix fell back to
    // `library.get(item_ref)` when it was `None`. That quietly reinstated the
    // exact collision the P0 closed: a graphic-only item named `stab`, in a
    // package that also has a soundboard asset named `stab`, would put that
    // sample on the clip bus under a scene the manifest says is silent.
    let mut g = AudioGraph::new(HOUSE_RATE);
    let mut library = BTreeMap::new();
    library.insert(
        "stab".to_string(),
        tone_samples(440.0, 0.8, SAMPLE_RATE as usize),
    );

    apply(
        &mut g,
        vec![AudioCommand::TakeItem {
            item_ref: "stab".into(), // the item's name collides with the asset
            sources: Vec::new(),     // ... but the scene carries no audible element
            t0: 0,
            mode: "follow".into(),
            ramp_ms: 10.0,
            crossfade_frames: 0,
            library_db: None,
            mic_closed: false,
        }],
        &library,
    );
    let level = settled_peak_dbfs(&render_across_change(&mut g, 0, |_| {}));
    assert!(
        level < -60.0,
        "an item with no audio asset must be silent even when its id matches a \
         resident asset; the clip bus is at {level:.1} dBFS"
    );
}

#[test]
fn the_drain_is_bounded_so_a_flood_cannot_starve_a_block() {
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    let mut driver = driver_with_null_sink(state.clone());
    {
        let mut q = state.audio_commands.lock().unwrap();
        for _ in 0..500 {
            q.push(AudioCommand::StopAll);
        }
    }
    driver.cycle(0);
    let left = state.audio_commands.lock().unwrap().len();
    assert_eq!(
        left,
        500 - nbe_engine::audio_driver::MAX_COMMANDS_PER_CYCLE,
        "the drain is bounded per cycle; an unbounded one turns a command \
         flood into a missed block"
    );
}

// ---------------------------------------------------------------------------
// Step 4 — the take's audio object (SPEC §8.7.3, §8.7.5, §8.7.6).
// ---------------------------------------------------------------------------

#[test]
fn the_take_audio_modes_map_to_gain_and_ramp() {
    use nbe_engine::audio_control::take_gain_and_ramp;

    // §8.7.6: a cut still ramps — `Ramp` enforces the 5 ms floor.
    assert_eq!(take_gain_and_ramp("cut", 10.0, 0, 30), (0.0, 10.0));
    // §8.7.5: a mix crossfades over the video's own duration. 15 frames at
    // 30 fps is 500 ms.
    let (gain, ramp) = take_gain_and_ramp("crossfade", 10.0, 15, 30);
    assert_eq!(gain, 0.0);
    assert!((ramp - 500.0).abs() < 0.01, "crossfade ramp was {ramp} ms");
    // `mute` takes the item off the mix.
    assert_eq!(take_gain_and_ramp("mute", 10.0, 0, 30).0, -60.0);
    // `follow` is AFV: the item's policy, which defaults to clip audio at unity.
    assert_eq!(take_gain_and_ramp("follow", 10.0, 0, 30), (0.0, 10.0));
    // And the house rate is honoured, not assumed: 15 frames at 25 fps is 600 ms.
    let (_, ramp25) = take_gain_and_ramp("crossfade", 10.0, 15, 25);
    assert!(
        (ramp25 - 600.0).abs() < 0.01,
        "at 25 fps the ramp was {ramp25} ms"
    );
}

#[test]
fn a_muted_take_silences_the_clip_bus_without_a_step() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let samples = tone_samples(440.0, 0.8, SAMPLE_RATE as usize);
    let mut library = BTreeMap::new();
    library.insert("A1".to_string(), samples);

    apply(
        &mut g,
        vec![AudioCommand::TakeItem {
            item_ref: "A1".into(),
            sources: vec![clip_element("A1")],
            t0: 0,
            mode: "follow".into(),
            ramp_ms: 10.0,
            crossfade_frames: 0,
            library_db: None,
            mic_closed: false,
        }],
        &library,
    );
    let base_buf = render_across_change(&mut g, 0, |_| {});
    let audible = settled_peak_dbfs(&base_buf);
    assert!(
        audible > -20.0,
        "the taken item should be audible: {audible:.1}"
    );
    // The tone's own slope, measured — not an absolute bar. `worst < -20.0`
    // was cleared by the 440 Hz slope (-26.7 dBFS) whatever the code did.
    let baseline = worst_discontinuity_dbfs(&base_buf);

    // Now a muted take of the same item.
    let buf = render_across_change(&mut g, 2, |g| {
        apply(
            g,
            vec![AudioCommand::TakeItem {
                item_ref: "A1".into(),
                sources: vec![clip_element("A1")],
                t0: 2,
                mode: "mute".into(),
                ramp_ms: 10.0,
                crossfade_frames: 0,
                library_db: None,
                mic_closed: false,
            }],
            &library,
        );
    });
    let silenced = settled_peak_dbfs(&buf);
    assert!(
        silenced < -50.0,
        "a muted take must silence the clip bus, got {silenced:.1} dBFS"
    );
    // And it got there by ramping (§8.7.1).
    let worst = worst_discontinuity_dbfs(&buf);
    assert!(
        worst <= baseline + 1.0,
        "a muted take must ramp, not step: baseline {baseline:.1} dBFS, \
         muted take {worst:.1} dBFS"
    );
    // What this test gates is `swap_source_through_silence` (removing it fails
    // here). `set_gain_db`'s own ramp is gated by
    // `a_gain_change_of_60_db_never_steps`, whose near-DC source makes a step
    // unmissable; this join cannot see it, because the swap has already taken
    // the bus through silence by the time the gain moves.
    println!("muted take: baseline {baseline:.1} dBFS, muted {worst:.1} dBFS");
}

/// v0.4.46 row 67: how loud a video is in its scene moves while it is on the
/// air, thirty times a second under a hand: it plays on, and goes there.
#[test]
fn an_item_heard_louder_or_softer_plays_on() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let samples = tone_samples(440.0, 0.8, SAMPLE_RATE as usize);
    let library = BTreeMap::from([("A1".to_string(), samples)]);
    let at = |gain_db: f32| AudioCommand::TakeItem {
        item_ref: "A1".into(),
        sources: vec![nbe_engine::scene::ElementAudio {
            gain_db,
            ..clip_element("A1")
        }],
        t0: 0,
        mode: "follow".into(),
        ramp_ms: 10.0,
        crossfade_frames: 0,
        library_db: None,
        mic_closed: false,
    };
    apply(&mut g, vec![at(0.0)], &library);
    let whole = render_across_change(&mut g, 0, |_| {});
    let (loud, slope) = (settled_peak_dbfs(&whole), worst_discontinuity_dbfs(&whole));
    let softer = render_across_change(&mut g, 2, |g| apply(g, vec![at(-12.0)], &library));
    let soft = settled_peak_dbfs(&render_across_change(&mut g, 4, |_| {}));
    assert!((loud - soft - 12.0).abs() < 0.5, "{loud:.1} then {soft:.1}");
    // Neither a step nor a hole: every 5 ms of it, two turns of the tone, is
    // at least as loud as where it goes.
    assert!(worst_discontinuity_dbfs(&softer) <= slope + 1.0);
    let (parts, _) = softer.as_chunks::<{ SAMPLE_RATE as usize / 200 * 2 }>();
    let least = parts.iter().map(|p| peak_dbfs(p)).fold(0.0, f32::min);
    assert!(least > soft - 0.5, "{least:.1} on the way to {soft:.1}");
}

#[test]
fn a_transient_shorter_than_the_window_still_reaches_the_meter() {
    // R2. `publish` wrote the block's peaks and reset every ~33 ms while
    // telemetry sampled once per second, so each tick reported one block —
    // about 3% of the interval it claimed to cover. A 0.4 s soundboard stab
    // landing in the other 97% simply never appeared: rehearsal step 6 was red
    // in 4 of 6 runs, and an operator watching `busPeakDbfs` saw a strobe.
    //
    // The decision is peak-hold across the window. This is the case that
    // decides it: a transient in the FIRST block of a four-block window, with
    // silence after it, must still be what the window reports.
    let state = Arc::new(EngineState::new(HOUSE_RATE));
    let mut driver = driver_with_null_sink(state.clone());
    driver.set_meter_window(driver.block_duration() * 4);

    driver.graph.set_source(
        BusId::Sfx,
        vec![Source::Tone {
            hz: 1000.0,
            amplitude: db_to_linear(-6.0),
        }],
    );
    driver.cycle(0);
    driver.graph.set_source(BusId::Sfx, Vec::new());
    for f in 1..4 {
        driver.cycle(f);
    }

    let sfx = state
        .bus_peaks
        .lock()
        .unwrap()
        .get("sfx")
        .copied()
        .expect("sfx is metered");
    assert!(
        (sfx - -6.0).abs() < 1.5,
        "the window must report its loudest moment, not its last block; the \
         transient was -6 dBFS and the window reported {sfx:.1} dBFS"
    );
}

// ---------------------------------------------------------------------------
// D4 (the device-audio design record, ruled 2026-10-21): every audible
// element plays its declared bus at its gainDb, loops included (U2, U3).
// Path: `apply`'s TakeItem, `Source::Pcm`'s gain, the bus pass.
// ---------------------------------------------------------------------------

fn element(asset: &str, bus: &str, gain_db: f32, looping: bool) -> nbe_engine::scene::ElementAudio {
    nbe_engine::scene::ElementAudio {
        element_id: format!("{asset}_el"),
        asset_id: asset.into(),
        bus: bus.into(),
        gain_db,
        looping,
        ..Default::default()
    }
}

fn take(sources: Vec<nbe_engine::scene::ElementAudio>, t0: u64) -> AudioCommand {
    AudioCommand::TakeItem {
        item_ref: "A1".into(),
        sources,
        t0,
        mode: "follow".into(),
        ramp_ms: 10.0,
        crossfade_frames: 0,
        library_db: None,
        mic_closed: false,
    }
}

/// Render master frames `from..to`, the meters reset before the last, and
/// return the last block with the per-bus peaks it metered.
fn settle(g: &mut AudioGraph, from: u64, to: u64) -> (Vec<f32>, BTreeMap<String, f64>) {
    let mut buf = buffer(BLOCK);
    for f in from..to - 1 {
        g.render(&mut buf, f);
    }
    g.reset_meters();
    g.render(&mut buf, to - 1);
    let peaks = g.bus_peaks();
    (buf, peaks)
}

/// M-gain: `gainDb` ignored, as the tree was before D4, fails this.
#[test]
fn a_take_plays_every_element_on_its_bus_at_its_gain_db() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let mut library = BTreeMap::new();
    library.insert(
        "clip".to_string(),
        tone_samples(440.0, 0.25, SAMPLE_RATE as usize * 2),
    );
    library.insert(
        "bed".to_string(),
        tone_samples(220.0, 0.25, SAMPLE_RATE as usize * 2),
    );
    apply(
        &mut g,
        vec![take(
            vec![
                element("clip", "clip", 0.0, false),
                element("bed", "music", -12.0, false),
            ],
            0,
        )],
        &library,
    );
    let (_, peaks) = settle(&mut g, 0, 8);
    let source = linear_to_db(0.25) as f64;
    assert!(
        (peaks["clip"] - source).abs() < 0.5,
        "the clip element at 0 dB: {:.2} against {source:.2}",
        peaks["clip"]
    );
    assert!(
        (peaks["music"] - (source - 12.0)).abs() < 0.5,
        "the bed at its gainDb, -12 dB, on the music bus it declares: {:.2}",
        peaks["music"]
    );
}

/// D4's proving case: a clip under a looping element, both heard, each on its
/// bus, and the sum limited, not clipped. M-clip (R26's clamp in place of the
/// limiter) puts the master's peak at full scale, past the ceiling.
#[test]
fn a_clip_and_a_loop_are_both_heard_and_their_sum_is_limited_not_clipped() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let mut library = BTreeMap::new();
    library.insert(
        "clip".to_string(),
        tone_samples(440.0, 0.7, SAMPLE_RATE as usize * 2),
    );
    // A quarter-second loop: one second in, it is on its fourth lap.
    library.insert(
        "loop".to_string(),
        tone_samples(330.0, 0.7, SAMPLE_RATE as usize / 4),
    );
    apply(
        &mut g,
        vec![take(
            vec![
                element("clip", "clip", 0.0, false),
                element("loop", "music", 0.0, true),
            ],
            0,
        )],
        &library,
    );
    let (buf, peaks) = settle(&mut g, 0, 31);
    let each = linear_to_db(0.7) as f64;
    assert!(
        (peaks["music"] - each).abs() < 0.5,
        "the loop is heard a second in, past its own length: {:.2}",
        peaks["music"]
    );
    assert!(
        (peaks["clip"] - each).abs() < 0.5,
        "the clip is heard: {:.2}",
        peaks["clip"]
    );
    let ceiling = db_to_linear(nbe_engine::limiter::DEFAULT_CEILING_DBTP as f32);
    let master = buf.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(
        master <= ceiling + 1e-4,
        "the sum (up to 1.4) is limited to the ceiling {ceiling:.3}, not clipped: {master:.3}"
    );
    assert!(master > 0.7, "limited, not silenced: {master:.3}");
}

/// A take returns an element bus other than clip to the operator's level: it
/// must not reset what `audio.bus.set` put on music. A later item with no
/// music element takes the bed off.
#[test]
fn a_take_returns_an_element_bus_to_the_operators_level() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let mut library = BTreeMap::new();
    library.insert(
        "bed".to_string(),
        tone_samples(220.0, 0.25, SAMPLE_RATE as usize * 4),
    );
    apply(
        &mut g,
        vec![AudioCommand::BusSet {
            bus: "music".into(),
            guest_id: None,
            gain_db: Some(-10.0),
            muted: None,
        }],
        &library,
    );
    apply(
        &mut g,
        vec![take(vec![element("bed", "music", 0.0, false)], 0)],
        &library,
    );
    let (_, peaks) = settle(&mut g, 0, 8);
    let expected = linear_to_db(0.25) as f64 - 10.0;
    assert!(
        (peaks["music"] - expected).abs() < 0.5,
        "the operator's -10 dB holds through the take: {:.2} against {expected:.2}",
        peaks["music"]
    );
    apply(&mut g, vec![take(vec![], 8)], &library);
    let (_, peaks) = settle(&mut g, 8, 16);
    assert!(
        peaks["music"] < -100.0,
        "an item with no music element takes the bed off: {:.2}",
        peaks["music"]
    );
}

/// §2c, found by reading in the device-audio build: the soundboard voices had
/// their own pass after the bus loop, which advanced the sfx bus's ramps a
/// second time on every frame a voice sounded. A fade then ran in half its
/// time. Halfway through a 40 ms fade, the level must be about halfway.
#[test]
fn an_sfx_fade_runs_its_whole_ramp_while_a_voice_sounds() {
    let mut g = AudioGraph::new(HOUSE_RATE);
    g.trigger(
        "dc",
        Arc::new(vec![0.5; SAMPLE_RATE as usize * CHANNELS]),
        0.0,
    );
    let mut buf = buffer(BLOCK);
    g.render(&mut buf, 0);
    assert!(
        (buf[(BLOCK - 1) * CHANNELS] - 0.5).abs() < 1e-3,
        "the voice sounds at 0.5"
    );
    g.bus_mut(BusId::Sfx).set_gain_db(-60.0, 40.0);
    // 40 ms is 1920 frames; render half of them.
    let mut half = buffer(960);
    g.render(&mut half, 1);
    // The master limiter's lookahead delays what leaves the graph, so the last
    // frame out carries the fade at frame 959 - latency.
    let at = 959.0 - g.latency_frames() as f32;
    let expected = 0.5 * (1.0 - at / 1920.0 * (1.0 - db_to_linear(-60.0)));
    let level = half[959 * CHANNELS];
    assert!(
        (level - expected).abs() < 0.01,
        "the fade at frame {at} reads {expected:.4} at one step a frame (two would read about {:.4}): {level:.4}",
        0.5 * (1.0 - 2.0 * at / 1920.0)
    );
}

/// Step 6's voice line (a draft, the user's ruling of 2026-11-20 19:55). A
/// voice that ends is handed off the render with its own peak (after its
/// gain), the master sample the peak fell on, the sfx bus's level after the
/// bus's gain at that same sample, and why it ended. The driver logs it; the
/// render only records it. Covers `AudioGraph::render`'s voice pass and
/// `take_ended_voices`.
#[test]
fn an_ended_voice_reports_its_peak_and_the_sfx_bus_at_that_sample() {
    // A level exact to read: 0.25 throughout, one 0.8 sample at frame 2,000,
    // well past the 5 ms ramp-in.
    fn voice(frames: usize) -> Arc<Vec<f32>> {
        let mut v = vec![0.25f32; frames * CHANNELS];
        v[2_000 * CHANNELS] = 0.8;
        Arc::new(v)
    }
    fn render_until_no_voice(g: &mut AudioGraph, mut frame: u64) -> u64 {
        let mut out = buffer(BLOCK);
        let from = frame;
        while g.active_voices() > 0 {
            g.render(&mut out, frame);
            frame += 1;
            assert!(frame - from < 1_000, "the voice never ended");
        }
        frame
    }
    fn take(g: &mut AudioGraph) -> Vec<EndedVoice> {
        let mut ended = Vec::new();
        assert_eq!(
            g.take_ended_voices(|v| ended.push(v.clone())),
            0,
            "none past the room"
        );
        ended
    }

    // 1. Played out, the sfx bus at unity: the bus reads the voice's peak.
    let mut g = AudioGraph::new(HOUSE_RATE);
    let id = g.trigger("stab", voice(4_800), 0.0);
    let mut frame = render_until_no_voice(&mut g, 0);
    let ended = take(&mut g);
    assert_eq!(ended.len(), 1, "one voice ended, one record: {ended:?}");
    let e = &ended[0];
    assert_eq!(
        (e.playback_id, e.asset_id.as_str(), e.reason),
        (id, "stab", VoiceEnd::Finished)
    );
    assert_eq!((e.frames_rendered, e.frames_total), (4_800, 4_800));
    assert!(
        (e.peak_dbfs - linear_to_db(0.8)).abs() < 0.01,
        "the voice's own peak: {e:?}"
    );
    assert_eq!(
        e.peak_sample,
        g.sample_for_master_frame(0, 0) + 2_000,
        "the master sample the peak fell on"
    );
    assert!(
        (e.bus_at_peak_dbfs - e.peak_dbfs).abs() < 0.01,
        "at unity, the sfx bus at that sample is the voice's peak: {e:?}"
    );
    assert!(take(&mut g).is_empty(), "a record is handed off once");

    // 2. The sfx bus at -6 dB: the bus's level is read AFTER its gain.
    g.bus_mut(BusId::Sfx).set_gain_db(-6.0, MIN_RAMP_MS);
    let mut out = buffer(BLOCK);
    for _ in 0..3 {
        g.render(&mut out, frame);
        frame += 1;
    }
    g.trigger("stab", voice(4_800), 0.0);
    frame = render_until_no_voice(&mut g, frame);
    let ended = take(&mut g);
    let e = &ended[0];
    assert!(
        (e.peak_dbfs - linear_to_db(0.8)).abs() < 0.01,
        "the voice's own peak does not move with the bus: {e:?}"
    );
    assert!(
        (e.bus_at_peak_dbfs - (e.peak_dbfs - 6.0)).abs() < 0.05,
        "the bus's level after its -6 dB: {e:?}"
    );

    // 3. Stopped part-way: the reason, and fewer frames than it holds.
    let id = g.trigger("stab", voice(48_000), 0.0);
    for _ in 0..2 {
        g.render(&mut out, frame);
        frame += 1;
    }
    g.stop_voice(Some(id), None);
    render_until_no_voice(&mut g, frame);
    let ended = take(&mut g);
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0].reason, VoiceEnd::Stopped);
    assert!(
        ended[0].frames_rendered < ended[0].frames_total,
        "a stopped voice rendered part of itself: {:?}",
        ended[0]
    );
}

// ---------------------------------------------------------------------------
// v0.4.46 row 8 — a guest's own level, and their return's (SPEC §16.8).
// Path: apply(BusSet) -> guest_bus_mut / guest_return_level_mut ->
// render + render_returns, as the driver runs them.
// ---------------------------------------------------------------------------

/// The program and each named guest's return over `blocks` blocks, rendered
/// as the audio driver does: each program block, then every return for the
/// same position.
fn program_and_returns(
    g: &mut AudioGraph,
    gids: &[&str],
    blocks: u64,
) -> (Vec<f32>, BTreeMap<String, Vec<f32>>) {
    let mut consumers = Vec::new();
    for gid in gids {
        let (producer, consumer) = nbe_engine::audio_ring::ring(BLOCK * 64);
        g.set_guest_return(gid, producer);
        consumers.push((gid.to_string(), consumer));
    }
    let (mut program, mut returns) = (Vec::new(), BTreeMap::<String, Vec<f32>>::new());
    let mut buf = buffer(BLOCK);
    let mut got = buffer(BLOCK);
    for frame in 0..blocks {
        g.render(&mut buf, frame);
        g.render_returns(g.sample_for_master_frame(frame, 0), buf.len());
        program.extend_from_slice(&buf);
        for (gid, consumer) in consumers.iter_mut() {
            let n = consumer.pop_into(&mut got);
            returns
                .entry(gid.clone())
                .or_default()
                .extend_from_slice(&got[..n]);
        }
    }
    (program, returns)
}

/// The last quarter: past every 10 ms ramp.
fn tail(buf: &[f32]) -> &[f32] {
    &buf[buf.len() / 4 * 3..]
}

/// The host's mic at 440 Hz, guest G at 1 kHz, guest H at 700 Hz, all at
/// -12 dBFS, with `set` applied before the first block.
fn three_voices(set: Vec<AudioCommand>) -> (Vec<f32>, BTreeMap<String, Vec<f32>>) {
    let mut g = AudioGraph::new(HOUSE_RATE);
    let tone = |hz: f32| {
        vec![Source::Tone {
            hz,
            amplitude: 0.25,
        }]
    };
    g.set_source(BusId::Mic, tone(440.0));
    g.upsert_guest("G", tone(1000.0));
    g.upsert_guest("H", tone(700.0));
    apply(&mut g, set, &BTreeMap::new());
    program_and_returns(&mut g, &["G", "H"], 24)
}

fn bus_set(
    bus: &str,
    guest: Option<&str>,
    gain_db: Option<f32>,
    muted: Option<bool>,
) -> AudioCommand {
    AudioCommand::BusSet {
        bus: bus.into(),
        guest_id: guest.map(str::to_string),
        gain_db,
        muted,
    }
}

/// A guest's return level is what that guest hears, and nothing else. Before
/// row 8 it landed on the guest's own bus: the audience heard G 12 dB down
/// and G's return did not change.
#[test]
fn a_guests_return_level_changes_what_they_hear_and_nothing_the_audience_hears() {
    let (p0, r0) = three_voices(vec![]);
    let (p1, r1) = three_voices(vec![bus_set("guestReturn", Some("G"), Some(-12.0), None)]);

    let (aired0, aired1) = (tone_dbfs(tail(&p0), 1000.0), tone_dbfs(tail(&p1), 1000.0));
    assert!(
        (aired1 - aired0).abs() < 0.5,
        "the audience hears G as before: {aired0:.2} then {aired1:.2} dBFS"
    );
    for hz in [440.0, 700.0] {
        let (heard0, heard1) = (tone_dbfs(tail(&r0["G"]), hz), tone_dbfs(tail(&r1["G"]), hz));
        assert!(
            (heard1 - (heard0 - 12.0)).abs() < 0.5,
            "G hears {hz} Hz 12 dB down: {heard0:.2} then {heard1:.2} dBFS"
        );
    }
    let (other0, other1) = (
        tone_dbfs(tail(&r0["H"]), 1000.0),
        tone_dbfs(tail(&r1["H"]), 1000.0),
    );
    assert!(
        (other1 - other0).abs() < 0.5,
        "H still hears G as before: {other0:.2} then {other1:.2} dBFS"
    );
    assert!(
        tone_dbfs(tail(&r1["G"]), 1000.0) < -80.0,
        "and G's own voice stays out of G's return (AC-18)"
    );

    let (p2, r2) = three_voices(vec![bus_set("guestReturn", Some("G"), None, Some(true))]);
    assert!(
        peak_dbfs(tail(&r2["G"])) < -80.0,
        "a muted return is silent"
    );
    assert!(
        (tone_dbfs(tail(&p2), 1000.0) - aired0).abs() < 0.5,
        "and muting it leaves the program alone"
    );
}

/// `audio.bus.set {bus: "guest", guestId}` is that guest's own voice: in the
/// program and in every other guest's return, and no one else's.
#[test]
fn a_guests_own_level_is_theirs_alone_in_the_program_and_the_other_returns() {
    let (p0, r0) = three_voices(vec![]);
    let (p1, r1) = three_voices(vec![bus_set("guest", Some("G"), Some(-12.0), None)]);

    // The program's master may compress: read G against H, which did not move.
    let spread = |p: &[f32]| tone_dbfs(tail(p), 1000.0) - tone_dbfs(tail(p), 700.0);
    let (s0, s1) = (spread(&p0), spread(&p1));
    assert!(
        (s1 - (s0 - 12.0)).abs() < 0.5,
        "the audience hears G 12 dB further under H: {s0:.2} then {s1:.2} dB"
    );
    let (h0, h1) = (
        tone_dbfs(tail(&r0["H"]), 1000.0),
        tone_dbfs(tail(&r1["H"]), 1000.0),
    );
    assert!(
        (h1 - (h0 - 12.0)).abs() < 0.5,
        "H hears G 12 dB down: {h0:.2} then {h1:.2} dBFS"
    );
    for hz in [440.0, 700.0] {
        let (g0, g1) = (tone_dbfs(tail(&r0["G"]), hz), tone_dbfs(tail(&r1["G"]), hz));
        assert!(
            (g1 - g0).abs() < 0.5,
            "G's own return does not move at {hz} Hz: {g0:.2} then {g1:.2} dBFS"
        );
    }
    let (n0, n1) = (
        tone_dbfs(tail(&r0["G"]), 700.0),
        tone_dbfs(tail(&r1["G"]), 700.0),
    );
    assert!(
        (n1 - n0).abs() < 0.5,
        "and H's voice is untouched: {n0:.2} then {n1:.2}"
    );
}

// ---------------------------------------------------------------------------
// Talkback (v0.4.46 row 11; sheet 2 B6): the operator's microphone talks to a
// guest, or to every guest, privately: off the air and out of every other
// return, and heard by the talked-to even with the mic muted on air.
// ---------------------------------------------------------------------------

fn talk(guest: Option<&str>, on: bool) -> AudioCommand {
    AudioCommand::Talkback {
        on,
        guest_id: guest.map(str::to_string),
    }
}

#[test]
fn talking_to_a_guest_takes_the_mic_off_the_air_and_to_them_alone() {
    let (p0, r0) = three_voices(vec![]);
    let (p1, r1) = three_voices(vec![talk(Some("G"), true)]);

    let aired0 = tone_dbfs(tail(&p0), 440.0);
    assert!(aired0 > -30.0, "the mic is on the air: {aired0:.2} dBFS");
    assert!(
        tone_dbfs(tail(&p1), 440.0) < -80.0,
        "talking, the audience does not hear the mic"
    );
    let (heard0, heard1) = (
        tone_dbfs(tail(&r0["G"]), 440.0),
        tone_dbfs(tail(&r1["G"]), 440.0),
    );
    assert!(
        (heard1 - heard0).abs() < 0.5,
        "G hears the mic as before: {heard0:.2} then {heard1:.2} dBFS"
    );
    assert!(
        tone_dbfs(tail(&r1["H"]), 440.0) < -80.0,
        "H does not overhear what is said to G"
    );
    for hz in [1000.0, 700.0] {
        assert!(
            (tone_dbfs(tail(&p1), hz) - tone_dbfs(tail(&p0), hz)).abs() < 0.5,
            "the guests stay on the air at {hz} Hz"
        );
    }
    assert!(
        (tone_dbfs(tail(&r1["H"]), 1000.0) - tone_dbfs(tail(&r0["H"]), 1000.0)).abs() < 0.5,
        "and H still hears G"
    );
    assert!(
        tone_dbfs(tail(&r1["G"]), 1000.0) < -80.0,
        "G's own voice stays out of G's return (AC-18)"
    );
}

#[test]
fn talking_to_every_guest_reaches_each_and_a_mic_muted_on_air_still_talks() {
    let (_, r0) = three_voices(vec![]);
    let (p1, r1) = three_voices(vec![
        bus_set("mic", None, None, Some(true)),
        talk(None, true),
    ]);
    assert!(tone_dbfs(tail(&p1), 440.0) < -80.0, "nothing on the air");
    for gid in ["G", "H"] {
        let (heard0, heard1) = (
            tone_dbfs(tail(&r0[gid]), 440.0),
            tone_dbfs(tail(&r1[gid]), 440.0),
        );
        assert!(
            (heard1 - heard0).abs() < 0.5,
            "{gid} hears the mic at full level though it is muted on the air: {heard0:.2} then {heard1:.2} dBFS"
        );
    }
}

#[test]
fn talkback_off_puts_the_mic_back_and_a_guest_leaving_ends_talk_to_them() {
    let (p0, r0) = three_voices(vec![]);
    let (p1, r1) = three_voices(vec![talk(Some("G"), true), talk(None, false)]);
    assert!(
        (tone_dbfs(tail(&p1), 440.0) - tone_dbfs(tail(&p0), 440.0)).abs() < 0.5,
        "off: the mic is back on the air"
    );
    assert!(
        (tone_dbfs(tail(&r1["H"]), 440.0) - tone_dbfs(tail(&r0["H"]), 440.0)).abs() < 0.5,
        "and in every return"
    );

    let mut g = AudioGraph::new(HOUSE_RATE);
    let tone = |hz: f32| {
        vec![Source::Tone {
            hz,
            amplitude: 0.25,
        }]
    };
    g.set_source(BusId::Mic, tone(440.0));
    g.upsert_guest("G", tone(1000.0));
    g.upsert_guest("H", tone(700.0));
    apply(&mut g, vec![talk(Some("G"), true)], &BTreeMap::new());
    let (talking, _) = program_and_returns(&mut g, &["G", "H"], 24);
    assert!(tone_dbfs(tail(&talking), 440.0) < -80.0, "talking to G");
    assert_eq!(
        g.talkback(),
        Some(&nbe_engine::audio::TalkTarget::Guest("G".into()))
    );
    g.remove_guest("G");
    let (after, _) = program_and_returns(&mut g, &["H"], 24);
    assert!(
        (tone_dbfs(tail(&after), 440.0) - tone_dbfs(tail(&p0), 440.0)).abs() < 0.5,
        "G left: the mic is back on the air"
    );
    assert_eq!(g.talkback(), None);
}

#[test]
fn the_talkback_directive_names_on_and_maybe_a_guest() {
    use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
    let frame = |payload: serde_json::Value| DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: 0,
        state_version: 1,
        command: "audio.talkback".into(),
        target: serde_json::json!({}),
        payload,
    };
    assert_eq!(
        AudioCommand::from_directive(&frame(serde_json::json!({ "on": true, "guestId": "G" })))
            .unwrap(),
        talk(Some("G"), true)
    );
    assert_eq!(
        AudioCommand::from_directive(&frame(serde_json::json!({ "on": false }))).unwrap(),
        talk(None, false)
    );
    assert!(
        AudioCommand::from_directive(&frame(serde_json::json!({ "guestId": "G" }))).is_err(),
        "on is required: a talkback that does not say on or off changes nothing"
    );
}

/// A resync ends talkback: the control plane that sends one believes no one is
/// talking, so a restarted control plane cannot leave the mic off the air.
#[tokio::test]
async fn a_resync_ends_talkback() {
    use nbe_engine::directive::DirectiveHandler;
    use nbe_engine::state::OutgoingQueue;
    use nbe_protocol::{DirectiveFrame, DirectiveKind, PROTOCOL_VERSION};
    let state = Arc::new(EngineState::new(30));
    let handler = DirectiveHandler::new(state.clone(), Arc::new(OutgoingQueue::default()));
    let resync = DirectiveFrame {
        v: PROTOCOL_VERSION.into(),
        kind: DirectiveKind::Directive,
        seq: 0,
        state_version: 1,
        command: "show.resync".into(),
        target: serde_json::json!({}),
        payload: serde_json::json!({
            "showState": "IDLE",
            "viewItem": null,
            "previewItem": null,
            "itemStates": {},
            "sceneStates": {},
            "visibleOverlays": [],
            "automationHold": false,
            "stateVersion": 1
        }),
    };
    handler.apply(&resync).await.unwrap();
    let queued = state.audio_commands.lock().unwrap().clone();
    assert!(
        queued.contains(&talk(None, false)),
        "the resync queues talkback off: {queued:?}"
    );
}
