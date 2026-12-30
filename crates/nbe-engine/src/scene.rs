//! Scene resolution (Prompt 04 Step 1): show state → pixels.
//!
//! The chain is `view_item` / `preview_item` → rundown Item → Scene → Elements
//! → layers. Everything here is CPU-side and allocation-light; the GPU side
//! (`render.rs`) turns a `ResolvedScene` into draws.
//!
//! Decoding happens here, at `show.load` time, never in the render loop
//! (SPEC §7.13).

use crate::clips::{AtEnd, Began, Play};
use crate::effects::{Effects, Named};
use crate::entrance::{Entrance, Look};
use crate::frame::{Frame, Framed, Named as FrameNamed};
use crate::key::Key;
use nbe_core::scene_graph::DEEPEST;
use std::collections::HashMap;

/// A decoded, ready-to-upload image.
#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    /// Laid out as [`crate::decode::Layout::Rgba8`] is: each colour with its
    /// transparency in it.
    pub rgba: Vec<u8>,
}

impl From<image::RgbaImage> for DecodedImage {
    fn from(image: image::RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        let mut rgba = image.into_raw();
        crate::decode::premultiply(rgba.as_chunks_mut::<4>().0);
        Self {
            width,
            height,
            rgba,
        }
    }
}

/// Why [`DecodedImage::read_within`] gave none.
#[derive(Debug)]
pub enum ReadImageError {
    File(std::io::Error),
    NotAnImage,
    TooLarge,
}

impl DecodedImage {
    /// A generated slate: the engine can always show something, even with no
    /// usable asset on disk (SPEC §7.14 — the fallback is never a disk read at
    /// trigger time, and never nothing).
    pub fn generated_slate(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let mut px = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..(width * height) {
            px.extend_from_slice(&rgba);
        }
        Self {
            width,
            height,
            rgba: px,
        }
    }

    /// Decode an image file no side of which is longer than `largest`: its
    /// header is read first, and nothing larger is ever decoded.
    pub fn read_within(file: &std::path::Path, largest: u32) -> Result<Self, ReadImageError> {
        let open = || -> Result<_, ReadImageError> {
            image::ImageReader::open(file)
                .and_then(image::ImageReader::with_guessed_format)
                .map_err(ReadImageError::File)
        };
        let (w, h) = open()?
            .into_dimensions()
            .map_err(|_| ReadImageError::NotAnImage)?;
        if w.max(h) > largest {
            return Err(ReadImageError::TooLarge);
        }
        let mut reader = open()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(largest);
        limits.max_image_height = Some(largest);
        reader.limits(limits);
        let rgba = reader
            .decode()
            .map_err(|_| ReadImageError::NotAnImage)?
            .to_rgba8();
        Ok(rgba.into())
    }

    /// Decode image bytes. Returns None when the bytes are not a usable image
    /// — the caller substitutes a generated slate and logs.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let img = image::load_from_memory(bytes).ok()?;
        Some(img.to_rgba8().into())
    }
}

/// What a single element contributes to a frame.
#[derive(Debug, Clone, PartialEq)]
pub enum LayerSource {
    /// A solid fill (`graphic` elements carrying `fields.color`).
    Solid([f32; 4]),
    /// A decoded image, addressed by asset id.
    Image(String),
    /// A decoded video asset, addressed by asset id. Which frame is shown is
    /// a function of the master clock, resolved by the render loop
    /// (SPEC §12.1) — the layer only names the source.
    Video {
        asset_id: String,
        /// Whether the element loops (`videoLoop`) or plays once (`clip`).
        looping: bool,
        /// Which showing of it this is, and what it does at its end.
        play: Play,
    },
    /// Shaped text, addressed by the element that declares it.
    ///
    /// Like [`LayerSource::Video`], this only *names* what to draw: the content
    /// a clock shows is a function of the master clock and a ticker's scroll
    /// offset is a function of the master frame, and both are resolved by the
    /// render loop at draw time (§12.1's discipline, the same one
    /// `overlay_alpha` follows). Resolution here stays pure — no shaping, no
    /// I/O, nothing that could not run twice with the same answer.
    Text(TextLayer),
    /// A live source's newest frame (`camera` elements: `camera:<cameraId>`).
    /// Drawn from the source's upload ring (`live.rs`); a source with nothing
    /// uploaded draws nothing, and its loss on the View engages the slate.
    Live { source_id: String },
    /// A slideshow (v0.4.46 row 62), addressed by the scene and the element it
    /// is of: which of its pictures shows is where that showing of it is
    /// ([`crate::slides::Walks`]), and the render loop asks. `slides` names
    /// only pictures there are.
    Slides {
        scene: Option<String>,
        element_id: String,
        slides: crate::slides::Slides,
    },
    /// The lines of a file of numbers (§7.20, v0.4.46 row 70), addressed by
    /// its asset, and how they are shown now.
    Chart {
        asset_id: String,
        data: crate::chart::Data,
        seen: crate::chart::Seen,
    },
    /// Pictures that are drawn together first and shown as one (v0.4.46 row
    /// 60): those of another scene (§7.7), or a group of this one's (§7.6).
    Together {
        scene: Option<String>,
        layers: Vec<Layer>,
    },
}

/// What a text element draws, before the clock is consulted.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLayer {
    pub element_id: String,
    pub content: TextContent,
    pub color: [f32; 4],
    /// The backing fill drawn in the element's box under the text, RGBA with
    /// the opacity in alpha (`fields.backingColor`, `fields.backingOpacity`;
    /// [`backing_of`]). `None`: bare text, as before.
    pub backing: Option<[f32; 4]>,
    /// How far the text sits inside its box, in View pixels, on every side:
    /// `fields.backingPadding` when the text has a backing, else 0
    /// ([`text_inset_px`]). The backing still fills the whole box.
    pub text_inset_px: f32,
    /// Font asset ids, resolved from the element's template (§6.5's
    /// `fontAssetIds`). Empty means the package named no face, and the render
    /// loop draws nothing rather than reaching for a system one.
    pub font_asset_ids: Vec<String>,
    /// A ticker scrolls; a lower third does not.
    pub scroll: bool,
    /// Pixels per master frame. §6.5: scroll position is a pure function of
    /// `(masterFrame, speedPxPerFrame)`.
    pub speed_px_per_frame: f32,
    /// Text a command put on air at runtime (`graphic.show`/`update`,
    /// `breaking.show`). Its raster is shaped and uploaded off the render
    /// thread before the command is acknowledged ([`crate::text_prep`]); the
    /// render loop only looks it up and never shapes it. A miss draws nothing
    /// for that frame and is counted, rather than shaping on the frame path.
    pub prepared_only: bool,
}

/// The two kinds of text content: one fixed until someone edits it, one a
/// function of the clock.
#[derive(Debug, Clone, PartialEq)]
pub enum TextContent {
    /// Fixed until a `graphic.update` changes it.
    Static(String),
    /// A clock face (§16.13). The string is derived per frame from the master
    /// clock, but it only *changes* about once a second, which is what keeps
    /// re-shaping off the frame path.
    Clock(ClockSpec),
}

/// `ClockConfig` as the engine reads it (§16.13).
#[derive(Debug, Clone, PartialEq)]
pub struct ClockSpec {
    /// `wall` reads the host clock; `showElapsed` reads the master clock and
    /// never wall time (§11).
    pub show_elapsed: bool,
    pub format: String,
    pub blink_colon: bool,
}

/// One composited element, already ordered and resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub source: LayerSource,
    /// Normalized destination rect (x, y, w, h) in 0..1 of the target.
    pub rect: [f32; 4],
    /// The part of its picture that is shown in there (v0.4.46 row 58),
    /// `[u, v, w, h]` in 0..1 of the picture; text has none.
    pub crop: [f32; 4],
    /// The wall that is taken out of it (§7.11, v0.4.46 row 57).
    pub key: Option<Key>,
    /// Its colours and its edges (§7.18, v0.4.46 row 66).
    pub effects: Effects,
    pub opacity: f32,
    pub z: i64,
    /// The frame it is gone again on the View, counted from its clock's `t0`
    /// (v0.4.46 row 34, [`crate::graphics::still_up`]); `None`: it stays.
    pub out_after: Option<u64>,
    /// The frame round it (§7.19, v0.4.46 row 69): `rect` is all of the box
    /// then, and `source` is in its place in there.
    pub frame: Option<Framed>,
}

/// The resolved contents of one bus at one master-clock frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedScene {
    pub layers: Vec<Layer>,
}

impl ResolvedScene {
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// Every picture in it, also those that are drawn together first, each
    /// with where it is in the frame.
    pub fn pictures(&self) -> Vec<(&Layer, [f32; 4])> {
        fn add<'a>(layers: &'a [Layer], place: Place, out: &mut Vec<(&'a Layer, [f32; 4])>) {
            for l in layers {
                let inside = l.frame.as_ref().map(|f| f.shape.plan.picture);
                let rect = place.of(inside.map_or(l.rect, |p| crate::frame::part_of(l.rect, p)));
                match &l.source {
                    LayerSource::Together { layers, .. } => {
                        add(layers, Place { rect, crop: l.crop }, out);
                    }
                    _ => out.push((l, rect)),
                }
            }
        }
        let mut out = Vec::new();
        let (rect, crop) = (FULL_RECT, FULL_RECT);
        add(&self.layers, Place { rect, crop }, &mut out);
        out
    }
}

/// Where a picture is that others are in, and which part of it is shown.
#[derive(Clone, Copy)]
struct Place {
    rect: [f32; 4],
    crop: [f32; 4],
}

impl Place {
    /// Where `r` of the picture is in the frame.
    fn of(self, r: [f32; 4]) -> [f32; 4] {
        let ([x, y, w, h], [u, v, cw, ch]) = (self.rect, self.crop);
        let (sx, sy) = (w / cw, h / ch);
        [
            x + (r[0] - u) * sx,
            y + (r[1] - v) * sy,
            r[2] * sx,
            r[3] * sy,
        ]
    }
}

/// An element on screen, the scene it is of (`None`: an overlay's), and what
/// is drawn in it: a group's, or another scene's.
pub(crate) struct Seen<'a> {
    pub(crate) e: &'a ElementSpec,
    pub(crate) scene: Option<&'a str>,
    pub(crate) within: Vec<Seen<'a>>,
}

/// An item the operator added to the show (v0.4.46 row 30): its id, the
/// package's item it is a copy of, and its scene.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddedItem {
    pub id: String,
    pub of: Option<String>,
    #[serde(rename = "sceneRef")]
    pub scene: Option<String>,
}

/// A scene that is not as the package has it (v0.4.46 row 37): what is in it,
/// each element as a manifest declares one, the lowest first.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangedScene {
    pub id: String,
    pub elements: Vec<serde_json::Value>,
}

/// One of those, as the index holds it.
#[derive(Debug)]
struct Changed {
    /// As given: a file's picture is not fitted into its box yet.
    elements: Vec<ElementSpec>,
    /// What the scene is without the change; `None` for one of the operator's.
    written: Option<Vec<ElementSpec>>,
}

/// The slice of the manifest the renderer needs, indexed at `show.load`.
#[derive(Debug, Default)]
pub struct PackageIndex {
    /// item id → scene id (for `sceneRef` items).
    pub item_scene: HashMap<String, String>,
    /// item id → item kind (`slate` renders a generated scene).
    pub item_kind: HashMap<String, String>,
    /// item id → `audioPolicy` (SPEC §17: `clip` | `bed` | `mute`, default
    /// `clip`). The manifest states what an item's audio should do; the
    /// resolution below obeys it rather than inferring it.
    pub item_audio_policy: HashMap<String, String>,
    /// item id → its captions (`Item.captions`, v0.4.42 row 4), for items
    /// that declare any.
    pub item_captions: HashMap<String, crate::record::captions::ItemCaptions>,
    /// The items above that the operator added to the show (v0.4.46 row 30),
    /// by id: the rest are the package's own.
    added_items: std::collections::HashSet<String>,
    /// The scenes above that are files put into the running show (row 36), and
    /// the assets below that were found for missing ones (row 44).
    added_media: std::collections::HashSet<String>,
    /// The assets the package was loaded without (v0.4.46 row 44), each with
    /// the kind it is declared to be.
    missing: HashMap<String, String>,
    /// Those of them that were found and are taken back: what is still kept of
    /// one is for its picture to leave the air with (row 65).
    taken_back: std::collections::HashSet<String>,
    /// The scenes that are not as written (v0.4.46 row 37), by id.
    changed_scenes: HashMap<String, Changed>,
    /// Each ready file's picture in the whole View, and whether it has sound.
    media_shapes: HashMap<String, ([f32; 4], bool)>,
    /// item id → the graphics the operator gave it (v0.4.46 row 34), drawn
    /// over its scene, in the order given.
    pub item_graphics: HashMap<String, Vec<crate::graphics::RuntimeGraphic>>,
    /// scene id → elements, already sorted low-z to high-z.
    pub scenes: HashMap<String, Vec<ElementSpec>>,
    /// overlay id → elements, already sorted low-z to high-z (§7.10). Same
    /// `ElementSpec` shape as scenes: the overlay level composites the same
    /// elements the transition composites, only per its own on-air set.
    pub overlays: HashMap<String, Vec<ElementSpec>>,
    /// overlay id → enter-animation duration in frames, read off the elements'
    /// declared `enterAnimation` at index time. The bound is the maximum across
    /// the overlay's elements; 1 when nothing is declared (a show lands at the
    /// next frame boundary and is complete on it).
    pub overlay_enter_frames: HashMap<String, u64>,
    /// overlay id → exit-animation duration in frames, same derivation.
    pub overlay_exit_frames: HashMap<String, u64>,
    /// asset id → packaged font bytes, read at index time (§6.5, assumption 11).
    pub fonts: HashMap<String, Vec<u8>>,
    /// Font asset ids in declaration order, so the first declared face is the
    /// one a template that names none falls back to.
    pub font_order: Vec<String>,
    /// template id → the packaged font asset ids it names (§6.5 `fontAssetIds`).
    ///
    /// Resolved at index time so `layer_for` stays pure. A template absent from
    /// this map, or present with an empty list, names no face — and an element
    /// using it draws no text, because assumption 11 forbids reaching for a
    /// host-system font when the package supplied none.
    pub template_fonts: HashMap<String, Vec<String>>,
    /// template id → its §6.5 class (`lowerThirdHeadline`, `lowerThirdName`,
    /// `breakingBanner`, `ticker`, `generic`), for the runtime graphics a
    /// `graphic.show` or `breaking.show` puts on air ([`crate::graphics`]).
    pub template_kind: HashMap<String, String>,
    /// Template ids in declaration order, so "the package's breaking template"
    /// is the first one declared and not whichever a hash map yields.
    pub template_order: Vec<String>,
    /// asset id → decoded image, for `image`-kind assets only.
    pub images: HashMap<String, DecodedImage>,
    /// asset id → its numbers, for `chart`-kind assets only (§7.20).
    pub charts: HashMap<String, crate::chart::Data>,
    /// asset id → kind, so video references can be skipped by scope, not error.
    pub asset_kind: HashMap<String, String>,
    /// The manifest's requested quality profile (SPEC §10.1.1).
    pub requested_quality: Option<nbe_protocol::QualityProfile>,
    /// asset id → source path, for assets decoded after indexing (video).
    pub asset_source: HashMap<String, String>,
    /// asset id → declared `loop.periodFrames` (SPEC §12.9: the manifest's
    /// declaration takes precedence over the decoded frame count).
    pub declared_loop_period: HashMap<String, u32>,
    /// asset id → declared `loop.vramBudgetMib` (SPEC §12.4/§12.5).
    ///
    /// The engine ignored this entirely and planned every loop against a
    /// hardcoded 1024 MiB, so a package asking for a small cache got a large
    /// one and preflight's residency answer did not match the engine's.
    pub declared_vram_budget_mib: HashMap<String, u32>,
    /// The house rate the manifest declares (`show.video.frameRate`).
    ///
    /// Carried so the engine can check it against the rate it is actually
    /// running. Nothing reconciled the two before: the engine takes its rate
    /// from `NBE_HOUSE_RATE` (default 30) and never looked at the manifest, so
    /// a 25 fps package loaded without that variable mapped every
    /// non-house-rate asset against 30 and no path detected it.
    pub declared_house_rate: Option<u32>,
    /// `show.audio.truePeakDbtp`: the master limiter's ceiling while this show
    /// is loaded (SPEC §8.2's note, v0.4.8 row 14). `None` when the manifest
    /// does not say, and the spec default applies.
    pub declared_true_peak_dbtp: Option<f64>,
    /// `show.audio.compressor` (SPEC §8.2 #1, U6): `None` when the manifest
    /// does not say, and `gentle` applies.
    pub declared_compressor: Option<serde_json::Value>,
    /// `show.audio.loudnessProfile` (v0.4.39): `None` means the default,
    /// streaming-16. (`loudnessTargetLufs` is the asset level; the auto-level
    /// no longer reads it.)
    pub declared_loudness_profile: Option<String>,
    /// `show.audio.loudnessTargetOverrideLufs` (v0.4.39): the operator's
    /// override, read at load only.
    pub declared_loudness_target_override_lufs: Option<f64>,
    /// `show.audio.autoLevel` (SPEC §8.2 #3, U7): `None` means on.
    pub declared_auto_level: Option<bool>,
    /// What `element.toggle` and `element.set` changed on air (SPEC v0.4.44
    /// row 5). Keyed by element id for a change to every element with the
    /// id, or by `<scene>/<element>` ([`scene_patch_key`]) for one scene's
    /// own (v0.4.46 row 22). Empty at every load: a new show starts as its
    /// manifest declares it. Read through [`Self::patch_of`], never beside it.
    pub element_patches: HashMap<String, ElementPatch>,
    /// By scene and element, as a scene's own change is: when each video was
    /// switched on in a scene that was on already (v0.4.46 row 84). An
    /// overlay's has no scene.
    pub(crate) began: HashMap<String, Began>,
    /// How many samples the pictures of each clip last.
    pub periods: HashMap<String, u64>,
    /// What a change set on its way ([`crate::entrance`], v0.4.46 row 65).
    pub(crate) moves: crate::entrance::Moves,
}

