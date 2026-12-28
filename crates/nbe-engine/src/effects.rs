//! How a picture looks, beside what is in it (SPEC §7.18, v0.4.46 row 66): how
//! light and how full its colours are, how sharp or how blurred it is, and how
//! round its corners are.
//!
//! The shader draws it (`render.rs`); here is what it is told, and the same sum
//! for a test to hold it to.

/// Each by its name in `effects`, and the least it can be; the most is 1, and
/// at 0 it does nothing.
const NAMES: [(&str, f64); 7] = [
    ("brightness", -1.0),
    ("contrast", -1.0),
    ("saturation", -1.0),
    ("warmth", -1.0),
    ("sharpness", 0.0),
    ("blur", 0.0),
    ("corners", 0.0),
];

/// How much of each, as [`NAMES`] has them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Effects([f32; 7]);

/// What a change says of them: those that it names, and nothing of the others.
/// Each by itself, so that nobody who is blurred in one scene is seen because
/// every scene was made warmer.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Named([Option<f32>; 7]);

/// How much of the light is red, green and blue (BT.709).
const LIGHT: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// How far a blur goes at its most, in parts of its box's shorter side: a face
/// that fills the picture is nobody's any more.
const BLUR_MOST: f32 = 0.25;

impl Named {
    /// Read `effects` as `element.set` has it.
    pub fn read(v: &serde_json::Value) -> Result<Self, String> {
        let mut out = Self::default();
        for (name, value) in v.as_object().ok_or("effects is not an object")? {
            let at = NAMES
                .iter()
                .position(|(n, _)| n == name)
                .ok_or_else(|| format!("effects names `{name}`"))?;
            let least = NAMES[at].1;
            let much = value
                .as_f64()
                .filter(|v| (least..=1.0).contains(v))
                .ok_or_else(|| format!("effects.{name} is not a number from {least} to 1"))?;
            out.0[at] = Some(much as f32);
        }
        Ok(out)
    }

    /// This change with `over` laid on it.
    pub fn with(self, over: Self) -> Self {
        Self(std::array::from_fn(|i| over.0[i].or(self.0[i])))
    }

    /// This change without what `other` names.
    pub fn without(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| {
            self.0[i].filter(|_| other.0[i].is_none())
        }))
    }

    /// What this change makes of `was`.
    pub fn on(self, was: Effects) -> Effects {
        Effects(std::array::from_fn(|i| self.0[i].unwrap_or(was.0[i])))
    }
}

impl Effects {
    pub const NONE: Self = Self([0.0; 7]);

    /// Read `effects` as the manifest has it: what it does not name is not
    /// there.
    pub fn read(v: &serde_json::Value) -> Result<Self, String> {
        Ok(Named::read(v)?.on(Self::NONE))
    }

    /// `part` of the way from this to `to`.
    pub fn toward(self, to: Self, part: f32) -> Self {
        Self(std::array::from_fn(|i| {
            self.0[i] + (to.0[i] - self.0[i]) * part
        }))
    }

    /// How far it is blurred, in parts of its box's shorter side; 0 is not.
    pub fn blur(&self) -> f32 {
        self.0[5] * BLUR_MOST
    }

    /// What the shader is told: what each colour is multiplied by and the power
    /// it is raised to (all 0: the colours are as they are), then the contrast,
    /// how full the colours are, how sharp, and how round the corners.
    pub fn told(&self) -> [[f32; 4]; 2] {
        let [brightness, contrast, saturation, warmth, sharpness, _, corners] = self.0;
        let edges = [2f32.powf(contrast), 1.0 + saturation, sharpness, corners];
        if [brightness, contrast, saturation, warmth] == [0.0; 4] {
            return [[0.0; 4], edges];
        }
        // White has as much light after it as before.
        let gains = [1.0 + 0.4 * warmth, 1.0, 1.0 - 0.4 * warmth];
        let light: f32 = gains.iter().zip(LIGHT).map(|(g, l)| g * l).sum();
        let [r, g, b] = gains.map(|g| g / light);
        [[r, g, b, 2f32.powf(-brightness)], edges]
    }

