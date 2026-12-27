//! A slideshow (SPEC §7.17, v0.4.46 row 62): pictures of the show in one box,
//! one after the other, each whole in it or filling it.
//!
//! What it is ([`Slides`]) is the package's or the operator's; where it is
//! ([`Walk`]) belongs to one showing of it: it starts with its first picture
//! each time its scene comes on, and the operator may take it on or back. The
//! render loop asks once a frame what is to be seen ([`Walks::shown`]). It goes
//! by pictures and not by how many have been, so that one put in, taken out or
//! still loading never makes what is on the air jump.

use std::time::{Duration, Instant};

use crate::render::Bus;

/// How the next picture comes in the place of the one that is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Change {
    Cut,
    #[default]
    Mix,
    /// It pushes the other out, from the right; from the left on the way back.
    Slide,
}

/// A slideshow as a manifest declares it (`element.slides`).
#[derive(Debug, Clone, PartialEq)]
pub struct Slides {
    pub asset_ids: Vec<String>,
    pub seconds: f64,
    pub change: Change,
    pub change_seconds: f64,
    /// After the last one the first again.
    pub round: bool,
    /// After the last one nothing, when it does not go round.
    pub hide_when_done: bool,
    /// It goes on only when it is told to.
    pub by_hand: bool,
    /// Each fills the box, its edges cut off, and is not shown whole in it.
    pub fill: bool,
}

/// The least a picture stays.
const SECONDS_LEAST: f64 = 0.5;

impl Slides {
    pub fn read(v: &serde_json::Value) -> Option<Self> {
        let ids = v.get("assetIds")?.as_array()?;
        let yes = |key: &str, unless: bool| v.get(key).and_then(|b| b.as_bool()).unwrap_or(unless);
        let number = |key: &str, unless: f64| v.get(key).and_then(|n| n.as_f64()).unwrap_or(unless);
        Some(Self {
            asset_ids: ids
                .iter()
                .filter_map(|id| id.as_str().map(str::to_string))
                .collect(),
            seconds: number("seconds", 5.0),
            change: match v.get("change").and_then(|c| c.as_str()) {
                Some("cut") => Change::Cut,
                Some("slide") => Change::Slide,
                _ => Change::Mix,
            },
            change_seconds: number("changeSeconds", 0.5),
            round: yes("loop", true),
            hide_when_done: yes("hideWhenDone", false),
            by_hand: yes("byHand", false),
            fill: yes("fill", false),
        })
    }

    /// How many frames a picture is the one that is there.
    fn every(&self, rate: u32) -> u64 {
        frames(self.seconds.max(SECONDS_LEAST), rate).max(1)
    }

    /// How many of them it takes to come.
    fn coming(&self, rate: u32) -> u64 {
        match self.change {
            Change::Cut => 0,
            _ if self.by_hand => frames(self.change_seconds, rate),
            _ => frames(self.change_seconds, rate).min(self.every(rate)),
        }
    }

    fn at(&self, picture: &str) -> Option<usize> {
        self.asset_ids.iter().position(|a| a == picture)
    }
}

fn frames(seconds: f64, rate: u32) -> u64 {
    (seconds.max(0.0) * rate as f64).round() as u64
}

/// Where the operator takes a slideshow (`slides.step`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    On,
    Back,
    To(String),
}

/// What is to be seen of one in a frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    pub now: Option<String>,
    /// What it comes in the place of, `part` of the way: 1 when it is there.
    pub from: Option<String>,
    pub part: f32,
    pub back: bool,
}

/// Where one showing of a slideshow is.
#[derive(Debug, Clone, PartialEq, Default)]
struct Walk {
    /// The picture that is there, or comes; `None` when it is over, or has none.
    now: Option<String>,
    /// Its place among them, for when it is taken out of them.
    place: usize,
    from: Option<String>,
    since: u64,
    back: bool,
    /// It comes in the place of what was there, and has not just begun.
    comes: bool,
    /// The operator chose the picture that is there.
    chosen: bool,
    /// Nothing is there because it is done, and not for want of a picture.
    done: bool,
    /// The picture that was there in the engine before this one, which may
    /// still be loading, and the frame until which nothing is shown for it.
    awaits: Option<(String, u64)>,
    /// Taken on or back since the last frame.
    steps: Vec<Step>,
}