/// The key of one scene's own change to an element (v0.4.46 row 22). No id
/// can hold a `/` (the manifest's `Id` pattern), so it never meets an element
/// id, and the control plane builds the same key.
pub fn scene_patch_key(scene_id: &str, element_id: &str) -> String {
    format!("{scene_id}/{element_id}")
}

/// An on-air change to a declared element (`element.toggle`, `element.set`;
/// SPEC v0.4.44 row 5). Each field present replaces the element's declared
/// value until the next load; an absent field leaves it. Unscoped, it applies
/// to every element with the id, in every scene and overlay that declares
/// one; scoped to a scene (v0.4.46 row 22), to that scene's element only.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ElementPatch {
    pub visible: Option<bool>,
    pub opacity: Option<f32>,
    /// The element's whole box, from a `transform` whose absent keys take
    /// the manifest's defaults, as a declared one's do ([`rect_of`]).
    pub rect: Option<[f32; 4]>,
    /// The part of its picture that is shown (`crop`).
    pub crop: Option<[f32; 4]>,
    /// The whole of its `chromaKey`; `Some(None)` is none.
    pub key: Option<Option<Key>>,
    /// Those of its `effects` that were changed.
    pub effects: Named,
    /// What was changed of its `frame` (v0.4.46 row 69).
    pub frame: FrameNamed,
    /// What was changed of how its `chart` is shown (v0.4.46 row 70).
    pub chart: crate::chart::Named,
    /// How it comes and goes (v0.4.46 row 65).
    pub entrance: Option<Entrance>,
    /// How loud its own sound is, and whether it is on (v0.4.46 row 67).
    pub sound: Sound,
    /// What a clip does after its last picture (v0.4.46 row 84).
    pub at_end: Option<AtEnd>,
}

/// What a change says of an element's own sound, each part by itself.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sound {
    pub gain_db: Option<f32>,
    pub muted: Option<bool>,
}

impl Sound {
    /// Read `audio` as `element.set` has it.
    fn read(v: &serde_json::Value) -> Result<Self, String> {
        let mut out = Self::default();
        for (name, value) in v.as_object().ok_or("audio is not an object")? {
            match name.as_str() {
                "muted" => {
                    let muted = value.as_bool().ok_or("audio.muted is not true or false")?;
                    out.muted = Some(muted);
                }
                "gainDb" => {
                    let db = value.as_f64().filter(|v| (-60.0..=12.0).contains(v));
                    let db = db.ok_or("audio.gainDb is not a number from -60 to 12")?;
                    out.gain_db = Some(db as f32);
                }
                other => return Err(format!("audio names `{other}`")),
            }
        }
        Ok(out)
    }
}

/// A patch that cannot apply: the code it is refused with, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchRefusal {
    pub code: &'static str,
    pub reason: String,
}

impl ElementPatch {
    /// Read a patch as the control plane sends one: `{ visible?, opacity?,
    /// transform?, crop?, chromaKey?, effects?, entrance?, audio?, frame?, chart?,
    /// atEnd? }`: the
    /// box and the part of the picture in it are two, so that a move leaves
    /// the part as it is.
    pub fn read(v: &serde_json::Value) -> Result<Self, PatchRefusal> {
        let bad = |reason: String| PatchRefusal {
            code: "E_BAD_PAYLOAD",
            reason,
        };
        let Some(fields) = v.as_object() else {
            return Err(bad("the patch is not an object".into()));
        };
        let mut patch = ElementPatch::default();
        for (key, value) in fields {
            match key.as_str() {
                "visible" => {
                    patch.visible = Some(
                        value
                            .as_bool()
                            .ok_or_else(|| bad("visible is not a boolean".into()))?,
                    )
                }
                "opacity" => {
                    let o = value
                        .as_f64()
                        .filter(|o| (0.0..=1.0).contains(o))
                        .ok_or_else(|| bad("opacity is not a number from 0 to 1".into()))?;
                    patch.opacity = Some(o as f32);
                }
                "transform" => patch.rect = Some(transform_rect(value)?),
                "crop" => patch.crop = Some(crop_rect(value)?),
                "chromaKey" => patch.key = Some(Key::read(value).map_err(bad)?),
                "effects" => patch.effects = Named::read(value).map_err(bad)?,
                "frame" => patch.frame = FrameNamed::read(value).map_err(bad)?,
                "chart" => patch.chart = crate::chart::Named::read(value).map_err(bad)?,
                "entrance" => patch.entrance = Some(Entrance::read(value).map_err(bad)?),
                "audio" => patch.sound = Sound::read(value).map_err(bad)?,
                "atEnd" => patch.at_end = Some(AtEnd::read(value).map_err(bad)?),
                other => {
                    return Err(bad(format!(
                        "the patch names `{other}`, which no element has"
                    )))
                }
            }
        }
        Ok(patch)
    }

    /// `over` laid on this patch: its present fields replace.
    pub fn merge(&mut self, over: &ElementPatch) {
        self.visible = over.visible.or(self.visible);
        self.opacity = over.opacity.or(self.opacity);
        self.rect = over.rect.or(self.rect);
        self.crop = over.crop.or(self.crop);
        self.key = over.key.or(self.key);
        self.effects = self.effects.with(over.effects);
        self.frame = std::mem::take(&mut self.frame).with(&over.frame);
        self.chart.merge(&over.chart);
        self.entrance = over.entrance.or(self.entrance);
        self.sound = Sound {
            gain_db: over.sound.gain_db.or(self.sound.gain_db),
            muted: over.sound.muted.or(self.sound.muted),
        };
        self.at_end = over.at_end.or(self.at_end);
    }

    /// This patch without the fields `other` gives: a change to every
    /// element with an id is the last word on what it changes, so a scene's
    /// own change gives way field by field (v0.4.46 row 22).
    pub fn without(&self, other: &ElementPatch) -> ElementPatch {
        ElementPatch {
            visible: if other.visible.is_some() {
                None
            } else {
                self.visible
            },
            opacity: if other.opacity.is_some() {
                None
            } else {
                self.opacity
            },
            rect: if other.rect.is_some() {
                None
            } else {
                self.rect
            },
            crop: if other.crop.is_some() {
                None
            } else {
                self.crop
            },
            key: if other.key.is_some() { None } else { self.key },
            effects: self.effects.without(other.effects),
            frame: self.frame.without(&other.frame),
            chart: self.chart.without(&other.chart),
            entrance: if other.entrance.is_some() {
                None
            } else {
                self.entrance
            },
            sound: Sound {
                gain_db: self.sound.gain_db.filter(|_| other.sound.gain_db.is_none()),
                muted: self.sound.muted.filter(|_| other.sound.muted.is_none()),
            },
            at_end: self.at_end.filter(|_| other.at_end.is_none()),
        }
    }

    /// Whether the patch changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// How far a box may lie from the frame and how large it may be, in frames
/// (`$defs.Transform`): something small in a group is a large part of it, and
/// the other way round.
const BOX_MOST: f64 = 100.0;

/// A patch's `transform`: the box it names, in the schema's ranges, absent
/// keys at the manifest's defaults.
fn transform_rect(t: &serde_json::Value) -> Result<[f32; 4], PatchRefusal> {
    let bad = |reason: String| PatchRefusal {
        code: "E_BAD_PAYLOAD",
        reason,
    };
    let Some(fields) = t.as_object() else {
        return Err(bad("transform is not an object".into()));
    };
    for (key, value) in fields {
        let range = match key.as_str() {
            "x" | "y" => -BOX_MOST..=BOX_MOST,
            "w" | "h" => 0.0..=BOX_MOST,
            other => return Err(bad(format!("transform names `{other}`"))),
        };
        if !value.as_f64().is_some_and(|v| range.contains(&v)) {
            return Err(bad(format!(
                "transform.{key} is not a number from {} to {}",
                range.start(),
                range.end()
            )));
        }
    }
    Ok(rect_of(Some(t)))
}

/// A patch's `crop`: the part of the picture that is shown. A side of nothing
/// is refused: it would show one line of the picture, drawn out.
fn crop_rect(c: &serde_json::Value) -> Result<[f32; 4], PatchRefusal> {
    let bad = |reason: String| PatchRefusal {
        code: "E_BAD_PAYLOAD",
        reason,
    };
    let fields = c
        .as_object()
        .ok_or_else(|| bad("crop is not an object".into()))?;
    for (key, value) in fields {
        let least = match key.as_str() {
            "u" | "v" => 0.0,
            "w" | "h" => 0.01,
            other => return Err(bad(format!("crop names `{other}`"))),
        };
        if !value.as_f64().is_some_and(|v| (least..=1.0).contains(&v)) {
            return Err(bad(format!("crop.{key} is not a number from {least} to 1")));
        }
    }
    Ok(crop_of(Some(c)))
}

/// The part of the picture a `crop` names, kept inside the picture. Absent
/// fields mean all of it.
fn crop_of(crop: Option<&serde_json::Value>) -> [f32; 4] {
    let get = |k: &str, d: f64| {
        let v = crop.and_then(|c| c.get(k)).and_then(|v| v.as_f64());
        v.unwrap_or(d).clamp(0.0, 1.0) as f32
    };
    let (u, v) = (get("u", 0.0).min(0.99), get("v", 0.0).min(0.99));
    let part = |k: &str, from: f32| get(k, 1.0).clamp(0.01, 1.0 - from);
    [u, v, part("w", u), part("h", v)]
}

impl PackageIndex {
    /// The §12.4 budget one loop asset is planned against.
    ///
    /// Named once, here, because the engine and preflight must plan the same
    /// loop against the same ceiling. The engine used to build a
    /// `CacheBudget { per_loop_mib: 1024, total_mib: 4096 }` inline at the load
    /// site — four and eight times §12.4's table, a Prompt 05 placeholder that
    /// outlived the spec section that would have corrected it — and read the
    /// manifest's `vramBudgetMib` not at all. Preflight meanwhile held §12.4's
    /// real numbers, so the two sides of one shared planner disagreed about
    /// which loops are resident: a 100-frame 1080p RGBA8 loop was streamed and
    /// charged nothing by preflight while the engine made it resident at
    /// 791 MiB, and the package was air-ready.
    pub fn loop_budget(&self, asset_id: &str) -> nbe_core::loop_cache::CacheBudget {
        nbe_core::loop_cache::CacheBudget::from_manifest(
            self.declared_vram_budget_mib.get(asset_id).copied(),
        )
    }
}

/// One source a take plays (the device-audio design record, D4): an
/// element's asset, on the bus its `audio.bus` declares, at its `gainDb`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ElementAudio {
    pub element_id: String,
    pub asset_id: String,
    /// `clip`, `guest`, `sfx`, `music` or `mic` (`LayerAudio.bus`).
    pub bus: String,
    pub gain_db: f32,
    /// A `videoLoop` element loops its audio, and so does a clip that plays
    /// again at its end.
    pub looping: bool,
    /// After how many samples it does, for a clip: with its picture, however
    /// long its sound is. `None`: after its last.
    pub period: Option<u64>,
    /// The frame it was switched on at, in a scene that was on already
    /// ([`crate::clips::Began`]).
    pub began: Option<u64>,
}

/// One element, reduced to what this prompt can draw.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementSpec {
    pub id: String,
    pub kind: String,
    pub z: i64,
    pub visible: bool,
    pub asset_id: Option<String>,
    /// `element.audio.bus` (SPEC §7.4 `LayerAudio`), defaulted to `clip`.
    /// The manifest says which bus an element's audio belongs on; the audio
    /// resolution reads it instead of guessing from z-order.
    pub audio_bus: String,
    /// `element.audio.muted` (SPEC §7.4). Also in the schema, also previously
    /// unread — a muted element went to air.
    pub audio_muted: bool,
    /// `element.audio.gainDb` (SPEC §7.4), 0 dB by default: the element's
    /// level on its bus (D4; U2, which found it parsed and ignored).
    pub audio_gain_db: f32,
    /// Its file has no sound, or is not ready: there is none to turn on.
    pub no_sound: bool,
    pub color: Option<[f32; 4]>,
    /// `fields.backingColor` at `fields.backingOpacity` ([`backing_of`]): a
    /// fill under the element's text, in its box.
    pub backing: Option<[f32; 4]>,
    /// `fields.backingPadding` ([`backing_padding_of`]), if declared.
    pub backing_padding_px: Option<f32>,
    pub rect: [f32; 4],
    /// `fill`, of a file put into a scene on the board (v0.4.46 row 86): its
    /// picture covers its place, and what is too much of it is outside.
    pub fills: bool,
    /// `transform.crop`: the part of its picture that is shown.
    pub crop: [f32; 4],
    /// `chromaKey` (§7.11), when it is enabled.
    pub key: Option<Key>,
    /// `effects` (§7.18).
    pub effects: Effects,
    /// `frame` (§7.19).
    pub frame: Frame,
    /// `chart` (§7.20): how one shows its numbers.
    pub chart: crate::chart::Way,
    pub opacity: f32,
    /// `enterAnimation.durationFrames`, if the element declares one. The
    /// overlay level reads these to bound a show/hide animation (§7.10); the
    /// scene path does not animate.
    pub enter_frames: Option<u64>,
    /// `entrance`: how it comes into a scene and leaves it (§7.4).
    pub entrance: Option<Entrance>,
    /// `atEnd`: what a clip does after its last picture (§12.8.2).
    pub at_end: AtEnd,
    /// `exitAnimation.durationFrames`, same derivation.
    pub exit_frames: Option<u64>,
    /// The template this element names, if any (§6.5).
    pub template_id: Option<String>,
    /// The element's text content, read from the fields its template declares.
    /// `fields.text` for a ticker, `fields.headline` for a banner or lower
    /// third, joined with `fields.subhead`/`fields.role` when present.
    pub text: Option<String>,
    /// `element.clock` (§16.13), present only on a `clock` element.
    pub clock: Option<ClockSpec>,
    /// Ticker scroll speed in pixels per master frame, from
    /// `fields.speedPxPerFrame` when the package states one.
    pub speed_px_per_frame: f32,
    /// `cameraId`, on a `camera` element (SPEC §7.4).
    pub camera_id: Option<String>,
    /// `guestId`, on a `guest` element (SPEC §7.4; PR D).
    pub guest_id: Option<String>,
    /// `browserId`, on a `browser` element (SPEC §7.4; v0.4.46 row 28).
    pub browser_id: Option<String>,
    /// `sceneRef`, on an element that is another scene (§7.7).
    pub scene_ref: Option<String>,
    /// `children`, on a `group`: the ids of what is in it (§7.6).
    pub children: Vec<String>,
    /// `slides`, on a `slideshow` (§7.17).
    pub slides: Option<crate::slides::Slides>,
}

impl ElementSpec {
    /// A kind whose box cannot move on air in this build: a graphic, a
    /// ticker and a clock are drawn as text shaped to their declared box, or
    /// as a fill beside such text, and nothing re-shapes them when the box
    /// changes. `element.set`'s `transform` is refused for these (v0.4.44
    /// row 5); a picture element (a clip, a loop, a camera, a guest) moves.
    pub fn box_fixed_on_air(&self) -> bool {
        matches!(self.kind.as_str(), "graphic" | "ticker" | "clock")
    }

    /// Words in a frame, and no picture (§7.19).
    pub fn is_card(&self) -> bool {
        self.kind == "card"
    }

    /// The lines of a file of numbers (§7.20).
    pub fn is_chart(&self) -> bool {
        self.kind == "chart"
    }
}

