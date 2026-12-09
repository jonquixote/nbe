//! SPEC §10.6 (v0.4.42 row 4): an item's captions. Preflight refuses text a
//! caption cannot show, in `caption.cue`'s own words (`badCaption`), and warns
//! a cue at or past a timed item's end, which never airs (`captionAfterEnd`).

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

fn has(list: &[String], code: &str, needle: &str) -> bool {
    list.iter()
        .any(|m| m.starts_with(code) && m.contains(needle))
}

#[test]
fn good_captions_pass_and_each_bad_text_is_refused_by_name() {
    let fine = package(|m| {
        m["rundown"]["items"][0]["captions"] = serde_json::json!([
            { "atFrame": 0, "text": "Good evening\nfrom the newsroom" },
            { "atFrame": 90, "text": "  padded  ", "durationFrames": 60 },
            { "atFrame": 120, "text": "x".repeat(42) }
        ]);
    });
    let (code, errors, warnings) = run(fine.path());
    assert!(
        !errors
            .iter()
            .chain(&warnings)
            .any(|m| m.starts_with("badCaption") || m.starts_with("captionAfterEnd")),
        "errors {errors:?} warnings {warnings:?}"
    );
    assert_eq!(code, 0, "errors {errors:?} warnings {warnings:?}");

    for (text, why) in [
        ("tab\there", "control character"),
        ("one\ntwo\nthree", "one or two lines"),
        ("first\n   ", "line is empty"),
        ("   ", "line is empty"),
        ("y".repeat(43).leak() as &str, "at most 42 characters"),
    ] {
        let pkg = package(|m| {
            m["rundown"]["items"][0]["captions"] = serde_json::json!([{ "atFrame": 0, "text": "fine" }, { "atFrame": 30, "text": text }]);
        });
        let (code, errors, warnings) = run(pkg.path());
        assert_eq!(code, 2, "{text:?}: errors {errors:?} warnings {warnings:?}");
        assert!(
            has(&errors, "badCaption", "item \"A1\" caption 1") && has(&errors, "badCaption", why),
            "{text:?}: errors {errors:?}"
        );
        assert!(!has(&errors, "badCaption", "caption 0"), "{errors:?}");
    }
}

#[test]
fn a_cue_at_or_past_a_timed_items_end_is_warned_and_an_untimed_item_has_no_end() {
    let pkg = package(|m| {
        m["rundown"]["items"][0]["durationFrames"] = serde_json::json!(90);
        m["rundown"]["items"][0]["captions"] = serde_json::json!([
            { "atFrame": 89, "text": "last frame" },
            { "atFrame": 90, "text": "at the end" },
            { "atFrame": 500, "text": "long after" }
        ]);
    });
    let (code, errors, warnings) = run(pkg.path());
    assert!(
        !errors.iter().any(|m| m.starts_with("badCaption")),
        "{errors:?}"
    );
    assert!(
        !has(&warnings, "captionAfterEnd", "caption 0"),
        "{warnings:?}"
    );
    assert!(
        has(&warnings, "captionAfterEnd", "caption 1 at frame 90"),
        "{warnings:?}"
    );
    assert!(
        has(&warnings, "captionAfterEnd", "caption 2 at frame 500"),
        "{warnings:?}"
    );
    assert_eq!(
        code, 1,
        "a warning: errors {errors:?} warnings {warnings:?}"
    );

    let untimed = package(|m| {
        m["rundown"]["items"][0]["captions"] =
            serde_json::json!([{ "atFrame": 100000, "text": "whenever" }]);
    });
    let (_, _, warnings) = run(untimed.path());
    assert!(
        !warnings.iter().any(|m| m.starts_with("captionAfterEnd")),
        "{warnings:?}"
    );
}