impl Walk {
    fn put(&mut self, now: Option<usize>, s: &Slides, since: u64, back: bool) {
        self.from = std::mem::replace(&mut self.now, now.map(|i| s.asset_ids[i].clone()));
        self.place = now.unwrap_or(self.place);
        (self.since, self.back, self.comes) = (since, back, true);
        self.done = now.is_none() && !s.asset_ids.is_empty();
    }

    /// The one after the one that is there: `Err` when there is none after it.
    fn after(&self, s: &Slides) -> Result<Option<usize>, ()> {
        let next = self.place + 1;
        match self.now {
            _ if next < s.asset_ids.len() && self.now.is_some() => Ok(Some(next)),
            _ if s.round && s.asset_ids.len() > 1 => Ok(Some(0)),
            Some(_) if s.hide_when_done && !s.round => Ok(None),
            _ => Err(()),
        }
    }

    fn step(&mut self, step: Step, s: &Slides, frame: u64) {
        let last = s.asset_ids.len().checked_sub(1);
        let (to, back) = match step {
            Step::On if self.now.is_none() => (last.map(|_| Some(0)), false),
            Step::On => (self.after(s).ok(), false),
            Step::Back if self.now.is_none() => (last.map(Some), true),
            Step::Back if self.place > 0 => (Some(Some(self.place - 1)), true),
            Step::Back => (last.filter(|l| s.round && *l > 0).map(Some), true),
            Step::To(id) => {
                let to = s.at(&id).filter(|_| self.now.as_ref() != Some(&id));
                (to.map(Some), to.is_some_and(|i| i < self.place))
            }
        };
        if let Some(to) = to {
            self.put(to, s, frame, back);
            self.chosen = true;
        }
    }

    /// On to where it is at `frame`.
    fn go(&mut self, s: &Slides, rate: u32, frame: u64) {
        self.since = self.since.min(frame);
        if let Some((picture, until)) = self.awaits.take() {
            match s.at(&picture) {
                Some(i) => {
                    self.put(Some(i), s, frame, false);
                    self.comes = false;
                }
                None if self.steps.is_empty() && frame < until => {
                    self.awaits = Some((picture, until));
                    return;
                }
                None => {}
            }
        }
        if let Some(now) = &self.now {
            match s.at(now) {
                Some(i) => self.place = i,
                // It was taken out: the one in its place is there.
                None => {
                    let i = s.asset_ids.len().checked_sub(1).map(|l| self.place.min(l));
                    self.put(i, s, frame, false);
                    self.comes = false;
                }
            }
        }
        for step in std::mem::take(&mut self.steps) {
            self.step(step, s, frame);
        }
        // Its first picture is there only now, or it does not hide any more.
        let hidden = self.done && s.hide_when_done && !s.round;
        if self.now.is_none() && !hidden && !s.asset_ids.is_empty() {
            self.put(Some(0), s, frame, false);
        }
        let (every, coming) = (s.every(rate), s.coming(rate));
        while !s.by_hand && self.now.is_some() && frame >= self.since + every {
            match self.after(s) {
                Ok(next) => self.put(next, s, self.since + every, false),
                Err(()) => break,
            }
        }
        // While it waits, its time does not run: a picture put in after the
        // last one is the next, and not one of many that are late.
        let waits = s.by_hand || self.after(s).is_err();
        if waits && frame - self.since > coming {
            self.since = frame - coming.min(every - 1);
            self.comes = false;
        }
    }

    fn shown(&self, s: &Slides, rate: u32, frame: u64) -> Shown {
        let (gone, coming) = (frame - self.since, s.coming(rate));
        if !self.comes || gone >= coming {
            return Shown {
                now: self.now.clone(),
                part: 1.0,
                ..Shown::default()
            };
        }
        Shown {
            now: self.now.clone(),
            from: self.from.clone(),
            part: (gone + 1) as f32 / (coming + 1) as f32,
            back: self.back,
        }
    }
}

/// Which showing: the bus, the scene and the element, and since when.
#[derive(Debug, Clone, PartialEq)]
struct Of {
    bus: Bus,
    scene: Option<String>,
    element: String,
    t0: u64,
}

