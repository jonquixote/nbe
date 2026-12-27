//! The wall behind a picture taken out of it (SPEC §7.11, v0.4.46 row 57): a
//! green or a blue screen behind somebody, or the black behind a logo.
//!
//! A colour is told from the rest by its hue and how full it is, whatever the
//! light on it: a wall is darker in its corners, and a face in front of it is
//! as bright as it. Black, white and grey have no hue; what is taken out then
//! is what is about as bright (a luma key). What is in between, hair and an
//! edge, is let through in part, and the light the wall throws on whoever is
//! in front of it is taken back.
//!
//! The shader draws it (`render.rs`); here is what it is told, and the same
//! sum for a test to hold it to.

/// BT.709: how bright a colour is, and its hue: blue against that, and red.
fn split(rgb: [f32; 3]) -> [f32; 3] {
    let y = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    [y, (rgb[2] - y) / 1.8556, (rgb[0] - y) / 1.5748]
}

/// In the shade a wall has less colour by as much as it has less light, down
/// to this part of it: darker than that, everything looks alike.
const DIMMEST: f32 = 0.35;

/// Under this a colour has no hue to speak of.
const NO_HUE: f32 = 0.04;

/// What is taken out of an element's picture, in §7.11's words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub color: [f32; 3],
    pub tolerance: f32,
    pub softness: f32,
    pub spill: f32,
    pub feather: f32,
    /// The part of the picture that is kept at all, `[x, y, w, h]`: what is
    /// outside it goes, whatever its colour (the garbage matte).
    pub matte: [f32; 4],
}

/// The colours §7.11 names, as a lit cloth of them is in a camera.
const GREEN: [f32; 3] = [0.10, 0.65, 0.20];
const BLUE: [f32; 3] = [0.10, 0.25, 0.75];

impl Key {
    /// Read `chromaKey` as the manifest and `element.set` have it, absent keys
    /// at their defaults. `Ok(None)`: it is not enabled.
    pub fn read(v: &serde_json::Value) -> Result<Option<Self>, String> {
        let fields = v.as_object().ok_or("chromaKey is not an object")?;
        for name in fields.keys() {
            let known = [
                "enabled",
                "color",
                "customColorHex",
                "tolerance",
                "softness",
                "spillSuppression",
                "edgeFeather",
                "garbageMatte",
            ];
            if !known.contains(&name.as_str()) {
                return Err(format!("chromaKey names `{name}`"));
            }
        }
        let enabled = match fields.get("enabled") {
            None => true,
            Some(e) => e.as_bool().ok_or("chromaKey.enabled is not a boolean")?,
        };
        let part = |name: &str, default: f32| match fields.get(name) {
            None => Ok(default),
            Some(v) => v
                .as_f64()
                .filter(|v| (0.0..=1.0).contains(v))
                .map(|v| v as f32)
                .ok_or(format!("chromaKey.{name} is not a number from 0 to 1")),
        };
        let custom = match fields.get("customColorHex") {
            None => None,
            Some(hex) => Some(
                hex.as_str()
                    .and_then(crate::scene::parse_hex_rgb)
                    .ok_or("chromaKey.customColorHex is not #RRGGBB")?,
            ),
        };
        let color = match fields.get("color").map(|c| c.as_str()) {
            // A colour of its own is what it is given for.
            None if custom.is_some() => None,
            None | Some(Some("green")) => Some(GREEN),
            Some(Some("blue")) => Some(BLUE),
            Some(Some("custom")) => None,
            Some(_) => return Err("chromaKey.color is not green, blue or custom".into()),
        };
        let color = match (color, custom) {
            (Some(named), _) => named,
            (None, Some([r, g, b, _])) => [r, g, b],
            (None, None) => return Err("a custom colour takes a customColorHex".into()),
        };
        let key = Self {
            color,
            tolerance: part("tolerance", 0.30)?,
            softness: part("softness", 0.20)?,
            spill: part("spillSuppression", 0.50)?,
            feather: part("edgeFeather", 0.10)?,
            matte: crate::scene::rect_of(fields.get("garbageMatte")),
        };
        Ok(enabled.then_some(key))
    }

    /// How near the wall a colour is where it is gone, and where all of it is
    /// kept: 1 is the wall itself, 0 a grey, or what is a quarter of the way
    /// from black to white away.
    fn edges(&self) -> [f32; 2] {
        let gone = (1.0 - 1.5 * self.tolerance).max(0.05);
        let kept = gone * (1.0 - 2.0 * self.softness).max(0.0);
        [gone, kept.min(gone - 0.02)]
    }

    /// What the shader is told: the wall (its hue, how bright it is, and 1 for
    /// a hue or 2 for a brightness), how it is taken out, and the part kept.
    pub fn told(&self) -> [[f32; 4]; 3] {
        let [y, b, r] = split(self.color);
        let kind = if b.hypot(r) < NO_HUE { 2.0 } else { 1.0 };
        let [gone, kept] = self.edges();
        let spill = (1.6 * self.spill).min(1.0);
        let [x, top, w, h] = self.matte;
        [
            [b, r, y, kind],
            // The feather in pixels of the picture.
            [gone, kept, spill, 4.0 * self.feather],
            [x, top, x + w, top + h],
        ]
    }

