//! Text shaping and rasterization for the graphics layer (Prompt 07b).
//!
//! **Everything here runs off the frame path.** SPEC §6.5 forbids per-frame
//! relayout and §7.13 gives the frame budget no room for one: shaping a line of
//! Arabic is milliseconds, and the compositor's whole budget is 33 ms. So a
//! [`TextRaster`] is produced when *content* changes and held as pixels until it
//! changes again. The ticker scrolls by moving where the compositor samples that
//! texture, never by shaping it again.
//!
//! **Fonts come from the show package and nowhere else.** §0.1 assumption 11
//! forbids a host-system fallback, and `docs/portability.md` row 7 records why
//! that is an asset rather than a limitation: a package that carries its faces
//! renders identically on a machine that has never seen it. [`FontBook`] is
//! therefore built by handing it font *bytes*; it has no path to a system
//! directory, and `cosmic-text` is compiled without `fontconfig` so the
//! machinery to find one is not linked in.
//!
//! One face is the engine's own (v0.4.46 row 69): the words of a frame (§7.19)
//! are in it unless they are in the show's. It is in the program, so it too is
//! the same on every machine.

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};

/// Inter, every weight of it (SIL Open Font License, `fonts/Inter-OFL.txt`).
static HOUSE: &[u8] = include_bytes!("../fonts/Inter.ttf");

/// Whose letters a text is in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Face {
    /// The show's first, and none when it has none.
    #[default]
    Show,
    /// The house's, this heavy; `own`: the show's, when it has one.
    House { weight: u16, own: bool },
}

/// The faces a show package declared, and nothing else.
///
/// Built from bytes: there is deliberately no constructor that takes a
/// directory. A caller that wants a face must have read it out of the package,
/// which is the only place a face may come from.
pub struct FontBook {
    system: FontSystem,
    cache: SwashCache,
    /// Family names registered, in declaration order. The first is the default
    /// for text that names no family.
    families: Vec<String>,
    /// The house face's ([`HOUSE`]). It is no show's, so it is not among them.
    house: Option<String>,
}

impl std::fmt::Debug for FontBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontBook")
            .field("families", &self.families)
            .finish_non_exhaustive()
    }
}

impl FontBook {
    /// Build from packaged font bytes, in the order the manifest declared them.
    ///
    /// An unreadable face is skipped rather than fatal: preflight is what
    /// refuses a package whose `fontAssetIds` do not resolve (§19), and the
    /// engine's job at this point is to draw what it was given. A book with no
    /// usable face draws nothing, which [`TextRaster::rasterize`] reports as
    /// `None` rather than as a panic on air.
    pub fn from_packaged(faces: Vec<Vec<u8>>) -> Self {
        // An empty locale list and no system source: the database starts empty
        // and only gains what we put in it.
        let mut system = FontSystem::new_with_locale_and_db(
            "en-US".to_string(),
            cosmic_text::fontdb::Database::new(),
        );
        let mut families = Vec::new();
        for bytes in faces {
            let db = system.db_mut();
            let before: Vec<_> = db.faces().map(|f| f.id).collect();
            db.load_font_data(bytes);
            // Name the family the face actually declares, rather than assuming.
            for face in db.faces() {
                if !before.contains(&face.id) {
                    if let Some((name, _)) = face.families.first() {
                        if !families.contains(name) {
                            families.push(name.clone());
                        }
                    }
                }
            }
        }
        let house = cosmic_text::fontdb::Source::Binary(std::sync::Arc::new(HOUSE));
        let ids = system.db_mut().load_font_source(house);
        let face = ids.first().and_then(|id| system.db().face(*id));
        let house = face.and_then(|f| Some(f.families.first()?.0.clone()));
        Self {
            system,
            cache: SwashCache::new(),
            families,
            house,
        }
    }