/// Where a slideshow is that is on the View, or in the Preview: as the tick
/// has it.
#[derive(Debug, Clone, PartialEq)]
pub struct At {
    pub bus: Bus,
    pub scene: Option<String>,
    pub element: String,
    pub picture: Option<String>,
}

impl At {
    pub fn report(self) -> nbe_protocol::SlidesReport {
        nbe_protocol::SlidesReport {
            on: match self.bus {
                Bus::View => "view".into(),
                Bus::Preview => "preview".into(),
            },
            scene_id: self.scene,
            element_id: self.element,
            asset_id: self.picture,
        }
    }
}

/// Every showing there is, and those of a while ago.
#[derive(Debug)]
pub struct Walks {
    walks: Vec<(Of, Walk, u64)>,
    /// Steps taken before the first frame of a showing.
    early: Vec<(Option<String>, String, Step, Instant)>,
    /// Where those on the View were in the engine before this one.
    resumed: Vec<(Of, Option<String>)>,
    /// What the control plane was last told; `None`: it is to be told anew.
    told: Option<Vec<At>>,
    /// The newest frame of each bus: the View's, the Preview's.
    newest: [u64; 2],
}

/// How many showings are remembered: one the slate is over is found again.
const KEPT: usize = 32;

/// A showing that was asked for in the last so many frames is there.
const LATELY: u64 = 30;

/// How many seconds a picture may take to be there again in an engine that
/// started anew.
const RELOADS: f64 = 3.0;

/// How long a step waits for a showing that is about to begin.
const WAITS: Duration = Duration::from_secs(1);

impl Default for Walks {
    fn default() -> Self {
        Self {
            walks: Vec::new(),
            early: Vec::new(),
            resumed: Vec::new(),
            told: Some(Vec::new()),
            newest: [0; 2],
        }
    }
}

impl Walks {
    /// A frame of `bus` is about to be drawn, whether or not one is in it.
    pub fn frame(&mut self, bus: Bus, frame: u64) {
        self.newest[bus as usize] = frame;
    }

    /// What is to be seen of `s` at `frame`, on the air (or in the Preview)
    /// since `t0`. One the operator took somewhere in the Preview comes on the
    /// View as it was there.
    pub fn shown(
        &mut self,
        (bus, scene, element): (Bus, Option<&str>, &str),
        (frame, t0): (u64, u64),
        s: &Slides,
        rate: u32,
    ) -> Shown {
        let of = Of {
            bus,
            scene: scene.map(str::to_string),
            element: element.to_string(),
            t0,
        };
        let i = match self.walks.iter().position(|(o, ..)| *o == of) {
            Some(i) => i,
            None => {
                let before = self.walks.iter().rev().find(|(o, w, seen)| {
                    o.bus == Bus::Preview
                        && bus == Bus::View
                        && w.chosen
                        && (o.scene == of.scene && o.element == of.element)
                        && seen + LATELY >= frame
                });
                let at = before.and_then(|(_, w, _)| s.at(w.now.as_ref()?));
                let first = at.or((!s.asset_ids.is_empty()).then_some(0));
                let mut walk = Walk::default();
                walk.put(first, s, t0.min(frame), false);
                walk.comes = false;
                if let Some(i) = self.resumed.iter().position(|(o, _)| *o == of) {
                    let was = self.resumed.remove(i).1;
                    let until = frame + frames(RELOADS, rate);
                    walk = Walk {
                        done: was.is_none(),
                        since: frame,
                        chosen: true,
                        awaits: was.map(|picture| (picture, until)),
                        ..Walk::default()
                    };
                }
                self.early.retain(|(scene, element, step, since)| {
                    let its = *element == of.element && (scene.is_none() || *scene == of.scene);
                    if its && since.elapsed() < WAITS {
                        walk.steps.push(step.clone());
                    }
                    !its && since.elapsed() < WAITS
                });
                if self.walks.len() == KEPT {
                    let oldest = (0..KEPT).min_by_key(|&i| self.walks[i].2);
                    self.walks.remove(oldest.unwrap_or(0));
                }
                self.walks.push((of, walk, frame));
                self.walks.len() - 1
            }
        };
        let (_, walk, seen) = &mut self.walks[i];
        *seen = frame;
        walk.go(s, rate, frame);
        walk.shown(s, rate, frame)
    }