impl PackageIndex {
    /// Build the index from a manifest value plus the package root (for asset
    /// decode). Validation is the control plane's job (SPEC §1.4 of the
    /// Prompt 02a addendum) — this only reads structure.
    pub fn build(manifest: &serde_json::Value, package_root: &std::path::Path) -> Self {
        let mut idx = PackageIndex {
            requested_quality: manifest
                .get("qualityProfile")
                .and_then(|v| v.as_str())
                .and_then(parse_quality),
            declared_house_rate: manifest
                .get("show")
                .and_then(|sh| sh.get("video"))
                .and_then(|v| v.get("frameRate"))
                .and_then(|v| v.as_u64())
                .map(|r| r as u32),
            declared_true_peak_dbtp: manifest
                .get("show")
                .and_then(|sh| sh.get("audio"))
                .and_then(|a| a.get("truePeakDbtp"))
                .and_then(|v| v.as_f64()),
            declared_compressor: manifest
                .get("show")
                .and_then(|sh| sh.get("audio"))
                .and_then(|a| a.get("compressor"))
                .cloned(),
            declared_loudness_profile: manifest
                .get("show")
                .and_then(|sh| sh.get("audio"))
                .and_then(|a| a.get("loudnessProfile"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            declared_loudness_target_override_lufs: manifest
                .get("show")
                .and_then(|sh| sh.get("audio"))
                .and_then(|a| a.get("loudnessTargetOverrideLufs"))
                .and_then(|v| v.as_f64()),
            declared_auto_level: manifest
                .get("show")
                .and_then(|sh| sh.get("audio"))
                .and_then(|a| a.get("autoLevel"))
                .and_then(|v| v.as_bool()),
            template_fonts: manifest
                .get("templates")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|t| {
                            let id = t.get("id").and_then(|v| v.as_str())?.to_string();
                            let fonts = t
                                .get("fontAssetIds")
                                .and_then(|f| f.as_array())
                                .map(|f| {
                                    f.iter()
                                        .filter_map(|v| v.as_str().map(String::from))
                                        .collect::<Vec<_>>()
                                })
                                .unwrap_or_default();
                            Some((id, fonts))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            ..Default::default()
        };
        for t in manifest
            .get("templates")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            let (Some(id), Some(kind)) = (
                t.get("id").and_then(|v| v.as_str()),
                t.get("kind").and_then(|v| v.as_str()),
            ) else {
                continue;
            };
            idx.template_kind.insert(id.to_string(), kind.to_string());
            idx.template_order.push(id.to_string());
        }

        for asset in manifest
            .get("assets")
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
        {
            let (Some(id), Some(kind), Some(src)) = (
                asset.get("id").and_then(|v| v.as_str()),
                asset.get("kind").and_then(|v| v.as_str()),
                asset.get("source").and_then(|v| v.as_str()),
            ) else {
                continue;
            };
            idx.asset_kind.insert(id.to_string(), kind.to_string());
            idx.asset_source.insert(id.to_string(), src.to_string());
            if let Some(period) = asset
                .get("loop")
                .and_then(|l| l.get("periodFrames"))
                .and_then(|v| v.as_u64())
            {
                idx.declared_loop_period
                    .insert(id.to_string(), period as u32);
            }
            if let Some(mib) = asset
                .get("loop")
                .and_then(|l| l.get("vramBudgetMib"))
                .and_then(|v| v.as_u64())
            {
                idx.declared_vram_budget_mib
                    .insert(id.to_string(), mib.min(u32::MAX as u64) as u32);
            }
            if kind == "font" {
                // Packaged faces are read here, at the load boundary, for the
                // same reason images are: §7.13 leaves no room to touch the
                // filesystem while a frame is due. Declaration order is kept —
                // the first face a package declares is the one text falls back
                // to when a template names none.
                match std::fs::read(package_root.join(src)) {
                    Ok(bytes) => {
                        idx.font_order.push(id.to_string());
                        idx.fonts.insert(id.to_string(), bytes);
                    }
                    Err(e) => {
                        tracing::warn!(asset = id, error = %e, "font asset unreadable; skipping")
                    }
                }
                continue;
            }
            if kind == "chart" {
                // Preflight has refused one that does not read.
                match nbe_core::chart::ChartData::read(&package_root.join(src)) {
                    Ok(data) => {
                        idx.charts.insert(id.to_string(), data.into());
                    }
                    Err(why) => {
                        tracing::warn!(asset = id, %why, "chart asset unreadable; skipping")
                    }
                }
                continue;
            }
            if kind != "image" {
                continue; // video is decoded by `video.rs`, not here
            }
            match std::fs::read(package_root.join(src)).ok().as_deref() {
                Some(bytes) => match DecodedImage::decode(bytes) {
                    Some(img) => {
                        idx.images.insert(id.to_string(), img);
                    }
                    None => tracing::warn!(asset = id, "image asset is not decodable; skipping"),
                },
                None => tracing::warn!(asset = id, "image asset unreadable; skipping"),
            }
        }

        for scene in manifest
            .get("scenes")
            .and_then(|s| s.as_array())
            .into_iter()
            .flatten()
        {
            let Some(id) = scene.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let mut elements: Vec<ElementSpec> = scene
                .get("elements")
                .and_then(|e| e.as_array())
                .into_iter()
                .flatten()
                .filter_map(element_spec)
                .collect();
            elements.sort_by_key(|e| e.z);
            idx.scenes.insert(id.to_string(), elements);
        }

        for overlay in manifest
            .get("overlays")
            .and_then(|s| s.as_array())
            .into_iter()
            .flatten()
        {
            let Some(id) = overlay.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let mut elements: Vec<ElementSpec> = overlay
                .get("elements")
                .and_then(|e| e.as_array())
                .into_iter()
                .flatten()
                .filter_map(element_spec)
                .collect();
            elements.sort_by_key(|e| e.z);
            idx.overlay_enter_frames.insert(
                id.to_string(),
                elements
                    .iter()
                    .filter_map(|e| e.enter_frames)
                    .max()
                    .unwrap_or(1),
            );
            idx.overlay_exit_frames.insert(
                id.to_string(),
                elements
                    .iter()
                    .filter_map(|e| e.exit_frames)
                    .max()
                    .unwrap_or(1),
            );
            idx.overlays.insert(id.to_string(), elements);
        }

        index_sequence(manifest.get("rundown"), &mut idx);
        idx
    }

    /// The audio-bearing asset an item shows: item → scene → elements → asset.
    ///
    /// The forward direction of `items_using_asset`, and the fix for the P0 the
    /// midpoint review found. Audio is made resident at `show.load` keyed by
    /// **asset id**; a take arrives carrying an **item ref**. Every package
    /// used in testing happened to name them the same string, so the lookup
    /// appeared to work; on the dress show — item `A1`, asset `A1_clip` — it
    /// missed and the take installed no source. Every bus sat at −120 dBFS
    /// with the graph, the driver and the decode path all working.
    ///
    /// Resolved at load and arm time, never on the take path: §7.13 forbids
    /// this kind of walk on the frame path, and a take must not depend on a
    /// map lookup that can fail silently.
    ///
    /// What a take of this item plays: one source per audible element of the
    /// scene it shows (the device-audio design record, D4, ruled 2026-10-21:
    /// "every audible element plays its declared bus at its gainDb, loops
    /// included"; U2, U3).
    ///
    /// The element must be **drawn**: it comes from `drawn_elements`, the same
    /// walk `resolve` uses, so it cannot be an element the renderer never
    /// shows. Then, all of:
    ///
    /// - the item is not `audioPolicy: "mute"` (SPEC §17);
    /// - the element is a `clip` or a `videoLoop` (a loop loops its audio), a
    ///   `camera` (its microphone) or a `browser` (what its page plays);
    /// - it does not declare `audio.muted` (SPEC §7.4), and is not muted in
    ///   the scene (v0.4.46 row 67);
    /// - its asset can carry audio: `video`, `alphaVideo` or `audio`. A
    ///   picture with no track, or an asset the load never made resident,
    ///   misses in the library and plays nothing.
    ///
    /// Each source goes to the bus its `audio.bus` declares, at its
    /// `audio.gainDb`, or the one the scene was given for it, and sources on
    /// one bus sum. In z then manifest order.
    ///
    /// What another scene in this one shows is heard too (v0.4.46 row 60), and
    /// once: a source that is there already is not added again.
    ///
    /// *(§2c: this replaces `item_audio_asset`, which chose ONE clip-bus
    /// picture asset: the first unmuted `clip` declaring `bus: "clip"`. Under it
    /// a loop's audio was decoded, held and never heard, an element declaring
    /// `music` or `sfx` was never played, and `gainDb` was ignored. Its rules
    /// against positional guessing stand: every source here is what the
    /// manifest states.)*
    ///
    /// `audioPolicy: "bed"` is logged and treated as `clip`, as before: the
    /// item-level policy has no meaning distinct from its elements' buses.
    pub fn item_audio(&self, item_ref: &str) -> Vec<ElementAudio> {
        match self.item_audio_policy.get(item_ref).map(String::as_str) {
            Some("mute") => return Vec::new(),
            Some("bed") => tracing::warn!(
                item = %item_ref,
                "audioPolicy \"bed\" has no meaning beyond its elements' buses; treating as \"clip\""
            ),
            _ => {}
        }
        let mut plays: Vec<ElementAudio> = Vec::new();
        let own = self.scene_of(item_ref);
        for (e, scene) in self.drawn_elements(item_ref) {
            let Some(a) = self.element_audio(e, scene) else {
                continue;
            };
            let there = |p: &ElementAudio| p.asset_id == a.asset_id;
            if scene == own || !plays.iter().any(there) {
                plays.push(a);
            }
        }
        plays
    }

    /// What `element.set` left of the sound of `e` in `scene`: a video's, and
    /// of nothing else. A camera of the same name keeps its microphone as it
    /// is declared, and so do a guest and a page (v0.4.46 row 67).
    fn sound_of(&self, e: &ElementSpec, scene: Option<&str>) -> Sound {
        match e.kind.as_str() {
            "clip" | "videoLoop" => self.patch_of(e, scene).sound,
            _ => Sound::default(),
        }
    }

    /// Whether the sound of `e` is off in `scene`, as declared or as
    /// `element.set` left it.
    fn sound_is_off(&self, e: &ElementSpec, scene: Option<&str>) -> bool {
        e.no_sound || self.sound_of(e, scene).muted.unwrap_or(e.audio_muted)
    }

    /// What one element plays in `scene`, if it plays anything.
    fn element_audio(&self, e: &ElementSpec, scene: Option<&str>) -> Option<ElementAudio> {
        let gain_db = self.sound_of(e, scene).gain_db;
        let gain_db = gain_db.unwrap_or(e.audio_gain_db);
        Some(e)
            .filter(|e| matches!(e.kind.as_str(), "clip" | "videoLoop" | "camera" | "browser"))
            .filter(|e| !self.sound_is_off(e, scene))
            .and_then(|e| {
                // A camera's mic (PR C): a live input, keyed by the camera's
                // source id, on the element's bus (`mic` unless it says). And
                // a web page's sound (v0.4.46 row 45), with the clips'.
                let live = match e.kind.as_str() {
                    "camera" => Some(crate::live::live_audio_id(e.camera_id.as_deref()?)),
                    "browser" => Some(crate::live::page_audio_id(e.browser_id.as_deref()?)),
                    _ => None,
                };
                if let Some(asset_id) = live {
                    return Some(ElementAudio {
                        element_id: e.id.clone(),
                        asset_id,
                        bus: e.audio_bus.clone(),
                        gain_db,
                        ..Default::default()
                    });
                }
                let asset = e.asset_id.as_deref()?;
                let again = self.at_end_of(e, scene) == AtEnd::Again;
                self.asset_can_carry_audio(asset).then(|| ElementAudio {
                    element_id: e.id.clone(),
                    asset_id: asset.to_string(),
                    bus: e.audio_bus.clone(),
                    gain_db,
                    looping: e.kind == "videoLoop" || again,
                    period: self.periods.get(asset).copied().filter(|_| again),
                    began: self.began(e, scene).map(|b| b.at),
                })
            })
    }

    /// The items whose take plays audio of their own (v0.4.39 row 4, for
    /// `audio.silent`): every item with item audio (a clip or loop whose
    /// asset can carry a track, or a camera's mic), and every item that
    /// draws an unmuted guest, whose voice is a live input on its own bus.
    /// An item whose `audioPolicy` is `mute` has none. A web page is not
    /// expected to play anything: most only have something to read.
    pub fn items_with_own_audio(
        &self,
        item_audio: &std::collections::BTreeMap<String, Vec<ElementAudio>>,
    ) -> std::collections::BTreeSet<String> {
        self.item_scene
            .keys()
            .filter(|item| {
                item_audio.get(*item).is_some_and(|plays| {
                    plays
                        .iter()
                        .any(|e| !e.asset_id.starts_with(crate::live::PAGE_AUDIO))
                }) || (self.item_audio_policy.get(*item).map(String::as_str) != Some("mute")
                    && self
                        .drawn_elements(item)
                        .iter()
                        .any(|(e, s)| e.kind == "guest" && !self.sound_is_off(e, *s)))
            })
            .cloned()
            .collect()
    }

    /// The items that have the show's microphone off (v0.4.46 row 38): the
    /// item's `audioPolicy` is `mute`, or it shows cameras and each of them
    /// declares `audio.muted`. In every other it is heard until it is muted.
    pub fn items_without_mic(&self) -> std::collections::BTreeSet<String> {
        let closes = |item: &String| {
            let drawn = self.drawn_elements(item);
            let cameras = drawn.iter().filter(|(e, _)| e.kind == "camera");
            let mut cameras = cameras.peekable();
            self.item_audio_policy.get(item).map(String::as_str) == Some("mute")
                || (cameras.peek().is_some() && cameras.all(|(e, s)| self.sound_is_off(e, *s)))
        };
        // Every item: a slate has no scene, and may have it off.
        self.item_kind
            .keys()
            .filter(|i| closes(i))
            .cloned()
            .collect()
    }

    /// Whether an asset can carry an audio track.
    fn asset_can_carry_audio(&self, asset_id: &str) -> bool {
        matches!(
            self.asset_kind.get(asset_id).map(String::as_str),
            Some("video") | Some("alphaVideo") | Some("audio")
        )
    }

    /// item ref → what a take of that item plays, for every item with any
    /// audio. Built once at load.
    pub fn item_audio_map(&self) -> std::collections::BTreeMap<String, Vec<ElementAudio>> {
        self.item_scene
            .keys()
            .filter_map(|item| {
                let sources = self.item_audio(item);
                (!sources.is_empty()).then(|| (item.clone(), sources))
            })
            .collect()
    }

    /// Which rundown items would SHOW this asset.
    ///
    /// A decode failure has to be attributed to something the control plane's
    /// §17.3 machine tracks. That machine tracks Items; an asset id is
    /// unresolvable to it, so a fault reported against an asset cannot drive
    /// anything to `ERROR` (SPEC §5.9.3).
    ///
    /// Derived from the LAYERS an item draws, and that is the whole point.
    ///
    /// That is not cosmetic. `server.ts` turns an `itemEvent` into
    /// `state.markError(itemRef)`; §17.3 makes `ERROR` recoverable only via
    /// `item.reset`, and if the item is on air the control plane raises
    /// `fallbackActive`. So a broken asset the renderer never touched takes a
    /// healthy item off the air.
    ///
    /// This has been wrong twice, each time because the question was asked of
    /// the wrong thing:
    ///
    /// 1. It walked `scenes` → `item_scene` directly, with none of
    ///    `drawn_elements`' filters, so it blamed items for assets behind
    ///    `visible: false`, at `opacity: 0`, on an element kind the renderer
    ///    does not draw, or in the scene of a slated item.
    /// 2. Fixing that unified the ELEMENT predicate — `drawn_elements` plus
    ///    `layer_for(e).is_some()` — but left the ASSET predicate independent:
    ///    `e.asset_id == Some(asset_id)`. Those are two different questions,
    ///    and `layer_for`'s `graphic` arm returns `Some(Solid)` **without ever
    ///    reading `asset_id`**. The schema permits `assetId` on every element
    ///    kind, so a `graphic` card carrying one is drawn as a solid, shows
    ///    nothing of the asset, and was still blamed for it.
    ///
    /// So the predicate now asks the LAYER what it shows, rather than asking
    /// the element what it mentions. An element can only be blamed for an
    /// asset its own layer names. That closes the class rather than the
    /// instance: a future `layer_for` arm that ignores `asset_id` is correct
    /// here by construction instead of needing another filter.
    pub fn items_using_asset(&self, asset_id: &str) -> Vec<String> {
        let mut items: Vec<String> = self
            .item_scene
            .keys()
            .filter(|item| {
                self.resolve(Some(item))
                    .pictures()
                    .iter()
                    .any(|(layer, _)| match &layer.source {
                        LayerSource::Image(a) => a == asset_id,
                        LayerSource::Chart { asset_id: a, .. } => a == asset_id,
                        LayerSource::Video { asset_id: a, .. } => a == asset_id,
                        // A solid shows no asset, whatever the element names.
                        LayerSource::Solid(_) => false,
                        // Text shows no asset either. Its packaged font is an
                        // asset the manifest declares, but a font is not a
                        // source a decode fault can be blamed on — this walk
                        // answers "which items show this media", and a glyph
                        // is not media.
                        LayerSource::Text(_) => false,
                        LayerSource::Live { .. } => false,
                        LayerSource::Slides { slides, .. } => {
                            slides.asset_ids.iter().any(|a| a == asset_id)
                        }
                        // What is in it has been asked for itself.
                        LayerSource::Together { .. } => false,
                    })
            })
            .cloned()
            .collect();
        items.sort();
        items
    }

    /// Resolve one overlay to drawable layers (§7.10). An overlay composites above
    /// the transition; its elements resolve through the same `layer_for` walk as
    /// scene elements, so the two can never disagree about what a given element
    /// draws.
    pub fn resolve_overlay(&self, overlay_id: &str) -> ResolvedScene {
        self.resolve_overlay_at(overlay_id, None)
    }

    /// The same, as it is drawn at a frame (v0.4.46 row 65).
    pub fn resolve_overlay_at(&self, overlay_id: &str, at: Option<u64>) -> ResolvedScene {
        // Through the same `shown` filter as a scene's elements: an overlay
        // element declared `visible: false`, or toggled off, was drawn here,
        // because this walk never read `visible` (v0.4.44 row 5).
        let elements = self.overlays.get(overlay_id).into_iter();
        let seen = elements.flat_map(|els| self.seen(els, None, 0, at));
        ResolvedScene {
            layers: seen.filter_map(|s| self.layer_for(&s, at)).collect(),
        }
    }

    /// Resolve one item reference to drawable layers. An item that resolves to
    /// nothing yields an empty scene, which renders as black — a defined
    /// picture, not an error.
    ///
    /// It is as it is to be: what draws asks for a frame ([`Self::resolve_at`]).
    pub fn resolve(&self, item_ref: Option<&str>) -> ResolvedScene {
        self.resolve_at(item_ref, None)
    }

    /// The same, as it is drawn at a frame: something of it may be on its way
    /// in, out, or from one place to another (v0.4.46 row 65).
    pub fn resolve_at(&self, item_ref: Option<&str>, at: Option<u64>) -> ResolvedScene {
        ResolvedScene {
            layers: self
                .resolve_identified(item_ref, at)
                .into_iter()
                .map(|(_, l)| l)
                .collect(),
        }
    }

    /// [`Self::resolve`]'s layers, each with the id of the element that
    /// draws it: the Move pairs elements by id (v0.4.46 row 18). One walk,
    /// so the two cannot disagree.
    pub fn resolve_identified(&self, item_ref: Option<&str>, at: Option<u64>) -> IdentifiedLayers {
        let Some(item) = item_ref else {
            return Vec::new();
        };
        let mut layers: IdentifiedLayers =
            if self.item_kind.get(item).map(String::as_str) == Some("slate") {
                vec![(
                    None,
                    Layer {
                        source: LayerSource::Solid(SLATE_COLOR),
                        rect: FULL_RECT,
                        crop: FULL_RECT,
                        key: None,
                        effects: Effects::NONE,
                        opacity: 1.0,
                        z: 0,
                        out_after: None,
                        frame: None,
                    },
                )]
            } else {
                self.seen_of(item, at)
                    .iter()
                    .filter_map(|s| self.layer_for(s, at).map(|l| (Some(s.e.id.clone()), l)))
                    .collect()
            };
        if let (Some(scene), Some(frame)) = (self.scene_of(item), at) {
            self.moves.with_leaving(scene, &mut layers, frame);
        }
        // v0.4.46 row 34: the item's own graphics, one of its pictures like
        // any other, so whatever shows the item shows them: the Preview, the
        // View, and every transition between two items.
        layers.extend(
            self.item_graphics
                .get(item)
                .into_iter()
                .flatten()
                .filter_map(|g| g.layer().map(|l| (Some(g.element_id.clone()), l))),
        );
        layers
    }

    /// The elements this item actually puts on screen, in draw order.
    ///
    /// The single source of truth for "what is this item showing". `resolve`
    /// turns these into layers, and `item_audio_asset` picks the take's audio
    /// from the same list.
    ///
    /// Deriving both from one function is the point. Five production bugs have
    /// been found in the audio rule across four rewrites, and the sharpest
    /// class — audio resolving to an asset the renderer never draws — kept
    /// surviving because the two paths walked the scene SEPARATELY and could
    /// disagree. A `slate` item was the last instance: `resolve` short-circuits
    /// to a generated solid and never reads the scene, while the audio walk
    /// read the scene anyway, so slating an item left its clip audio on air.
    ///
    /// One walk cannot disagree with itself. That is structural, in the same
    /// sense as §8.6's mix-minus: not "tested against", but unrepresentable.
    ///
    /// *(v0.4.46 row 60)* What is in a group, and in another scene in this
    /// one, is drawn, so it is in here too: each element with the scene it is
    /// of, after the one it is in.
    fn drawn_elements(&self, item_ref: &str) -> Vec<(&ElementSpec, Option<&str>)> {
        fn add<'a>(seen: Vec<Seen<'a>>, out: &mut Vec<(&'a ElementSpec, Option<&'a str>)>) {
            for s in seen {
                out.push((s.e, s.scene));
                add(s.within, out);
            }
        }
        let mut out = Vec::new();
        add(self.seen_of(item_ref, None), &mut out);
        out
    }

    /// The one walk of an item's scene: as it is to be, or as it is drawn at
    /// a frame.
    fn seen_of(&self, item_ref: &str, at: Option<u64>) -> Vec<Seen<'_>> {
        // A slate draws a generated solid and nothing from the scene, so it
        // shows no elements — and therefore carries no item audio.
        if self.item_kind.get(item_ref).map(String::as_str) == Some("slate") {
            return Vec::new();
        }
        let Some(scene_id) = self.item_scene.get(item_ref) else {
            return Vec::new();
        };
        let Some(elements) = self.scenes.get(scene_id) else {
            return Vec::new();
        };
        self.seen(elements, Some(scene_id), 0, at)
    }

