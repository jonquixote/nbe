//! A file as it comes off a phone, opened for the show (v0.4.46 row 36).
//!
//! The fixture is stored 3840x2160 and turned a quarter by its file, so it is
//! seen 2160x3840: red, green over blue, white. 60 pictures a second with
//! gaps, one of them 0.15 s long. A square in the middle brightens with time,
//! luma 30 + 80 t, so a frame says which moment it is.

use nbe_decode::{DecodeError, DecodeSession, DecodedFrame, Layout, Normalized};
use std::path::{Path, PathBuf};

const HOUSE: Normalized = Normalized {
    rate: 30,
    width: 1920,
    height: 1080,
};

fn media(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name)
}

/// The colour of one pixel: BT.709 out of video range.
fn at(f: &DecodedFrame, x: f64, y: f64) -> [u8; 3] {
    assert_eq!(f.layout, Layout::Nv12);
    let (w, h) = (f.width as usize, f.height as usize);
    assert_eq!(f.pixels.len(), w * h * 3 / 2);
    let (col, row) = ((w as f64 * x) as usize, (h as f64 * y) as usize);
    let chroma = w * h + row / 2 * w + col / 2 * 2;
    let luma = (f64::from(f.pixels[row * w + col]) - 16.0) * 255.0 / 219.0;
    let of = |i: usize| (f64::from(f.pixels[i]) - 128.0) * 255.0 / 224.0;
    let (cb, cr) = (of(chroma), of(chroma + 1));
    [
        luma + 1.5748 * cr,
        luma - 0.1873 * cb - 0.4681 * cr,
        luma + 1.8556 * cb,
    ]
    .map(|c| c.round().clamp(0.0, 255.0) as u8)
}

fn near(got: [u8; 3], want: [u8; 3]) -> bool {
    got.iter().zip(want).all(|(g, w)| g.abs_diff(w) < 40)
}

/// The moment a frame shows, in seconds, read off its middle.
fn moment(f: &DecodedFrame) -> f64 {
    let luma = f64::from(at(f, 0.5, 0.5)[1]) * 219.0 / 255.0 + 16.0;
    (luma - 30.0) / 80.0
}

#[test]
fn a_phones_clip_is_upright_and_fits_the_view() {
    let mut s = DecodeSession::open_normalized(&media("phone_sideways_4k_vfr.mp4"), HOUSE, 0)
        .expect("opens");
    let f = s.next_frame().expect("decodes").expect("has a frame");
    assert_eq!(
        (f.width, f.height),
        (608, 1080),
        "9:16, as tall as the View"
    );
    for (x, y, want, name) in [
        (0.1, 0.1, [255, 0, 0], "red, top left"),
        (0.9, 0.1, [0, 255, 0], "green, top right"),
        (0.1, 0.9, [0, 0, 255], "blue, bottom left"),
        (0.9, 0.9, [255, 255, 255], "white, bottom right"),
    ] {
        let got = at(&f, x, y);
        assert!(near(got, want), "{name}: {got:?}");
    }
}

#[test]
fn every_frame_is_its_own_moment_at_the_house_rate() {
    let mut s = DecodeSession::open_normalized(&media("phone_sideways_4k_vfr.mp4"), HOUSE, 0)
        .expect("opens");
    let length = s.length_frames().expect("a length");
    assert_eq!(s.nominal_frame_rate(), 30.0);
    assert_eq!(length, 74, "2.483 s at 30 a second, whole frames");
    // The moments the file has a picture of, as it stores them.
    let mut stored = DecodeSession::open(&media("phone_sideways_4k_vfr.mp4")).expect("opens");
    let mut moments = Vec::new();
    while let Some(m) = stored.next_frame_meta().expect("decodes") {
        moments.push(m.pts_seconds);
    }
    let mut n = 0;
    let mut late = 0.0;
    while let Some(f) = s.next_frame().expect("decodes") {
        assert_eq!(f.index, n);
        let t = n as f64 / 30.0;
        assert!((f.pts_seconds - t).abs() < 1e-3);
        // The newest picture there is by then: through the 0.15 s gap, the
        // last one before it.
        let shown = moments
            .iter()
            .copied()
            .filter(|p| *p <= t + 1e-3)
            .fold(0.0, f64::max);
        let got = moment(&f);
        // Two steps of luma, which the coding moves it by; and over the clip
        // less than half a picture (1/60 s) of the file's.
        assert!(
            (got - shown).abs() < 0.026,
            "frame {n} shows {got:.3} s, not {shown:.3} s"
        );
        late += shown - got;
        n += 1;
    }
    let late = late / n as f64;
    assert!(late.abs() < 0.008, "{late:.4} s late over the clip");
    assert_eq!(n, length, "as many as it said");
}

