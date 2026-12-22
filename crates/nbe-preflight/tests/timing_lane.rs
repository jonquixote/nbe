//! SPEC v0.4.46 row 21: the show's planned length (`Sequence.lengthFrames`)
//! and a live item's planned length (`Item.plannedFrames`), for the board's
//! timing lane. A package that gives them is air-ready (the manifest parses
//! them: `Item` refuses fields it does not know); one that gives a length
//! that is no length is refused by the schema.
use std::path::Path;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_nbe-preflight");

fn run(pkg: &Path) -> (i32, Vec<String>) {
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
    let errors = report["errors"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| e.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    (code, errors)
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
            ] }
        ],
        "rundown": { "id": "R", "lengthFrames": 54000, "items": [
            { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN", "plannedFrames": 900 },
            { "id": "A2", "kind": "sceneRef", "sceneRef": "SCN" }
        ] },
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

#[test]
fn a_show_length_and_a_planned_length_are_read_and_the_package_is_air_ready() {
    let pkg = package(|_| {});
    let (code, errors) = run(pkg.path());
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(code, 0, "{errors:?}");

    let text = std::fs::read_to_string(pkg.path().join("manifest.json")).unwrap();
    let m: nbe_core::manifest::Manifest = serde_json::from_str(&text).expect("the manifest parses");
    assert_eq!(m.rundown.length_frames, Some(54000));
    assert_eq!(m.rundown.items[0].planned_frames, Some(900));
    assert_eq!(m.rundown.items[1].planned_frames, None);
}

#[test]
fn a_length_that_is_no_length_is_refused() {
    for (what, edit) in [
        (
            "a show 0 frames long",
            serde_json::json!({ "at": "length", "v": 0 }),
        ),
        (
            "a plan 0 frames long",
            serde_json::json!({ "at": "planned", "v": 0 }),
        ),
        (
            "a fraction of a frame",
            serde_json::json!({ "at": "length", "v": 1.5 }),
        ),
    ] {
        let pkg = package(|m| {
            if edit["at"] == "length" {
                m["rundown"]["lengthFrames"] = edit["v"].clone();
            } else {
                m["rundown"]["items"][0]["plannedFrames"] = edit["v"].clone();
            }
        });
        let (code, errors) = run(pkg.path());
        assert_ne!(code, 0, "{what}: {errors:?}");
        assert!(!errors.is_empty(), "{what}");
    }
}