    /// The same of one scene, and not of those that are in it.
    pub(crate) fn seen_here<'a>(
        &'a self,
        elements: &'a [ElementSpec],
        scene: Option<&'a str>,
        at: Option<u64>,
    ) -> Vec<Seen<'a>> {
        self.seen(elements, scene, DEEPEST, at)
    }

    /// What is on screen of a list of elements, the lowest first. What a group
    /// names is in the group and nowhere else (§7.6), in the first that names
    /// it; scenes are drawn in one another to a depth of [`DEEPEST`] (§7.7).
    fn seen<'a>(
        &'a self,
        elements: &'a [ElementSpec],
        scene: Option<&'a str>,
        deep: usize,
        at: Option<u64>,
    ) -> Vec<Seen<'a>> {
        let mut group_of: HashMap<&str, &str> = HashMap::new();
        for g in elements.iter().filter(|e| e.kind == "group") {
            for child in &g.children {
                group_of.entry(child).or_insert(&g.id);
            }
        }
        self.seen_in(None, elements, &group_of, scene, (deep, at))
    }

    /// Of those, the ones in `group`, or in none.
    fn seen_in<'a>(
        &'a self,
        group: Option<&str>,
        elements: &'a [ElementSpec],
        group_of: &HashMap<&str, &str>,
        scene: Option<&'a str>,
        (deep, at): (usize, Option<u64>),
    ) -> Vec<Seen<'a>> {
        let here = |e: &&ElementSpec| group_of.get(e.id.as_str()).copied() == group;
        let shown = elements.iter().filter(here);
        shown
            .filter(|e| self.look_at(e, scene, at).is_some())
            .map(|e| {
                let within = match (e.kind.as_str(), e.scene_ref.as_ref()) {
                    ("group", _) => {
                        self.seen_in(Some(&e.id), elements, group_of, scene, (deep, at))
                    }
                    ("sceneRef", Some(of)) if deep < DEEPEST => {
                        let other = self.scenes.get_key_value(of);
                        other.map_or(Vec::new(), |(id, els)| {
                            self.seen(els, Some(id), deep + 1, at)
                        })
                    }
                    _ => Vec::new(),
                };
                Seen { e, scene, within }
            })
            .collect()
    }

    /// The scenes that are in `scene_id`, itself first, each once.
    pub fn scenes_in<'a>(&'a self, scene_id: &'a str) -> Vec<&'a str> {
        let mut out = vec![scene_id];
        let mut n = 0;
        while let Some(id) = out.get(n).copied() {
            let refs = self.scenes.get(id).into_iter().flatten();
            for of in refs.filter_map(|e| e.scene_ref.as_deref()) {
                if !out.contains(&of) {
                    out.push(of);
                }
            }
            n += 1;
        }
        out
    }

    /// The scenes that are not as the package has them are now exactly these
    /// (v0.4.46 row 37). One the package has, or a file's own, is this in its
    /// place, and is itself again when it is not among them; another is a
    /// scene more, and goes when no item shows it any longer.
    pub fn set_changed_scenes(&mut self, given: Vec<ChangedScene>) {
        let mut before = std::mem::take(&mut self.changed_scenes);
        for ChangedScene { id, elements } in given {
            let elements = elements.iter().filter_map(element_spec).collect();
            let written = match before.remove(&id) {
                Some(was) => was.written,
                None => self.scenes.get(&id).cloned(),
            };
            self.changed_scenes
                .insert(id, Changed { elements, written });
        }
        let mut made = Vec::new();
        for (id, was) in before {
            match was.written {
                Some(written) => {
                    self.scenes.insert(id, written);
                }
                None => made.push((id, was)),
            }
        }
        self.lay_changed_scenes();
        // Asked last: a scene that is changed now may have one of them in it.
        for (id, was) in made {
            if self.is_shown_by_an_item(&id) {
                self.changed_scenes.insert(id, was); // with the next change
            } else {
                self.scenes.remove(&id);
            }
        }
    }

    /// Put the changed scenes in force, a file's picture whole in the middle
    /// of its box, or covering it, silent until the file is ready.
    pub fn lay_changed_scenes(&mut self) {
        for (id, scene) in &self.changed_scenes {
            let laid = scene.elements.iter().cloned().map(|mut e| {
                let file = e
                    .asset_id
                    .as_ref()
                    .filter(|a| self.added_media.contains(*a));
                if let Some(file) = file {
                    match self.media_shapes.get(file) {
                        Some((shape, has_audio)) => {
                            // A frame's box is the frame's: the picture
                            // has its place in it (§7.19).
                            if !e.frame.is_there() {
                                e.rect = placed_in(e.rect, *shape, e.fills);
                            }
                            e.no_sound = !has_audio;
                        }
                        None => e.no_sound = true,
                    }
                }
                e
            });
            self.scenes.insert(id.clone(), laid.collect());
        }
    }

    /// The items the operator added to the show are now exactly `added`
    /// (v0.4.46 row 30), each a copy of the package's item it names, or a bare
    /// item for its scene. The package's own items never change. One no
    /// longer named goes, unless `showing` says it still draws (on the View, in
    /// the Preview, or leaving in a transition): it goes with the next change.
    pub fn set_added_items(&mut self, added: Vec<AddedItem>, showing: impl Fn(&str) -> bool) {
        let gone: Vec<String> = self
            .added_items
            .iter()
            .filter(|id| !added.iter().any(|a| a.id == **id) && !showing(id))
            .cloned()
            .collect();
        for id in gone {
            self.added_items.remove(&id);
            self.item_scene.remove(&id);
            self.item_kind.remove(&id);
            self.item_audio_policy.remove(&id);
            self.item_captions.remove(&id);
        }
        for AddedItem { id, of, scene } in added {
            if self.item_kind.contains_key(&id) {
                continue; // the package's own, or added before
            }
            let of = of.filter(|of| self.item_kind.contains_key(of));
            let copy =
                |map: &HashMap<String, String>| of.as_ref().and_then(|of| map.get(of).cloned());
            let kind = copy(&self.item_kind).unwrap_or_else(|| "sceneRef".to_string());
            let policy = copy(&self.item_audio_policy).unwrap_or_else(|| "clip".to_string());
            if let Some(scene) = copy(&self.item_scene).or(scene) {
                self.item_scene.insert(id.clone(), scene);
            }
            if let Some(cues) = of
                .as_ref()
                .and_then(|of| self.item_captions.get(of))
                .cloned()
            {
                self.item_captions.insert(id.clone(), cues);
            }
            self.item_kind.insert(id.clone(), kind);
            self.item_audio_policy.insert(id.clone(), policy);
            self.added_items.insert(id);
        }
    }

    /// A file put into the running show (v0.4.46 row 36): a scene of its own,
    /// with one element showing one asset, all three by the file's id. It
    /// fills the frame until [`Self::place_media`] says what shape it is.
    /// `false`, and nothing changed, when the package has a scene or an asset
    /// of that id: what it declares never changes.
    ///
    /// One found for an asset the package was loaded without (row 44) is that
    /// asset, where the package shows it, and makes no scene.
    pub fn add_media(&mut self, id: &str, kind: crate::media::MediaKind) -> bool {
        if self.loaded_without(id) {
            self.added_media.insert(id.to_string());
            self.asset_kind
                .insert(id.to_string(), kind.as_str().to_string());
            self.media_shapes.remove(id);
            return true;
        }
        let made_here = matches!(self.changed_scenes.get(id), Some(c) if c.written.is_none());
        let taken =
            (self.scenes.contains_key(id) && !made_here) || self.asset_kind.contains_key(id);
        if taken && !self.added_media.contains(id) {
            return false;
        }
        self.added_media.insert(id.to_string());
        self.asset_kind
            .insert(id.to_string(), kind.as_str().to_string());
        let element = element_spec(&serde_json::json!({
            "id": id, "kind": kind.element(), "z": 0, "assetId": id,
        }));
        self.media_shapes.remove(id);
        let mut own: Vec<ElementSpec> = element.into_iter().collect();
        for e in &mut own {
            e.no_sound = true; // nothing to hear until it is ready
        }
        match self.changed_scenes.get_mut(id) {
            Some(changed) => changed.written = Some(own),
            None => {
                self.scenes.insert(id.to_string(), own);
            }
        }
        true
    }

    /// The file's picture is in `rect`, and whether it has any sound to play.
    pub fn place_media(&mut self, id: &str, rect: [f32; 4], has_audio: bool) {
        self.media_shapes.insert(id.to_string(), (rect, has_audio));
        let own = match self.changed_scenes.get_mut(id) {
            _ if self.missing.contains_key(id) => None,
            Some(changed) => changed.written.as_mut(),
            None => self.scenes.get_mut(id),
        };
        for e in own.into_iter().flatten() {
            e.rect = rect;
            e.no_sound = !has_audio;
        }
        self.lay_changed_scenes();
    }

    /// `false`, and nothing changed, when `id` is not such a file's.
    pub fn remove_media(&mut self, id: &str) -> bool {
        if !self.added_media.remove(id) {
            return false;
        }
        self.asset_kind.remove(id);
        self.images.remove(id);
        self.charts.remove(id);
        self.media_shapes.remove(id);
        if let Some(kind) = self.missing.get(id) {
            self.asset_kind.insert(id.to_string(), kind.clone());
            return true;
        }
        match self.changed_scenes.get_mut(id) {
            Some(changed) => changed.written = None,
            None => {
                self.scenes.remove(id);
            }
        }
        true
    }

    /// The package is loaded without these of its files (v0.4.46 row 44), as
    /// the control plane found it: one that has come back since is not read.
    pub fn load_without(&mut self, ids: &[String]) {
        for id in ids {
            self.images.remove(id);
            self.charts.remove(id);
            if let Some(kind) = self.asset_kind.get(id) {
                self.missing.insert(id.clone(), kind.clone());
            }
        }
    }

    /// The files the show has no more, though something of them is kept: one
    /// that was found for a missing one is in none of the scenes from now on.
    pub fn take_back(&mut self, ids: impl Iterator<Item = String>) {
        self.taken_back = ids.filter(|id| self.missing.contains_key(id)).collect();
    }

    fn is_taken_back(&self, e: &ElementSpec) -> bool {
        let file = e.asset_id.as_deref();
        file.is_some_and(|a| self.taken_back.contains(a))
    }

    /// Whether the package was loaded without `id`, found since or not.
    pub fn loaded_without(&self, id: &str) -> bool {
        self.missing.contains_key(id)
    }

    /// Whether any item's scene is `scene_id`, or has it in it.
    pub fn is_shown_by_an_item(&self, scene_id: &str) -> bool {
        let mut scenes = self.item_scene.values();
        scenes.any(|s| s == scene_id || self.scenes_in(s).contains(&scene_id))
    }

    /// Whether the file `id` is in the scene of any item, its own or another.
    /// Not one found for a missing one: that asset's scenes stay without it.
    pub fn is_media_shown_by_an_item(&self, id: &str) -> bool {
        if self.loaded_without(id) {
            return false;
        }
        let mut scenes = self.item_scene.values();
        scenes.any(|s| self.scenes_in(s).contains(&id) || self.assets_in(s).contains(&id))
    }

    /// Whether files are all that `scene_id` shows, and none of them is ready.
    pub fn waits_whole(&self, scene_id: &str) -> bool {
        // Of it and of every scene in it: a scene or a group shows nothing by
        // itself.
        let mut shows = self.elements_in(scene_id).peekable();
        shows.peek().is_some() && shows.all(|e| self.waits(e) || self.is_taken_back(e))
    }

    /// Whether `e` is a file's that is not ready, and shows nothing yet.
    pub(crate) fn waits(&self, e: &ElementSpec) -> bool {
        let ours = |a: &str| self.added_media.contains(a) || self.loaded_without(a);
        let file = e.asset_id.as_deref();
        file.is_some_and(|a| ours(a) && !self.media_shapes.contains_key(a))
    }

    /// The pictures of `scene_id` and of every scene in it.
    fn elements_in<'a>(&'a self, scene_id: &'a str) -> impl Iterator<Item = &'a ElementSpec> {
        let scenes = self.scenes_in(scene_id).into_iter();
        let elements = scenes.filter_map(|s| self.scenes.get(s)).flatten();
        elements.filter(|e| e.kind != "group" && e.kind != "sceneRef")
    }

    /// The assets they are of.
    pub fn assets_in<'a>(&'a self, scene_id: &'a str) -> Vec<&'a str> {
        let elements = self.elements_in(scene_id);
        elements.filter_map(|e| e.asset_id.as_deref()).collect()
    }

    /// The scene an item shows, if it names one.
    pub fn scene_of(&self, item_ref: &str) -> Option<&str> {
        self.item_scene.get(item_ref).map(String::as_str)
    }

    /// What `element.toggle` / `element.set` changed on `e`, drawn in
    /// `scene` (`None` for an overlay's): the change to every element with
    /// its id, with the scene's own laid over it (v0.4.46 row 22).
    pub fn patch_of(&self, e: &ElementSpec, scene: Option<&str>) -> ElementPatch {
        let mut patch = self.element_patches.get(&e.id).cloned().unwrap_or_default();
        if let Some(own) = scene.and_then(|s| self.element_patches.get(&scene_patch_key(s, &e.id)))
        {
            patch.merge(own);
        }
        patch
    }

    /// Whether `e` is on, and has its file: seen, unless it is faded away.
    pub(crate) fn is_switched_on(&self, e: &ElementSpec, scene: Option<&str>) -> bool {
        self.patch_of(e, scene).visible.unwrap_or(e.visible) && !self.is_taken_back(e)
    }

    /// Whether `e` is on screen at all: visible, and not fully transparent,
    /// as declared or as `element.toggle` / `element.set` left it (v0.4.44
    /// row 5). Fully transparent is not on screen: `visible: false` was
    /// filtered and `opacity: 0` was not, so a transparent element was not
    /// the picture but was the audio. Nor is one whose file was taken back.
    fn shown(&self, e: &ElementSpec, scene: Option<&str>) -> bool {
        self.is_switched_on(e, scene) && self.patch_of(e, scene).opacity.unwrap_or(e.opacity) > 0.0
    }

    /// What is seen of `e`, drawn in `scene`: where it is to be, or, at a
    /// frame, where it is on its way (v0.4.46 row 65). `None`: nothing.
    pub(crate) fn look_at(
        &self,
        e: &ElementSpec,
        scene: Option<&str>,
        at: Option<u64>,
    ) -> Option<Look> {
        let (there, _) = self.at_rest(e, &self.patch_of(e, scene));
        self.moves
            .look(scene, &e.id, there, self.shown(e, scene), at)
    }

    /// Where `e` is to be, and its frame: the box and the opacity as `patch`,
    /// what `element.set` left, has them, else as declared (v0.4.44 row 5,
    /// v0.4.46 row 22).
    fn at_rest(&self, e: &ElementSpec, patch: &ElementPatch) -> (Look, Frame) {
        let rect = patch.rect.unwrap_or(e.rect);
        let frame = patch.frame.on(&e.frame);
        let shape = frame.on(rect, !e.is_card());
        let chart = self.chart_of(e).map(|data| {
            let place = shape.map_or(rect, |s| crate::frame::part_of(rect, s.plan.picture));
            let way = patch.chart.on(&e.chart);
            let shape = crate::chart::Shape::of(data.numbers(), &way, place, shape.as_ref());
            crate::chart::Seen::there(shape)
        });
        let look = Look {
            alpha: patch.opacity.unwrap_or(e.opacity),
            rect,
            crop: patch.crop.unwrap_or(e.crop),
            effects: patch.effects.on(e.effects),
            frame: shape,
            chart,
        };
        (look, frame)
    }

    /// The numbers `e` shows, when it is a chart and they are there.
    fn chart_of(&self, e: &ElementSpec) -> Option<&crate::chart::Data> {
        let file = e.asset_id.as_deref().filter(|_| e.is_chart());
        self.charts.get(file?)
    }

    /// The frame round `e` as it is drawn, `look` being what is seen of it.
    /// Its words are broken into lines for where it is to be; on its way there
    /// from another place they take the place of those it had.
    fn framed(
        &self,
        e: &ElementSpec,
        scene: Option<&str>,
        look: &Look,
        at: Option<u64>,
    ) -> Option<Framed> {
        let shape = look.frame?;
        let (there, frame) = self.at_rest(e, &self.patch_of(e, scene));
        let id = scene_patch_key(scene.unwrap_or_default(), &e.id);
        let lines = |l: &Look| {
            let shape = l.frame.as_ref();
            shape.map_or(Vec::new(), |s| frame.lines(&id, l.rect, s))
        };
        let lines = match at.and_then(|now| self.moves.came_from(scene, &e.id, now)) {
            Some((was, part)) => crate::frame::passing(lines(&was), lines(&there), part),
            None => lines(&there),
        };
        Some(Framed { shape, lines })
    }

    /// The words in the frames of the show, and those of its charts, as they are
    /// laid out where each is to be: those of `element`, in `scene` or wherever
    /// it is, with `patch` laid over it, or all there are.
    pub fn framed_words(
        &self,
        element: Option<(&str, Option<&str>, &ElementPatch)>,
    ) -> Vec<crate::text_prep::Said> {
        use crate::text_prep::Said;
        let scenes = self.scenes.iter().map(|(id, els)| (Some(id.as_str()), els));
        let places = scenes.chain(self.overlays.values().map(|els| (None, els)));
        let mut out = Vec::new();
        for (scene, elements) in places {
            for e in elements {
                let mut patch = self.patch_of(e, scene);
                if let Some((id, of, over)) = element {
                    if e.id != id || of.is_some_and(|of| Some(of) != scene) {
                        continue;
                    }
                    patch.merge(over);
                }
                let (there, frame) = self.at_rest(e, &patch);
                if let Some(shape) = &there.frame {
                    let id = scene_patch_key(scene.unwrap_or_default(), &e.id);
                    let lines = frame.lines(&id, there.rect, shape);
                    out.extend(lines.into_iter().map(Said::Line));
                }
                if let (Some(data), Some(seen)) = (self.chart_of(e), &there.chart) {
                    let sheet = data.sheet(&seen.to);
                    let scene = scene.unwrap_or_default().to_string();
                    out.push(Said::Sheet { scene, sheet });
                }
            }
        }
        out
    }

    /// What `e` does after its last picture in `scene`, when it is a clip.
    pub(crate) fn at_end_of(&self, e: &ElementSpec, scene: Option<&str>) -> AtEnd {
        match e.kind.as_str() {
            "clip" => self.patch_of(e, scene).at_end.unwrap_or(e.at_end),
            _ => AtEnd::Stay,
        }
    }

    /// When `e` was switched on in `scene`, which was on already.
    fn began(&self, e: &ElementSpec, scene: Option<&str>) -> Option<Began> {
        let key = scene_patch_key(scene.unwrap_or_default(), &e.id);
        self.began.get(&key).copied()
    }

    /// How `e` comes and goes, if anything says so: `entrance`, or the length
    /// its `enterAnimation` and `exitAnimation` have.
    pub(crate) fn entrance_of(&self, e: &ElementSpec, scene: Option<&str>) -> Option<Entrance> {
        let fades = || {
            let frames_in = e.enter_frames.or(e.exit_frames)?;
            Some(Entrance {
                kind: crate::entrance::Kind::Fade,
                frames_in,
                frames_out: e.exit_frames.unwrap_or(frames_in),
            })
        };
        self.patch_of(e, scene)
            .entrance
            .or(e.entrance)
            .or_else(fades)
    }

    /// Every declared element with this id, overlays first (an id may be
    /// declared in more than one scene; a patch changes them all).
    pub fn elements_named<'a>(
        &'a self,
        element_id: &'a str,
    ) -> impl Iterator<Item = &'a ElementSpec> {
        self.overlays
            .values()
            .flatten()
            .chain(self.scenes.values().flatten())
            .filter(move |e| e.id == element_id)
    }

    /// Lay `patch` over what element `element_id` already has changed
    /// (`element.toggle`, `element.set`; v0.4.44 row 5): in `scene` only, or,
    /// with no scene, in every scene and overlay, where it is the last word
    /// on what it changes: each scene's own change gives way field by field
    /// (v0.4.46 row 22). The caller has checked that the element is declared
    /// (in the scene, when one is named).
    pub fn patch_element(&mut self, element_id: &str, scene: Option<&str>, patch: &ElementPatch) {
        let key = match scene {
            Some(s) => scene_patch_key(s, element_id),
            None => {
                let suffix = format!("/{element_id}");
                self.element_patches.retain(|k, own| {
                    if k.ends_with(&suffix) {
                        *own = own.without(patch);
                        !own.is_empty()
                    } else {
                        true
                    }
                });
                element_id.to_string()
            }
        };
        self.element_patches.entry(key).or_default().merge(patch);
    }

    /// Whether scene `scene_id` declares element `element_id`.
    pub fn scene_declares(&self, scene_id: &str, element_id: &str) -> bool {
        self.scenes
            .get(scene_id)
            .is_some_and(|els| els.iter().any(|e| e.id == element_id))
    }

    /// Every element's changes, the whole set, replacing what the engine held
    /// (a present map, even an empty one, is the state; v0.4.44 row 5). One of
    /// what is not in the show changes nothing until it is: an undo may bring
    /// a scene back (v0.4.46 row 37), and only the change of scenes is sent.
    pub fn replace_element_patches(&mut self, patches: HashMap<String, ElementPatch>) {
        for id in patches.keys() {
            let declared = match id.split_once('/') {
                Some((scene, element)) => self.scene_declares(scene, element),
                None => self.elements_named(id).next().is_some(),
            };
            if !declared {
                tracing::warn!(element = %id, "a change names an element that is not in the show; it waits for it");
            }
        }
        self.element_patches = patches;
    }

    /// Build a text layer, resolving the element's template to its packaged
    /// fonts. A template that names no face yields an empty font list, and the
    /// render loop draws nothing — never a host-system fallback (assumption 11).
    pub(crate) fn text_layer(
        &self,
        e: &ElementSpec,
        content: TextContent,
        scroll: bool,
        prepared_only: bool,
    ) -> LayerSource {
        let fonts = e
            .template_id
            .as_deref()
            .and_then(|t| self.template_fonts.get(t))
            .cloned()
            .unwrap_or_default();
        LayerSource::Text(TextLayer {
            element_id: e.id.clone(),
            content,
            color: e.color.unwrap_or([1.0, 1.0, 1.0, 1.0]),
            backing: e.backing,
            text_inset_px: text_inset_px(e.backing, e.backing_padding_px),
            font_asset_ids: fonts,
            scroll,
            speed_px_per_frame: e.speed_px_per_frame,
            prepared_only,
        })
    }

    /// A declared element by id, overlays first, then scenes (§7.10's overlay
    /// level is where a runtime graphic's host normally lives).
    pub fn declared_element(&self, element_id: &str) -> Option<&ElementSpec> {
        self.overlays
            .values()
            .flatten()
            .chain(self.scenes.values().flatten())
            .find(|e| e.id == element_id)
    }

    /// The first declared element that names `template_id`, overlays first
    /// and in a stable order: the box a runtime graphic of that template is
    /// drawn in when the command names no element.
    pub fn template_host(&self, template_id: &str) -> Option<&ElementSpec> {
        let mut overlay_ids: Vec<&String> = self.overlays.keys().collect();
        overlay_ids.sort();
        let mut scene_ids: Vec<&String> = self.scenes.keys().collect();
        scene_ids.sort();
        overlay_ids
            .into_iter()
            .filter_map(|id| self.overlays.get(id))
            .chain(scene_ids.into_iter().filter_map(|id| self.scenes.get(id)))
            .flatten()
            .find(|e| e.template_id.as_deref() == Some(template_id))
    }

    /// The package's breaking-banner template: the first declared with that
    /// class (§6.5 class 3).
    pub fn breaking_template(&self) -> Option<&str> {
        self.template_order
            .iter()
            .find(|id| self.template_kind.get(*id).map(String::as_str) == Some("breakingBanner"))
            .map(String::as_str)
    }

    /// What the changed scenes have as written: any of it may be put back.
    fn as_written(&self) -> impl Iterator<Item = &ElementSpec> {
        let changed = self.changed_scenes.values();
        changed.flat_map(|c| c.written.iter().flatten())
    }

    /// Every `cameraId` the show's elements name, overlays and scenes, sorted
    /// and once each: the cameras that run. One the package names runs also
    /// while no scene has it, since it may be put back (v0.4.46 row 37); and
    /// one that is seen leaving, until it has.
    pub fn camera_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .cameras_in_the_show()
            .map(str::to_string)
            .chain(self.moves.cameras_leaving().map(|(id, _)| id.to_string()))
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    fn cameras_in_the_show(&self) -> impl Iterator<Item = &str> {
        self.overlays
            .values()
            .flatten()
            .chain(self.scenes.values().flatten())
            .chain(self.as_written())
            .filter(|e| e.kind == "camera")
            .filter_map(|e| e.camera_id.as_deref())
    }

    /// Every guest the show has a place for, sorted and once each.
    pub fn guest_ids(&self) -> std::collections::BTreeSet<String> {
        self.overlays
            .values()
            .flatten()
            .chain(self.scenes.values().flatten())
            .chain(self.as_written())
            .filter_map(|e| e.guest_id.clone())
            .collect()
    }

    /// The frame in which the last camera that is only seen leaving has left.
    pub fn camera_leaves_until(&self) -> Option<u64> {
        let gone = |id: &str| !self.cameras_in_the_show().any(|c| c == id);
        let leaving = self.moves.cameras_leaving();
        leaving.filter(|(id, _)| gone(id)).map(|(_, f)| f).max()
    }

    /// What has left by `now` is gone; all of it when the clock stands
    /// (`None`), and what was on its way is where it is to be.
    pub fn forget_what_left(&mut self, now: Option<u64>) {
        match now {
            Some(frame) => self.moves.forget(frame),
            None => self.moves = Default::default(),
        }
    }

    /// Whether any element of the package shows the web page `browser_id`.
    pub fn has_browser(&self, browser_id: &str) -> bool {
        self.overlays
            .values()
            .flatten()
            .chain(self.scenes.values().flatten())
            .chain(self.as_written())
            .any(|e| e.kind == "browser" && e.browser_id.as_deref() == Some(browser_id))
    }

    /// Every declared ticker element, overlays and scenes: the elements a
    /// `ticker.override` re-points at its items.
    pub fn declared_tickers(&self) -> Vec<&ElementSpec> {
        self.overlays
            .values()
            .flatten()
            .chain(self.scenes.values().flatten())
            .filter(|e| e.kind == "ticker")
            .collect()
    }

    pub(crate) fn layer_for(&self, seen: &Seen, at: Option<u64>) -> Option<Layer> {
        let (e, scene) = (seen.e, seen.scene);
        let source = match e.kind.as_str() {
            "group" | "sceneRef" => LayerSource::Together {
                scene: e.scene_ref.clone(),
                layers: seen
                    .within
                    .iter()
                    .filter_map(|s| self.layer_for(s, at))
                    .collect(),
            },
            // A graphic with text on it is text; a graphic without is the solid
            // fill it always was. Both reach the same `draw_for`.
            "graphic" if e.text.is_some() => {
                self.text_layer(e, TextContent::Static(e.text.clone()?), false, false)
            }
            "graphic" => LayerSource::Solid(e.color.unwrap_or(PLACEHOLDER_GRAPHIC)),
            "ticker" => self.text_layer(e, TextContent::Static(e.text.clone()?), true, false),
            "clock" => self.text_layer(e, TextContent::Clock(e.clock.clone()?), false, false),
            "camera" => LayerSource::Live {
                source_id: crate::live::camera_source_id(e.camera_id.as_deref()?),
            },
            // A guest's picture (PR D): the same live layer as a camera, fed
            // by the guest's session (`guest.rs`) once `guest.connect` runs.
            "guest" => LayerSource::Live {
                source_id: crate::live::guest_source_id(e.guest_id.as_deref()?),
            },
            // A web page's picture (v0.4.46 row 28), once `browser.open` has
            // opened one: until then the layer draws nothing.
            "browser" => LayerSource::Live {
                source_id: crate::live::browser_source_id(e.browser_id.as_deref()?),
            },
            // Words in a frame: there is no picture in it.
            "card" => LayerSource::Solid([0.0; 4]),
            // How it is seen now is in its look, below.
            "chart" => {
                let data = self.chart_of(e)?.clone();
                LayerSource::Chart {
                    asset_id: e.asset_id.clone()?,
                    seen: self.look_at(e, scene, at)?.chart?,
                    data,
                }
            }
            // Those of its pictures that are there: one that is still loading,
            // or that the show is without, is passed over.
            "slideshow" => {
                let mut slides = e.slides.clone()?;
                slides.asset_ids.retain(|a| self.images.contains_key(a));
                LayerSource::Slides {
                    scene: scene.map(str::to_string),
                    element_id: e.id.clone(),
                    slides,
                }
            }
            "clip" | "videoLoop" => {
                let asset = e.asset_id.as_deref()?;
                match self.asset_kind.get(asset).map(String::as_str) {
                    Some("image") if self.images.contains_key(asset) => {
                        LayerSource::Image(asset.to_string())
                    }
                    // Prompt 05: video is drawn. The scope boundary Prompt 04
                    // drew is gone; a genuine decode failure is now a fault the
                    // caller reports as `itemEvent: decodeError`.
                    Some("video") | Some("alphaVideo") => LayerSource::Video {
                        asset_id: asset.to_string(),
                        looping: e.kind == "videoLoop",
                        play: Play {
                            scene: scene.map(str::to_string),
                            element: e.id.clone(),
                            began: self.began(e, scene),
                            at_end: self.at_end_of(e, scene),
                            leaves_in: self.entrance_of(e, scene).map(|w| match w.kind {
                                crate::entrance::Kind::Cut => 0,
                                _ => w.frames_out,
                            }),
                        },
                    },
                    _ => return None,
                }
            }
            _ => return None,
        };
        let look = self.look_at(e, scene, at)?;
        let frame = self.framed(e, scene, &look, at);
        if e.is_card() && frame.is_none() {
            return None;
        }
        Some(Layer {
            source,
            frame,
            rect: look.rect,
            crop: look.crop,
            key: self.patch_of(e, scene).key.unwrap_or(e.key),
            effects: look.effects,
            opacity: look.alpha,
            z: e.z,
            out_after: None,
        })
    }
}

