//! What a video of a scene does by itself (SPEC §12.8.2, v0.4.46 row 84).
//!
//! It plays from its first picture each time it is shown: when its scene comes
//! on, and when it is switched on in a scene that is on already ([`Began`]).
//! After its last picture it stays there, goes, or plays again ([`AtEnd`]).
//! Which picture a frame has of it is as ever a function of the master clock
//! (§12.1): only the frame it counts from is its own.

use crate::entrance::{Before, Showing};
use crate::render::Bus;
use crate::scene::{scene_patch_key, ElementSpec, PackageIndex};
use nbe_core::scene_graph::DEEPEST;
use std::collections::HashMap;

/// What a clip does after its last picture (`atEnd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AtEnd {
    /// Its last picture stays (§12.8.1 rule 5).
    #[default]
    Stay,
    /// It is seen no more, until it is shown again.
    Hide,
    /// The first picture again.
    Again,
}

impl AtEnd {
    pub fn read(v: &serde_json::Value) -> Result<Self, String> {
        match v.as_str() {
            Some("stay") => Ok(Self::Stay),
            Some("hide") => Ok(Self::Hide),
            Some("again") => Ok(Self::Again),
            _ => Err("atEnd is not \"stay\", \"hide\" or \"again\"".into()),
        }
    }
}

/// When a video was switched on in a scene that was on already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Began {
    pub at: u64,
    /// For how many frames the clock of a clip had stood still by then, on
    /// each bus: the View's when its item is stopped, the Preview's when it
    /// waits on its cue.
    pub held: [u64; 2],
}

/// Which showing of a video a layer is, and how that one plays.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Play {
    pub scene: Option<String>,
    pub element: String,
    pub began: Option<Began>,
    pub at_end: AtEnd,
    /// How long it takes to go; `None`: as long as anything does that says
    /// nothing of it.
    pub leaves_in: Option<u64>,
}

impl Play {
    /// The frame its first picture is counted from, in a scene that is on
    /// since `t0` and whose clock stood still for `held` frames of it. `t0`
    /// has gone on with those.
    pub fn since(&self, bus: Bus, t0: u64, held: u64) -> u64 {
        match self.began {
            Some(b) if b.at > t0.saturating_sub(held) => {
                b.at + held.saturating_sub(b.held[bus as usize])
            }
            _ => t0,
        }
    }

    /// How much is left of it to be seen on the View `past` frames after its
    /// end: the first of them is the first with less of it.
    pub fn left_after(&self, past: u64, rate: u32) -> f32 {
        if self.at_end != AtEnd::Hide {
            return 1.0;
        }
        let usual = || crate::entrance::Entrance::usual(rate).frames_out;
        let frames = self.leaves_in.unwrap_or_else(usual);
        1.0 - (past + 1).min(frames + 1) as f32 / (frames + 1) as f32
    }
}

/// How many frames of the house `length` frames of a source last.
pub fn house_frames(length: u64, source_rate: u32, house_rate: u32) -> u64 {
    if source_rate == 0 || house_rate == 0 || source_rate == house_rate {
        return length;
    }
    let frames = u128::from(length) * u128::from(house_rate);
    frames.div_ceil(u128::from(source_rate)) as u64
}

/// A clip that is on the View: since which frame, and how long it lasts.
#[derive(Debug, Clone, PartialEq)]
pub struct At {
    pub scene: Option<String>,
    pub element: String,
    pub since: u64,
    pub frames: u64,
}

impl At {
    pub fn is_over(&self, frame: u64) -> bool {
        frame >= self.since.saturating_add(self.frames)
    }

    pub fn report(self) -> nbe_protocol::ClipReport {
        nbe_protocol::ClipReport {
            scene_id: self.scene,
            element_id: self.element,
            since_frame: self.since,
            frames: self.frames,
        }
    }
}

/// Every clip that is on the View, as the render loop has it.
#[derive(Debug, Default)]
pub struct OnAir {
    now: Vec<At>,
    /// The control plane does not have it yet.
    news: bool,
}

impl OnAir {
    pub fn is(&mut self, now: Vec<At>) {
        if self.now != now {
            self.now = now;
            self.news = true;
        }
    }

