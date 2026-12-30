//! Clips and pictures put into a running show (v0.4.46 row 36).
//!
//! The package is read once, at its load, with the show waiting for it. A file
//! dropped on the board arrives with the show on air, so nothing about it may
//! wait on it or be waited for: it is read, decoded and put on the graphics
//! card aside, one file at a time, and the render thread is handed what is
//! finished, a map insert. Until then the file has its place in the show and
//! draws nothing; the control plane takes no item to air before it is ready.
//!
//! A file is a scene of its own: one element, one asset, all three by the
//! file's one id (`PackageIndex::add_media`), so an item shows it as it shows
//! any scene. One found for a file the package was loaded without (row 44) has
//! that asset's id and its place in the package's scenes, and no scene of its own.

use crate::decode::{DecodeError, DecodedFrame, Normalized};
use crate::gpu::{make_frame_texture, make_texture, UploadPool};
use crate::lock::LockExt;
use crate::render::{VIEW_H, VIEW_W};
use crate::scene::{DecodedImage, ReadImageError};
use crate::video::VideoAsset;
use nbe_protocol::{ChartFacts, ChartLine, MediaBox, MediaReport, MediaState};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The first frames of a clip that stay on the graphics card for as long as it
/// is in the show, and the frames kept ahead of the one that shows. Together
/// a second: a file is opened anywhere in 0.2 s, 0.6 s for the heaviest phone
/// footage measured (4K at 60, HEVC, on the reference Mac), and a decoder is
/// open only while the clip is in the Preview or on the View.
pub const HEAD_FRAMES: u32 = 16;
pub const WINDOW_FRAMES: u32 = 16;

/// A clip's sound is held whole, as a package's is: 23 MB a minute.
pub const LONGEST: Duration = Duration::from_secs(30 * 60);

/// How long the loader rests after each picture it puts on the card, so the
/// show's own frames have the card and the queue to themselves in between.
const BETWEEN_UPLOADS: Duration = Duration::from_millis(8);

/// A still's longest side. The board sends none larger than the View; past
/// this the card itself may refuse the texture.
const LARGEST_STILL: u32 = 8192;

/// The part of the graphics card a new clip may bring the engine up to.
const ROOM: f64 = 0.9;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Video,
    Image,
    /// A file of numbers (§7.20).
    Chart,
    /// Only in the place of a sound the package was loaded without (row 44).
    Audio,
}

impl MediaKind {
    /// Its asset's kind, as a manifest says it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Image => "image",
            Self::Chart => "chart",
            Self::Audio => "audio",
        }
    }

    /// The kind of the element that shows it in a scene of its own.
    pub fn element(self) -> &'static str {
        match self {
            Self::Chart => "chart",
            _ => "clip",
        }
    }
}

/// A file the control plane says is in the show: `rundown.items`' `media`, a
/// load's and a resync's `addedMedia`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GivenMedia {
    pub id: String,
    pub file: PathBuf,
    pub kind: MediaKind,
}

fn report(id: &str, state: MediaState) -> MediaReport {
    MediaReport {
        id: id.to_string(),
        state,
        transform: None,
        duration_frames: None,
        has_audio: false,
        chart: None,
        reason: None,
    }
}

/// What there is to choose of a chart, as the board is told it.
fn facts(data: &nbe_core::chart::ChartData) -> ChartFacts {
    let facts = data.facts();
    let line = |l: nbe_core::chart::ChartLine| ChartLine {
        id: l.id,
        name: l.name,
    };
    ChartFacts {
        title: facts.title,
        lines: facts.lines.into_iter().map(line).collect(),
        cases: facts.cases,
    }
}

struct Kept {
    given: GivenMedia,
    /// Its turn on the shelf: a file taken out and put back is another one,
    /// and what was being prepared for the first is not the second's.
    turn: u64,
    begun: bool,
    report: MediaReport,
}

/// The files in the show, and how far each has come.
#[derive(Default)]
pub struct Shelf {
    files: Vec<Kept>,
    turns: u64,
    at_work: bool,
}

/// What a new set of files changes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub gone: Vec<String>,
    pub new: Vec<GivenMedia>,
}

impl Shelf {
    /// What [`Self::set`] with `given` would take in: the files not here yet,
    /// the ones whose id now names another file, and the ones that failed,
    /// which may do now (the card has room again).
    pub fn new_in(&self, given: &[GivenMedia]) -> Vec<GivenMedia> {
        given
            .iter()
            .filter(|g| {
                !self
                    .files
                    .iter()
                    .any(|k| k.given == **g && k.report.state != MediaState::Failed)
            })
            .cloned()
            .collect()
    }