    /// What becomes of a colour, as the shader has it.
    pub fn of(&self, rgb: [f32; 3]) -> [f32; 3] {
        let [[r, g, b, power], [contrast, full, ..]] = self.told();
        if power == 0.0 {
            return rgb;
        }
        let gains = [r, g, b];
        let lit: [f32; 3] = std::array::from_fn(|i| {
            ((rgb[i] * gains[i]).min(1.0).powf(power) - 0.5) * contrast + 0.5
        });
        let y: f32 = lit.iter().zip(LIGHT).map(|(c, l)| c * l).sum();
        lit.map(|c| (y + (c - y) * full).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(v: serde_json::Value) -> Effects {
        Effects::read(&v).unwrap()
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.005)
    }

    const FACE: [f32; 3] = [0.55, 0.40, 0.30];

    #[test]
    fn it_is_read_as_the_manifest_has_it() {
        assert_eq!(read(serde_json::json!({})), Effects::NONE);
        let all = read(serde_json::json!({
            "brightness": 0.1, "contrast": 0.2, "saturation": -0.3, "warmth": -0.4,
            "sharpness": 0.5, "blur": 0.6, "corners": 0.7
        }));
        assert_eq!(all, Effects([0.1, 0.2, -0.3, -0.4, 0.5, 0.6, 0.7]));
        for (bad, why) in [
            (serde_json::json!([]), "effects is not an object"),
            (serde_json::json!({ "glow": 1 }), "effects names `glow`"),
            (
                serde_json::json!({ "warmth": 1.1 }),
                "effects.warmth is not a number from -1 to 1",
            ),
            (
                serde_json::json!({ "blur": -0.1 }),
                "effects.blur is not a number from 0 to 1",
            ),
            (
                serde_json::json!({ "corners": "round" }),
                "effects.corners is not a number from 0 to 1",
            ),
        ] {
            assert_eq!(Effects::read(&bad), Err(why.to_string()));
        }
    }

    /// Each by itself: a change to one says nothing of another.
    #[test]
    fn a_change_is_of_what_it_names() {
        let named = |v: serde_json::Value| Named::read(&v).unwrap();
        let here = named(serde_json::json!({ "blur": 1, "warmth": 0.5 }));
        let everywhere = named(serde_json::json!({ "warmth": 0 }));
        let left = here.without(everywhere);
        assert_eq!(left, named(serde_json::json!({ "blur": 1 })));
        assert_eq!(left.without(here), Named::default());
        let written = read(serde_json::json!({ "warmth": -0.2, "corners": 0.4 }));
        let shown = serde_json::json!({ "blur": 1, "warmth": 0, "corners": 0.4 });
        assert_eq!(everywhere.with(left).on(written), read(shown));
        assert_eq!(Named::default().on(written), written);
    }

    #[test]
    fn what_changes_no_colour_leaves_every_colour_as_it_is() {
        let edges = read(serde_json::json!({ "sharpness": 1, "blur": 1, "corners": 1 }));
        assert_eq!(edges.of(FACE), FACE);
        assert_eq!(edges.told()[0], [0.0; 4]);
    }

    /// Lighter and darker is about what is between black and white: neither
    /// goes grey, and nothing burns out.
    #[test]
    fn a_dark_picture_is_made_lighter_and_its_black_and_white_stay() {
        for (brightness, grey) in [(1.0, 0.5), (0.5, 0.375), (0.0, 0.25), (-1.0, 0.0625)] {
            let e = read(serde_json::json!({ "brightness": brightness }));
            assert!(near(e.of([0.25; 3]), [grey; 3]), "{:?}", e.of([0.25; 3]));
            assert!(near(e.of([0.0; 3]), [0.0; 3]) && near(e.of([1.0; 3]), [1.0; 3]));
        }
    }

    #[test]
    fn contrast_parts_the_dark_from_the_light() {
        let more = read(serde_json::json!({ "contrast": 1 }));
        assert!(near(more.of([0.4; 3]), [0.3; 3]) && near(more.of([0.6; 3]), [0.7; 3]));
        let less = read(serde_json::json!({ "contrast": -1 }));
        assert!(near(less.of([0.0; 3]), [0.25; 3]) && near(less.of([1.0; 3]), [0.75; 3]));
        for e in [more, less] {
            assert!(near(e.of([0.5; 3]), [0.5; 3]));
        }
    }

    #[test]
    fn without_saturation_it_is_black_and_white() {
        let grey = read(serde_json::json!({ "saturation": -1 }));
        let y = 0.2126 * 0.55 + 0.7152 * 0.40 + 0.0722 * 0.30;
        assert!(near(grey.of(FACE), [y; 3]));
        let full = read(serde_json::json!({ "saturation": 1 })).of(FACE);
        assert!(full[0] > 0.6 && full[2] < 0.25, "{full:?}");
    }

    /// A cold camera beside a warm one: the light it has stays the same.
    #[test]
    fn warmth_goes_from_blue_to_red_and_is_no_lighter() {
        let light = |c: [f32; 3]| c.iter().zip(LIGHT).map(|(c, l)| c * l).sum::<f32>();
        for (warmth, is_warm) in [(0.5, true), (-0.5, false)] {
            let [r, g, b] = read(serde_json::json!({ "warmth": warmth })).of([0.5; 3]);
            assert_eq!(r > g && g > b, is_warm, "{r} {g} {b}");
            assert!((light([r, g, b]) - 0.5).abs() < 0.005);
        }
    }
}