    /// What is on, when the control plane does not have it yet.
    pub fn news(&mut self) -> Option<Vec<At>> {
        std::mem::take(&mut self.news).then(|| self.now.clone())
    }

    /// The control plane said what is on the air: it is told anew.
    pub fn told(&mut self) {
        self.news = true;
    }

    /// Those with this id, in `scene`, or in any.
    pub fn of<'a>(
        &'a self,
        scene: Option<&'a str>,
        element: &'a str,
    ) -> impl Iterator<Item = &'a At> {
        let is_it =
            move |a: &&At| a.element == element && (scene.is_none() || a.scene.as_deref() == scene);
        self.now.iter().filter(is_it)
    }
}

/// A video that is switched on: the scene and the element, and its file.
pub(crate) type On = (String, String);

impl PackageIndex {
    /// The videos that are switched on in what is on the monitors, loaded or
    /// not. How much of one is to be seen is another thing: one faded to
    /// nothing plays on.
    pub(crate) fn switched_on(&self, showing: &Showing) -> Vec<On> {
        let mut on = Vec::new();
        for id in showing.items.iter().filter_map(|i| self.scene_of(i)) {
            if let Some((id, elements)) = self.scenes.get_key_value(id) {
                self.switched_on_in(elements, Some(id), 0, &mut on);
            }
        }
        for elements in showing.overlays.iter().filter_map(|o| self.overlays.get(o)) {
            self.switched_on_in(elements, None, 0, &mut on);
        }
        on
    }

    fn switched_on_in(
        &self,
        elements: &[ElementSpec],
        scene: Option<&str>,
        deep: usize,
        on: &mut Vec<On>,
    ) {
        let mut group_of: HashMap<&str, &ElementSpec> = HashMap::new();
        for g in elements.iter().filter(|e| e.kind == "group") {
            for child in &g.children {
                group_of.entry(child).or_insert(g);
            }
        }
        for e in elements {
            let with_its_groups =
                std::iter::successors(Some(e), |e| group_of.get(e.id.as_str()).copied());
            if !with_its_groups
                .take(elements.len() + 1)
                .all(|e| self.is_switched_on(e, scene))
            {
                continue;
            }
            match (e.kind.as_str(), &e.asset_id, &e.scene_ref) {
                ("clip" | "videoLoop", Some(file), _) => {
                    let key = scene_patch_key(scene.unwrap_or_default(), &e.id);
                    on.push((key, file.clone()));
                }
                ("sceneRef", _, Some(of)) if deep < DEEPEST => {
                    if let Some((id, others)) = self.scenes.get_key_value(of) {
                        self.switched_on_in(others, Some(id), deep + 1, on);
                    }
                }
                _ => {}
            }
        }
    }

    /// What was switched on since `before` begins with its first picture.
    pub(crate) fn begin(&mut self, before: &Before) {
        for on in self.switched_on(&before.showing) {
            if !before.on.contains(&on) {
                self.began.insert(on.0, before.showing.next());
            }
        }
    }

    /// `element` of `scene`, a clip that is over, was shown again: it begins
    /// anew, and comes as it does when it had gone.
    pub(crate) fn play_again(&self, before: &mut Before, scene: Option<&str>, element: &str) {
        let key = scene_patch_key(scene.unwrap_or_default(), element);
        before.on.retain(|(on, _)| *on != key);
        let mut its = match scene {
            Some(s) => self.scenes.get(s).into_iter().flatten(),
            None => None.into_iter().flatten(),
        }
        .chain(self.overlays.values().flatten().filter(|_| scene.is_none()));
        if its.any(|e| e.id == element && self.at_end_of(e, scene) == AtEnd::Hide) {
            before.without(scene, element);
        }
    }

    /// The file `id` is here now. What was put on while it was not begins now;
    /// what was there from its scene's start is where it would have been.
    pub(crate) fn begin_late(&mut self, id: &str, showing: &Showing) {
        for (key, file) in self.switched_on(showing) {
            if let Some(began) = self.began.get_mut(&key).filter(|_| file == id) {
                *began = showing.next();
            }
        }
    }