    /// The show's files are now `given`, and any that `still_shown` says an
    /// item yet draws, which go with the next change.
    pub fn set(&mut self, given: &[GivenMedia], still_shown: impl Fn(&str) -> bool) -> Change {
        let new = self.new_in(given);
        let mut gone = Vec::new();
        self.files.retain(|k| {
            let id = &k.given.id;
            let again = new.iter().any(|n| n.id == *id);
            let stays = !again && (given.iter().any(|g| g.id == *id) || still_shown(id));
            if !stays {
                gone.push(id.clone());
            }
            stays
        });
        for given in &new {
            self.turns += 1;
            self.files.push(Kept {
                turn: self.turns,
                begun: false,
                report: report(&given.id, MediaState::Loading),
                given: given.clone(),
            });
        }
        Change { gone, new }
    }

    /// Nothing is in the show: a load, an unload.
    pub fn clear(&mut self) {
        self.files.clear();
    }

    /// `id` cannot be in the show; it is not prepared.
    pub fn refuse(&mut self, id: &str, reason: &str) {
        for k in self.files.iter_mut().filter(|k| k.given.id == id) {
            k.begun = true;
            k.report = report(id, MediaState::Failed);
            k.report.reason = Some(reason.to_string());
        }
    }

    /// The ids of those that cannot be shown.
    pub fn failed(&self) -> Vec<String> {
        let failed = |r: &MediaReport| r.state == MediaState::Failed;
        let reports = self.reports().into_iter();
        reports.filter(failed).map(|r| r.id).collect()
    }

    pub fn reports(&self) -> Vec<MediaReport> {
        self.files.iter().map(|k| k.report.clone()).collect()
    }

    /// Whether the caller is to work through the shelf: nobody does yet.
    pub fn begin_work(&mut self) -> bool {
        !std::mem::replace(&mut self.at_work, true)
    }

    /// The next file to prepare: one of `wanted` (on the View, in the Preview)
    /// before the others. `None` ends the work.
    pub fn next(&mut self, wanted: &[String]) -> Option<(GivenMedia, u64)> {
        let waiting = |k: &&mut Kept| !k.begun;
        let at = self
            .files
            .iter()
            .position(|k| !k.begun && wanted.contains(&k.given.id));
        let next = match at {
            Some(i) => self.files.get_mut(i),
            None => self.files.iter_mut().find(waiting),
        };
        match next {
            Some(k) => {
                k.begun = true;
                Some((k.given.clone(), k.turn))
            }
            None => {
                self.at_work = false;
                None
            }
        }
    }

    /// Whether `turn` is still the one `id` has on the shelf.
    pub fn holds(&self, id: &str, turn: u64) -> bool {
        self.files
            .iter()
            .any(|k| k.given.id == id && k.turn == turn)
    }

    /// What became of it. `false`, and nothing noted, when it is gone.
    pub fn settle(&mut self, turn: u64, report: MediaReport) -> bool {
        match self.files.iter_mut().find(|k| k.turn == turn) {
            Some(k) => {
                k.report = report;
                true
            }
            None => false,
        }
    }
}

/// Something for the render thread to take in at its next frame, in order.
pub enum Landing {
    Clip {
        id: String,
        head: Vec<wgpu::Texture>,
        /// The window, holding the frames after the head.
        window: Vec<wgpu::Texture>,
        length: u64,
        file: PathBuf,
        to: Normalized,
        landed: Sender<()>,
    },
    Still {
        id: String,
        picture: wgpu::Texture,
        landed: Sender<()>,
    },
    /// The lines of a chart ([`crate::chart::Strip`]).
    Chart {
        id: String,
        strips: Vec<wgpu::Texture>,
        landed: Sender<()>,
    },
    Gone(String),
}

/// The engine's files, shared by the directives, the loader and the render
/// thread.
#[derive(Default)]
pub struct Media {
    /// Held over what a change does to the show's assets, so a file that goes
    /// and the one being prepared for it cannot cross. Never taken by the
    /// render thread; never held while the package's lock is asked for.
    pub shelf: Mutex<Shelf>,
    landings: Mutex<Vec<Landing>>,
    any: AtomicBool,
    /// The render loop's card, once there is one.
    card: Mutex<Option<(wgpu::Device, wgpu::Queue)>>,
    /// Counts the changes to the sounds held, for the audio thread.
    pub sounds: AtomicU64,
}

