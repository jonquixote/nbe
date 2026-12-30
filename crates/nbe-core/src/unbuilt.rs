//! What a package may declare and this build does not draw (SPEC v0.4.40 row
//! 1), and the load check the engine shares with preflight (SPEC v0.4.44
//! row 4).
//!
//! Preflight reported these, and the control plane refused a load on them;
//! the engine never looked, so a package that reached it another way (a
//! resync's reload of a package changed on disk since, a control plane that
//! skipped preflight) loaded and aired its unbuilt parts as nothing. One
//! table now, read by both, with the same names, so the two cannot drift.

use crate::validate::{validate_manifest, ValidationError};

/// Element kinds the schema accepts and this engine does not draw, with the
/// SPEC section that defines each. An element of one of these kinds would air
/// as nothing, so the package is refused until the kind is built; the row
/// leaves this table in the PR that builds it.
/// The group and the scene in a scene left it in v0.4.46 row 60.
pub const UNBUILT_ELEMENT_KINDS: &[(&str, &str)] = &[("plugin", "§14")];

/// Transition kinds the schema accepts and the engine airs as a cut. A take
/// still airs, so these warn rather than refuse.
/// The wipe left this table in v0.4.43 row 1 (build order C1), the sting in
/// row 2 (C2), the move in v0.4.46 row 18.
pub const UNBUILT_TRANSITION_KINDS: &[&str] = &["dve"];

/// Whether a finding refuses the package or only warns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Would air as nothing: the package is refused.
    Error,
    /// Airs as something plainer: reported, not refused.
    Warning,
}

/// One unbuilt feature a package uses, worded as preflight reports it: a
/// leading name (`unbuiltElement:`, `chromaKeyColor:`, ...), then the why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    pub message: String,
}

