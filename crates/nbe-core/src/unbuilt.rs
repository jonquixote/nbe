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
pub const UNBUILT_ELEMENT_KINDS: &[(&str, &str)] =
    &[("group", "§7.6"), ("sceneRef", "§7.7"), ("plugin", "§14")];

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
/// leading name (`unbuiltElement:`, `unbuiltChromaKey:`, ...), then the why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    pub message: String,
}

/// Every unbuilt feature the manifest uses, in preflight's order: what would
/// air as nothing is an error (an element of an unbuilt kind, a chroma key, a
/// scene that extends another, NDI turned on); what would air as something
/// plainer is a warning (a transition preset of an unbuilt kind airs as a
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
            let keyed = el
                .get("chromaKey")
                .and_then(|k| k.get("enabled"))
                .and_then(|e| e.as_bool())
                .unwrap_or(false);
            if keyed {
                error(format!(
                    "unbuiltChromaKey: {what} \"{hid}\" element \"{eid}\" enables chromaKey; the keyer (SPEC §7.11) is not built yet"
                ));
            }
        }
    }

    let mut warnings = Vec::new();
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
        m["scenes"][1]["elements"] =
            serde_json::json!([{ "id": "x", "kind": "group", "z": 1, "children": ["bg"] }]);
        m["scenes"][1]["base"] = serde_json::json!("SCN");
        m["scenes"][0]["elements"][0]["chromaKey"] =
            serde_json::json!({ "enabled": true, "color": "green" });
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
                "unbuiltChromaKey",
                "unbuiltElement",
                "unbuiltNdi"
            ],
            "preflight's order: scene bases, then each holder's elements, then NDI"
        );
        assert_eq!(
            names(Severity::Warning),
            ["unbuiltTransition", "unbuiltPlugin", "unbuiltPulldown"]
        );
        let refused: Vec<String> = load_refusals(&m)
            .iter()
            .map(|r| r.split(':').next().unwrap_or("").to_string())
            .collect();
        assert_eq!(
            refused,
            [
                "unbuiltSceneBase",
                "unbuiltChromaKey",
                "unbuiltElement",
                "unbuiltNdi"
            ],
            "the load refuses on the errors only"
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