impl Media {
    pub fn set_card(&self, device: wgpu::Device, queue: wgpu::Queue) {
        *self.card.locked() = Some((device, queue));
    }

    pub fn card(&self) -> Option<(wgpu::Device, wgpu::Queue)> {
        self.card.locked().clone()
    }

    pub fn land(&self, landing: Landing) {
        self.landings.locked().push(landing);
        self.any.store(true, Ordering::Release);
    }

    /// What has come since the last call: one atomic read when nothing has.
    pub fn take_landings(&self) -> Vec<Landing> {
        if !self.any.swap(false, Ordering::Acquire) {
            return Vec::new();
        }
        std::mem::take(&mut *self.landings.locked())
    }

    /// Everything goes, with what was on its way: a load, an unload.
    pub fn clear(&self) {
        let mut shelf = self.shelf.locked();
        shelf.clear();
        self.landings.locked().clear();
    }
}

/// What a file came out as.
pub enum Picture {
    Clip(Box<VideoAsset>),
    Still(DecodedImage),
    Chart(crate::chart::Data),
    /// A sound has none.
    None,
}

/// A file ready to join the show.
pub struct Prepared {
    pub picture: Picture,
    pub sound: Option<Arc<Vec<f32>>>,
    pub report: MediaReport,
    /// Its pictures on the card: the head and the window, the one still, or the
    /// lines of a chart.
    /// Empty with no card, and then the render loop's first sync uploads it.
    pub textures: Vec<wgpu::Texture>,
}

/// Read, decode and upload one file. Blocking, and as long as it takes. The
/// error is for the operator.
pub fn prepare(
    given: &GivenMedia,
    house_rate: u32,
    card: Option<&(wgpu::Device, wgpu::Queue)>,
) -> Result<Prepared, String> {
    let mut ready = report(&given.id, MediaState::Ready);
    // A file itself, not a link, a folder or a pipe: the control plane puts
    // only files in the show's media folder, and reading must end.
    let is_a_file = std::fs::symlink_metadata(&given.file)
        .map_err(|e| missing(&e))?
        .is_file();
    if !is_a_file {
        return Err("It is not a file.".into());
    }
    let (picture, sound, frames) = match given.kind {
        MediaKind::Image => {
            let img =
                DecodedImage::read_within(&given.file, LARGEST_STILL).map_err(|e| match e {
                    ReadImageError::File(e) => missing(&e),
                    ReadImageError::NotAnImage => "This picture cannot be read.".to_string(),
                    ReadImageError::TooLarge => "This picture is too large.".to_string(),
                })?;
            ready.transform = Some(fitted(img.width, img.height));
            (Picture::Still(img), None, Vec::new())
        }
        MediaKind::Chart => {
            let data = nbe_core::chart::ChartData::read(&given.file)?;
            ready.chart = Some(facts(&data));
            (Picture::Chart(data.into()), None, Vec::new())
        }
        MediaKind::Audio => {
            let sound = nbe_decode::decode_audio(&given.file).map_err(|e| {
                tracing::error!(media = %given.id, err = %e, "a sound for the show did not decode");
                "This sound cannot be played.".to_string()
            })?;
            let track = sound.ok_or("There is no sound in this file.")?;
            ready.has_audio = true;
            (Picture::None, Some(Arc::new(track.samples)), Vec::new())
        }
        MediaKind::Video => {
            let to = Normalized {
                rate: house_rate,
                width: VIEW_W,
                height: VIEW_H,
            };
            let (mut clip, length) = crate::decode::retry_transient(
                || crate::video::load_dropped_clip(&given.id, &given.file, to),
                Duration::from_millis(500),
            )
            .map_err(|e| unreadable(&given.id, &e))?;
            if length > LONGEST.as_secs() * u64::from(house_rate) {
                return Err("It is longer than 30 minutes.".into());
            }
            // No sound is a clip without any; a sound that does not decode is
            // a clip the operator would air silent without knowing.
            let sound = nbe_decode::decode_audio(&given.file)
                .map_err(|e| {
                    tracing::error!(media = %given.id, err = %e, "a file's sound did not decode");
                    "Its sound cannot be read.".to_string()
                })?
                .map(|track| Arc::new(track.samples));
            ready.transform = Some(fitted(clip.width, clip.height));
            ready.duration_frames = Some(length);
            ready.has_audio = sound.is_some();
            // With no card the window's first frames stay with the clip, for
            // the render loop's first sync.
            let ahead = match clip.clip.as_mut() {
                Some(c) if card.is_some() => std::mem::take(&mut c.prime),
                _ => Vec::new(),
            };
            (Picture::Clip(Box::new(clip)), sound, ahead)
        }
    };
    let mut textures = Vec::new();
    if let Some((device, queue)) = card {
        match &picture {
            Picture::None => {}
            Picture::Chart(data) => textures = strips_on_card(device, queue, data),
            Picture::Still(img) => {
                let bytes = u64::from(img.width) * u64::from(img.height) * 4;
                room_for(device, bytes)?;
                let frame = DecodedFrame {
                    index: 0,
                    width: img.width,
                    height: img.height,
                    layout: crate::decode::Layout::Rgba8,
                    pixels: img.rgba.clone(),
                    pts_seconds: 0.0,
                };
                let tex = make_texture(device, img.width, img.height, &given.id);
                put(device, queue, &mut UploadPool::new(1), &tex, &frame);
                textures.push(tex);
            }
            Picture::Clip(clip) => {
                let all: Vec<&DecodedFrame> = clip.frames.iter().chain(&frames).collect();
                room_for(device, all.iter().map(|f| f.pixels.len() as u64).sum())?;
                let mut pool = UploadPool::new(2);
                for frame in all {
                    let (w, h) = (frame.width, frame.height);
                    let tex = make_frame_texture(device, frame.layout, w, h, &given.id);
                    put(device, queue, &mut pool, &tex, frame);
                    textures.push(tex);
                    std::thread::sleep(BETWEEN_UPLOADS);
                }
            }
        }
    }
    Ok(Prepared {
        picture,
        sound,
        report: ready,
        textures,
    })
}