/// Every unbuilt feature the manifest uses, in preflight's order: what would
/// air as nothing is an error (an element of an unbuilt kind, a chroma key
/// with no colour, a scene that extends another, scenes in one another that
/// cannot be drawn ([`crate::scene_graph`]), a slideshow of what is no picture
/// of the package, NDI turned on); what would
/// air as something plainer is a warning (a transition preset of an unbuilt kind airs as a
/// cut, a declared plugin is never loaded, an explicit pulldown is not
/// applied).
pub fn unbuilt_findings(manifest: &serde_json::Value) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut error = |message: String| {
        out.push(Finding {
            severity: Severity::Error,
            message,
        })
    };
    let arr = |v: Option<&serde_json::Value>| -> Vec<serde_json::Value> {
        v.and_then(|x| x.as_array()).cloned().unwrap_or_default()
    };
    let id_of = |v: &serde_json::Value| -> String {
        v.get("id")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };

    let mut warnings = Vec::new();
    let mut holders: Vec<(&str, serde_json::Value)> = Vec::new();
    for scene in arr(manifest.get("scenes")) {
        if scene.get("base").is_some() {
            error(format!(
                "unbuiltSceneBase: scene \"{}\" extends another scene (base); scene extension (SPEC §7.8) is not built yet",
                id_of(&scene)
            ));
        }
        holders.push(("scene", scene));
    }
    for overlay in arr(manifest.get("overlays")) {
        holders.push(("overlay", overlay));
    }
    let assets = arr(manifest.get("assets"));
    for (what, holder) in &holders {
        let hid = id_of(holder);
        for el in arr(holder.get("elements")) {
            let eid = id_of(&el);
            let kind = el.get("kind").and_then(|k| k.as_str()).unwrap_or("");
            if let Some((_, section)) = UNBUILT_ELEMENT_KINDS.iter().find(|(k, _)| *k == kind) {
                error(format!(
                    "unbuiltElement: {what} \"{hid}\" element \"{eid}\" is kind \"{kind}\", which this engine does not draw yet (SPEC {section})"
                ));
            }
            // v0.4.46 row 62: a slideshow names pictures the package has.
            let slides = el.get("slides").filter(|_| kind == "slideshow");
            for picture in arr(slides.and_then(|s| s.get("assetIds"))) {
                let picture = picture.as_str().unwrap_or("");
                let why = match assets.iter().find(|a| id_of(a) == picture) {
                    Some(a) if a.get("kind").and_then(|k| k.as_str()) == Some("image") => continue,
                    Some(_) => "which is not a picture (an image asset)",
                    None => "which the package does not declare",
                };
                error(format!(
                    "badSlides: {what} \"{hid}\" element \"{eid}\" shows \"{picture}\", {why} (SPEC §7.17)"
                ));
            }
            // v0.4.46 row 70: a chart is a file of numbers, and nothing else
            // shows one.
            let of = el.get("assetId").and_then(|a| a.as_str()).unwrap_or("");
            let file = assets.iter().find(|a| id_of(a) == of);
            let is_chart = file.map(|a| a.get("kind").and_then(|k| k.as_str()) == Some("chart"));
            let why = match (kind, is_chart) {
                ("chart", None) => Some("which the package does not declare"),
                ("chart", Some(false)) => Some("which is not a chart (a chart asset)"),
                ("clip" | "videoLoop", Some(true)) => {
                    Some("which is a chart: only an element of kind \"chart\" shows one")
                }
                _ => None,
            };
            if let Some(why) = why {
                error(format!(
                    "badChart: {what} \"{hid}\" element \"{eid}\" shows \"{of}\", {why} (SPEC §7.20)"
                ));
            }
            let does_nothing = match kind {
                "slideshow" => Some((
                    "Slides",
                    "is a slideshow, which shows its pictures as they are".to_string(),
                    "7.17",
                )),
                "card" => Some((
                    "Card",
                    "is words in a frame, which have no picture to colour".to_string(),
                    "7.19",
                )),
                "chart" => Some((
                    "Chart",
                    "is a chart, which has the colours that tell its lines apart".to_string(),
                    "7.20",
                )),
                "graphic" | "ticker" | "clock" => Some((
                    "NoPicture",
                    format!("is a {kind}, which has no picture to colour"),
                    "7.18",
                )),
                _ => None,
            };
            if let (Some(_), Some((name, why, rule))) = (el.get("effects"), does_nothing) {
                warnings.push(format!(
                    "effects{name}: {what} \"{hid}\" element \"{eid}\" {why}: its effects do nothing (SPEC §{rule})"
                ));
            }
            if el.get("frame").is_some() && matches!(kind, "graphic" | "ticker" | "clock" | "group")
            {
                warnings.push(format!(
                    "frameNoPicture: {what} \"{hid}\" element \"{eid}\" is a {kind}, which is no picture to put in a frame: its frame does nothing (SPEC §7.19)"
                ));
            }
            let key = el
                .get("chromaKey")
                .filter(|k| k.get("enabled").and_then(|e| e.as_bool()).unwrap_or(false));
            let Some(key) = key else { continue };
            if kind == "slideshow" {
                warnings.push(format!(
                    "chromaKeySlides: {what} \"{hid}\" element \"{eid}\" is a slideshow, which shows its pictures as they are: its chromaKey does nothing (SPEC §7.17)"
                ));
            } else if kind == "card" {
                warnings.push(format!(
                    "chromaKeyCard: {what} \"{hid}\" element \"{eid}\" is words in a frame, which have no picture to take a background out of: its chromaKey does nothing (SPEC §7.19)"
                ));
            } else if kind == "chart" {
                warnings.push(format!(
                    "chromaKeyChart: {what} \"{hid}\" element \"{eid}\" is a chart, which has no background to take out: its chromaKey does nothing (SPEC §7.20)"
                ));
            } else if matches!(kind, "graphic" | "ticker" | "clock") {
                warnings.push(format!(
                    "chromaKeyNoPicture: {what} \"{hid}\" element \"{eid}\" is a {kind}, which has no picture to take a background out of: its chromaKey does nothing (SPEC §7.11)"
                ));
            } else if key.get("color").and_then(|c| c.as_str()) == Some("custom")
                && key.get("customColorHex").is_none()
            {
                error(format!(
                    "chromaKeyColor: {what} \"{hid}\" element \"{eid}\" takes a colour of its own out of its background and names none (customColorHex, SPEC §7.11)"
                ));
            }
        }
    }

    for refusal in crate::scene_graph::refusals(manifest) {
        error(refusal);
    }

    for preset in arr(manifest.get("transitions")) {
        let kind = preset.get("kind").and_then(|k| k.as_str()).unwrap_or("");
        if UNBUILT_TRANSITION_KINDS.contains(&kind) {
            warnings.push(format!(
                "unbuiltTransition: transition preset \"{}\" is kind \"{kind}\", which airs as a cut until it is built (SPEC §7.9)",
                id_of(&preset)
            ));
        }
        // v0.4.46 row 18: the move draws four easings; the schema's other
        // two name no parameters to draw them by. The slide and the swipe
        // travel on the same four (row 20).
        let easing = preset.get("easing").and_then(|e| e.as_str()).unwrap_or("");
        if matches!(kind, "move" | "slide" | "swipe") && matches!(easing, "cubicBezier" | "spring")
        {
            warnings.push(format!(
                "moveEasing: transition preset \"{}\" declares easing \"{easing}\", which names no parameters to draw it by; the {kind} is drawn easeInOut (SPEC v0.4.46 rows 18 and 20)",
                id_of(&preset)
            ));
        }
    }
    for plugin in arr(manifest.get("plugins")) {
        warnings.push(format!(
            "unbuiltPlugin: plugin \"{}\" is declared and will not be loaded; the plugin system (SPEC §14) is not built yet",
            id_of(&plugin)
        ));
    }
    // §18.4: an asset's explicit pulldown is parsed and nothing consumes it,
    // so the asset plays on the house rate's ordinary cadence. Something
    // plainer airs: a warning (v0.4.40 row 6).
    for asset in arr(manifest.get("assets")) {
        if asset.get("pulldown").is_some() {
            warnings.push(format!(
                "unbuiltPulldown: asset \"{}\" declares a pulldown, which this engine does not apply yet (SPEC §18.4); it plays on the house rate's ordinary cadence",
                id_of(&asset)
            ));
        }
    }
    out.extend(warnings.into_iter().map(|message| Finding {
        severity: Severity::Warning,
        message,
    }));

    // §9.6.3: NDI output is a flag only. A package that turns it on would
    // send nothing where it expects a feed: refused (v0.4.40 row 6).
    let ndi_on = manifest
        .get("features")
        .and_then(|f| f.get("ndi"))
        .and_then(|n| n.get("enabled"))
        .and_then(|e| e.as_bool())
        .unwrap_or(false);
    if ndi_on {
        out.push(Finding {
            severity: Severity::Error,
            message: "unbuiltNdi: features.ndi.enabled is true; NDI output (SPEC §9.6.3) is not built yet, so no NDI feed would exist".to_string(),
        });
    }
    out
}