    /// The family `face` is in, and how heavy it is there; `None`: there is
    /// none.
    fn family(&self, face: Face) -> Option<(String, Weight)> {
        let own = || Some((self.families.first()?.clone(), Weight::NORMAL));
        match face {
            Face::Show => own(),
            Face::House {
                weight,
                own: theirs,
            } => {
                let house = || Some((self.house.clone()?, Weight(weight)));
                theirs.then(own).flatten().or_else(house)
            }
        }
    }

    /// The families this book holds, in declaration order.
    pub fn families(&self) -> &[String] {
        &self.families
    }

    /// True when no packaged face loaded. Rasterizing against an empty book
    /// yields `None`; it never falls back to a system face.
    pub fn is_empty(&self) -> bool {
        self.families.is_empty()
    }
}

/// What to draw, resolved. Everything here is content — change any field and the
/// raster must be rebuilt; change nothing and the existing pixels stand.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSpec {
    pub text: String,
    /// Pixel height of one line: the most it is. Words that run over their box
    /// at this height are made smaller until they do not.
    pub size_px: f32,
    /// RGBA, straight (not premultiplied), 0..1.
    pub color: [f32; 4],
    /// Target box in pixels. Text is laid out to this width; the raster is this
    /// size unless `grow_to_text` widens it.
    pub width_px: u32,
    pub height_px: u32,
    /// The ticker's case: lay out on one unwrapped line and make the raster as
    /// wide as the text needs, so scrolling is a sampling offset over a texture
    /// that already contains the whole item.
    pub grow_to_text: bool,
    pub face: Face,
}

impl TextSpec {
    /// The identity a cache keys on. Two specs with the same key produce the
    /// same pixels, which is what makes "shape once per content change" a rule
    /// a cache can enforce rather than a promise a caller has to keep.
    pub fn cache_key(&self) -> String {
        format!(
            "{}|{:.2}|{:?}|{}x{}|{}|{:?}",
            self.text,
            self.size_px,
            self.color,
            self.width_px,
            self.height_px,
            self.grow_to_text,
            self.face
        )
    }
}

/// Rasterized text: straight RGBA8, tightly packed, ready to upload.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRaster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// How wide the shaped text actually ran, in pixels. The ticker needs this:
    /// its scroll period is the text's own width, not the band's.
    pub text_width: u32,
}

/// The largest text raster, either side, in pixels: the device's
/// `max_texture_dimension_2d`. The engine requests the default limits
/// (`gpu.rs`, `DeviceDescriptor::default()`), whose 2D limit is 8192; a
/// raster wider than that cannot become a texture, and wgpu's validation
/// error for it panics the thread that made it (review4 step 1).
pub const MAX_TEXT_RASTER_PX: u32 = 8192;

/// Why a text was not rasterized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextRefusal {
    /// No face in the book, or a zero-area box: nothing to draw.
    Nothing,
    /// The shaped text needs a raster larger than a texture may be.
    TooLarge { width: u32, height: u32, max: u32 },
}

impl std::fmt::Display for TextRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Nothing => write!(f, "no face or an empty box"),
            Self::TooLarge { width, height, max } => write!(
                f,
                "the text needs a {width}x{height} px raster; the limit is {max} px a side"
            ),
        }
    }
}

impl TextRaster {
    /// Shape and rasterize. `None` when the book has no face, the spec asks
    /// for a zero-area raster, or the text would not fit a texture
    /// ([`MAX_TEXT_RASTER_PX`]); [`rasterize_checked`](Self::rasterize_checked)
    /// says which.
    ///
    /// Called on content change only. Never call this from the frame path.
    pub fn rasterize(book: &mut FontBook, spec: &TextSpec) -> Option<Self> {
        Self::rasterize_checked(book, spec).ok()
    }