/// The lines of a chart, a few kilobytes each.
pub fn strips_on_card(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    data: &crate::chart::Data,
) -> Vec<wgpu::Texture> {
    let strips = data.strips().iter();
    strips
        .map(|s| {
            let tex = make_texture(device, s.wide, 2, "chart line");
            queue.write_texture(
                tex.as_image_copy(),
                &s.texels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(s.wide * 4),
                    rows_per_image: Some(2),
                },
                tex.size(),
            );
            tex
        })
        .collect()
}

/// Where a picture goes in the View: as large as it fits, in the middle. One
/// within a hundredth of the View's own shape fills it, rather than leave a
/// hairline at its sides.
pub fn fitted(width: u32, height: u32) -> MediaBox {
    let (across, down) = (
        f64::from(width) / f64::from(VIEW_W),
        f64::from(height) / f64::from(VIEW_H),
    );
    let most = across.max(down).max(f64::MIN_POSITIVE);
    let near = |side: f64| if side > 0.99 { 1.0 } else { side };
    let (w, h) = (near(across / most), near(down / most));
    MediaBox {
        x: (1.0 - w) / 2.0,
        y: (1.0 - h) / 2.0,
        w,
        h,
    }
}

fn missing(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "The file is not there any more.".into(),
        _ => format!("The file cannot be opened ({}).", e.kind()),
    }
}

fn unreadable(id: &str, e: &DecodeError) -> String {
    tracing::error!(media = %id, err = %e, "a file for the show did not decode");
    match e {
        DecodeError::NoVideoTrack(_) => "There is no picture in this file.".into(),
        _ => "This video cannot be played.".into(),
    }
}

fn room_for(device: &wgpu::Device, bytes: u64) -> Result<(), String> {
    let Some((used, most)) = nbe_decode::zerocopy::memory(device) else {
        return Ok(()); // the driver does not say: it will page, not fail
    };
    if has_room(used, most, bytes) {
        return Ok(());
    }
    tracing::warn!(used, most, bytes, "no room on the graphics card for a file");
    Err("There is no room for it: take out a clip you no longer need.".into())
}

/// Whether `bytes` more leave the show its share of the card.
fn has_room(used: u64, most: u64, bytes: u64) -> bool {
    (used + bytes) as f64 <= most as f64 * ROOM
}