    /// The showings there are now, the newest of one last.
    fn there(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.walks.len()).filter(|&i| {
            let (of, _, seen) = &self.walks[i];
            seen.abs_diff(self.newest[of.bus as usize]) <= LATELY
        })
    }

    /// Take one on, back, or to a picture: the one on the View, or, when it is
    /// not there, the one in the Preview. When it is on neither it is about to
    /// be: the step waits for its first frame.
    pub fn step(&mut self, scene: Option<&str>, element: &str, step: Step) {
        let is_it =
            |o: &Of| o.element == element && (scene.is_none() || o.scene.as_deref() == scene);
        let newest = |bus: Bus| {
            let on = |&i: &usize| self.walks[i].0.bus == bus && is_it(&self.walks[i].0);
            self.there().filter(on).max_by_key(|&i| self.walks[i].0.t0)
        };
        match newest(Bus::View).or_else(|| newest(Bus::Preview)) {
            Some(i) => self.walks[i].1.steps.push(step),
            None => {
                let (scene, element) = (scene.map(str::to_string), element.to_string());
                self.early.push((scene, element, step, Instant::now()));
            }
        }
    }

    /// The View's showing since `t0` of one was at `picture` in the engine
    /// before this one. One this engine has shown itself goes on as it is.
    pub fn resume(
        &mut self,
        (scene, element): (Option<String>, String),
        t0: u64,
        picture: Option<String>,
    ) {
        let of = Of {
            bus: Bus::View,
            scene,
            element,
            t0,
        };
        if !self.walks.iter().any(|(o, ..)| *o == of) {
            self.resumed.push((of, picture));
        }
    }

    /// Where each one is: the newest showing of it on each bus.
    pub fn now(&self) -> Vec<At> {
        let mut out: Vec<(u64, At)> = Vec::new();
        for i in self.there() {
            let (of, walk, _) = &self.walks[i];
            let at = At {
                bus: of.bus,
                scene: of.scene.clone(),
                element: of.element.clone(),
                picture: walk.now.clone().or(walk.awaits.clone().map(|(p, _)| p)),
            };
            let same = |a: &At| a.bus == at.bus && a.scene == at.scene && a.element == at.element;
            match out.iter_mut().find(|(_, a)| same(a)) {
                Some((t0, _)) if *t0 > of.t0 => {}
                Some(older) => *older = (of.t0, at),
                None => out.push((of.t0, at)),
            }
        }
        out.into_iter().map(|(_, a)| a).collect()
    }

    /// [`Self::now`], when the control plane does not have it yet.
    pub fn news(&mut self) -> Option<Vec<At>> {
        let now = self.now();
        if self.told.as_ref() == Some(&now) {
            return None;
        }
        self.told = Some(now.clone());
        Some(now)
    }

    /// The control plane told this node what is on the air: it is told anew
    /// where each one is, also when nothing changed.
    pub fn told(&mut self) {
        self.told = None;
        self.resumed.clear();
    }

    /// Another show.
    pub fn clear(&mut self) {
        *self = Self {
            told: self.told.take(),
            ..Self::default()
        };
    }
}