    /// [`rasterize`](Self::rasterize), with the reason when there is no
    /// raster. A text too large for a texture is refused after shaping and
    /// before its pixels are allocated.
    pub fn rasterize_checked(book: &mut FontBook, spec: &TextSpec) -> Result<Self, TextRefusal> {
        if spec.width_px == 0 || spec.height_px == 0 {
            return Err(TextRefusal::Nothing);
        }

        let (family, weight) = book.family(spec.face).ok_or(TextRefusal::Nothing)?;
        let attrs = Attrs::new().family(Family::Name(&family)).weight(weight);
        let mut buffer = Buffer::new(&mut book.system, line_of(spec.size_px));

        // A ticker item is one unwrapped line; everything else wraps to its box.
        //
        // `None` is the API's own way to say "do not wrap". Passing `f32::MAX`
        // instead looks equivalent and is not: it reaches glyph placement as a
        // real coordinate, and cosmic-text's sub-pixel bucketing overflows on
        // it — `attempt to add with overflow` in `glyph_cache.rs`, reproduced
        // here on the first Arabic string that shaped into more than one run.
        let layout_width = if spec.grow_to_text {
            None
        } else {
            Some(spec.width_px as f32)
        };
        buffer.set_size(layout_width, Some(looked_at(spec.size_px, spec.height_px)));
        // `Shaping::Advanced` is what makes RTL and joined scripts correct
        // rather than a left-to-right run of isolated forms (AC-15). It is the
        // whole reason a shaping engine is here instead of a glyph table.
        buffer.set_text(&spec.text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut book.system, false);
        if !spec.grow_to_text {
            fit(&mut buffer, &mut book.system, spec);
        }

        // How wide the text ran, measured from the shaped runs.
        let mut text_width_f: f32 = 0.0;
        for run in buffer.layout_runs() {
            text_width_f = text_width_f.max(run.line_w);
        }
        let text_width = text_width_f.ceil().max(1.0) as u32;

        let width = if spec.grow_to_text {
            text_width.max(1)
        } else {
            spec.width_px
        };
        let height = spec.height_px;
        if width > MAX_TEXT_RASTER_PX || height > MAX_TEXT_RASTER_PX {
            return Err(TextRefusal::TooLarge {
                width,
                height,
                max: MAX_TEXT_RASTER_PX,
            });
        }
        let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];