    /// The clips of a scene on the View were on since these frames in the
    /// engine before this one. One this engine has begun itself goes on.
    pub fn resume_clips(&mut self, clips: Vec<nbe_protocol::ClipReport>) {
        for c in clips {
            let key = scene_patch_key(c.scene_id.as_deref().unwrap_or_default(), &c.element_id);
            let (at, held) = (c.since_frame, [0; 2]);
            self.began.entry(key).or_insert(Began { at, held });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(at: u64, held: [u64; 2]) -> Play {
        Play {
            began: Some(Began { at, held }),
            ..Play::default()
        }
    }

    #[test]
    fn it_begins_with_its_scene_or_when_it_is_shown_in_it() {
        assert_eq!(Play::default().since(Bus::View, 100, 0), 100);
        assert_eq!(shown(160, [0; 2]).since(Bus::View, 100, 0), 160);
        // The scene came on again since: that began it.
        assert_eq!(shown(160, [0; 2]).since(Bus::View, 400, 0), 400);
    }

    /// Falsified by: `began.at` alone. A clip switched on in a scene that
    /// waits on its cue ran on for as long as that had waited.
    #[test]
    fn it_stands_still_when_its_scene_does() {
        // The Preview waits since 100; it is switched on at 130, by when the
        // clock had stood still for 30 frames.
        let p = shown(130, [0, 30]);
        for (frame, held) in [(130, 30), (150, 50), (900, 800)] {
            assert_eq!(p.since(Bus::Preview, 100 + held, held), frame, "{frame}");
        }
        // Played from 900 on: it runs from its first picture there.
        assert_eq!(p.since(Bus::Preview, 900, 800), 900);
        // Stopped on the View at 200, forty frames after it was shown: it
        // stays forty frames in.
        let v = shown(160, [0; 2]);
        for held in [0, 1, 500] {
            assert_eq!(200 + held - v.since(Bus::View, 100 + held, held), 40);
        }
    }

    #[test]
    fn it_goes_at_its_end_when_it_is_to() {
        let hides = |leaves_in| Play {
            at_end: AtEnd::Hide,
            leaves_in,
            ..Play::default()
        };
        assert_eq!(hides(Some(0)).left_after(0, 30), 0.0, "a cut");
        let fades = hides(Some(3));
        let left: Vec<f32> = (0..5).map(|past| fades.left_after(past, 30)).collect();
        assert_eq!(left, [0.75, 0.5, 0.25, 0.0, 0.0]);
        assert_eq!(hides(None).left_after(9, 30), 0.0, "0.3 s, unless it says");
        assert!(hides(None).left_after(8, 30) > 0.0);
        assert_eq!(Play::default().left_after(9_999, 30), 1.0);
    }

    #[test]
    fn it_lasts_as_long_as_it_is_seen() {
        assert_eq!(house_frames(300, 30, 30), 300);
        assert_eq!(house_frames(240, 24, 30), 300);
        assert_eq!(house_frames(1, 24, 30), 2);
        for (length, source, house) in [(7, 24, 30), (100, 25, 30), (61, 60, 30), (50, 12, 25)] {
            let lasts = house_frames(length, source, house);
            let at = |f| crate::decode::clip_source_index(f, 0, length, source, house);
            assert!(at(lasts - 1).is_some() && at(lasts).is_none());
        }
    }

    #[test]
    fn what_is_on_is_told_once() {
        let at = |since| At {
            scene: Some("s".into()),
            element: "clip".into(),
            since,
            frames: 60,
        };
        let mut on = OnAir::default();
        on.is(Vec::new());
        assert_eq!(on.news(), None);
        on.is(vec![at(100)]);
        assert_eq!(on.news(), Some(vec![at(100)]));
        on.is(vec![at(100)]);
        assert_eq!(on.news(), None);
        on.told();
        assert_eq!(on.news(), Some(vec![at(100)]));
        assert!(!at(100).is_over(159) && at(100).is_over(160));
        let found = |scene, element| on.of(scene, element).count();
        assert_eq!([found(Some("s"), "clip"), found(None, "clip")], [1, 1]);
        assert_eq!([found(Some("t"), "clip"), found(None, "other")], [0, 0]);
    }
}