pub const FULL_RECT: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
/// The generated slate colour, used for `slate` items and for a fallback whose
/// asset could not be decoded.
pub const SLATE_COLOR: [f32; 4] = [0.75, 0.35, 0.05, 1.0];
const PLACEHOLDER_GRAPHIC: [f32; 4] = [0.5, 0.5, 0.5, 1.0];

fn index_sequence(sequence: Option<&serde_json::Value>, idx: &mut PackageIndex) {
    let Some(items) = sequence
        .and_then(|s| s.get("items"))
        .and_then(|i| i.as_array())
    else {
        return;
    };
    for item in items {
        let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Some(kind) = item.get("kind").and_then(|v| v.as_str()) {
            idx.item_kind.insert(id.to_string(), kind.to_string());
        }
        idx.item_audio_policy.insert(
            id.to_string(),
            item.get("audioPolicy")
                .and_then(|v| v.as_str())
                .unwrap_or("clip")
                .to_string(),
        );
        if let Some(scene) = item.get("sceneRef").and_then(|v| v.as_str()) {
            idx.item_scene.insert(id.to_string(), scene.to_string());
        }
        let cues: Vec<crate::record::captions::PackageCue> = item
            .get("captions")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|c| {
                        Some(crate::record::captions::PackageCue {
                            at_frame: c.get("atFrame")?.as_u64()?,
                            text: c.get("text")?.as_str()?.to_string(),
                            duration_frames: c.get("durationFrames").and_then(|v| v.as_u64()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !cues.is_empty() {
            idx.item_captions.insert(
                id.to_string(),
                crate::record::captions::ItemCaptions {
                    cues,
                    item_duration_frames: item.get("durationFrames").and_then(|v| v.as_u64()),
                },
            );
        }
    }
}

fn element_spec(e: &serde_json::Value) -> Option<ElementSpec> {
    // Lenient on air, but never silent: an element dropped here is a piece of
    // the picture that will not be there, and someone will be looking at a
    // black frame wondering why.
    let Some(id) = e.get("id").and_then(|v| v.as_str()).map(str::to_string) else {
        tracing::warn!(element = %e, "scene element has no id; skipping");
        return None;
    };
    let Some(kind) = e.get("kind").and_then(|v| v.as_str()).map(str::to_string) else {
        tracing::warn!(element = %id, "scene element has no kind; skipping");
        return None;
    };
    let is_camera = kind == "camera";
    let z = e.get("z").and_then(|v| v.as_i64()).unwrap_or(0);
    let visible = e.get("visible").and_then(|v| v.as_bool()).unwrap_or(true);
    let opacity = e.get("opacity").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
    let color = e
        .get("fields")
        .and_then(|f| f.get("color"))
        .and_then(|c| c.as_str())
        .and_then(parse_hex_rgb);
    // What is no picture wears none (preflight has said so).
    let bare = matches!(kind.as_str(), "graphic" | "ticker" | "clock" | "group");
    let frame = e.get("frame").filter(|_| !bare);
    let frame = frame.and_then(|v| Frame::read(v).ok()).unwrap_or_default();
    Some(ElementSpec {
        id,
        kind,
        z,
        visible,
        asset_id: e
            .get("assetId")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        audio_bus: e
            .get("audio")
            .and_then(|a| a.get("bus"))
            .and_then(|v| v.as_str())
            // A camera's audio is its mic: the mic bus unless it says.
            .unwrap_or(if is_camera { "mic" } else { "clip" })
            .to_string(),
        audio_muted: e
            .get("audio")
            .and_then(|a| a.get("muted"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        audio_gain_db: e
            .get("audio")
            .and_then(|a| a.get("gainDb"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            .clamp(-60.0, 12.0) as f32,
        no_sound: false,
        color,
        backing: backing_of(e.get("fields")),
        backing_padding_px: backing_padding_of(e.get("fields")),
        rect: rect_of(e.get("transform")),
        fills: e.get("fill").and_then(|v| v.as_bool()).unwrap_or(false),
        crop: crop_of(e.get("transform").and_then(|t| t.get("crop"))),
        // Preflight has refused one that does not read.
        key: e.get("chromaKey").and_then(|k| Key::read(k).ok()).flatten(),
        effects: e
            .get("effects")
            .and_then(|v| Effects::read(v).ok())
            .unwrap_or_default(),
        frame,
        chart: e
            .get("chart")
            .and_then(|v| crate::chart::Named::read(v).ok())
            .unwrap_or_default()
            .on(&Default::default()),
        opacity,
        // Preflight has refused one that does not read.
        entrance: e.get("entrance").and_then(|v| Entrance::read(v).ok()),
        at_end: e
            .get("atEnd")
            .and_then(|v| AtEnd::read(v).ok())
            .unwrap_or_default(),
        enter_frames: e
            .get("enterAnimation")
            .and_then(|a| a.get("durationFrames"))
            .and_then(|v| v.as_u64()),
        exit_frames: e
            .get("exitAnimation")
            .and_then(|a| a.get("durationFrames"))
            .and_then(|v| v.as_u64()),
        template_id: e
            .get("templateId")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        text: text_of(e.get("fields")),
        clock: clock_of(e.get("clock")),
        speed_px_per_frame: e
            .get("fields")
            .and_then(|f| f.get("speedPxPerFrame"))
            .and_then(|v| v.as_f64())
            .unwrap_or(DEFAULT_TICKER_SPEED_PX_PER_FRAME as f64) as f32,
        camera_id: e
            .get("cameraId")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        guest_id: e
            .get("guestId")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        browser_id: e
            .get("browserId")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        scene_ref: e
            .get("sceneRef")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        slides: e.get("slides").and_then(crate::slides::Slides::read),
        children: e
            .get("children")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
    })
}

/// Default ticker speed, in pixels per master frame.
///
/// 4 px/frame at the 30 fps house rate is 120 px/s — a 1920-wide item crosses
/// in 16 s, which is the pace news tickers actually run at. The package may
/// state its own via `fields.speedPxPerFrame`; this is only what an item that
/// says nothing gets.
pub const DEFAULT_TICKER_SPEED_PX_PER_FRAME: f32 = 4.0;

/// The text an element draws, gathered from the fields §6.5's templates declare.
///
/// Field names follow the template classes: a ticker carries `text`, a banner
/// and a lower third carry `headline` (plus `subhead`), a name strap carries
/// `name` (plus `role`). Absent fields yield `None`, which draws nothing — an
/// element whose text has not been filled in is empty, not a placeholder.
pub(crate) fn text_of(fields: Option<&serde_json::Value>) -> Option<String> {
    let f = fields?;
    let get = |k: &str| f.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty());
    let primary = get("text")
        .or_else(|| get("headline"))
        .or_else(|| get("name"))?;
    match get("subhead").or_else(|| get("role")) {
        Some(secondary) => Some(format!("{primary}\n{secondary}")),
        None => Some(primary.to_string()),
    }
}

/// `element.clock` → [`ClockSpec`], with the schema's own defaults.
fn clock_of(clock: Option<&serde_json::Value>) -> Option<ClockSpec> {
    let c = clock?;
    Some(ClockSpec {
        show_elapsed: c.get("mode").and_then(|v| v.as_str()) == Some("showElapsed"),
        format: c
            .get("format")
            .and_then(|v| v.as_str())
            .unwrap_or("HH:mm:ss")
            .to_string(),
        blink_colon: c
            .get("blinkColon")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    })
}

/// A picture of `shape` (its own box in the whole View) in the middle of
/// `area`: as large as it goes in it, or, where it `fills` it, as large as
/// nothing of `area` is left. The control plane's `placedIn`.
fn placed_in(area: [f32; 4], shape: [f32; 4], fills: bool) -> [f32; 4] {
    let (across, up) = (area[2] / shape[2], area[3] / shape[3]);
    let scale = if fills {
        across.max(up)
    } else {
        across.min(up)
    };
    if !scale.is_finite() {
        return area;
    }
    let (w, h) = (shape[2] * scale, shape[3] * scale);
    let (x, y) = (area[0] + (area[2] - w) / 2.0, area[1] + (area[3] - h) / 2.0);
    [x, y, w, h]
}

/// Transform → normalized destination rect. Absent fields mean full frame.
pub(crate) fn rect_of(transform: Option<&serde_json::Value>) -> [f32; 4] {
    let Some(t) = transform else { return FULL_RECT };
    let get = |k: &str, d: f64| t.get(k).and_then(|v| v.as_f64()).unwrap_or(d) as f32;
    [get("x", 0.0), get("y", 0.0), get("w", 1.0), get("h", 1.0)]
}

/// A text element's backing fill, from its fields: `backingColor` (`#rrggbb`)
/// at `backingOpacity` (0 to 1, clamped; 1 when absent). No `backingColor`, or
/// one that does not parse, is no backing: the text is drawn bare, as before.
/// The same two fields on a declared element and on a `graphic.show`, read
/// the way `color` is.
pub fn backing_of(fields: Option<&serde_json::Value>) -> Option<[f32; 4]> {
    let fields = fields?;
    let [r, g, b, _] = parse_hex_rgb(fields.get("backingColor")?.as_str()?)?;
    let opacity = fields
        .get("backingOpacity")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0)
        .clamp(0.0, 1.0) as f32;
    Some([r, g, b, opacity])
}

/// The text's inset inside its backing, in View pixels: `fields.backingPadding`
/// (a number, clamped to 0 to 512). Absent, or not a number: `None`.
pub fn backing_padding_of(fields: Option<&serde_json::Value>) -> Option<f32> {
    let p = fields?.get("backingPadding")?.as_f64()?;
    p.is_finite().then(|| p.clamp(0.0, 512.0) as f32)
}

/// How far a text layer's text sits inside its box: the backing's padding
/// when it has a backing, else 0. Padding without a backing does nothing:
/// it is the text's offset inside the bar.
pub fn text_inset_px(backing: Option<[f32; 4]>, padding_px: Option<f32>) -> f32 {
    match backing {
        Some(_) => padding_px.unwrap_or(0.0),
        None => 0.0,
    }
}

pub(crate) fn parse_hex_rgb(s: &str) -> Option<[f32; 4]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([
        ((v >> 16) & 0xff) as f32 / 255.0,
        ((v >> 8) & 0xff) as f32 / 255.0,
        (v & 0xff) as f32 / 255.0,
        1.0,
    ])
}

fn parse_quality(s: &str) -> Option<nbe_protocol::QualityProfile> {
    use nbe_protocol::QualityProfile as Q;
    match s {
        "potato" => Some(Q::Potato),
        "consumer" => Some(Q::Consumer),
        "pro" => Some(Q::Pro),
        "reference" => Some(Q::Reference),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Transitions (Step 2): quantized to master-clock frames.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionKind {
    Cut,
    Mix,
    /// §7.9's "mask tween" (v0.4.43 row 1; build order C1): the incoming
    /// item, whole, revealed by a hard edge crossing the frame in the
    /// transition's [`WipeDirection`] over its duration.
    Wipe,
    /// §7.9's "alpha overlay + audio with a defined cut point" (v0.4.43 row
    /// 2; build order C1's sibling C2): a cut at the sting's cut point, the
    /// transition's `start_frame`. The sting's clip and its audio are a
    /// one-shot of their own ([`StingPlay`]), which a later take does not
    /// stop.
    Sting,
    /// The Move (v0.4.46 row 18; sheet 1 A9, the visual half): what is in
    /// both scenes moves from where it was to where it goes, and the rest
    /// fades ([`move_between`]).
    Move,
    /// The slide (v0.4.46 row 20; sheet 1 C3, "slide/swipe"): the incoming
    /// scene travels in from the edge behind the transition's
    /// [`WipeDirection`] and pushes the outgoing scene out ahead of it, on
    /// the transition's easing ([`slide_offsets`]).
    Slide,
    /// The swipe (v0.4.46 row 20): the incoming scene travels in as a
    /// slide's does, over the outgoing scene, which stays where it is.
    Swipe,
    /// The dip (v0.4.46 row 20; sheet 1 C3, "fade-to-colour"): the outgoing
    /// scene fades to the transition's colour over the first half, and the
    /// incoming scene fades up from it over the second ([`dip_alphas`]).
    Dip,
}

impl TransitionKind {
    /// A timed transition: it runs over `duration_frames`, both items on the
    /// View while it does (a mix, a wipe, a move, a slide, a swipe or a dip;
    /// a cut snaps).
    pub fn is_timed(self) -> bool {
        matches!(
            self,
            Self::Mix | Self::Wipe | Self::Move | Self::Slide | Self::Swipe | Self::Dip
        )
    }

    /// A take landing mid-transition starts from the displayed state, frozen
    /// beneath it ([`Underlay`]), only when this kind's picture is one item
    /// at one alpha over a part of the frame: a mix's or a wipe's. Every
    /// other timed kind (a move, a slide, a swipe, a dip) snaps done instead.
    pub fn freezes_when_interrupted(self) -> bool {
        matches!(self, Self::Mix | Self::Wipe)
    }
}

/// Which item's clock a moved layer reads (§12.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveSide {
    /// In the outgoing scene only: it reads the outgoing item's clock.
    From,
    /// In the incoming scene (alone, or in both): it reads the incoming
    /// item's clock, so nothing jumps when the move completes.
    To,
}

/// Where a layer comes from, for the Move's second pairing: the same source
/// in both scenes is the same thing moving (principle 7: an element is a
/// thing in a scene, its source where it comes from). A solid fill comes
/// from nowhere: it pairs only by its element's id.
fn move_key(source: &LayerSource) -> Option<String> {
    match source {
        LayerSource::Live { source_id } => Some(format!("live:{source_id}")),
        LayerSource::Video { asset_id, .. } => Some(format!("video:{asset_id}")),
        LayerSource::Image(asset_id) => Some(format!("image:{asset_id}")),
        LayerSource::Chart { asset_id, .. } => Some(format!("chart:{asset_id}")),
        LayerSource::Text(t) => Some(format!("text:{}", t.element_id)),
        LayerSource::Slides { element_id, .. } => Some(format!("slides:{element_id}")),
        LayerSource::Together { scene, .. } => scene.as_ref().map(|s| format!("scene:{s}")),
        LayerSource::Solid(_) => None,
    }
}

/// The Move's easing (§7.9: a preset's `easing`; v0.4.46 row 18). The
/// schema's `cubicBezier` and `spring` name no parameters to draw them by:
/// the control plane sends neither, preflight warns (`moveEasing`), and the
/// move is drawn `easeInOut`, the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MoveEasing {
    Linear,
    EaseIn,
    EaseOut,
    /// Slow out, slow in.
    #[default]
    EaseInOut,
}

impl MoveEasing {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "linear" => Some(Self::Linear),
            "easeIn" => Some(Self::EaseIn),
            "easeOut" => Some(Self::EaseOut),
            "easeInOut" => Some(Self::EaseInOut),
            _ => None,
        }
    }

    /// How far along the way `progress` of the time is (cubic curves).
    pub fn apply(self, progress: f32) -> f32 {
        let p = progress.clamp(0.0, 1.0);
        match self {
            Self::Linear => p,
            Self::EaseIn => p * p * p,
            Self::EaseOut => 1.0 - (1.0 - p).powi(3),
            Self::EaseInOut => p * p * (3.0 - 2.0 * p),
        }
    }
}

/// The default easing's curve, [`MoveEasing::EaseInOut`].
pub fn move_ease(progress: f32) -> f32 {
    MoveEasing::EaseInOut.apply(progress)
}

/// A scene's layers with the id of the element each draws (`None` for one
/// no element declares: a slate's solid).
pub type IdentifiedLayers = Vec<(Option<String>, Layer)>;

/// The View `progress` of the way through a Move from `from` to `to`
/// (v0.4.46 row 18; §7.9's state diff, AC-23), bottom-up.
///
/// An element in both scenes moves: its rect and opacity (a fill's colour
/// too) go from the outgoing scene's to the incoming's on `easing`, at the
/// incoming scene's z. Elements pair by id first (§7.9: "two element-state
/// maps keyed by element ID"), when the two draw the same source or are
/// both fills; what is left pairs by source, in order, so a camera moves
/// whatever its element is called in each scene.
///
/// An element in the incoming scene only fades in over the first half of
/// the time; one in the outgoing scene only fades out over the second half:
/// two full-frame backgrounds never dip to black between them, and the
/// outgoing one is under the incoming one at the same z.
pub fn move_between(
    from: &[(Option<String>, Layer)],
    to: &[(Option<String>, Layer)],
    progress: f32,
    easing: MoveEasing,
) -> Vec<(Layer, MoveSide)> {
    let p = progress.clamp(0.0, 1.0);
    let e = easing.apply(p);
    let fade_in = (2.0 * p).min(1.0);
    let fade_out = (2.0 * (1.0 - p)).min(1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * e;
    let same_thing = |a: &LayerSource, b: &LayerSource| match (a, b) {
        (LayerSource::Solid(_), LayerSource::Solid(_)) => true,
        // Two groups of one name.
        (LayerSource::Together { scene: None, .. }, LayerSource::Together { scene: None, .. }) => {
            true
        }
        _ => move_key(a).is_some() && move_key(a) == move_key(b),
    };
    let mut used = vec![false; from.len()];
    let mut pair: Vec<Option<usize>> = vec![None; to.len()];
    for (n, (id, l)) in to.iter().enumerate() {
        let Some(id) = id else { continue };
        if let Some(i) = (0..from.len()).find(|&i| {
            !used[i]
                && from[i].0.as_deref() == Some(id.as_str())
                && same_thing(&from[i].1.source, &l.source)
        }) {
            used[i] = true;
            pair[n] = Some(i);
        }
    }
    for (n, (_, l)) in to.iter().enumerate() {
        let Some(k) = (pair[n].is_none()).then(|| move_key(&l.source)).flatten() else {
            continue;
        };
        if let Some(i) = (0..from.len())
            .find(|&i| !used[i] && move_key(&from[i].1.source).as_deref() == Some(k.as_str()))
        {
            used[i] = true;
            pair[n] = Some(i);
        }
    }
    // (z, rank, order): the outgoing scene's layers under the incoming's at
    // the same z; otherwise each scene's own order.
    let mut out: Vec<((i64, u8, usize), Layer, MoveSide)> = Vec::new();
    for (n, (_, l)) in to.iter().enumerate() {
        let layer = match pair[n] {
            Some(i) => {
                let f = &from[i].1;
                let source = match (&f.source, &l.source) {
                    (LayerSource::Solid(a), LayerSource::Solid(b)) => LayerSource::Solid([
                        lerp(a[0], b[0]),
                        lerp(a[1], b[1]),
                        lerp(a[2], b[2]),
                        lerp(a[3], b[3]),
                    ]),
                    (
                        LayerSource::Chart { seen: a, .. },
                        LayerSource::Chart {
                            asset_id,
                            data,
                            seen: b,
                        },
                    ) => LayerSource::Chart {
                        asset_id: asset_id.clone(),
                        data: data.clone(),
                        seen: crate::chart::Seen::between(Some(*a), Some(*b), e).unwrap_or(*b),
                    },
                    _ => l.source.clone(),
                };
                let from_to = |a: [f32; 4], b: [f32; 4]| std::array::from_fn(|i| lerp(a[i], b[i]));
                Layer {
                    source,
                    rect: from_to(f.rect, l.rect),
                    crop: from_to(f.crop, l.crop),
                    // A wall is out, or it is there: as in the scene it goes to.
                    key: l.key,
                    effects: f.effects.toward(l.effects, e),
                    frame: Framed::between(f.frame.as_ref(), l.frame.as_ref(), (f.rect, l.rect), e),
                    opacity: lerp(f.opacity, l.opacity),
                    z: l.z,
                    out_after: l.out_after,
                }
            }
            None => Layer {
                opacity: l.opacity * fade_in,
                ..l.clone()
            },
        };
        out.push(((l.z, 1, n), layer, MoveSide::To));
    }
    for (n, (_, f)) in from.iter().enumerate() {
        if !used[n] {
            out.push((
                (f.z, 0, n),
                Layer {
                    opacity: f.opacity * fade_out,
                    ..f.clone()
                },
                MoveSide::From,
            ));
        }
    }
    out.sort_by_key(|(k, _, _)| *k);
    out.into_iter()
        .filter(|(_, l, _)| l.opacity > 0.0)
        .map(|(_, l, s)| (l, s))
        .collect()
}

/// A sting playing over the View (v0.4.43 row 2): its clip, full frame, from
/// `start_frame` for the clip's own length, above the transition and below
/// the overlays (§7.10: `View = overlay(transition(A, B))`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StingPlay {
    pub asset_id: String,
    pub start_frame: u64,
}

/// Which way a wipe's edge travels (v0.4.43 row 1): `Right` reveals the
/// incoming item from the left edge, the edge moving right; `Left` from the
/// right edge; `Down` from the top; `Up` from the bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WipeDirection {
    #[default]
    Right,
    Left,
    Down,
    Up,
}

impl WipeDirection {
    /// The payload's word for it (`right`, `left`, `down`, `up`).
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "right" => Some(Self::Right),
            "left" => Some(Self::Left),
            "down" => Some(Self::Down),
            "up" => Some(Self::Up),
            _ => None,
        }
    }

    /// The way the edge travels, as a unit step in the frame's normalised
    /// coordinates (y grows downward).
    pub fn travel(self) -> [f32; 2] {
        match self {
            Self::Right => [1.0, 0.0],
            Self::Left => [-1.0, 0.0],
            Self::Down => [0.0, 1.0],
            Self::Up => [0.0, -1.0],
        }
    }

    /// The part of the frame the incoming item covers at `progress` (0..=1),
    /// as `[x0, y0, x1, y1]` in the frame's normalised coordinates.
    pub fn revealed(self, progress: f32) -> [f32; 4] {
        let p = progress.clamp(0.0, 1.0);
        match self {
            Self::Right => [0.0, 0.0, p, 1.0],
            Self::Left => [1.0 - p, 0.0, 1.0, 1.0],
            Self::Down => [0.0, 0.0, 1.0, p],
            Self::Up => [0.0, 1.0 - p, 1.0, 1.0],
        }
    }
}

