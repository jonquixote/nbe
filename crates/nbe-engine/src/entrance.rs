//! How something comes into a picture, moves in it and leaves it (SPEC §7.4,
//! v0.4.46 row 65). A change says where a thing is to be; what is drawn gets
//! there over a few frames.
//!
//! The index holds only what is to be seen. Around a change of a scene that is
//! on a monitor [`PackageIndex::before`] notes what is drawn, and
//! [`PackageIndex::soften`] begins a [`Move`] for each thing that is no longer
//! where it was. The sound does not wait for the picture: every walk that is
//! not asked for a frame reads what is to be seen.

use std::collections::{HashMap, HashSet};

use crate::effects::Effects;
use crate::frame::Shape;
use crate::scene::{scene_patch_key, ElementSpec, Layer, LayerSource, PackageIndex, Seen};

/// How something comes, and goes the same way back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cut,
    Fade,
    /// In from the edge of the frame that is nearest, and out over it.
    Slide,
    /// Out of its own middle. Text is not drawn again at every size: it fades.
    Grow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entrance {
    pub kind: Kind,
    pub frames_in: u64,
    pub frames_out: u64,
}

/// How long something takes that says nothing of it.
const USUAL_SECONDS: f64 = 0.3;
/// The longest (`$defs.Entrance`).
const FRAMES_MOST: u64 = 600;

impl Entrance {
    /// `entrance`, as a manifest and `element.set` have it.
    pub fn read(v: &serde_json::Value) -> Result<Self, String> {
        let fields = v.as_object().ok_or("entrance is not an object")?;
        if let Some(other) = fields
            .keys()
            .find(|k| !["kind", "durationFrames"].contains(&k.as_str()))
        {
            return Err(format!("entrance names `{other}`"));
        }
        let kind = match fields.get("kind").and_then(|k| k.as_str()) {
            Some("cut") => Kind::Cut,
            Some("fade") => Kind::Fade,
            Some("slide") => Kind::Slide,
            Some("grow") => Kind::Grow,
            _ => return Err("entrance.kind is not cut, fade, slide or grow".into()),
        };
        let frames = match fields.get("durationFrames") {
            None if kind == Kind::Cut => 1,
            n => n
                .and_then(|n| n.as_u64())
                .filter(|n| (1..=FRAMES_MOST).contains(n))
                .ok_or_else(|| {
                    format!("entrance.durationFrames is not a number from 1 to {FRAMES_MOST}")
                })?,
        };
        Ok(Self {
            kind,
            frames_in: frames,
            frames_out: frames,
        })
    }

    /// What an element that says nothing of it does.
    pub fn usual(rate: u32) -> Self {
        let frames = ((USUAL_SECONDS * rate as f64).round() as u64).max(1);
        Self {
            kind: Kind::Fade,
            frames_in: frames,
            frames_out: frames,
        }
    }
}

/// What is seen of an element: how much of it, where, which part, and in what
/// frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub alpha: f32,
    pub rect: [f32; 4],
    pub crop: [f32; 4],
    pub effects: Effects,
    pub frame: Option<Shape>,
    pub chart: Option<crate::chart::Seen>,
}

impl Look {
    fn of(layer: &Layer) -> Self {
        Self {
            alpha: layer.opacity,
            rect: layer.rect,
            crop: layer.crop,
            effects: layer.effects,
            frame: layer.frame.as_ref().map(|f| f.shape),
            chart: match &layer.source {
                LayerSource::Chart { seen, .. } => Some(*seen),
                _ => None,
            },
        }
    }

    pub fn put_on(self, layer: &mut Layer) {
        (layer.opacity, layer.rect, layer.crop) = (self.alpha, self.rect, self.crop);
        layer.effects = self.effects;
        if let (Some(f), Some(shape)) = (&mut layer.frame, self.frame) {
            f.shape = shape;
        }
        if let (LayerSource::Chart { seen, .. }, Some(now)) = (&mut layer.source, self.chart) {
            *seen = now;
        }
    }