/// Twelve pictures a second: at thirty, each stands for two or three frames,
/// and the clip is as long as it was.
#[test]
fn a_slower_clip_is_not_played_fast() {
    let own = DecodeSession::open(&media("cadence_12.mp4")).expect("opens");
    let seconds = own.length_frames().expect("a length") as f64 / 12.0;
    let mut s = DecodeSession::open_normalized(&media("cadence_12.mp4"), HOUSE, 0).expect("opens");
    let mut n = 0u64;
    while s.next_frame_meta().expect("decodes").is_some() {
        n += 1;
    }
    assert_eq!(n, (seconds * 30.0).round() as u64);
}

#[test]
fn it_starts_at_any_frame() {
    let path = media("phone_sideways_4k_vfr.mp4");
    let mut whole = DecodeSession::open_normalized(&path, HOUSE, 0).expect("opens");
    let mut all = Vec::new();
    while let Some(f) = whole.next_frame().expect("decodes") {
        all.push(moment(&f));
    }
    // In the middle, inside the gap, and the last one.
    for from in [50, 32, all.len() as u64 - 1] {
        let mut s = DecodeSession::open_normalized(&path, HOUSE, from).expect("opens");
        for n in from..all.len() as u64 {
            let f = s.next_frame().expect("decodes").expect("to the end");
            assert_eq!(f.index, n);
            let (got, want) = (moment(&f), all[n as usize]);
            assert!(
                (got - want).abs() < 0.035,
                "from {from}, frame {n} shows {got:.3} s, not {want:.3} s"
            );
        }
        assert!(s.next_frame().expect("decodes").is_none());
    }
}

/// Left nothing, right half of a yellow (v0.4.46 row 87). ProRes 4444 has
/// that as a yellow, HEVC as half the light, and each says so.
#[test]
fn a_see_through_file_stays_so_and_its_colours_have_it_in_them() {
    for name in ["half_straight.mov", "half_premultiplied.mov"] {
        let mut as_it_is = DecodeSession::open(&media(name)).expect("opens");
        let mut dropped = DecodeSession::open_normalized(&media(name), HOUSE, 0).expect("opens");
        assert_eq!(dropped.length_frames(), Some(15), "{name}: half a second");
        for s in [&mut as_it_is, &mut dropped] {
            let f = s.next_frame().expect("decodes").expect("a frame");
            assert_eq!(f.layout, Layout::Rgba8, "{name}");
            let at = |x: u32| {
                let i = ((f.height / 2 * f.width + f.width * x / 4) * 4) as usize;
                [0, 1, 2, 3].map(|c| f.pixels[i + c])
            };
            let near = |got: [u8; 4], want: [u8; 4]| {
                got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 14)
            };
            assert!(near(at(1), [0; 4]), "{name}: {:?}", at(1));
            assert!(near(at(3), [127, 127, 0, 127]), "{name}: {:?}", at(3));
        }
    }
}

#[test]
fn a_small_picture_keeps_its_size() {
    let mut s = DecodeSession::open_normalized(&media("cadence_12.mp4"), HOUSE, 0).expect("opens");
    let own = DecodeSession::open(&media("cadence_12.mp4"))
        .expect("opens")
        .next_frame()
        .expect("decodes")
        .expect("a frame");
    let f = s.next_frame().expect("decodes").expect("a frame");
    assert_eq!((f.width, f.height), (own.width, own.height));
}

#[test]
fn what_is_not_a_video_is_refused_by_name() {
    let refused = |name: &str| match DecodeSession::open_normalized(&media(name), HOUSE, 0) {
        Err(e) => e,
        Ok(_) => panic!("{name} opened"),
    };
    assert!(matches!(
        refused("corrupt.mp4"),
        DecodeError::NoVideoTrack(_)
    ));
    assert!(matches!(
        refused("tone_44k1.wav"),
        DecodeError::NoVideoTrack(_)
    ));
}