/// Where a picture `size` pixels large is in `area` of a frame of `frame`
/// pixels, and which part of it is seen: whole and in the middle, or filling
/// it with its edges cut off.
pub fn placed(
    area: [f32; 4],
    size: (u32, u32),
    frame: (u32, u32),
    fill: bool,
) -> ([f32; 4], [f32; 4]) {
    let whole = [0.0, 0.0, 1.0, 1.0];
    // Its width over its height, and the area's.
    let (of, to) = (
        size.0 as f32 / size.1.max(1) as f32,
        area[2] * frame.0 as f32 / (area[3] * frame.1 as f32),
    );
    if !(of > 0.0 && to > 0.0 && to.is_finite()) {
        return (area, whole);
    }
    // The part of the area it covers, or the part of it that is seen.
    let part = |of: f32, to: f32| {
        let (w, h) = ((of / to).min(1.0), (to / of).min(1.0));
        [(1.0 - w) / 2.0, (1.0 - h) / 2.0, w, h]
    };
    if fill {
        return (area, part(to, of));
    }
    let [x, y, w, h] = part(of, to);
    let rect = [
        area[0] + x * area[2],
        area[1] + y * area[3],
        w * area[2],
        h * area[3],
    ];
    (rect, whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 30;

    /// Three pictures, a second each, coming in ten frames.
    fn three() -> Slides {
        of(&["a", "b", "c"])
    }

    fn of(ids: &[&str]) -> Slides {
        Slides::read(&serde_json::json!({
            "assetIds": ids, "seconds": 1, "changeSeconds": 1.0 / 3.0,
        }))
        .unwrap()
    }

    /// One showing of it, on the View since frame 100.
    struct Showing(Walks, Slides);

    impl Showing {
        fn new(s: Slides) -> Self {
            Self(Walks::default(), s)
        }

        fn shown(&mut self, frame: u64) -> Shown {
            self.0.frame(Bus::View, frame);
            let of = (Bus::View, Some("S"), "e");
            self.0.shown(of, (frame, 100), &self.1, RATE)
        }

        /// The picture that is there, or comes; "-" for none.
        fn at(&mut self, frame: u64) -> String {
            self.shown(frame).now.unwrap_or("-".into())
        }

        fn step(&mut self, step: Step) {
            self.0.step(Some("S"), "e", step);
        }
    }

    fn there(id: &str) -> Shown {
        Shown {
            now: Some(id.into()),
            part: 1.0,
            ..Shown::default()
        }
    }

    #[test]
    fn a_picture_stays_its_time_and_the_next_comes_in_its_place() {
        let mut s = Showing::new(three());
        assert_eq!(
            s.shown(100),
            there("a"),
            "the first is there from the first frame"
        );
        assert_eq!(s.shown(129), there("a"));
        let first = s.shown(130);
        assert_eq!(first.from.as_deref(), Some("a"));
        assert_eq!((first.now.as_deref(), first.back), (Some("b"), false));
        assert!(first.part > 0.0 && first.part < 0.2, "{first:?}");
        let parts: Vec<f32> = (130..140).map(|f| s.shown(f).part).collect();
        assert!(parts.windows(2).all(|w| w[0] < w[1]), "{parts:?}");
        assert!(parts[9] < 1.0, "{parts:?}");
        assert_eq!(s.shown(140), there("b"));
        assert_eq!(
            [159, 160, 190].map(|f| s.at(f)),
            ["b", "c", "a"],
            "and round"
        );
        assert_eq!(s.at(190 + 30 * 7), "b", "after frames nobody drew");
    }

    #[test]
    fn it_ends_on_the_last_or_with_nothing() {
        let mut stays = Showing::new(Slides {
            round: false,
            ..three()
        });
        assert_eq!(
            [100, 160, 190, 900].map(|f| stays.at(f)),
            ["a", "c", "c", "c"]
        );
        let mut hides = Showing::new(Slides {
            round: false,
            hide_when_done: true,
            ..three()
        });
        let _ = hides.shown(100);
        let last = hides.shown(190);
        assert_eq!(
            (last.from.as_deref(), last.now),
            (Some("c"), None),
            "it goes as it came"
        );
        assert_eq!([200, 900].map(|f| hides.at(f)), ["-", "-"]);
        hides.step(Step::On);
        assert_eq!(hides.at(901), "a", "begun again by hand");
        hides.step(Step::Back);
        assert_eq!(hides.at(902), "a", "nothing before the first");
        // Told to start again after the last one, it does.
        assert_eq!(hides.at(1100), "-");
        hides.1.round = true;
        assert_eq!(hides.at(1101), "a");
        assert_eq!(
            Showing::new(of(&["a"])).at(900),
            "a",
            "one alone has no next"
        );
    }

    #[test]
    fn by_hand_it_goes_when_it_is_told_to() {
        let mut s = Showing::new(Slides {
            by_hand: true,
            ..three()
        });
        assert_eq!([100, 1000].map(|f| s.at(f)), ["a", "a"]);
        s.step(Step::On);
        let on = s.shown(1001);
        assert_eq!(
            (on.from.as_deref(), on.now.as_deref()),
            (Some("a"), Some("b"))
        );
        assert_eq!(s.shown(1100), there("b"));
        s.step(Step::Back);
        s.step(Step::Back);
        let back = s.shown(1101);
        assert_eq!(
            (back.now.as_deref(), back.back),
            (Some("c"), true),
            "before the first the last"
        );
        s.step(Step::To("b".into()));
        assert_eq!(s.at(1102), "b");
        s.step(Step::To("gone".into()));
        s.step(Step::To("b".into()));
        assert_eq!(s.at(1103), "b");
        assert_eq!(s.shown(1200), there("b"));
        s.1.round = false;
        s.step(Step::On);
        s.step(Step::On);
        assert_eq!(s.at(1201), "c", "and none after the last");
    }

    #[test]
    fn taken_on_by_hand_the_next_one_has_its_whole_time() {
        let mut s = Showing::new(three());
        let _ = s.shown(100);
        s.step(Step::On);
        assert_eq!([120, 149, 150].map(|f| s.at(f)), ["b", "b", "c"]);
    }

    #[test]
    fn another_list_never_makes_what_is_there_jump() {
        let mut s = Showing::new(three());
        assert_eq!([100, 145].map(|f| s.at(f)), ["a", "b"]);
        s.1 = of(&["c", "x", "b", "a"]);
        assert_eq!(s.shown(146), there("b"), "it is only in another place");
        assert_eq!(s.at(160), "a", "and what is after it there is next");
        s.1 = of(&["c", "x", "b"]);
        assert_eq!(
            s.shown(175),
            there("b"),
            "taken out: the last is there, at once"
        );
        s.1 = of(&[]);
        assert_eq!(s.at(176), "-");
        s.1 = of(&["y"]);
        assert_eq!(s.at(400), "y", "one put in is there");
    }

    #[test]
    fn one_put_in_after_the_last_is_the_next_and_not_late() {
        let mut s = Showing::new(Slides {
            round: false,
            ..three()
        });
        assert_eq!([100, 900].map(|f| s.at(f)), ["a", "c"]);
        s.1.asset_ids.extend(["d".into(), "e".into()]);
        assert_eq!(s.shown(901).now.as_deref(), Some("c"));
        let next = (901..).find(|f| s.at(*f) == "d").unwrap();
        assert!(next <= 931, "{next}");
        assert_eq!([next + 29, next + 30].map(|f| s.at(f)), ["d", "e"]);
    }

    #[test]
    fn it_begins_when_its_first_picture_is_there() {
        let mut s = Showing::new(of(&[]));
        assert_eq!([100, 119].map(|f| s.at(f)), ["-", "-"]);
        s.1 = three();
        let first = s.shown(120);
        assert_eq!((first.from, first.now.as_deref()), (None, Some("a")));
        assert!(
            first.part < 1.0,
            "it comes in, on what is on the air already"
        );
        assert_eq!([149, 150].map(|f| s.at(f)), ["a", "b"]);
    }

    #[test]
    fn a_step_waits_for_the_first_frame() {
        let mut s = Showing::new(three());
        s.step(Step::To("c".into()));
        s.0.step(Some("OTHER"), "e", Step::On);
        assert_eq!(s.at(100), "c");
        assert_eq!(s.at(101), "c", "once");
    }

    #[test]
    fn chosen_in_the_preview_it_comes_on_the_view_as_it_was_there() {
        let (mut w, s) = (Walks::default(), three());
        let at = |w: &mut Walks, bus, scene, frame, t0| {
            w.frame(bus, frame);
            w.shown((bus, Some(scene), "e"), (frame, t0), &s, RATE)
        };
        assert_eq!(at(&mut w, Bus::Preview, "S", 100, 100), there("a"));
        assert_eq!(at(&mut w, Bus::Preview, "S", 140, 100), there("b"));
        assert_eq!(
            at(&mut w, Bus::View, "S", 141, 141),
            there("a"),
            "it went on by itself: anew"
        );
        w.step(Some("S"), "e", Step::On);
        assert_eq!(
            at(&mut w, Bus::Preview, "S", 142, 100).now.as_deref(),
            Some("b"),
            "the step is the View's"
        );
        assert_eq!(
            at(&mut w, Bus::View, "S", 142, 141).now.as_deref(),
            Some("b")
        );

        assert_eq!(at(&mut w, Bus::Preview, "T", 150, 150), there("a"));
        w.step(Some("T"), "e", Step::To("c".into()));
        let _ = at(&mut w, Bus::Preview, "T", 151, 150);
        assert_eq!(
            at(&mut w, Bus::View, "T", 160, 160),
            there("c"),
            "as the hand left it"
        );
        assert_eq!(
            at(&mut w, Bus::View, "T", 700, 700),
            there("a"),
            "a while after, anew"
        );
    }

    #[test]
    fn the_control_plane_is_told_when_one_is_at_another_picture() {
        let mut s = Showing::new(three());
        assert_eq!(s.0.news(), None, "nothing to tell of");
        let _ = s.shown(100);
        let at = |picture: &str| {
            vec![At {
                bus: Bus::View,
                scene: Some("S".into()),
                element: "e".into(),
                picture: Some(picture.into()),
            }]
        };
        assert_eq!(s.0.news(), Some(at("a")));
        let _ = s.shown(101);
        assert_eq!(s.0.news(), None);
        let _ = s.shown(130);
        assert_eq!(s.0.news(), Some(at("b")));
        s.0.told();
        assert_eq!(s.0.news(), Some(at("b")), "also one that starts anew");
        // Off the air: other frames are drawn, and it is not in them.
        s.0.frame(Bus::View, 131 + LATELY);
        assert_eq!(s.0.news(), Some(vec![]));
        s.0.clear();
        assert_eq!(s.0.news(), None);
    }

    #[test]
    fn an_engine_that_starts_anew_goes_on_from_the_picture_that_was_there() {
        let resumed = |picture: Option<&str>, s: Slides| {
            let mut s = Showing::new(s);
            for t0 in [100, 5000] {
                let of = (Some("S".to_string()), "e".to_string());
                s.0.resume(of, t0, picture.map(str::to_string));
            }
            s
        };
        let mut s = resumed(Some("b"), three());
        assert_eq!(s.shown(5000), there("b"));
        assert_eq!(
            [5029, 5030].map(|f| s.at(f)),
            ["b", "c"],
            "for its whole time"
        );
        // It is loaded after the engine is on the air: nothing else before it.
        let mut s = resumed(Some("b"), of(&["a"]));
        assert_eq!([5000, 5080].map(|f| s.at(f)), ["-", "-"]);
        assert_eq!(
            s.0.now()[0].picture.as_deref(),
            Some("b"),
            "and it is not told otherwise"
        );
        s.1 = three();
        assert_eq!(s.shown(5081), there("b"));
        let mut s = resumed(Some("gone"), three());
        assert_eq!(
            [5000, 5089, 5090].map(|f| s.at(f)),
            ["-", "-", "a"],
            "for so long"
        );
        assert_eq!(
            resumed(None, three()).at(5000),
            "a",
            "none of its pictures was there yet"
        );
        let hides = Slides {
            round: false,
            hide_when_done: true,
            ..three()
        };
        assert_eq!(resumed(None, hides).at(5000), "-", "it was done");
        // One this engine shows goes on as it is.
        let mut s = Showing::new(three());
        let _ = s.shown(100);
        s.0.resume((Some("S".into()), "e".into()), 100, Some("c".into()));
        assert_eq!(s.at(101), "a");
    }

    #[test]
    fn a_picture_is_whole_in_the_box_or_fills_it() {
        let frame = (1920, 1080);
        let full = [0.0, 0.0, 1.0, 1.0];
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4);
        assert_eq!(placed(full, (1280, 720), frame, false), (full, full));
        // Upright on the whole frame: 0.316 of its width, in the middle.
        let (rect, uv) = placed(full, (720, 1280), frame, false);
        assert!(near(rect, [0.3418, 0.0, 0.3164, 1.0]), "{rect:?}");
        assert_eq!(uv, full);
        let (rect, uv) = placed(full, (720, 1280), frame, true);
        assert_eq!(rect, full);
        assert!(near(uv, [0.0, 0.3418, 1.0, 0.3164]), "{uv:?}");
        // A wide one in a square box of the frame's: 0.5625 x 1 of its height.
        let (rect, _) = placed([0.25, 0.0, 0.5625, 1.0], (2000, 1000), frame, false);
        assert!(near(rect, [0.25, 0.25, 0.5625, 0.5]), "{rect:?}");
        assert_eq!(placed([0.0; 4], (720, 1280), frame, false).0, [0.0; 4]);
    }
}