/// A manifest validation failure, worded as preflight reports it: the
/// version gate's and the transport gate's with their own names, a schema
/// violation as the validator words it.
pub fn validation_message(e: &ValidationError) -> String {
    match e {
        ValidationError::MigrationRequired { .. } => format!("migrationRequired: {e}"),
        ValidationError::MissingVersion => format!("malformedManifest: {e}"),
        ValidationError::SchemaViolation { .. } => e.to_string(),
        // SPEC v0.4.5: a transport §9 names but this build does not
        // implement. Reported with its own prefix so an operator can tell
        // "fix the manifest" from "the package is malformed".
        ValidationError::RefusedTransport { .. } => format!("refusedTransport: {e}"),
        ValidationError::SchemaCompile(_) => format!("internal: {e}"),
    }
}

/// What refuses a load (SPEC v0.4.44 row 4): the manifest's validation
/// failure, then every unbuilt feature that would air as nothing, each named
/// as preflight names it. Empty when the package may load. Warnings never
/// refuse.
pub fn load_refusals(manifest: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Err(e) = validate_manifest(manifest) {
        out.push(validation_message(&e));
    }
    out.extend(
        unbuilt_findings(manifest)
            .into_iter()
            .filter(|f| f.severity == Severity::Error)
            .map(|f| f.message),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A schema-valid manifest that uses nothing unbuilt.
    fn manifest() -> serde_json::Value {
        serde_json::json!({
            "manifestVersion": "0.4",
            "network": { "id": "n", "name": "T" },
            "show": {
                "id": "s", "title": "T",
                "video": { "width": 640, "height": 360, "frameRate": 30, "colorSpace": "rec709" },
                "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16.0, "truePeakDbtp": -1.5 },
                "fallbackAssetId": "slate"
            },
            "assets": [ { "id": "slate", "kind": "image", "source": "media/slate.png", "format": "png" } ],
            "templates": [ { "id": "TPL", "kind": "generic" } ],
            "scenes": [
                { "id": "SCN", "elements": [ { "id": "bg", "kind": "graphic", "z": 0, "templateId": "TPL" } ] },
                { "id": "SCN2", "elements": [] }
            ],
            "rundown": { "id": "R", "items": [ { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN" } ] },
            "control": { "bindings": [] }
        })
    }

    #[test]
    fn a_package_using_nothing_unbuilt_loads() {
        assert_eq!(unbuilt_findings(&manifest()), vec![]);
        assert_eq!(load_refusals(&manifest()), Vec::<String>::new());
    }

    #[test]
    fn what_airs_as_nothing_refuses_and_what_airs_plainer_does_not() {
        let mut m = manifest();
        m["scenes"][1]["elements"] = serde_json::json!([{ "id": "x", "kind": "plugin", "z": 1, "pluginId": "fx" },
                { "id": "g", "kind": "group", "z": 2, "children": ["gone"] }]);
        m["scenes"][1]["base"] = serde_json::json!("SCN");
        m["scenes"][0]["elements"][0]["chromaKey"] = serde_json::json!({ "enabled": true });
        m["scenes"][0]["elements"][0]["effects"] = serde_json::json!({ "blur": 0.5 });
        m["scenes"][0]["elements"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "cam", "kind": "camera", "z": 1, "cameraId": "main",
                "chromaKey": { "enabled": true, "color": "custom" }
            }));
        m["features"] = serde_json::json!({ "ndi": { "enabled": true } });
        m["transitions"] = serde_json::json!([{ "id": "T_DVE", "kind": "dve" }]);
        m["plugins"] = serde_json::json!([
            { "id": "fx", "kind": "effect", "source": "plugins/fx.wgsl", "version": "0.1.0", "permissions": [] }
        ]);
        m["assets"][0]["pulldown"] = serde_json::json!({ "mode": "pattern", "pattern": [2, 3] });
        let names = |sev: Severity| -> Vec<String> {
            unbuilt_findings(&m)
                .into_iter()
                .filter(|f| f.severity == sev)
                .map(|f| f.message.split(':').next().unwrap_or("").to_string())
                .collect()
        };
        assert_eq!(
            names(Severity::Error),
            [
                "unbuiltSceneBase",
                "chromaKeyColor",
                "unbuiltElement",
                "groupChild",
                "unbuiltNdi"
            ],
            "preflight's order: scene bases, then each holder's elements, what is in what, then NDI"
        );
        assert_eq!(
            names(Severity::Warning),
            [
                "effectsNoPicture",
                "chromaKeyNoPicture",
                "unbuiltTransition",
                "unbuiltPlugin",
                "unbuiltPulldown"
            ]
        );
        let refused: Vec<String> = load_refusals(&m)
            .iter()
            .map(|r| r.split(':').next().unwrap_or("").to_string())
            .collect();
        assert_eq!(
            refused,
            [
                "unbuiltSceneBase",
                "chromaKeyColor",
                "unbuiltElement",
                "groupChild",
                "unbuiltNdi"
            ],
            "the load refuses on the errors only"
        );
    }

    /// v0.4.46 row 62.
    #[test]
    fn a_slideshow_shows_pictures_the_package_has() {
        let mut m = manifest();
        let slides = |ids: &[&str]| serde_json::json!({ "assetIds": ids });
        m["assets"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "id": "clip", "kind": "video", "source": "media/c.mp4" }));
        m["scenes"][1]["elements"] = serde_json::json!([
            { "id": "trip", "kind": "slideshow", "z": 1, "slides": slides(&["slate"]) },
        ]);
        assert_eq!(unbuilt_findings(&m), vec![]);
        m["scenes"][1]["elements"][0]["slides"] = slides(&["slate", "clip", "gone"]);
        m["scenes"][1]["elements"][0]["chromaKey"] = serde_json::json!({ "enabled": true });
        m["scenes"][1]["elements"][0]["effects"] = serde_json::json!({ "corners": 1 });
        let found = unbuilt_findings(&m);
        let said = |i: usize| (found[i].severity, found[i].message.as_str());
        assert_eq!(found.len(), 4, "{found:?}");
        let of = "scene \"SCN2\" element \"trip\"";
        for (i, what) in [
            "\"clip\", which is not a picture",
            "\"gone\", which the package does not declare",
        ]
        .iter()
        .enumerate()
        {
            let (severity, message) = said(i);
            assert_eq!(severity, Severity::Error);
            let start = format!("badSlides: {of} shows {what}");
            assert!(message.starts_with(&start), "{message}");
        }
        for (i, name) in [(2, "effects"), (3, "chromaKey")] {
            assert_eq!(said(i).0, Severity::Warning);
            let start = format!("{name}Slides: {of} is a slideshow");
            assert!(said(i).1.starts_with(&start), "{found:?}");
        }
    }

    /// v0.4.46 row 69: a picture wears a frame, words are in one alone, and
    /// what is neither is told that its own does nothing.
    #[test]
    fn a_frame_goes_round_a_picture_or_words() {
        let mut m = manifest();
        let frame = serde_json::json!({
            "color": "#c8102e", "width": 0.3, "panel": "#0b1a2e", "opacity": 1, "accent": null,
            "heading": "Harbour reopens", "text": "The first ship is in.", "whole": true, "font": "show",
        });
        m["scenes"][1]["elements"] = serde_json::json!([
            { "id": "cam", "kind": "camera", "cameraId": "host", "z": 1, "frame": frame.clone() },
            { "id": "box", "kind": "card", "z": 2, "frame": frame.clone() },
        ]);
        assert_eq!(unbuilt_findings(&m), vec![]);
        assert_eq!(load_refusals(&m), Vec::<String>::new());
        let read: crate::manifest::Manifest = serde_json::from_value(m.clone()).unwrap();
        let card = read.scenes[1].elements[1].frame.as_ref().unwrap();
        assert_eq!(card.heading, "Harbour reopens");
        assert_eq!(
            (card.accent.as_deref(), card.font),
            (None, crate::manifest::FrameFont::Show)
        );

        let elements = &mut m["scenes"][1]["elements"];
        elements[1]["effects"] = serde_json::json!({ "corners": 1 });
        elements[1]["chromaKey"] = serde_json::json!({ "enabled": true });
        elements[0] = serde_json::json!({ "id": "now", "kind": "clock", "z": 1, "frame": frame });
        let found = unbuilt_findings(&m);
        let names: Vec<_> = found
            .iter()
            .map(|f| f.message.split(':').next().unwrap())
            .collect();
        assert_eq!(names, ["frameNoPicture", "effectsCard", "chromaKeyCard"]);
        assert!(found.iter().all(|f| f.severity == Severity::Warning));

        // Words in no frame are none.
        m["scenes"][1]["elements"][1]
            .as_object_mut()
            .unwrap()
            .remove("frame");
        let refused = load_refusals(&m);
        assert!(
            refused[0].contains("\"frame\" is a required property"),
            "{refused:?}"
        );
    }

    #[test]
    fn a_manifest_that_does_not_validate_is_refused_first_by_preflights_name() {
        let mut m = manifest();
        m.as_object_mut().unwrap().remove("manifestVersion");
        m["features"] = serde_json::json!({ "ndi": { "enabled": true } });
        let refused = load_refusals(&m);
        assert!(refused[0].starts_with("malformedManifest: "), "{refused:?}");
        assert!(refused[1].starts_with("unbuiltNdi: "), "{refused:?}");
        let mut old = manifest();
        old["manifestVersion"] = serde_json::json!("0.2");
        assert!(load_refusals(&old)[0].starts_with("migrationRequired: "));
        let mut no_control = manifest();
        no_control.as_object_mut().unwrap().remove("control");
        let refused = load_refusals(&no_control);
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(
            refused[0].contains("\"control\" is a required property"),
            "{refused:?}"
        );
    }
}