/// The form of the opening a wipe makes (v0.4.46 row 61).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WipeShape {
    /// A straight edge that crosses the frame.
    #[default]
    Edge,
    /// The same from corner to corner: `Right` from the top left, `Left` from
    /// the bottom right, `Down` from the top right, `Up` from the bottom left.
    Diagonal,
    /// A circle that opens from the middle; `Left` and `Up` close to it.
    Circle,
    /// A clock's hand from twelve; `Left` and `Up` go round the other way.
    Clock,
    /// Two doors that open from the middle: `Right` to the sides, `Down` up
    /// and down; `Left` and `Up` are the same two closing.
    Doors,
    /// Eight slats that open together, each as an edge does.
    Blinds,
}

impl WipeShape {
    /// The payload's word for it.
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "edge" => Some(Self::Edge),
            "diagonal" => Some(Self::Diagonal),
            "circle" => Some(Self::Circle),
            "clock" => Some(Self::Clock),
            "doors" => Some(Self::Doors),
            "blinds" => Some(Self::Blinds),
            _ => None,
        }
    }
}

/// How a wipe opens (v0.4.46 row 61): its shape, or a picture of the show
/// whose dark parts open first (`Left` and `Up`: its light ones), and how wide
/// its edge is, 0 to 1 of the whole way.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Opening {
    pub shape: WipeShape,
    pub picture: Option<String>,
    pub softness: f32,
}