        let [r, g, b, a] = spec.color;
        let (fr, fg, fb) = ((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8);
        let fa = a.clamp(0.0, 1.0);

        // swash gives coverage per pixel; the colour is ours. Coverage becomes
        // alpha, so the compositor's existing blend does the rest and text needs
        // no special blending path.
        let FontBook { system, cache, .. } = book;
        buffer.draw(
            system,
            cache,
            cosmic_text::Color::rgba(fr, fg, fb, 255),
            |x, y, w, h, colour| {
                let cov = colour.a() as f32 / 255.0;
                if cov <= 0.0 {
                    return;
                }
                for dy in 0..h {
                    for dx in 0..w {
                        let px = x + dx as i32;
                        let py = y + dy as i32;
                        if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
                            continue;
                        }
                        let i = ((py as usize) * (width as usize) + px as usize) * 4;
                        // Source-over against what is already there, so
                        // overlapping glyph boxes do not punch each other out.
                        let sa = cov * fa;
                        let da = rgba[i + 3] as f32 / 255.0;
                        let out_a = sa + da * (1.0 - sa);
                        if out_a <= 0.0 {
                            continue;
                        }
                        for (c, src) in [fr, fg, fb].into_iter().enumerate() {
                            let dc = rgba[i + c] as f32 / 255.0;
                            let oc = (src as f32 / 255.0 * sa + dc * da * (1.0 - sa)) / out_a;
                            rgba[i + c] = (oc * 255.0).round().clamp(0.0, 255.0) as u8;
                        }
                        rgba[i + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            },
        );

        Ok(Self {
            width,
            height,
            rgba,
            text_width,
        })
    }
}

fn line_of(size_px: f32) -> Metrics {
    Metrics::new(size_px, size_px * 1.25)
}

/// How far down lines are laid out: one past the box, so that `fit` sees that
/// there is more, and no further, however long the text.
fn looked_at(size_px: f32, height_px: u32) -> f32 {
    height_px as f32 + line_of(size_px).line_height
}

/// The least a line is made, in pixels: `text_prep::spec_for`'s own.
const LEAST_PX: f32 = 6.0;

/// SPEC v0.4.46 row 46: words that wrap to more lines than their box holds
/// lost what did not fit: a long headline aired as its first few words. They
/// are made smaller instead, as little as shows them all.
fn fit(buffer: &mut Buffer, system: &mut FontSystem, spec: &TextSpec) {
    let mut fits = |size_px: f32| {
        let (width, height) = (spec.width_px as f32, looked_at(size_px, spec.height_px));
        buffer.set_metrics_and_size(line_of(size_px), Some(width), Some(height));
        buffer.shape_until_scroll(system, false);
        let used: f32 = buffer.layout_runs().map(|run| run.line_height).sum();
        used <= spec.height_px as f32 + 0.01
    };
    if spec.size_px <= LEAST_PX || fits(spec.size_px) {
        return;
    }
    // The words are shaped once; each try lays the same shapes out anew.
    let (mut least, mut most) = (LEAST_PX, spec.size_px);
    for _ in 0..7 {
        let size = (least + most) / 2.0;
        if fits(size) {
            least = size;
        } else {
            most = size;
        }
    }
    fits(least);
}

/// What the shaper did, for tests that must assert on shaping rather than on ink.
///
/// AC-15 asks for RTL and multilingual text to be *correct*, and "some pixels
/// were lit" cannot tell correct from a left-to-right run of isolated forms.
/// These are the properties that can: whether bidi resolved the run
/// right-to-left, and which glyph ids the shaper actually selected — joined
/// Arabic forms have different ids from isolated ones, so comparing advanced
/// shaping against basic is a check that fails when shaping is off.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeReport {
    pub glyph_count: usize,
    /// True when any laid-out run resolved right-to-left.
    pub any_rtl: bool,
    /// Glyph ids in layout order.
    pub glyph_ids: Vec<u16>,
    /// Source byte offsets in layout order.
    pub starts: Vec<usize>,
    pub text_width: u32,
}

/// Shape without rasterizing, and report what the shaper decided.
///
/// `advanced` selects [`Shaping::Advanced`] (the production path) or
/// [`Shaping::Basic`]; the difference between the two reports is the evidence
/// that shaping is doing something.
pub fn shape_report(book: &mut FontBook, spec: &TextSpec, advanced: bool) -> Option<ShapeReport> {
    if book.is_empty() {
        return None;
    }
    let family = book.families.first()?.clone();
    let attrs = Attrs::new().family(Family::Name(&family));
    let metrics = Metrics::new(spec.size_px, spec.size_px * 1.25);
    let mut buffer = Buffer::new(&mut book.system, metrics);
    let layout_width = if spec.grow_to_text {
        None
    } else {
        Some(spec.width_px as f32)
    };
    buffer.set_size(layout_width, Some(spec.height_px as f32));
    buffer.set_text(
        &spec.text,
        &attrs,
        if advanced {
            Shaping::Advanced
        } else {
            Shaping::Basic
        },
        None,
    );
    buffer.shape_until_scroll(&mut book.system, false);

    let mut r = ShapeReport {
        glyph_count: 0,
        any_rtl: false,
        glyph_ids: Vec::new(),
        starts: Vec::new(),
        text_width: 0,
    };
    let mut w: f32 = 0.0;
    for run in buffer.layout_runs() {
        r.any_rtl |= run.rtl;
        w = w.max(run.line_w);
        for g in run.glyphs {
            r.glyph_count += 1;
            r.glyph_ids.push(g.glyph_id);
            r.starts.push(g.start);
        }
    }
    r.text_width = w.ceil().max(0.0) as u32;
    Some(r)
}

/// The gap between the two copies of a ticker item.
pub const TICKER_GAP: &str = "        ";

/// Lay a ticker item out for rasterization: the item twice, each followed by the
/// gap.
///
/// **Why twice.** The band shows a window onto this raster and the window slides
/// with the master frame. One copy, and a window near the end runs past it and
/// the sampler clamps — a frozen smear at every wrap. Two copies mean any window
/// of at most one period lies wholly inside the texture, so the wrap is seamless
/// *and* the existing clamped sampler stays correct for every layer in the
/// compositor. No repeating address mode is needed, which is why adding text did
/// not change how anything else is sampled.
///
/// What this does **not** guarantee is pixel-identical repetition: glyphs land at
/// sub-pixel offsets, so the second copy is phase-shifted a fraction of a pixel.
/// `the_ticker_raster_carries_the_item_twice_so_the_wrap_shows_no_jump` asserts
/// the guarantee that holds — the two halves carry the same content, measured as
/// column-ink correlation.
pub fn ticker_layout(content: &str) -> String {
    format!("{content}{TICKER_GAP}{content}{TICKER_GAP}")
}

/// One scroll period, in pixels, from the width [`ticker_layout`]'s output shaped
/// to.
///
/// Two copies went in, so one period is half of what came out. Note this derives
/// the period from the doubled raster's own width: stop doubling and the period
/// silently halves rather than erroring, which is exactly why the test above
/// asserts content rather than geometry.
pub fn ticker_period_px(shaped_width: u32) -> u32 {
    (shaped_width / 2).max(1)
}

/// The ticker's scroll offset, in pixels, as a pure function of the master clock.
///
/// SPEC §6.5: "scrolls by texture offset, driven by the master clock: scroll
/// position is a pure function of `(masterFrame, speedPxPerFrame)`.
/// Deterministic, drift-free, and free at frame time." This is that function,
/// and it is the same discipline `overlay_alpha` follows for alpha — no
/// accumulator, no last-frame state, so a resync or a take cannot perturb it and
/// two engines given the same frame agree.
///
/// The period is the text's own width: past it the offset wraps, so an item
/// scrolls forever without the raster growing.
pub fn ticker_offset_px(master_frame: u64, speed_px_per_frame: f32, text_width: u32) -> f32 {
    if text_width == 0 || speed_px_per_frame == 0.0 {
        return 0.0;
    }
    let period = text_width as f32;
    let raw = master_frame as f32 * speed_px_per_frame;
    raw.rem_euclid(period)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_book_rasterizes_nothing_rather_than_finding_a_system_face() {
        let mut book = FontBook::from_packaged(vec![]);
        assert!(book.is_empty());
        let spec = TextSpec {
            text: "BREAKING".into(),
            size_px: 32.0,
            color: [1.0, 1.0, 1.0, 1.0],
            width_px: 400,
            height_px: 48,
            grow_to_text: false,
            face: Face::Show,
        };
        assert!(
            TextRaster::rasterize(&mut book, &spec).is_none(),
            "no packaged face must mean no text, never a host fallback"
        );
    }

    #[test]
    fn the_scroll_offset_is_a_pure_function_of_the_master_frame() {
        // Same frame, same offset, no matter the call order or history.
        assert_eq!(ticker_offset_px(0, 4.0, 100), 0.0);
        assert_eq!(ticker_offset_px(10, 4.0, 100), 40.0);
        assert_eq!(ticker_offset_px(25, 4.0, 100), 0.0, "wraps at the period");
        assert_eq!(ticker_offset_px(26, 4.0, 100), 4.0);
        // Evaluated out of order, the answers do not change.
        assert_eq!(ticker_offset_px(10, 4.0, 100), 40.0);
        // Degenerate inputs are still answers, not panics.
        assert_eq!(ticker_offset_px(99, 0.0, 100), 0.0);
        assert_eq!(ticker_offset_px(99, 4.0, 0), 0.0);
    }
}