/// Put `frame` in `tex`, waiting for a staging buffer: the loader has time.
fn put(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pool: &mut UploadPool,
    tex: &wgpu::Texture,
    frame: &DecodedFrame,
) {
    loop {
        pool.take_returned();
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("media upload"),
        });
        if pool.stage(device, &mut enc, tex, frame).is_some() {
            queue.submit([enc.finish()]);
            pool.submitted();
            return;
        }
        // All with the GPU. An empty submission takes back what it has
        // finished with, as `live::LiveStaging` does.
        queue.submit(std::iter::empty());
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: &str) -> GivenMedia {
        GivenMedia {
            id: id.into(),
            file: format!("/media/{id}.mp4").into(),
            kind: MediaKind::Video,
        }
    }

    fn ids(files: &[GivenMedia]) -> Vec<&str> {
        files.iter().map(|f| f.id.as_str()).collect()
    }

    #[test]
    fn a_set_takes_in_what_is_new_and_lets_go_of_what_no_item_shows() {
        let mut shelf = Shelf::default();
        let first = shelf.set(&[clip("a"), clip("b"), clip("c")], |_| false);
        assert_eq!(ids(&first.new), ["a", "b", "c"]);
        assert!(first.gone.is_empty());
        let second = shelf.set(&[clip("b"), clip("d")], |id| id == "c");
        assert_eq!(ids(&second.new), ["d"], "b is kept");
        assert_eq!(second.gone, ["a"], "c still shows");
        let third = shelf.set(&[clip("b"), clip("d")], |_| false);
        assert_eq!(third.gone, ["c"], "and goes with the next change");
        assert!(third.new.is_empty());
    }

    #[test]
    fn another_file_under_the_same_id_is_new() {
        let mut shelf = Shelf::default();
        shelf.set(&[clip("a")], |_| false);
        let (_, old) = shelf.next(&[]).unwrap();
        let mut moved = clip("a");
        moved.file = "/media/elsewhere.mp4".into();
        let change = shelf.set(&[moved.clone()], |_| true);
        assert_eq!((change.gone, change.new), (vec!["a".into()], vec![moved]));
        assert!(!shelf.holds("a", old), "what was being made for it is not");
        assert!(!shelf.settle(old, report("a", MediaState::Ready)));
        assert_eq!(shelf.reports()[0].state, MediaState::Loading);
    }

    #[test]
    fn one_that_failed_is_tried_again_with_the_next_change() {
        let mut shelf = Shelf::default();
        shelf.set(&[clip("a"), clip("b")], |_| false);
        let (_, a) = shelf.next(&[]).unwrap();
        let (_, b) = shelf.next(&[]).unwrap();
        assert!(shelf.settle(a, report("a", MediaState::Failed)));
        assert!(shelf.settle(b, report("b", MediaState::Ready)));
        assert_eq!(
            ids(&shelf.set(&[clip("a"), clip("b")], |_| false).new),
            ["a"]
        );
    }

    #[test]
    fn what_is_wanted_is_prepared_first_and_one_worker_does_it() {
        let mut shelf = Shelf::default();
        shelf.set(&[clip("a"), clip("b"), clip("c")], |_| false);
        assert!(shelf.begin_work());
        assert!(!shelf.begin_work(), "somebody is at it");
        let order: Vec<String> =
            std::iter::from_fn(|| shelf.next(&["c".into()]).map(|(g, _)| g.id)).collect();
        assert_eq!(order, ["c", "a", "b"]);
        assert!(shelf.begin_work(), "the work ended with the last of them");
    }

    #[test]
    fn a_picture_is_as_large_as_it_fits_and_in_the_middle() {
        let near = |a: MediaBox, b: (f64, f64, f64, f64)| {
            [(a.x, b.0), (a.y, b.1), (a.w, b.2), (a.h, b.3)]
                .iter()
                .all(|(p, q)| (p - q).abs() < 1e-3)
        };
        let whole = (0.0, 0.0, 1.0, 1.0);
        assert!(near(fitted(1920, 1080), whole));
        assert!(near(fitted(640, 360), whole), "a small one is brought up");
        assert!(near(fitted(1906, 1080), whole), "no hairline at the sides");
        assert!(near(fitted(608, 1080), (0.3417, 0.0, 0.3167, 1.0)));
        assert!(near(fitted(1440, 1080), (0.125, 0.0, 0.75, 1.0)));
        assert!(near(fitted(1920, 800), (0.0, 0.1296, 1.0, 0.7407)));
    }

    #[test]
    fn a_clip_leaves_the_show_a_tenth_of_the_card() {
        const GB: u64 = 1 << 30;
        assert!(has_room(3 * GB, 4 * GB, GB / 2));
        assert!(!has_room(3 * GB, 4 * GB, GB * 3 / 4));
        assert!(!has_room(5 * GB, 4 * GB, 1), "over it already");
    }
}