/// An opening on its way: the new scene is there where it has been.
#[derive(Debug, Clone, PartialEq)]
pub struct Mask {
    pub opening: Opening,
    pub direction: WipeDirection,
    /// 0 to 1.
    pub progress: f32,
}

/// The narrowest edge: two pixels of the View, so none is a staircase.
const NARROWEST: f32 = 0.001;

impl Mask {
    /// What the shader is told: which shape, how far, how wide the edge and
    /// how wide the frame is for its height; then the way it runs. Where on
    /// the frame it comes when, 0 to 1, is `dot(at, run.xy) + run.z` for what
    /// has an edge, and `when * run.x + run.z` for the rest.
    ///
    /// `picture`: whether the one it goes by is there. One that has left the
    /// show leaves its shape.
    pub fn told(&self, picture: bool) -> [[f32; 4]; 2] {
        use WipeDirection::{Down, Left, Right, Up};
        let line = match self.direction {
            Right => [1.0, 0.0, 0.0],
            Left => [-1.0, 0.0, 1.0],
            Down => [0.0, 1.0, 0.0],
            Up => [0.0, -1.0, 1.0],
        };
        let round = match self.direction {
            Right | Down => [1.0, 0.0, 0.0],
            Left | Up => [-1.0, 0.0, 1.0],
        };
        let (which, run) = match self.opening.shape {
            _ if picture => (6.0, round),
            WipeShape::Edge => (1.0, line),
            WipeShape::Diagonal => {
                let run = match self.direction {
                    Right => [0.5, 0.5, 0.0],
                    Left => [-0.5, -0.5, 1.0],
                    Down => [-0.5, 0.5, 0.5],
                    Up => [0.5, -0.5, 0.5],
                };
                (1.0, run)
            }
            WipeShape::Circle => (2.0, round),
            WipeShape::Clock => (3.0, round),
            WipeShape::Doors => (
                4.0,
                match self.direction {
                    Right | Left => [1.0, 0.0, 0.0],
                    Down | Up => [0.0, 1.0, 0.0],
                },
            ),
            WipeShape::Blinds => (5.0, line),
        };
        let closes = f32::from(matches!(self.direction, Left | Up));
        let soft = self.opening.softness.clamp(NARROWEST, 1.0);
        let wide = crate::render::VIEW_W as f32 / crate::render::VIEW_H as f32;
        [
            [which, self.progress, soft, wide],
            [run[0], run[1], run[2], closes],
        ]
    }
}

/// An in-flight transition between two items on the View bus.
#[derive(Debug, Clone)]
pub struct Transition {
    pub from_item: Option<String>,
    /// The master frame the OUTGOING item went on air. A mix renders both
    /// scenes, and each must be read at its own point in its own timeline.
    pub from_start_frame: u64,
    /// The frame `item.stop` stopped it at, if it did: it goes out as the
    /// picture it holds, and comes back so (v0.4.46 row 80).
    pub from_hold: Option<u64>,
    pub to_item: String,
    pub kind: TransitionKind,
    /// A wipe's edge direction; read only when `kind` is `Wipe`.
    pub direction: WipeDirection,
    /// How a wipe opens (v0.4.46 row 61); read only when `kind` is `Wipe`.
    pub opening: Opening,
    pub duration_frames: u64,
    /// The first frame on which the transition is visible. A transition never
    /// begins mid-frame: the control plane's directive lands, and the next
    /// boundary is where it takes effect.
    pub start_frame: u64,
    /// Frozen mid-mix underlay (Step 1): when a MIX take lands while another
    /// mix is still in flight, the interrupted blend is frozen here instead
    /// of discarded — the old transition's layers (base plus to_item at its
    /// frozen α; a zero-α to_item is skipped, and an empty result means no
    /// underlay at all) composite beneath the new to_item at its fresh α,
    /// so the new transition starts from the displayed state. Dropped (reads
    /// as absent) the frame the new transition completes. `None` on every
    /// other path: a cut landing mid-mix snaps (no underlay — a cut is
    /// supposed to jump), and a take after a completed mix is ordinary.
    ///
    /// The underlay is FLAT (depth 1 by construction): chained mid-mix
    /// interrupts extend `layers`, never nest. See [`Underlay`].
    pub underlay: Option<Underlay>,
    /// A take the operator's hand holds (the T-bar, v0.4.46 row 9). `None`
    /// for a timed take, whose progress is the clock's over
    /// `duration_frames`.
    pub hand: Option<Hand>,
    /// A move's easing (v0.4.46 row 18), and a slide's or a swipe's (row
    /// 20); read only for those kinds.
    pub easing: MoveEasing,
    /// A dip's colour (v0.4.46 row 20), RGBA 0..1; read only for
    /// [`TransitionKind::Dip`]. Black when the take names none.
    pub color: [f32; 4],
}

/// Where a hand has a take (v0.4.46 row 9), or, let go, the way it takes from
/// there by itself (row 80).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hand {
    /// Held at this position, 0 to 1, wherever the clock is; 1 completes it.
    At(f32),
    /// Let go: from `from` to `to`, 0 (it goes back) or 1 (it is finished),
    /// over `frames` from the frame `start`. There it is complete.
    Going {
        from: f32,
        to: f32,
        start: u64,
        frames: u64,
    },
}

impl Hand {
    pub fn position(&self, frame: u64) -> f32 {
        match *self {
            Hand::At(p) => p.clamp(0.0, 1.0),
            Hand::Going { to, .. } if self.is_through(frame) => to,
            Hand::Going {
                from,
                to,
                start,
                frames,
            } => from + (to - from) * (frame.saturating_sub(start) as f32 / frames as f32),
        }
    }

    /// Nothing of the transition is left to draw.
    pub fn is_through(&self, frame: u64) -> bool {
        match *self {
            Hand::At(p) => p >= 1.0,
            Hand::Going { start, frames, .. } => frame >= start + frames,
        }
    }
}

/// A dip's colour when the take names none.
pub const DIP_BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// Where a slide or a swipe draws each scene at `progress` (v0.4.46 row 20):
/// the offset of the outgoing scene (`None` when it is not drawn moved: a
/// swipe leaves it where it is) and of the incoming scene, in the frame's
/// normalised coordinates. The incoming scene starts one frame's width (or
/// height) behind the edge and ends in place; a slide's outgoing scene goes
/// the same distance ahead of it, so the two stay joined at the edge.
pub fn slide_offsets(
    kind: TransitionKind,
    direction: WipeDirection,
    easing: MoveEasing,
    progress: f32,
) -> (Option<[f32; 2]>, [f32; 2]) {
    let e = easing.apply(progress);
    let [tx, ty] = direction.travel();
    let incoming = [-(1.0 - e) * tx, -(1.0 - e) * ty];
    let outgoing = match kind {
        TransitionKind::Slide => Some([e * tx, e * ty]),
        _ => None,
    };
    (outgoing, incoming)
}

/// A scene drawn `offset` away from where it stands.
pub fn shifted(mut scene: ResolvedScene, offset: [f32; 2]) -> ResolvedScene {
    for layer in &mut scene.layers {
        layer.rect[0] += offset[0];
        layer.rect[1] += offset[1];
    }
    scene
}

/// A dip's two levels at `progress` (v0.4.46 row 20): the colour's over the
/// outgoing scene, and the incoming scene's over the colour. The colour comes
/// up over the first half (the outgoing scene gone at the middle) and the
/// incoming scene comes up over the second, so the middle frame is the colour
/// alone.
pub fn dip_alphas(progress: f32) -> (f32, f32) {
    let p = progress.clamp(0.0, 1.0);
    if p < 0.5 {
        (p * 2.0, 0.0)
    } else {
        (1.0, p * 2.0 - 1.0)
    }
}

/// The whole frame in one colour: a dip's middle.
pub fn solid_scene(color: [f32; 4]) -> ResolvedScene {
    ResolvedScene {
        layers: vec![Layer {
            source: LayerSource::Solid(color),
            rect: FULL_RECT,
            crop: FULL_RECT,
            key: None,
            effects: Effects::NONE,
            opacity: 1.0,
            z: 0,
            out_after: None,
            frame: None,
        }],
    }
}

/// A take's colour word (`#rrggbb`), as a dip draws it.
pub fn parse_dip_color(word: &str) -> Option<[f32; 4]> {
    parse_hex_rgb(word)
}

/// The frozen remains of interrupted mixes: the displayed composite as it
/// stood at the interrupting take's `start_frame − 1` — the last blended
/// frame the audience saw — as a flat bottom-up layer list.
///
/// WHY FLAT (collapse rule): the render path reads exactly three things from
/// a frozen level — its item ref, its frozen alpha, and its `t0` (§12.1
/// clock). The interrupted `Transition` shells around them (progress,
/// duration, kind, start_frame) are never consulted again after the freeze,
/// so nesting whole `Transition`s retains dead metadata at O(depth) clone
/// cost per take — O(n²) over a chain — plus an O(depth) re-walk every frame.
/// A chained interrupt therefore appends ONE [`FrozenLayer`] (the outgoing
/// transition's to_item at its frozen α) onto the already-frozen layers
/// instead of wrapping the old transition: the visible frame IS this
/// flattened top blend, and nothing beneath it is reachable by any path.
#[derive(Debug, Clone)]
pub struct Underlay {
    /// Bottom-up frozen layers. Index 0 is the base as-frozen (alpha 1.0 when
    /// the interrupted transition had a from_item; a chained interrupt clones
    /// the old underlay verbatim, so layers[0] carries whatever alpha it froze
    /// with — always the displayed composite's own base, never a guess). Each further entry is one interrupted
    /// transition's to_item at its frozen alpha. One entry per chained
    /// interrupt — small (item ref + two numbers), and dropped whole when
    /// the new transition completes.
    pub layers: Vec<FrozenLayer>,
}

/// One frozen level of the displayed composite: WHAT (item ref), HOW OPAQUE
/// (alpha frozen at the interrupting take's `start_frame − 1`), and WHEN (the
/// item's own `t0`, so video timelines keep reading their own clocks).
#[derive(Debug, Clone)]
pub struct FrozenLayer {
    pub item: String,
    pub alpha: f32,
    pub t0: u64,
    /// The part of the frame it covered when frozen (an interrupted wipe's
    /// incoming item, v0.4.43 row 1), `[x0, y0, x1, y1]` normalised; `None`
    /// covers the whole frame.
    pub clip: Option<[f32; 4]>,
    /// The opening it was seen through when frozen (v0.4.46 row 61).
    pub mask: Option<Mask>,
}

impl Transition {
    /// The clock a moved layer reads (§12.1; v0.4.46 row 18): an element
    /// only in the outgoing scene the outgoing item's, every other the
    /// incoming item's.
    pub fn move_t0(&self, side: MoveSide, frame: u64) -> u64 {
        match side {
            MoveSide::From => self.from_t0(frame),
            MoveSide::To => self.start_frame,
        }
    }

    /// The outgoing item's clock at `frame`: its start, which goes on with the
    /// frames once it is stopped, so that every source stays where it was.
    pub fn from_t0(&self, frame: u64) -> u64 {
        self.from_start_frame + self.from_held(frame)
    }

    /// For how many frames it has stood still by then.
    pub fn from_held(&self, frame: u64) -> u64 {
        self.from_hold.map_or(0, |at| frame.saturating_sub(at))
    }

    /// Progress at `frame`: 0.0 before the start, 1.0 once complete. A cut is
    /// a mix of duration zero.
    pub fn progress(&self, frame: u64) -> f32 {
        if frame < self.start_frame {
            return 0.0;
        }
        if self.kind == TransitionKind::Cut {
            return 1.0;
        }
        if let Some(hand) = self.hand {
            return hand.position(frame);
        }
        if self.duration_frames == 0 {
            return 1.0;
        }
        let elapsed = frame - self.start_frame;
        if elapsed >= self.duration_frames {
            1.0
        } else {
            elapsed as f32 / self.duration_frames as f32
        }
    }

    pub fn is_complete(&self, frame: u64) -> bool {
        match self.hand {
            Some(hand) => frame >= self.start_frame && hand.is_through(frame),
            None => self.progress(frame) >= 1.0,
        }
    }