    /// Where `kind` has it come from, and go to. `bounds` is what is seen of
    /// it: a group's box is the whole frame, whatever is in it.
    fn away(self, kind: Kind, bounds: [f32; 4]) -> Self {
        let [x, y, w, h] = self.rect;
        match kind {
            Kind::Cut | Kind::Fade => Self { alpha: 0.0, ..self },
            Kind::Slide => {
                let [bx, by, bw, bh] = bounds;
                // The first of those that are as near: what fills the frame
                // comes from the right, as a scene does.
                let ways = [
                    (1.0 - bx, [1.0 - bx, 0.0]),
                    (bx + bw, [-(bx + bw), 0.0]),
                    (1.0 - by, [0.0, 1.0 - by]),
                    (by + bh, [0.0, -(by + bh)]),
                ];
                let nearest = ways
                    .iter()
                    .fold(ways[0], |a, b| if b.0 < a.0 { *b } else { a });
                // One that is out of the frame already is where it goes.
                let [dx, dy] = if nearest.0 > 0.0 {
                    nearest.1
                } else {
                    [0.0, 0.0]
                };
                Self {
                    rect: [x + dx, y + dy, w, h],
                    ..self
                }
            }
            Kind::Grow => {
                let (cx, cy) = (bounds[0] + bounds[2] / 2.0, bounds[1] + bounds[3] / 2.0);
                Self {
                    rect: [cx, cy, 0.0, 0.0],
                    ..self
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    In,
    Out,
    /// It was there, and is there, in another place.
    Over,
}

/// One thing on its way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    from: Look,
    /// Where it leaves to; any other goes to where it is to be, wherever a
    /// hand puts that in the meantime.
    away: Option<Look>,
    way: Way,
    began: u64,
    frames: u64,
}

/// A frame that is drawn may be this much older than the one a change came in.
const LATE: u64 = 30;

impl Move {
    /// How far it is at `frame`; `None` when it is there. The frames of a show
    /// that started again are not those it began in.
    fn part(&self, frame: u64) -> Option<f32> {
        if frame.saturating_add(LATE) < self.began {
            return None;
        }
        let gone = frame.saturating_sub(self.began);
        (gone < self.frames).then(|| gone as f32 / self.frames as f32)
    }

    /// How much of its way `p` of its time is: it arrives softly, leaves softly
    /// from where it was, and between two places does both.
    fn eased(&self, p: f32) -> f32 {
        match self.way {
            Way::In => 1.0 - (1.0 - p).powi(3),
            Way::Out => p.powi(3),
            Way::Over => p * p * (3.0 - 2.0 * p),
        }
    }

    fn look(&self, there: Look, frame: u64) -> Option<Look> {
        let p = self.part(frame)?;
        let to = self.away.unwrap_or(there);
        let eased = self.eased(p);
        let part = |a: f32, b: f32, p: f32| a + (b - a) * p;
        let all = |a: [f32; 4], b: [f32; 4]| std::array::from_fn(|i| part(a[i], b[i], eased));
        Some(Look {
            alpha: part(self.from.alpha, to.alpha, p),
            rect: all(self.from.rect, to.rect),
            crop: all(self.from.crop, to.crop),
            effects: self.from.effects.toward(to.effects, eased),
            frame: Shape::between(self.from.frame, to.frame, (self.from.rect, to.rect), eased),
            chart: crate::chart::Seen::between(self.from.chart, to.chart, eased),
        })
    }
}

/// Something that was taken out of a scene and is still seen leaving it.
#[derive(Debug, Clone, PartialEq)]
struct Leaving {
    id: String,
    layer: Layer,
    going: Move,
    /// What was over it, the lowest first: it stays under them.
    under: Vec<String>,
}

/// Everything that is on its way.
#[derive(Debug, Clone, Default)]
pub struct Moves {
    /// By scene and element, as a scene's own change is ([`key`]).
    moving: HashMap<String, Move>,
    /// By scene.
    leaving: HashMap<String, Vec<Leaving>>,
}

/// An overlay's element has no scene, and no scene has an empty name.
fn key(scene: Option<&str>, element: &str) -> String {
    scene_patch_key(scene.unwrap_or_default(), element)
}

impl Moves {
    /// What is drawn at `frame` of an element that is to be seen as `there`,
    /// or no longer (`shown`).
    pub fn look(
        &self,
        scene: Option<&str>,
        element: &str,
        there: Look,
        shown: bool,
        frame: Option<u64>,
    ) -> Option<Look> {
        let on_its_way = || self.moving.get(&key(scene, element))?.look(there, frame?);
        // Nothing is on its way most of the time.
        let now = if self.moving.is_empty() {
            None
        } else {
            on_its_way()
        };
        now.or(shown.then_some(there))
    }

    /// Where an element comes from that goes to another place, and how much of
    /// its way it has gone.
    pub fn came_from(&self, scene: Option<&str>, element: &str, frame: u64) -> Option<(Look, f32)> {
        if self.moving.is_empty() {
            return None;
        }
        let going = self.moving.get(&key(scene, element))?;
        let part = going.part(frame).filter(|_| going.way == Way::Over)?;
        Some((going.from, going.eased(part)))
    }

    /// Put what is still leaving `scene` between its layers.
    pub fn with_leaving(&self, scene: &str, layers: &mut Vec<(Option<String>, Layer)>, frame: u64) {
        for l in self.leaving.get(scene).into_iter().flatten() {
            let Some(look) = l.going.look(Look::of(&l.layer), frame) else {
                continue;
            };
            let mut layer = l.layer.clone();
            look.put_on(&mut layer);
            let over = |id: &Option<String>| id.as_ref().is_some_and(|id| l.under.contains(id));
            let at = layers.iter().position(|(id, _)| over(id));
            layers.insert(at.unwrap_or(layers.len()), (Some(l.id.clone()), layer));
        }
    }

    /// The cameras in what is leaving, and the frame in which each has left.
    pub fn cameras_leaving(&self) -> impl Iterator<Item = (&str, u64)> {
        fn cameras<'a>(layer: &'a Layer, to: &mut Vec<&'a str>) {
            match &layer.source {
                LayerSource::Live { source_id } => to.extend(source_id.strip_prefix("camera:")),
                LayerSource::Together { layers, .. } => layers.iter().for_each(|l| cameras(l, to)),
                _ => {}
            }
        }
        self.leaving.values().flatten().flat_map(|l| {
            let mut ids = Vec::new();
            cameras(&l.layer, &mut ids);
            let left = l.going.began.saturating_add(l.going.frames);
            ids.into_iter().map(move |id| (id, left))
        })
    }

    pub fn forget(&mut self, frame: u64) {
        self.moving.retain(|_, m| m.part(frame).is_some());
        self.leaving.retain(|_, all| {
            all.retain(|l| l.going.part(frame).is_some());
            !all.is_empty()
        });
    }
}

/// One element as it is drawn, or is to be, in one scene.
struct Known {
    look: Look,
    bounds: [f32; 4],
    /// It is to be seen, and not on its way out.
    stays: bool,
    /// The group it is in, and what is in it.
    group: Option<String>,
    holds: Vec<String>,
    entrance: Option<Entrance>,
    is_text: bool,
}

/// One scene, or an overlay (`None`).
struct Place {
    scene: Option<String>,
    overlay: Option<String>,
    elements: HashMap<String, Known>,
    /// What is in it and in no group, the lowest first.
    layers: Vec<(String, Layer)>,
}

/// What is on the monitors: of anything else nobody sees a change.
#[derive(Debug, Clone, Default)]
pub struct Showing {
    pub items: Vec<String>,
    pub overlays: Vec<String>,
    /// For how many frames the clock of a clip has stood still on each bus.
    pub held: [u64; 2],
    /// `None` while the clock stands: what is changed is there then.
    pub now: Option<u64>,
}

impl Showing {
    /// What is switched on now begins with the next frame.
    pub(crate) fn next(&self) -> crate::clips::Began {
        crate::clips::Began {
            at: self.now.map_or(0, |f| f + 1),
            held: self.held,
        }
    }
}

/// What was drawn before a change ([`PackageIndex::before`]).
pub struct Before {
    frame: u64,
    places: Vec<Place>,
    /// What was asked for, and the videos that were switched on in it.
    pub(crate) showing: Showing,
    pub(crate) on: Vec<crate::clips::On>,
}

impl Before {
    /// Whether asset `id` is in one of them: it is needed for a moment more.
    pub fn shows(&self, id: &str) -> bool {
        fn has(layer: &Layer, id: &str) -> bool {
            match &layer.source {
                LayerSource::Image(a)
                | LayerSource::Video { asset_id: a, .. }
                | LayerSource::Chart { asset_id: a, .. } => a == id,
                LayerSource::Slides { slides, .. } => slides.asset_ids.iter().any(|a| a == id),
                LayerSource::Together { layers, .. } => layers.iter().any(|l| has(l, id)),
                LayerSource::Solid(_) | LayerSource::Text(_) | LayerSource::Live { .. } => false,
            }
        }
        let mut layers = self.places.iter().flat_map(|p| &p.layers);
        layers.any(|(_, l)| has(l, id))
    }

    /// `element` of `scene` was not there: it comes.
    pub(crate) fn without(&mut self, scene: Option<&str>, element: &str) {
        let its = |p: &&mut Place| p.scene.as_deref() == scene;
        for p in self.places.iter_mut().filter(its) {
            p.elements.remove(element);
        }
    }
}

impl PackageIndex {
    /// The scenes that are on a monitor, and those in them.
    pub fn scenes_shown(&self, showing: &Showing) -> Vec<&str> {
        let of = |item: &String| self.item_scene.get(item).map(String::as_str);
        let shown = showing.items.iter().filter_map(of);
        shown.flat_map(|scene| self.scenes_in(scene)).collect()
    }

    /// What is drawn now, before a change.
    pub fn before(&self, showing: &Showing) -> Before {
        let Some(frame) = showing.now else {
            return Before {
                frame: 0,
                places: Vec::new(),
                showing: Showing::default(),
                on: Vec::new(),
            };
        };
        let mut scenes: Vec<&str> = Vec::new();
        for item in &showing.items {
            for scene in self
                .scene_of(item)
                .map(|s| self.scenes_in(s))
                .into_iter()
                .flatten()
            {
                if !scenes.contains(&scene) {
                    scenes.push(scene);
                }
            }
        }
        let at = Some(frame);
        let of_scenes = scenes.into_iter().map(|s| self.place(Some(s), None, at));
        let of_overlays = showing
            .overlays
            .iter()
            .map(|o| self.place(None, Some(o), at));
        Before {
            frame,
            places: of_scenes.chain(of_overlays).collect(),
            showing: showing.clone(),
            on: self.switched_on(showing),
        }
    }

    fn place(&self, scene: Option<&str>, overlay: Option<&str>, at: Option<u64>) -> Place {
        let elements = match (scene, overlay) {
            (Some(s), _) => self.scenes.get(s),
            (_, Some(o)) => self.overlays.get(o),
            _ => None,
        };
        let seen = elements.map_or(Vec::new(), |els| self.seen_here(els, scene, at));
        let mut known = HashMap::new();
        for s in &seen {
            self.note(s, None, at, &mut known);
        }
        let layer = |s: &Seen| Some((s.e.id.clone(), self.layer_for(s, at)?));
        Place {
            scene: scene.map(str::to_string),
            overlay: overlay.map(str::to_string),
            elements: known,
            // Only what was there can leave.
            layers: at.map_or(Vec::new(), |_| seen.iter().filter_map(layer).collect()),
        }
    }

    fn note(
        &self,
        s: &Seen,
        group: Option<&str>,
        at: Option<u64>,
        to: &mut HashMap<String, Known>,
    ) {
        let Some(look) = self.look_at(s.e, s.scene, at).filter(|_| !self.waits(s.e)) else {
            return;
        };
        let is_group = s.e.kind == "group";
        let inside = s.within.iter().filter(|_| is_group);
        let holds: Vec<String> = inside.clone().map(|c| c.e.id.clone()).collect();
        for child in inside {
            self.note(child, Some(&s.e.id), at, to);
        }
        let known = Known {
            look,
            bounds: self.bounds(s, at),
            stays: self.look_at(s.e, s.scene, None).is_some(),
            group: group.map(str::to_string),
            holds,
            entrance: self.entrance_of(s.e, s.scene),
            is_text: s.e.box_fixed_on_air(),
        };
        to.insert(s.e.id.clone(), known);
    }

    /// What is seen of an element: of a group, round what is in it.
    fn bounds(&self, s: &Seen, at: Option<u64>) -> [f32; 4] {
        let Some(Look { rect, .. }) = self.look_at(s.e, s.scene, at) else {
            return crate::scene::FULL_RECT;
        };
        if s.e.kind != "group" || s.within.is_empty() {
            return rect;
        }
        let mut round = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for [x, y, w, h] in s.within.iter().map(|c| self.bounds(c, at)) {
            round = [
                round[0].min(x),
                round[1].min(y),
                round[2].max(x + w),
                round[3].max(y + h),
            ];
        }
        let [x, y, w, h] = rect;
        let [l, t, r, b] = round;
        [x + l * w, y + t * h, (r - l) * w, (b - t) * h]
    }

    /// Begin what a change made since `before` asks for: what is there now and
    /// was not comes, what was there and is not leaves, each as it does; and
    /// what is elsewhere goes there over `glide` frames, or is there. A file
    /// that is not ready is not there yet: it comes when it is.
    pub fn soften(&mut self, before: Before, glide: Option<u64>, rate: u32) {
        if before.places.is_empty() {
            return;
        }
        self.begin(&before);
        let now = before.frame;
        self.moves.forget(now);
        for was in &before.places {
            let is = self.place(was.scene.as_deref(), was.overlay.as_deref(), None);
            let scene = was.scene.as_deref();
            let frames = |n: u64| n.clamp(1, FRAMES_MOST);
            for (id, k) in &is.elements {
                let had = was.elements.get(id);
                let key = key(scene, id);
                let entrance = k.entrance.unwrap_or(Entrance::usual(rate));
                let begin = |from: Look, way: Way, n: u64| Move {
                    from,
                    away: None,
                    way,
                    began: now,
                    frames: frames(n),
                };
                match had {
                    // It is where it was, or on its way there.
                    Some(h) if h.stays => {
                        if let Some(n) = glide.filter(|_| h.look != k.look && h.group == k.group) {
                            self.moves.moving.insert(key, begin(h.look, Way::Over, n));
                        }
                    }
                    // It was leaving: it turns round.
                    Some(h) => {
                        self.moves
                            .moving
                            .insert(key, begin(h.look, Way::In, entrance.frames_in));
                    }
                    // Put together from what was there, or in a group that
                    // comes itself: nothing of it is new.
                    None if k.holds.iter().any(|c| was.elements.contains_key(c)) => {}
                    None if k.comes_with(&is.elements, &was.elements) => {}
                    None => {
                        let left = self.moves.leaving.get(scene.unwrap_or_default());
                        let left = left.into_iter().flatten().find(|l| l.id == *id);
                        let from = match left.and_then(|l| l.going.look(Look::of(&l.layer), now)) {
                            Some(look) => look,
                            None => k.look.away(k.kind(entrance), k.bounds),
                        };
                        if entrance.kind != Kind::Cut {
                            self.moves
                                .moving
                                .insert(key, begin(from, Way::In, entrance.frames_in));
                        }
                    }
                }
            }
            if let Some(left) = self.moves.leaving.get_mut(scene.unwrap_or_default()) {
                left.retain(|l| !is.elements.contains_key(&l.id));
            }
            let declared: HashSet<String> = self.declared_in(was).map(|e| e.id.clone()).collect();
            for (id, k) in &was.elements {
                if is.elements.contains_key(id) || !k.stays {
                    continue;
                }
                let entrance = k.entrance.unwrap_or(Entrance::usual(rate));
                if entrance.kind == Kind::Cut {
                    self.moves.moving.remove(&key(scene, id));
                    continue;
                }
                let going = Move {
                    from: k.look,
                    away: Some(k.look.away(k.kind(entrance), k.bounds)),
                    way: Way::Out,
                    began: now,
                    frames: frames(entrance.frames_out),
                };
                if declared.contains(id) {
                    // Hidden itself, and not only what it is in.
                    let own = self.declared_in(was).find(|e| e.id == *id);
                    if own.is_some_and(|e| self.look_at(e, scene, None).is_none()) {
                        self.moves.moving.insert(key(scene, id), going);
                    }
                    continue;
                }
                // Taken out. What was in a group goes at once, and a group
                // that was taken apart is still there in its pieces.
                self.moves.moving.remove(&key(scene, id));
                let Some(at) = was.layers.iter().position(|(l, _)| l == id) else {
                    continue;
                };
                if k.holds.iter().any(|c| declared.contains(c)) {
                    continue;
                }
                let leaving = Leaving {
                    id: id.clone(),
                    layer: was.layers[at].1.clone(),
                    going,
                    under: was.layers[at + 1..]
                        .iter()
                        .map(|(l, _)| l.clone())
                        .collect(),
                };
                let here = scene.unwrap_or_default().to_string();
                self.moves.leaving.entry(here).or_default().push(leaving);
            }
        }
    }

    fn declared_in(&self, place: &Place) -> impl Iterator<Item = &ElementSpec> {
        let of_scene = place.scene.as_ref().and_then(|s| self.scenes.get(s));
        let of_overlay = place.overlay.as_ref().and_then(|o| self.overlays.get(o));
        of_scene.or(of_overlay).into_iter().flatten()
    }
}

impl Known {
    /// Text is not drawn again at every size.
    fn kind(&self, entrance: Entrance) -> Kind {
        match entrance.kind {
            Kind::Grow if self.is_text => Kind::Fade,
            kind => kind,
        }
    }

    /// Whether a group it is in comes, and brings it.
    fn comes_with(&self, is: &HashMap<String, Known>, was: &HashMap<String, Known>) -> bool {
        let mut group = self.group.as_ref();
        while let Some(id) = group {
            if !was.contains_key(id) {
                return true;
            }
            group = is.get(id).and_then(|g| g.group.as_ref());
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{ChangedScene, ElementPatch};
    use serde_json::{json, Value};

    const RATE: u32 = 30;
    const CORNER: [f32; 4] = [0.7, 0.68, 0.28, 0.28];

    fn camera(id: &str, more: Value) -> Value {
        let mut e = json!({ "id": id, "kind": "camera", "cameraId": id, "z": 0 });
        e.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        e
    }
    fn at([x, y, w, h]: [f32; 4]) -> Value {
        json!({ "transform": { "x": x, "y": y, "w": w, "h": h } })
    }
    /// One item, on the View, showing a scene of these; and a second scene.
    fn show(elements: Vec<Value>) -> PackageIndex {
        let manifest = json!({
            "scenes": [{ "id": "S", "elements": elements }, { "id": "T", "elements": [camera("far", json!({}))] }],
            "rundown": { "id": "r", "items": [
                { "id": "I", "kind": "sceneRef", "sceneRef": "S" }, { "id": "J", "kind": "sceneRef", "sceneRef": "T" }] },
        });
        PackageIndex::build(&manifest, std::path::Path::new("/nowhere"))
    }

    fn change(
        index: &mut PackageIndex,
        now: u64,
        over: Option<u64>,
        how: impl FnOnce(&mut PackageIndex),
    ) {
        let before = index.before(&Showing {
            items: vec!["I".into()],
            overlays: vec!["O".into()],
            now: Some(now),
            ..Showing::default()
        });
        how(index);
        index.soften(before, over, RATE);
    }
    fn set(index: &mut PackageIndex, now: u64, element: &str, patch: Value) {
        let patch = ElementPatch::read(&patch).unwrap();
        change(index, now, None, |i| i.patch_element(element, None, &patch));
    }
    /// The scene is these from here on.
    fn put(index: &mut PackageIndex, now: u64, elements: Vec<Value>) {
        change(index, now, None, |i| {
            i.set_changed_scenes(vec![ChangedScene {
                id: "S".into(),
                elements,
            }])
        });
    }
    /// What is drawn at a frame, the lowest first.
    fn drawn(index: &PackageIndex, frame: u64) -> Vec<(String, Look)> {
        let layers = index.resolve_identified(Some("I"), Some(frame)).into_iter();
        layers.map(|(id, l)| (id.unwrap(), Look::of(&l))).collect()
    }
    fn look(index: &PackageIndex, frame: u64, id: &str) -> Option<Look> {
        drawn(index, frame)
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, l)| l)
    }
    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn what_is_hidden_fades_out_and_what_is_shown_fades_in() {
        let mut index = show(vec![camera("a", json!({ "opacity": 0.8 }))]);
        set(&mut index, 100, "a", json!({ "visible": false }));
        assert_eq!(
            index.resolve(Some("I")).layers.len(),
            0,
            "it is to be gone, and is not heard"
        );
        let alphas: Vec<f32> = (100..109)
            .map(|f| look(&index, f, "a").unwrap().alpha)
            .collect();
        assert!(
            near(alphas[0], 0.8) && near(alphas[3], 0.8 * 2.0 / 3.0),
            "{alphas:?}"
        );
        assert!(alphas.windows(2).all(|w| w[1] < w[0]), "{alphas:?}");
        assert_eq!(look(&index, 109, "a"), None, "0.3 s, and it is gone");

        set(&mut index, 200, "a", json!({ "visible": true }));
        assert_eq!(look(&index, 200, "a").unwrap().alpha, 0.0);
        assert!(near(look(&index, 203, "a").unwrap().alpha, 0.8 / 3.0));
        assert_eq!(look(&index, 209, "a").unwrap().alpha, 0.8);
    }

    #[test]
    fn pressed_again_on_its_way_out_it_turns_round_where_it_is() {
        let mut index = show(vec![camera("a", json!({}))]);
        set(&mut index, 100, "a", json!({ "visible": false }));
        let was = look(&index, 106, "a").unwrap().alpha;
        set(&mut index, 106, "a", json!({ "visible": true }));
        assert_eq!(look(&index, 106, "a").unwrap().alpha, was, "no jump");
        assert!(look(&index, 107, "a").unwrap().alpha > was);
        assert_eq!(look(&index, 115, "a").unwrap().alpha, 1.0);
        // And the other way round.
        set(&mut index, 200, "a", json!({ "visible": false }));
        set(&mut index, 203, "a", json!({ "visible": true }));
        let up = look(&index, 206, "a").unwrap().alpha;
        set(&mut index, 206, "a", json!({ "visible": false }));
        assert_eq!(look(&index, 206, "a").unwrap().alpha, up);
        assert_eq!(look(&index, 215, "a"), None);
    }

    #[test]
    fn a_slide_is_over_the_nearest_edge_and_back() {
        let slide = json!({ "entrance": { "kind": "slide", "durationFrames": 10 } });
        for (rect, away) in [
            (CORNER, [1.0, 0.68]),
            ([0.02, 0.04, 0.28, 0.28], [-0.28, 0.04]),
            ([0.3, 0.02, 0.4, 0.2], [0.3, -0.2]),
            ([0.3, 0.78, 0.4, 0.2], [0.3, 1.0]),
            ([0.0, 0.0, 1.0, 1.0], [1.0, 0.0]),
        ] {
            let mut element = camera("a", at(rect));
            element
                .as_object_mut()
                .unwrap()
                .extend(slide.as_object().unwrap().clone());
            let mut index = show(vec![element]);
            set(&mut index, 100, "a", json!({ "visible": false }));
            let xs: Vec<Look> = (100..110).map(|f| look(&index, f, "a").unwrap()).collect();
            assert!(
                xs.iter().all(|l| l.alpha == 1.0),
                "it slides, and is all there"
            );
            assert_eq!(xs[0].rect, rect);
            let end = xs[9].rect;
            assert!(
                (end[0] - away[0]).abs() < 0.3 && (end[1] - away[1]).abs() < 0.3,
                "{rect:?} goes to {away:?}: {end:?}"
            );
            assert_eq!(look(&index, 110, "a"), None);
            set(&mut index, 200, "a", json!({ "visible": true }));
            let start = look(&index, 200, "a").unwrap().rect;
            assert!(
                near(start[0], away[0]) && near(start[1], away[1]),
                "{start:?}"
            );
            assert_eq!(look(&index, 210, "a").unwrap().rect, rect);
        }
    }

    #[test]
    fn it_grows_out_of_its_middle_but_text_fades() {
        let grow = json!({ "entrance": { "kind": "grow", "durationFrames": 10 } });
        let mut element = camera("a", at(CORNER));
        element
            .as_object_mut()
            .unwrap()
            .extend(grow.as_object().unwrap().clone());
        let clock = json!({ "id": "t", "kind": "clock", "z": 1, "clock": { "mode": "wall", "format": "HH:mm" }, "entrance": grow["entrance"] });
        let mut index = show(vec![element, clock]);
        for (now, visible) in [(100, false), (200, true)] {
            for id in ["a", "t"] {
                set(&mut index, now, id, json!({ "visible": visible }));
            }
        }
        let start = look(&index, 200, "a").unwrap();
        assert!(
            near(start.rect[0], 0.84) && near(start.rect[1], 0.82) && start.rect[2] == 0.0,
            "{start:?}"
        );
        assert_eq!(start.alpha, 1.0);
        let text = look(&index, 200, "t").unwrap();
        assert_eq!((text.alpha, text.rect[2]), (0.0, 1.0));
    }

    #[test]
    fn a_cut_is_a_cut_and_the_operators_word_is_over_the_shows() {
        let mut index = show(vec![
            camera("a", json!({ "entrance": { "kind": "cut" } })),
            camera(
                "b",
                json!({ "enterAnimation": { "durationFrames": 4 }, "exitAnimation": { "durationFrames": 20 } }),
            ),
        ]);
        set(&mut index, 100, "a", json!({ "visible": false }));
        assert_eq!(look(&index, 100, "a"), None);
        set(&mut index, 101, "a", json!({ "visible": true }));
        assert_eq!(look(&index, 101, "a").unwrap().alpha, 1.0);
        set(
            &mut index,
            102,
            "a",
            json!({ "entrance": { "kind": "fade", "durationFrames": 2 } }),
        );
        assert_eq!(
            look(&index, 102, "a").unwrap().alpha,
            1.0,
            "that alone moves nothing"
        );
        set(&mut index, 103, "a", json!({ "visible": false }));
        assert_eq!(look(&index, 104, "a").unwrap().alpha, 0.5);
        // As the show declares its animations.
        set(&mut index, 200, "b", json!({ "visible": false }));
        assert!(look(&index, 219, "b").is_some());
        assert_eq!(look(&index, 220, "b"), None);
        set(&mut index, 300, "b", json!({ "visible": true }));
        assert_eq!(look(&index, 304, "b").unwrap().alpha, 1.0);
    }

    #[test]
    fn a_place_pressed_is_gone_to_and_a_hand_is_followed_at_once() {
        let mut index = show(vec![camera("a", json!({}))]);
        let corner = ElementPatch::read(
            &json!({ "transform": { "x": 0.7, "y": 0.68, "w": 0.28, "h": 0.28 } }),
        )
        .unwrap();
        change(&mut index, 100, Some(10), |i| {
            i.patch_element("a", None, &corner)
        });
        let xs: Vec<f32> = (100..=110)
            .map(|f| look(&index, f, "a").unwrap().rect[0])
            .collect();
        assert_eq!((xs[0], xs[10]), (0.0, 0.7));
        assert!(
            near(xs[5], 0.35) && xs.windows(2).all(|w| w[1] > w[0]),
            "{xs:?}"
        );
        set(
            &mut index,
            200,
            "a",
            json!({ "transform": { "x": 0.1, "w": 0.5, "h": 0.5 } }),
        );
        assert_eq!(look(&index, 200, "a").unwrap().rect[0], 0.1);
        // Taken in the hand on its way, it is still on its way to the hand.
        change(&mut index, 300, Some(10), |i| {
            i.patch_element("a", None, &corner)
        });
        set(
            &mut index,
            305,
            "a",
            json!({ "transform": { "x": 0.0, "w": 0.5, "h": 0.5 } }),
        );
        assert_eq!(look(&index, 310, "a").unwrap().rect[0], 0.0);
    }

    #[test]
    fn what_is_put_in_comes_and_what_is_taken_out_goes_under_what_was_over_it() {
        let (a, b, c) = (
            camera("a", json!({})),
            camera("b", at(CORNER)),
            camera("c", at(CORNER)),
        );
        let mut index = show(vec![a.clone(), b.clone()]);
        put(&mut index, 100, vec![a.clone(), b.clone(), c.clone()]);
        assert_eq!(look(&index, 100, "c").unwrap().alpha, 0.0);
        assert_eq!(look(&index, 109, "c").unwrap().alpha, 1.0);
        assert_eq!(
            look(&index, 100, "a").unwrap().alpha,
            1.0,
            "the others stay as they are"
        );

        put(&mut index, 200, vec![a.clone(), c.clone()]);
        assert_eq!(index.resolve(Some("I")).layers.len(), 2);
        let ids = |i: &PackageIndex, f| {
            drawn(i, f)
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&index, 203), ["a", "b", "c"]);
        let half = look(&index, 203, "b").unwrap().alpha;
        // Taken back before it is gone.
        put(&mut index, 203, vec![a.clone(), b.clone(), c.clone()]);
        assert_eq!(ids(&index, 203), ["a", "b", "c"], "once");
        assert_eq!(look(&index, 203, "b").unwrap().alpha, half);
        assert_eq!(look(&index, 212, "b").unwrap().alpha, 1.0);
        put(&mut index, 300, vec![a]);
        assert_eq!(ids(&index, 309), ["a"]);
    }

    #[test]
    fn what_is_put_together_or_taken_apart_does_not_blink() {
        let (a, b) = (camera("a", json!({})), camera("b", at(CORNER)));
        let group =
            |id: &str, of: &[&str]| json!({ "id": id, "kind": "group", "z": 0, "children": of });
        let mut index = show(vec![a.clone(), b.clone()]);
        let seen = |i: &PackageIndex, f| {
            drawn(i, f)
                .iter()
                .map(|(id, l)| (id.clone(), l.alpha))
                .collect::<Vec<_>>()
        };
        put(
            &mut index,
            100,
            vec![a.clone(), b.clone(), group("g", &["a", "b"])],
        );
        assert_eq!(seen(&index, 100), [("g".to_string(), 1.0)]);
        put(&mut index, 200, vec![a.clone(), b.clone()]);
        assert_eq!(
            seen(&index, 200),
            [("a".to_string(), 1.0), ("b".to_string(), 1.0)]
        );
        // A whole group that is new comes as one thing.
        put(&mut index, 300, vec![]);
        put(
            &mut index,
            400,
            vec![a.clone(), b.clone(), group("g", &["a", "b"])],
        );
        let layers = index.resolve_at(Some("I"), Some(400)).layers;
        let LayerSource::Together { layers: inside, .. } = &layers[0].source else {
            panic!("{layers:?}")
        };
        assert_eq!((layers[0].opacity, inside[0].opacity), (0.0, 1.0));
        // And goes as one.
        put(&mut index, 500, vec![]);
        assert_eq!(seen(&index, 500), [("g".to_string(), 1.0)]);
        assert_eq!(seen(&index, 509), []);
    }

    #[test]
    fn a_group_slides_by_what_is_seen_of_it() {
        let mut index = show(vec![
            camera("a", at(CORNER)),
            json!({ "id": "g", "kind": "group", "z": 0, "children": ["a"], "entrance": { "kind": "slide", "durationFrames": 10 } }),
        ]);
        set(&mut index, 100, "g", json!({ "visible": false }));
        set(&mut index, 200, "g", json!({ "visible": true }));
        let start = look(&index, 200, "g").unwrap().rect;
        assert!(
            near(start[0], 0.3) && near(start[1], 0.0),
            "as far as the camera in it needs: {start:?}"
        );
    }

    #[test]
    fn a_file_comes_when_it_is_ready() {
        let mut index = show(vec![]);
        index.add_media("clip-1", crate::media::MediaKind::Video);
        let file = json!({ "id": "file", "kind": "clip", "assetId": "clip-1", "z": 0 });
        put(&mut index, 100, vec![file]);
        assert_eq!(
            look(&index, 100, "file").unwrap().alpha,
            1.0,
            "it has no picture: nothing to bring in"
        );
        change(&mut index, 200, None, |i| {
            i.place_media("clip-1", CORNER, false)
        });
        assert_eq!(look(&index, 200, "file").unwrap().alpha, 0.0);
        assert_eq!(look(&index, 209, "file").unwrap().alpha, 1.0);
    }

    #[test]
    fn a_frames_box_is_not_cut_to_its_picture() {
        let mut index = show(vec![]);
        index.add_media("clip-1", crate::media::MediaKind::Video);
        let file = |id: &str, frame| {
            json!({ "id": id, "kind": "clip", "assetId": "clip-1", "z": 0, "frame": frame,
                    "transform": { "x": 0.5, "y": 0.0, "w": 0.5, "h": 0.5 } })
        };
        let files = vec![
            file("bare", json!({})),
            file("framed", json!({ "opacity": 1.0 })),
        ];
        put(&mut index, 100, files);
        index.place_media("clip-1", [0.25, 0.0, 0.5, 1.0], false);
        let rect = |id| look(&index, 200, id).unwrap().rect;
        assert_eq!(rect("bare"), [0.625, 0.0, 0.25, 0.5]);
        assert_eq!(rect("framed"), [0.5, 0.0, 0.5, 0.5]);
    }

    /// What is behind somebody (row 86): nothing of its place is left.
    #[test]
    fn a_picture_that_fills_covers_its_place() {
        let mut index = show(vec![]);
        index.add_media("clip-1", crate::media::MediaKind::Video);
        let file = |id: &str, fill: bool| json!({ "id": id, "kind": "clip", "assetId": "clip-1", "z": 0, "fill": fill });
        put(
            &mut index,
            100,
            vec![file("whole", false), file("fills", true)],
        );
        // Half as wide as the View; then half as high.
        for (shape, covers) in [
            ([0.25, 0.0, 0.5, 1.0], [0.0, -0.5, 1.0, 2.0]),
            ([0.0, 0.25, 1.0, 0.5], [-0.5, 0.0, 2.0, 1.0]),
        ] {
            index.place_media("clip-1", shape, false);
            let rect = |id| look(&index, 200, id).unwrap().rect;
            assert_eq!([rect("whole"), rect("fills")], [shape, covers]);
        }
    }

    #[test]
    fn a_camera_that_leaves_runs_until_it_has_left() {
        let group = json!({ "id": "g", "kind": "group", "z": 0, "children": ["new"] });
        let mut index = show(vec![camera("own", json!({}))]);
        put(
            &mut index,
            100,
            vec![camera("own", json!({})), camera("new", json!({})), group],
        );
        assert_eq!(index.camera_ids(), ["far", "new", "own"]);
        put(&mut index, 200, vec![]);
        assert_eq!(index.camera_ids(), ["far", "new", "own"]);
        assert_eq!(
            index.camera_leaves_until(),
            Some(209),
            "the package's own runs on"
        );
        index.forget_what_left(Some(208));
        assert_eq!(index.camera_leaves_until(), Some(209));
        index.forget_what_left(Some(209));
        assert_eq!(
            (index.camera_leaves_until(), index.camera_ids()),
            (None, vec!["far".into(), "own".into()])
        );
    }

    #[test]
    fn when_the_clock_stops_nothing_is_on_its_way_any_more() {
        let mut index = show(vec![camera("new", json!({})), camera("a", json!({}))]);
        put(&mut index, 100, vec![camera("a", json!({}))]);
        set(&mut index, 101, "a", json!({ "visible": false }));
        index.forget_what_left(None);
        assert_eq!(index.camera_leaves_until(), None);
        assert_eq!(drawn(&index, 102), []);
    }

    #[test]
    fn nothing_goes_anywhere_while_the_clock_stands() {
        let mut index = show(vec![camera("a", json!({}))]);
        let before = index.before(&Showing {
            items: vec!["I".into()],
            ..Showing::default()
        });
        index.patch_element(
            "a",
            None,
            &ElementPatch::read(&json!({ "visible": false })).unwrap(),
        );
        index.soften(before, None, RATE);
        assert_eq!(look(&index, 0, "a"), None);
    }

    #[test]
    fn nobody_sees_a_change_of_a_scene_that_is_on_no_monitor() {
        let mut index = show(vec![camera("a", json!({}))]);
        set(&mut index, 100, "far", json!({ "visible": false }));
        assert_eq!(index.resolve_at(Some("J"), Some(100)).layers.len(), 0);
        assert!(index.moves.moving.is_empty());
    }

    #[test]
    fn a_show_that_starts_again_finds_everything_where_it_is_to_be() {
        let mut index = show(vec![camera("a", json!({}))]);
        set(&mut index, 5000, "a", json!({ "visible": false }));
        assert!(
            look(&index, 4999, "a").is_some(),
            "a frame that was being drawn"
        );
        assert_eq!(look(&index, 3, "a"), None);
    }

    #[test]
    fn a_bad_one_is_refused_and_says_why() {
        for (v, why) in [
            (json!("fade"), "not an object"),
            (
                json!({ "kind": "spin", "durationFrames": 9 }),
                "not cut, fade, slide or grow",
            ),
            (json!({ "kind": "fade" }), "durationFrames"),
            (
                json!({ "kind": "fade", "durationFrames": 0 }),
                "durationFrames",
            ),
            (
                json!({ "kind": "fade", "durationFrames": 601 }),
                "durationFrames",
            ),
            (
                json!({ "kind": "fade", "durationFrames": 9, "from": "left" }),
                "names `from`",
            ),
        ] {
            let said = Entrance::read(&v).unwrap_err();
            assert!(said.contains(why), "{v}: {said}");
        }
        assert_eq!(Entrance::usual(30).frames_in, 9);
        assert_eq!(Entrance::usual(60).frames_out, 18);
    }
}
