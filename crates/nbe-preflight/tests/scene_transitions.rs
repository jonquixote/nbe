//! SPEC v0.4.46 row 10: a scene's own transition (`transitionIn`) and its
//! pair presets (`transitionFrom`) name presets the package declares, and a
//! pair names an item of the rundown; preflight refuses a dangling name
//! (`unknownTransition`).
use std::path::Path;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_nbe-preflight");

fn run(pkg: &Path) -> (i32, Vec<String>, Vec<String>) {
    let out = Command::new(BIN)
        .arg("--package-path")
        .arg(pkg)
        .output()
        .expect("run preflight");
    let code = out.status.code().expect("exit code");
    let report = serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(pkg.join("preflight_report.json")).expect("report written"),
    )
    .expect("report parses");
    let list = |k: &str| -> Vec<String> {
        report[k]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|e| e.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    (code, list("errors"), list("warnings"))
}

/// A minimal air-ready package, with `edit` applied to its manifest.
fn package(edit: impl FnOnce(&mut serde_json::Value)) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        8,
        8,
        image::Rgba([9, 9, 9, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    std::fs::write(dir.path().join("media/slate.png"), &png).unwrap();
    let mut manifest = serde_json::json!({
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
            { "id": "SCN", "elements": [
                { "id": "bg", "kind": "graphic", "z": 0, "templateId": "TPL" }
            ] },
            { "id": "SCN2", "elements": [] }
        ],
        "rundown": { "id": "R", "items": [ { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN" } ] },
        "control": { "bindings": [] }
    });
    edit(&mut manifest);
    std::fs::write(
        dir.path().join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    dir
}

fn with_scenes(edit: impl FnOnce(&mut serde_json::Value)) -> tempfile::TempDir {
    package(|m| {
        m["transitions"] = serde_json::json!([
            { "id": "MIX", "kind": "mix", "durationFrames": 15 },
            { "id": "WIPE", "kind": "wipe", "durationFrames": 20 }
        ]);
        m["rundown"]["items"] = serde_json::json!([
            { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN" },
            { "id": "A2", "kind": "sceneRef", "sceneRef": "SCN2", "transitionIn": "WIPE", "transitionFrom": { "A1": "MIX" } }
        ]);
        edit(m);
    })
}

fn transition_errors(errors: &[String]) -> Vec<&String> {
    errors
        .iter()
        .filter(|e| e.starts_with("unknownTransition"))
        .collect()
}

#[test]
fn a_scenes_own_transition_and_its_pairs_naming_declared_presets_and_items_pass() {
    let pkg = with_scenes(|_| {});
    let (_, errors, _) = run(pkg.path());
    assert!(transition_errors(&errors).is_empty(), "{errors:?}");
}

#[test]
fn a_scenes_own_transition_naming_no_preset_is_refused() {
    let pkg = with_scenes(|m| m["rundown"]["items"][1]["transitionIn"] = "STING".into());
    let (code, errors, _) = run(pkg.path());
    assert_ne!(code, 0);
    let hits = transition_errors(&errors);
    assert_eq!(hits.len(), 1, "{errors:?}");
    assert!(
        hits[0].contains("\"A2\"") && hits[0].contains("\"STING\""),
        "{hits:?}"
    );
}

#[test]
fn a_pair_from_an_item_not_in_the_rundown_or_by_no_preset_is_refused() {
    let pkg = with_scenes(|m| {
        m["rundown"]["items"][1]["transitionFrom"] =
            serde_json::json!({ "B9": "MIX", "A1": "NOPE" })
    });
    let (code, errors, _) = run(pkg.path());
    assert_ne!(code, 0);
    let hits = transition_errors(&errors);
    assert_eq!(hits.len(), 2, "{errors:?}");
    assert!(
        hits.iter()
            .any(|e| e.contains("\"B9\"") && e.contains("not in the rundown")),
        "{hits:?}"
    );
    assert!(
        hits.iter()
            .any(|e| e.contains("\"A1\"") && e.contains("\"NOPE\"")),
        "{hits:?}"
    );
}