    /// How the incoming item draws at `frame` while the transition runs: its
    /// alpha, the part of the frame it covers and the opening it is seen
    /// through. A mix: the progress, the whole frame. A wipe: whole (alpha
    /// 1), over the revealed part, which a hard straight edge has in whole
    /// pixels and any other a mask.
    pub fn incoming_at(&self, frame: u64) -> (f32, Option<[f32; 4]>, Option<Mask>) {
        let progress = self.progress(frame);
        if self.kind != TransitionKind::Wipe {
            return (progress, None, None);
        }
        if self.opening == Opening::default() {
            return (1.0, Some(self.direction.revealed(progress)), None);
        }
        let mask = Mask {
            opening: self.opening.clone(),
            direction: self.direction,
            progress,
        };
        (1.0, None, Some(mask))
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;
    use nbe_core::loop_cache::{self, CachePolicy, LoopSpec};

    fn index_with_loop(loop_json: &str) -> PackageIndex {
        let manifest: serde_json::Value = serde_json::from_str(&format!(
            r#"{{
              "manifestVersion": "0.4",
              "show": {{ "video": {{ "width": 1920, "height": 1080, "frameRate": 30 }} }},
              "assets": [
                {{ "id": "L", "kind": "video", "source": "media/l.mp4", "loop": {loop_json} }}
              ],
              "scenes": [], "rundown": {{ "id": "R", "items": [] }}
            }}"#
        ))
        .expect("fixture parses");
        PackageIndex::build(&manifest, std::path::Path::new("/nonexistent"))
    }

    /// A 100-frame 1080p RGBA8 loop, planned the way the engine plans it.
    fn plan_100_rgba8(budget: loop_cache::CacheBudget) -> loop_cache::CachePlan {
        loop_cache::plan(
            LoopSpec {
                width: 1920,
                height: 1080,
                period_frames: 100,
                has_alpha: false,
                // The engine's decode path is RGBA8 today (`video.rs`).
                yuv_sampling: false,
                gop_frames: 0,
                declared_format: None,
            },
            budget,
        )
    }

    #[test]
    fn an_undeclared_loop_is_planned_against_the_spec_table() {
        // SPEC §12.4: 256 MiB per loop, 512 MiB total. The engine planned every
        // loop against a hardcoded 1024/4096 instead — four and eight times the
        // table — so it held loops preflight had reported as streamed and
        // charged nothing for. Nothing tested it, which is why a placeholder
        // from Prompt 05 survived the section that superseded it.
        let index = index_with_loop(r#"{ "periodFrames": 100 }"#);
        let budget = index.loop_budget("L");
        assert_eq!(budget.per_loop_mib(), loop_cache::DEFAULT_PER_LOOP_MIB);
        assert_eq!(budget.total_mib(), loop_cache::DEFAULT_TOTAL_LOOP_MIB);
        assert_eq!(budget.effective_mib(), 256);

        // And the consequence that made the divergence visible: at 256 MiB a
        // 100-frame RGBA8 loop does NOT fit (32 frames do), so the engine
        // streams it — the same answer preflight reports.
        let plan = plan_100_rgba8(budget);
        assert_eq!(plan.max_frames_by_budget, 32);
        assert_eq!(plan.cache_policy_selected, CachePolicy::Streaming);
    }

    #[test]
    fn a_declared_vram_budget_is_honoured() {
        // The engine read `vramBudgetMib` nowhere, so a package asking for a
        // small cache got a large one.
        let small = index_with_loop(r#"{ "periodFrames": 100, "vramBudgetMib": 128 }"#);
        assert_eq!(small.loop_budget("L").per_loop_mib(), 128);
        assert_eq!(small.loop_budget("L").effective_mib(), 128);

        // A declaration ABOVE §12.4's total is still bounded by it: the total
        // short-loop budget is shared, and one loop may not claim past it.
        let large = index_with_loop(r#"{ "periodFrames": 100, "vramBudgetMib": 1024 }"#);
        assert_eq!(large.loop_budget("L").per_loop_mib(), 1024);
        assert_eq!(
            large.loop_budget("L").effective_mib(),
            loop_cache::DEFAULT_TOTAL_LOOP_MIB,
            "§12.4's total is a ceiling, not a suggestion"
        );

        // An asset with no loop at all falls back to the table.
        assert_eq!(
            small.loop_budget("nosuch").per_loop_mib(),
            loop_cache::DEFAULT_PER_LOOP_MIB
        );
    }
}

#[cfg(test)]
mod move_tests {
    //! v0.4.46 row 18: the Move's layers, frame by frame.
    use super::*;

    fn live(id: &str, rect: [f32; 4], z: i64) -> Layer {
        Layer {
            source: LayerSource::Live {
                source_id: id.into(),
            },
            rect,
            crop: FULL_RECT,
            key: None,
            effects: Effects::NONE,
            opacity: 1.0,
            z,
            out_after: None,
            frame: None,
        }
    }
    fn image(id: &str, rect: [f32; 4], z: i64) -> Layer {
        Layer {
            source: LayerSource::Image(id.into()),
            rect,
            crop: FULL_RECT,
            key: None,
            effects: Effects::NONE,
            opacity: 1.0,
            z,
            out_after: None,
            frame: None,
        }
    }
    /// Each layer its own element id, `e0`, `e1`, … unless given.
    fn scene(layers: Vec<Layer>) -> IdentifiedLayers {
        layers
            .into_iter()
            .enumerate()
            .map(|(i, l)| (Some(format!("e{i}")), l))
            .collect()
    }
    fn ided(layers: Vec<(&str, Layer)>) -> IdentifiedLayers {
        layers
            .into_iter()
            .map(|(id, l)| (Some(id.to_string()), l))
            .collect()
    }
    fn move_between(a: &IdentifiedLayers, b: &IdentifiedLayers, p: f32) -> Vec<(Layer, MoveSide)> {
        super::move_between(a, b, p, MoveEasing::EaseInOut)
    }
    const FULL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    const LEFT_HALF: [f32; 4] = [0.0, 0.25, 0.5, 0.5];

    #[test]
    fn the_same_camera_in_both_scenes_moves_from_where_it_was_to_where_it_goes() {
        let a = scene(vec![live("camera:host", FULL, 0)]);
        let b = scene(vec![
            image("bg", FULL, 0),
            live("camera:host", LEFT_HALF, 1),
        ]);
        let at = |p: f32| move_between(&a, &b, p);
        let cam = |p: f32| {
            at(p)
                .into_iter()
                .find(|(l, _)| {
                    l.source
                        == LayerSource::Live {
                            source_id: "camera:host".into(),
                        }
                })
                .unwrap()
        };
        assert_eq!(cam(0.0).0.rect, FULL, "it starts where it was");
        assert_eq!(cam(1.0).0.rect, LEFT_HALF, "it ends where it goes");
        let mid = cam(0.5).0.rect;
        assert_eq!(
            mid,
            [0.0, 0.125, 0.75, 0.75],
            "halfway on the ease is halfway"
        );
        assert!(
            cam(0.25).0.rect[2] > 0.75 + 0.1,
            "slow out: a quarter of the time is less than a quarter of the way"
        );
        assert_eq!(
            cam(0.5).1,
            MoveSide::To,
            "it reads the incoming item's clock"
        );
        assert_eq!(
            at(0.5).last().unwrap().0.source,
            LayerSource::Live {
                source_id: "camera:host".into()
            },
            "at the incoming z: over the background"
        );
    }

    #[test]
    fn what_is_in_one_scene_only_fades_and_two_backgrounds_never_dip() {
        let a = scene(vec![image("bgA", FULL, 0)]);
        let b = scene(vec![image("bgB", FULL, 0)]);
        let op = |p: f32, id: &str| {
            move_between(&a, &b, p)
                .into_iter()
                .find(|(l, _)| l.source == LayerSource::Image(id.into()))
                .map(|(l, _)| l.opacity)
        };
        assert_eq!(
            op(0.0, "bgB"),
            None,
            "nothing of the incoming one at the start"
        );
        assert_eq!(
            op(0.25, "bgB"),
            Some(0.5),
            "it fades in over the first half"
        );
        assert_eq!(
            op(0.25, "bgA"),
            Some(1.0),
            "the outgoing one stays whole under it"
        );
        assert_eq!(op(0.5, "bgB"), Some(1.0));
        assert_eq!(
            op(0.75, "bgA"),
            Some(0.5),
            "it fades out over the second half, under the incoming one"
        );
        assert_eq!(op(1.0, "bgA"), None);
        let order: Vec<_> = move_between(&a, &b, 0.4)
            .into_iter()
            .map(|(l, s)| (l.source, s))
            .collect();
        assert_eq!(
            order,
            vec![
                (LayerSource::Image("bgA".into()), MoveSide::From),
                (LayerSource::Image("bgB".into()), MoveSide::To)
            ],
            "the outgoing one under the incoming one at the same z, on its own clock"
        );
    }

    #[test]
    fn elements_pair_by_id_first_then_by_source_in_order() {
        // AC-23: "match elements by persistent identity". The second camera
        // element of A is the first of B by id: it is the one that moves
        // there, whatever the order.
        let a = ided(vec![
            ("wide", live("cam", FULL, 1)),
            ("inset", live("cam", LEFT_HALF, 2)),
        ]);
        let b = ided(vec![
            ("inset", live("cam", [0.5, 0.25, 0.5, 0.5], 1)),
            ("other", live("cam", FULL, 2)),
        ]);
        let end = move_between(&a, &b, 1.0);
        let start = move_between(&a, &b, 0.0);
        assert_eq!(
            start.iter().map(|(l, _)| l.rect).collect::<Vec<_>>(),
            vec![LEFT_HALF, FULL],
            "inset from its own box; the rest by source"
        );
        assert_eq!(
            end.iter().map(|(l, _)| l.rect).collect::<Vec<_>>(),
            vec![[0.5, 0.25, 0.5, 0.5], FULL]
        );
        // The same id over another source is not the same thing: it fades.
        let a = ided(vec![("box", image("one", FULL, 1))]);
        let b = ided(vec![("box", image("two", LEFT_HALF, 1))]);
        let mid = move_between(&a, &b, 0.25);
        assert_eq!(mid.len(), 2, "one out, one in: {mid:?}");
        assert_eq!(mid[0].0.rect, FULL, "the outgoing one stays where it was");
    }

    #[test]
    fn a_fill_pairs_by_its_id_alone_and_its_colour_moves_too() {
        let fill = |c: f32, rect: [f32; 4]| Layer {
            source: LayerSource::Solid([c, c, c, 1.0]),
            rect,
            crop: FULL_RECT,
            key: None,
            effects: Effects::NONE,
            opacity: 1.0,
            z: 0,
            out_after: None,
            frame: None,
        };
        let a = ided(vec![("bg", fill(0.0, FULL))]);
        let b = ided(vec![("bg", fill(1.0, LEFT_HALF))]);
        let mid = move_between(&a, &b, 0.5);
        assert_eq!(mid.len(), 1, "{mid:?}");
        assert_eq!(mid[0].0.source, LayerSource::Solid([0.5, 0.5, 0.5, 1.0]));
        assert_eq!(mid[0].0.rect, [0.0, 0.125, 0.75, 0.75]);
        // Two fills under different ids are two things: never paired by source.
        let b = ided(vec![("panel", fill(1.0, LEFT_HALF))]);
        assert_eq!(move_between(&a, &b, 0.5).len(), 2);
    }

    fn together(of: Option<&str>, rect: [f32; 4], layers: Vec<Layer>) -> Layer {
        Layer {
            source: LayerSource::Together {
                scene: of.map(str::to_string),
                layers,
            },
            ..image("", rect, 0)
        }
    }

    #[test]
    fn a_scene_in_two_scenes_is_one_thing_that_moves() {
        let inset = |of, rect| ided(vec![("i", together(of, rect, vec![]))]);
        for (from, to, sides) in [
            (Some("S"), Some("S"), 1),
            (Some("S"), Some("T"), 2),
            (None, None, 1),
        ] {
            let mid = move_between(&inset(from, FULL), &inset(to, LEFT_HALF), 0.5);
            assert_eq!(mid.len(), sides, "{from:?} to {to:?}");
        }
    }

    /// Where the pictures in it are, for a camera that is lost there: a part
    /// of the inner scene's right half, in the frame's right lower quarter.
    #[test]
    fn the_pictures_of_a_scene_in_a_scene_are_where_they_are_seen() {
        let mut inner = together(
            Some("S"),
            [0.5, 0.5, 0.5, 0.5],
            vec![live("a", FULL, 0), live("b", [0.5, 0.0, 0.25, 1.0], 1)],
        );
        let rects = |l: &Layer| {
            let layers = vec![l.clone(), live("c", LEFT_HALF, 2)];
            let scene = ResolvedScene { layers };
            let pictures = scene.pictures();
            pictures.iter().map(|(_, r)| *r).collect::<Vec<_>>()
        };
        let there = [0.75, 0.5, 0.125, 0.5];
        assert_eq!(rects(&inner), [[0.5, 0.5, 0.5, 0.5], there, LEFT_HALF]);
        inner.crop = [0.5, 0.0, 0.5, 1.0];
        let half = [0.5, 0.5, 0.25, 0.5];
        assert_eq!(rects(&inner), [[0.0, 0.5, 1.0, 0.5], half, LEFT_HALF]);
    }

    #[test]
    fn a_source_in_a_scene_twice_pairs_first_with_first() {
        let a = scene(vec![
            live("cam", [0.0, 0.0, 0.5, 0.5], 1),
            live("cam", [0.5, 0.5, 0.5, 0.5], 2),
        ]);
        let b = ided(vec![
            ("x", live("cam", [0.0, 0.0, 1.0, 1.0], 1)),
            ("y", live("cam", [0.25, 0.25, 0.5, 0.5], 2)),
        ]);
        let cams: Vec<_> = move_between(&a, &b, 0.5)
            .into_iter()
            .map(|(l, _)| l.rect)
            .collect();
        assert_eq!(cams, vec![[0.0, 0.0, 0.75, 0.75], [0.375, 0.375, 0.5, 0.5]]);
    }

    #[test]
    fn each_easing_draws_its_curve() {
        let a = scene(vec![live("cam", [0.0, 0.0, 1.0, 1.0], 1)]);
        let b = scene(vec![live("cam", [1.0, 0.0, 1.0, 1.0], 1)]);
        let x = |easing: MoveEasing, p: f32| super::move_between(&a, &b, p, easing)[0].0.rect[0];
        assert_eq!(x(MoveEasing::Linear, 0.25), 0.25);
        assert_eq!(x(MoveEasing::EaseIn, 0.5), 0.125, "slow out of the start");
        assert_eq!(x(MoveEasing::EaseOut, 0.5), 0.875, "slow into the end");
        assert_eq!(x(MoveEasing::EaseInOut, 0.5), 0.5);
        assert!(x(MoveEasing::EaseInOut, 0.25) < 0.25 && x(MoveEasing::EaseInOut, 0.75) > 0.75);
        for e in [
            MoveEasing::Linear,
            MoveEasing::EaseIn,
            MoveEasing::EaseOut,
            MoveEasing::EaseInOut,
        ] {
            assert_eq!(
                (x(e, 0.0), x(e, 1.0)),
                (0.0, 1.0),
                "{e:?} starts and ends where the scenes are"
            );
        }
        assert_eq!(
            MoveEasing::parse("spring"),
            None,
            "no parameters to draw it by"
        );
        assert_eq!(MoveEasing::default(), MoveEasing::EaseInOut);
    }

    #[test]
    fn an_outgoing_only_element_keeps_its_items_clock_and_every_other_reads_the_incoming() {
        let t = Transition {
            from_item: Some("A".into()),
            from_start_frame: 100,
            from_hold: None,
            to_item: "B".into(),
            kind: TransitionKind::Move,
            direction: WipeDirection::default(),
            opening: Opening::default(),
            duration_frames: 20,
            start_frame: 400,
            underlay: None,
            hand: None,
            easing: MoveEasing::default(),
            color: DIP_BLACK,
        };
        assert_eq!(t.move_t0(MoveSide::From, 410), 100);
        assert_eq!(t.move_t0(MoveSide::To, 410), 400);
        // Stopped at 390, it shows at every frame what it showed there.
        let stopped = Transition {
            from_hold: Some(390),
            ..t.clone()
        };
        assert_eq!(stopped.from_t0(380), 100, "it ran until then");
        assert_eq!(410 - stopped.move_t0(MoveSide::From, 410), 390 - 100);
    }

    #[test]
    fn a_slide_joins_the_two_scenes_at_the_edge_and_a_swipe_leaves_the_outgoing_still() {
        use TransitionKind::{Slide, Swipe};
        use WipeDirection::{Down, Left, Right, Up};
        let lin = MoveEasing::Linear;
        assert_eq!(
            slide_offsets(Slide, Right, lin, 0.0),
            (Some([0.0, 0.0]), [-1.0, 0.0])
        );
        assert_eq!(
            slide_offsets(Slide, Right, lin, 0.25),
            (Some([0.25, 0.0]), [-0.75, 0.0])
        );
        assert_eq!(
            slide_offsets(Slide, Right, lin, 1.0),
            (Some([1.0, 0.0]), [0.0, 0.0])
        );
        assert_eq!(
            slide_offsets(Slide, Left, lin, 0.25),
            (Some([-0.25, 0.0]), [0.75, 0.0])
        );
        assert_eq!(
            slide_offsets(Slide, Down, lin, 0.25),
            (Some([0.0, 0.25]), [0.0, -0.75])
        );
        assert_eq!(
            slide_offsets(Slide, Up, lin, 0.25),
            (Some([0.0, -0.25]), [0.0, 0.75])
        );
        assert_eq!(slide_offsets(Swipe, Right, lin, 0.25), (None, [-0.75, 0.0]));
        // On its easing: easeInOut is half way at the middle, behind before.
        let (_, early) = slide_offsets(Slide, Right, MoveEasing::EaseInOut, 0.25);
        assert!(
            early[0] < -0.75,
            "eased: slower out of the start ({early:?})"
        );
        assert_eq!(
            slide_offsets(Slide, Right, MoveEasing::EaseInOut, 0.5).1,
            [-0.5, 0.0]
        );
        // Wherever it is, the two scenes meet at the edge: nothing between.
        for p in [0.1, 0.3, 0.5, 0.9] {
            let (out, inc) = slide_offsets(Slide, Right, MoveEasing::EaseInOut, p);
            assert!(
                (out.unwrap()[0] - (inc[0] + 1.0)).abs() < 1e-6,
                "joined at {p}"
            );
        }
    }

    #[test]
    fn a_dip_brings_its_colour_up_then_the_incoming_scene_up_from_it() {
        assert_eq!(dip_alphas(0.0), (0.0, 0.0));
        assert_eq!(dip_alphas(0.25), (0.5, 0.0));
        assert_eq!(
            dip_alphas(0.5),
            (1.0, 0.0),
            "the middle is the colour alone"
        );
        assert_eq!(dip_alphas(0.75), (1.0, 0.5));
        assert_eq!(dip_alphas(1.0), (1.0, 1.0));
        assert_eq!(parse_dip_color("#ffffff"), Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(parse_dip_color("white"), None);
        let s = solid_scene(DIP_BLACK);
        assert_eq!(s.layers.len(), 1);
        assert_eq!(s.layers[0].rect, FULL_RECT);
    }

    #[test]
    fn only_a_mix_or_a_wipe_freezes_under_a_take_that_lands_on_it() {
        use TransitionKind::*;
        for k in [Mix, Wipe] {
            assert!(k.freezes_when_interrupted(), "{k:?}");
        }
        for k in [Cut, Sting, Move, Slide, Swipe, Dip] {
            assert!(!k.freezes_when_interrupted(), "{k:?}");
        }
        for k in [Slide, Swipe, Dip] {
            assert!(k.is_timed(), "{k:?}");
        }
    }

    #[test]
    fn a_move_is_timed_like_a_mix() {
        assert!(TransitionKind::Move.is_timed());
        assert_eq!(move_ease(0.0), 0.0);
        assert_eq!(move_ease(1.0), 1.0);
        assert_eq!(move_ease(0.5), 0.5);
    }
}