    /// How much of a colour is kept, as the shader has it: 0 is the wall.
    pub fn keeps(&self, rgb: [f32; 3]) -> f32 {
        let [[kb, kr, ky, kind], [gone, kept, ..], _] = self.told();
        let [y, b, r] = split(rgb);
        let near = if kind == 2.0 {
            1.0 - (y - ky).abs().max(2.0 * b.hypot(r)) / 0.25
        } else {
            let size = kb.hypot(kr);
            let (db, dr) = (kb / size, kr / size);
            let along = b * db + r * dr;
            let lit = (y / ky).clamp(DIMMEST, 1.0);
            (along - (b - db * along).hypot(r - dr * along)) / (size * lit)
        };
        let t = ((near - kept) / (gone - kept)).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(v: serde_json::Value) -> Key {
        Key::read(&v).unwrap().unwrap()
    }

    fn rgb(hex: &str) -> [f32; 3] {
        let [r, g, b, _] = crate::scene::parse_hex_rgb(hex).unwrap();
        [r, g, b]
    }

    /// Colours as a camera gives them: a cloth in full light and in a corner,
    /// and who and what is in front of it.
    #[test]
    fn a_wall_goes_in_its_light_and_its_shade_and_who_is_before_it_stays() {
        let green = key(serde_json::json!({ "enabled": true }));
        for wall in ["#3CA046", "#2E7D38", "#50C060", "#00B140", "#1E5A28"] {
            assert!(
                green.keeps(rgb(wall)) < 0.05,
                "{wall}: {}",
                green.keeps(rgb(wall))
            );
        }
        let people = [
            "#F1C9A5", "#C68642", "#8D5524", "#3B2219", // skin
            "#FFFFFF", "#808080", "#101010", "#7A1F1F", "#1F3F7A", "#C9B18A",
        ];
        for who in people {
            assert!(
                green.keeps(rgb(who)) > 0.98,
                "{who}: {}",
                green.keeps(rgb(who))
            );
        }
        let blue = key(serde_json::json!({ "color": "blue" }));
        assert!(blue.keeps(rgb("#2A48B8")) < 0.05);
        for who in &people[..7] {
            assert!(
                blue.keeps(rgb(who)) > 0.98,
                "{who}: {}",
                blue.keeps(rgb(who))
            );
        }
        // An edge, most of it wall and some of it skin, is let through in part.
        let edge = green.keeps([0.41, 0.67, 0.37]);
        assert!((0.5..0.95).contains(&edge), "{edge}");
    }

    #[test]
    fn black_behind_a_logo_goes_by_how_bright_it_is() {
        let black = key(serde_json::json!({ "color": "custom", "customColorHex": "#000000" }));
        assert_eq!(black.told()[0][3], 2.0);
        for (color, keeps) in [
            ("#000000", 0.0),
            ("#0A0A0A", 0.0),
            ("#808080", 1.0),
            ("#FFFFFF", 1.0),
            ("#600000", 1.0),
        ] {
            assert!(
                (black.keeps(rgb(color)) - keeps).abs() < 0.02,
                "{color}: {}",
                black.keeps(rgb(color))
            );
        }
        let white = key(serde_json::json!({ "customColorHex": "#FFFFFF" }));
        assert!(white.keeps(rgb("#FAFAFA")) < 0.02 && white.keeps(rgb("#808080")) > 0.98);
    }

    #[test]
    fn more_of_it_goes_the_higher_the_tolerance() {
        let of = |t: f64| key(serde_json::json!({ "tolerance": t })).keeps(rgb("#5B7A5E"));
        let kept: Vec<f32> = [0.0, 0.3, 0.5, 0.6].map(of).to_vec();
        assert!(
            kept.is_sorted_by(|a, b| a >= b) && kept[0] > 0.98 && kept[3] < 0.5,
            "{kept:?}"
        );
        let hard = key(serde_json::json!({ "softness": 0.0 }));
        let [gone, all] = hard.edges();
        assert!(
            gone > all,
            "an edge has a width, or the shader divides by nothing"
        );
    }

    #[test]
    fn it_is_read_as_the_manifest_has_it() {
        assert_eq!(
            Key::read(&serde_json::json!({ "enabled": false })),
            Ok(None)
        );
        let k =
            key(serde_json::json!({ "enabled": true, "garbageMatte": { "x": 0.25, "w": 0.5 } }));
        assert_eq!(
            (k.tolerance, k.softness, k.spill, k.feather),
            (0.3, 0.2, 0.5, 0.1)
        );
        assert_eq!(k.told()[2], [0.25, 0.0, 0.75, 1.0]);
        for wrong in [
            serde_json::json!(true),
            serde_json::json!({ "enabled": 1 }),
            serde_json::json!({ "tolerance": 1.5 }),
            serde_json::json!({ "color": "red" }),
            serde_json::json!({ "color": "custom" }),
            serde_json::json!({ "customColorHex": "green" }),
            serde_json::json!({ "despill": 1 }),
        ] {
            assert!(Key::read(&wrong).is_err(), "{wrong}");
        }
    }
}
