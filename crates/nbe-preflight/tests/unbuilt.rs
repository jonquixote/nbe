//! SPEC v0.4.40 row 1: preflight names the features the schema accepts and the
//! engine does not build yet. What would air as nothing is refused (exit 2);
//! what would air as something plainer warns (exit 1). Each case below fails if
//! its check is removed, and the clean case fails if a check fires on a package
//! that uses none of them.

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
fn a_package_using_none_of_them_is_not_flagged() {
    let pkg = package(|_| {});
    let (code, errors, warnings) = run(pkg.path());
    assert!(
        !errors
            .iter()
            .chain(&warnings)
            .any(|m| m.starts_with("unbuilt")),
        "errors {errors:?} warnings {warnings:?}"
    );
    assert_eq!(code, 0, "errors {errors:?} warnings {warnings:?}");
}

#[test]
fn an_unbuilt_element_kind_is_refused_in_a_scene_and_in_an_overlay() {
    let pkg = package(|m| {
        m["scenes"][1]["elements"] =
            serde_json::json!([{ "id": "x", "kind": "plugin", "z": 1, "pluginId": "fx" }]);
        m["overlays"] = serde_json::json!([
            { "id": "OV", "elements": [{ "id": "y", "kind": "plugin", "z": 1, "pluginId": "fx" }] }
        ]);
    });
    let (code, errors, _) = run(pkg.path());
    assert_eq!(code, 2, "{errors:?}");
    for at in [
        "scene \"SCN2\" element \"x\" is kind \"plugin\"",
        "overlay \"OV\" element \"y\" is kind \"plugin\"",
    ] {
        assert!(has(&errors, "unbuiltElement", at), "{errors:?}");
    }
    assert!(errors.iter().any(|e| e.contains("§14")), "{errors:?}");
}

/// Groups, and scenes in scenes, are drawn (v0.4.46 row 60). What of them
/// cannot be is refused: `nbe_core::scene_graph` has every case.
#[test]
fn a_group_and_a_scene_in_a_scene_pass_and_a_scene_in_itself_does_not() {
    let with = |of: &'static str, child: &'static str| {
        let pkg = package(|m| {
            m["scenes"][1]["elements"] = serde_json::json!([
                { "id": "inset", "kind": "sceneRef", "z": 1, "sceneRef": of },
                { "id": "both", "kind": "group", "z": 2, "children": [child] }
            ]);
            m["overlays"] = serde_json::json!([
                { "id": "OV", "elements": [{ "id": "o", "kind": "sceneRef", "z": 1, "sceneRef": "SCN2" }] }
            ]);
        });
        run(pkg.path())
    };
    let (code, errors, warnings) = with("SCN", "inset");
    assert_eq!(code, 0, "errors {errors:?} warnings {warnings:?}");
    let (code, errors, _) = with("SCN2", "inset");
    assert_eq!(code, 2);
    assert!(has(&errors, "sceneCircle", "SCN2 → SCN2"), "{errors:?}");
    let (code, errors, _) = with("GONE", "gone");
    assert_eq!(code, 2);
    assert!(has(&errors, "sceneInScene", "\"GONE\""), "{errors:?}");
    assert!(has(&errors, "groupChild", "\"gone\""), "{errors:?}");
}

/// The keyer is built (v0.4.46 row 57): a picture's key passes. One on a
/// graphic is said to do nothing, and one that names no colour is refused.
#[test]
fn a_chroma_key_passes_on_a_picture_with_a_colour() {
    let with = |element: usize, key: serde_json::Value| {
        let pkg = package(|m| {
            m["scenes"][0]["elements"] = serde_json::json!([
                { "id": "bg", "kind": "graphic", "z": 0, "templateId": "TPL", "fields": {} },
                { "id": "cam", "kind": "camera", "z": 1, "cameraId": "main" }
            ]);
            m["scenes"][0]["elements"][element]["chromaKey"] = key;
        });
        run(pkg.path())
    };
    for key in [
        serde_json::json!({ "enabled": true, "color": "green" }),
        serde_json::json!({ "enabled": true, "customColorHex": "#000000", "color": "custom" }),
        serde_json::json!({ "enabled": false, "color": "custom" }),
    ] {
        let (code, errors, warnings) = with(1, key.clone());
        assert_eq!(code, 0, "{key}: {errors:?}");
        assert!(
            !warnings.iter().any(|w| w.starts_with("chromaKey")),
            "{warnings:?}"
        );
    }
    let (code, errors, _) = with(1, serde_json::json!({ "enabled": true, "color": "custom" }));
    assert!(
        has(&errors, "chromaKeyColor", "element \"cam\""),
        "{errors:?}"
    );
    assert_eq!(code, 2, "{errors:?}");
    let (code, errors, warnings) = with(0, serde_json::json!({ "enabled": true }));
    assert!(
        has(&warnings, "chromaKeyNoPicture", "element \"bg\""),
        "{warnings:?}"
    );
    assert_eq!(code, 1, "{errors:?}");
}

/// v0.4.46 row 66: each effect in its range, on what has a picture.
#[test]
fn effects_are_read_and_do_nothing_to_words() {
    let with = |element: usize, effects: serde_json::Value| {
        let pkg = package(|m| {
            m["scenes"][0]["elements"] = serde_json::json!([
                { "id": "bg", "kind": "graphic", "z": 0, "templateId": "TPL", "fields": {} },
                { "id": "cam", "kind": "camera", "z": 1, "cameraId": "main" }
            ]);
            m["scenes"][0]["elements"][element]["effects"] = effects;
        });
        run(pkg.path())
    };
    let all = serde_json::json!({
        "brightness": -1, "contrast": 1, "saturation": -1, "warmth": 0.5,
        "sharpness": 1, "blur": 0.25, "corners": 1
    });
    let (code, errors, warnings) = with(1, all);
    assert_eq!(code, 0, "{errors:?}");
    assert!(
        !warnings.iter().any(|w| w.starts_with("effects")),
        "{warnings:?}"
    );
    for bad in [
        serde_json::json!({ "blur": -0.5 }),
        serde_json::json!({ "warmth": 2 }),
        serde_json::json!({ "glow": 1 }),
    ] {
        let (code, errors, _) = with(1, bad.clone());
        assert_eq!(code, 2, "{bad}: {errors:?}");
    }
    let (code, errors, warnings) = with(0, serde_json::json!({ "blur": 0.5 }));
    assert!(
        has(&warnings, "effectsNoPicture", "element \"bg\""),
        "{warnings:?}"
    );
    assert_eq!(code, 1, "{errors:?}");
}

#[test]
fn a_scene_extending_another_is_refused() {
    let pkg = package(|m| {
        m["scenes"][1]["base"] = serde_json::json!("SCN");
    });
    let (code, errors, _) = run(pkg.path());
    assert!(
        has(&errors, "unbuiltSceneBase", "scene \"SCN2\""),
        "{errors:?}"
    );
    assert_eq!(code, 2, "{errors:?}");
}

#[test]
fn an_unbuilt_transition_preset_warns_and_the_built_kinds_do_not() {
    let pkg = package(|m| {
        m["transitions"] = serde_json::json!([
            { "id": "T_CUT", "kind": "cut" },
            { "id": "T_MIX", "kind": "mix", "durationFrames": 15 },
            { "id": "T_WIPE", "kind": "wipe" },
            { "id": "T_STING", "kind": "sting" },
            { "id": "T_MOVE", "kind": "move" },
            { "id": "T_SLIDE", "kind": "slide", "direction": "up" },
            { "id": "T_SWIPE", "kind": "swipe" },
            { "id": "T_DIP", "kind": "dip", "color": "#ffffff" },
            { "id": "T_DVE", "kind": "dve" }
        ]);
    });
    let (code, errors, warnings) = run(pkg.path());
    assert!(
        has(&warnings, "unbuiltTransition", "\"T_DVE\""),
        "T_DVE: {warnings:?}"
    );
    // The wipe is drawn since v0.4.43 row 1, the sting since row 2 (this
    // one names no clip, which `stingNoClip` reports, below).
    assert!(
        !has(&warnings, "unbuiltTransition", "\"T_STING\""),
        "{warnings:?}"
    );
    // The move is drawn since v0.4.46 row 18; the slide, the swipe and the
    // dip since row 20.
    for id in [
        "T_CUT", "T_MIX", "T_WIPE", "T_MOVE", "T_SLIDE", "T_SWIPE", "T_DIP",
    ] {
        assert!(
            !warnings.iter().any(|w| w.contains(&format!("\"{id}\""))),
            "{id}: {warnings:?}"
        );
    }
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(code, 1, "warnings only: {warnings:?}");
}

/// v0.4.46 row 18: the move draws four easings; the schema's `cubicBezier`
/// and `spring` name no parameters, so a move that declares one warns that
/// it is drawn `easeInOut`. Only a move's easing is read.
#[test]
fn a_move_easing_with_nothing_to_draw_it_by_warns() {
    let pkg = package(|m| {
        m["transitions"] = serde_json::json!([
            { "id": "T_OUT", "kind": "move", "easing": "easeOut" },
            { "id": "T_SPRING", "kind": "move", "easing": "spring" },
            { "id": "T_BEZIER", "kind": "move", "easing": "cubicBezier" },
            { "id": "T_MIX_SPRING", "kind": "mix", "easing": "spring" },
            { "id": "T_SLIDE_SPRING", "kind": "slide", "easing": "spring" },
            { "id": "T_SWIPE_BEZIER", "kind": "swipe", "easing": "cubicBezier" },
            { "id": "T_DIP_SPRING", "kind": "dip", "easing": "spring" }
        ]);
    });
    let (code, errors, warnings) = run(pkg.path());
    for id in ["T_SPRING", "T_BEZIER", "T_SLIDE_SPRING", "T_SWIPE_BEZIER"] {
        assert!(
            has(&warnings, "moveEasing", &format!("\"{id}\"")),
            "{id}: {warnings:?}"
        );
    }
    // A dip does not travel: its easing is not read.
    for id in ["T_OUT", "T_MIX_SPRING", "T_DIP_SPRING"] {
        assert!(
            !warnings.iter().any(|w| w.contains(&format!("\"{id}\""))),
            "{id}: {warnings:?}"
        );
    }
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(code, 1, "warnings only: {warnings:?}");
}

#[test]
fn a_declared_plugin_warns_that_it_is_not_loaded() {
    let pkg = package(|m| {
        m["plugins"] = serde_json::json!([
            { "id": "fx", "kind": "effect", "source": "plugins/fx.wgsl", "version": "0.1.0", "permissions": [] }
        ]);
    });
    let (_, _, warnings) = run(pkg.path());
    assert!(
        has(&warnings, "unbuiltPlugin", "plugin \"fx\""),
        "{warnings:?}"
    );
}

#[test]
fn a_declared_pulldown_warns_that_it_is_not_applied() {
    let pkg = package(|m| {
        m["assets"][0]["pulldown"] = serde_json::json!({ "mode": "pattern", "pattern": [2, 3] });
    });
    let (code, errors, warnings) = run(pkg.path());
    assert!(
        has(&warnings, "unbuiltPulldown", "asset \"slate\""),
        "{warnings:?}"
    );
    assert!(
        !errors.iter().any(|e| e.starts_with("unbuilt")),
        "{errors:?}"
    );
    assert_ne!(code, 2, "a pulldown warns, it does not refuse: {errors:?}");
}

#[test]
fn ndi_turned_on_is_refused_and_ndi_off_is_not() {
    let on = package(|m| m["features"] = serde_json::json!({ "ndi": { "enabled": true } }));
    let (code, errors, _) = run(on.path());
    assert!(
        has(&errors, "unbuiltNdi", "features.ndi.enabled"),
        "{errors:?}"
    );
    assert_eq!(code, 2);

    let off = package(|m| m["features"] = serde_json::json!({ "ndi": { "enabled": false } }));
    let (code, errors, warnings) = run(off.path());
    assert!(
        !errors
            .iter()
            .chain(&warnings)
            .any(|m| m.starts_with("unbuiltNdi")),
        "{errors:?} {warnings:?}"
    );
    assert_eq!(code, 0, "{errors:?} {warnings:?}");
}

/// SPEC v0.4.46 row 61: a wipe's shape is one of the six, its edge no wider
/// than its way, and the picture it goes by an image the package declares.
#[test]
fn a_wipes_shape_and_picture_are_checked() {
    let shapes = ["edge", "diagonal", "circle", "clock", "doors", "blinds"];
    let good = package(|m| {
        let all = shapes.map(|s| serde_json::json!({ "id": s, "kind": "wipe", "shape": s, "softness": 1, "matteAssetId": "slate" }));
        m["transitions"] = serde_json::json!(all);
    });
    let (code, errors, warnings) = run(good.path());
    assert_eq!(code, 0, "{errors:?} {warnings:?}");

    let bad = package(|m| {
        m["assets"].as_array_mut().unwrap().push(serde_json::json!(
            { "id": "CLIP", "kind": "video", "source": "media/clip.mp4", "format": "h264" }
        ));
        m["transitions"] = serde_json::json!([
            { "id": "T_CLIP", "kind": "wipe", "matteAssetId": "CLIP" },
            { "id": "T_NOPE", "kind": "wipe", "matteAssetId": "NOPE" },
            { "id": "T_MIX", "kind": "mix", "matteAssetId": "NOPE" }
        ]);
    });
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media/av_tone.mp4"),
        bad.path().join("media/clip.mp4"),
    )
    .unwrap();
    let (code, errors, _) = run(bad.path());
    assert_eq!(code, 2, "{errors:?}");
    assert!(
        has(
            &errors,
            "badWipe",
            "\"T_CLIP\" goes by the picture \"CLIP\", which is not a picture"
        ),
        "{errors:?}"
    );
    assert!(
        has(
            &errors,
            "badWipe",
            "\"T_NOPE\" goes by the picture \"NOPE\", which the package does not declare"
        ),
        "{errors:?}"
    );
    assert!(
        !errors.iter().any(|e| e.contains("T_MIX")),
        "a mix has no picture: {errors:?}"
    );

    for wrong in [
        serde_json::json!({ "shape": "star" }),
        serde_json::json!({ "softness": 1.5 }),
    ] {
        let mut preset = serde_json::json!({ "id": "T", "kind": "wipe" });
        preset
            .as_object_mut()
            .unwrap()
            .extend(wrong.as_object().unwrap().clone());
        let pkg = package(|m| m["transitions"] = serde_json::json!([preset]));
        let (code, errors, _) = run(pkg.path());
        assert_ne!(code, 0, "{wrong}: {errors:?}");
    }
}

/// SPEC v0.4.43 row 2: a sting preset's clip is a plain video clip the
/// package declares, and its cut point falls within the clip's length at the
/// house rate; a sting preset naming no clip or no cut point warns. `av_tone.mp4`: 640x360,
/// 30 frames at 30 fps, the package's own format.
#[test]
fn a_sting_presets_clip_and_cut_point_are_checked() {
    let pkg = package(|m| {
        m["assets"].as_array_mut().unwrap().push(serde_json::json!(
            { "id": "CLIP", "kind": "video", "source": "media/clip.mp4", "format": "h264" }
        ));
        m["transitions"] = serde_json::json!([
            { "id": "T_OK", "kind": "sting", "stingAssetId": "CLIP", "cutPointFrame": 10 },
            { "id": "T_EDGE", "kind": "sting", "stingAssetId": "CLIP", "cutPointFrame": 29 },
            { "id": "T_HALF", "kind": "sting", "stingAssetId": "CLIP" },
            { "id": "T_BARE", "kind": "sting" },
            { "id": "T_NOPE", "kind": "sting", "stingAssetId": "NOPE" },
            { "id": "T_IMG", "kind": "sting", "stingAssetId": "slate" },
            { "id": "T_LATE", "kind": "sting", "stingAssetId": "CLIP", "cutPointFrame": 30 }
        ]);
    });
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media/av_tone.mp4"),
        pkg.path().join("media/clip.mp4"),
    )
    .unwrap();
    let (code, errors, warnings) = run(pkg.path());
    assert!(has(&warnings, "stingNoClip", "\"T_BARE\""), "{warnings:?}");
    assert!(
        has(&warnings, "stingNoCutPoint", "\"T_HALF\""),
        "{warnings:?}"
    );
    assert!(has(&errors, "badSting", "\"T_NOPE\""), "{errors:?}");
    assert!(has(&errors, "badSting", "\"T_IMG\""), "{errors:?}");
    assert!(
        has(
            &errors,
            "badSting",
            "\"T_LATE\" cuts at frame 30, not within its sting's 30 frames"
        ),
        "{errors:?}"
    );
    for id in ["T_OK", "T_EDGE"] {
        let named = format!("\"{id}\"");
        assert!(
            !errors.iter().chain(&warnings).any(|m| m.contains(&named)),
            "{id}: {errors:?} {warnings:?}"
        );
    }
    assert_eq!(code, 2, "{errors:?}");
}

/// The sting's length is counted in house frames: a 30-frame clip at 30 fps
/// runs 60 frames of a 60 fps show, so a cut point of 30 is within it and 60
/// is not.
#[test]
fn a_sting_presets_cut_point_counts_in_house_frames() {
    let pkg = package(|m| {
        m["show"]["video"]["frameRate"] = serde_json::json!(60);
        m["assets"].as_array_mut().unwrap().push(serde_json::json!(
            { "id": "CLIP", "kind": "video", "source": "media/clip.mp4", "format": "h264" }
        ));
        m["transitions"] = serde_json::json!([
            { "id": "T_MID", "kind": "sting", "stingAssetId": "CLIP", "cutPointFrame": 30 },
            { "id": "T_END", "kind": "sting", "stingAssetId": "CLIP", "cutPointFrame": 60 }
        ]);
    });
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/media/av_tone.mp4"),
        pkg.path().join("media/clip.mp4"),
    )
    .unwrap();
    let (_, errors, warnings) = run(pkg.path());
    assert!(
        has(
            &errors,
            "badSting",
            "\"T_END\" cuts at frame 60, not within its sting's 60 frames"
        ),
        "{errors:?}"
    );
    assert!(
        !errors
            .iter()
            .chain(&warnings)
            .any(|m| m.contains("\"T_MID\"")),
        "{errors:?} {warnings:?}"
    );
}

/// SPEC v0.4.46 row 62: a slideshow without `slides`, or with a number out of
/// its range, is no package; one that shows what is no picture is named.
#[test]
fn a_slideshow_says_which_pictures_and_how_it_goes() {
    let with = |element: serde_json::Value| {
        let pkg = package(|m| m["scenes"][1]["elements"] = serde_json::json!([element]));
        run(pkg.path())
    };
    let trip = |slides: serde_json::Value| serde_json::json!({ "id": "trip", "kind": "slideshow", "z": 1, "slides": slides });
    let (code, errors, _) = with(trip(
        serde_json::json!({ "assetIds": ["slate"], "seconds": 8, "change": "slide" }),
    ));
    assert_eq!(code, 0, "{errors:?}");
    let (_, errors, _) = with(trip(serde_json::json!({ "assetIds": ["gone"] })));
    assert!(has(&errors, "badSlides", "\"gone\""), "{errors:?}");
    for bad in [
        serde_json::json!({ "id": "trip", "kind": "slideshow", "z": 1 }),
        trip(serde_json::json!({ "assetIds": [] })),
        trip(serde_json::json!({ "assetIds": ["slate", "slate"] })),
        trip(serde_json::json!({ "assetIds": ["slate"], "seconds": 0 })),
        trip(serde_json::json!({ "assetIds": ["slate"], "change": "fly" })),
        serde_json::json!({ "id": "x", "kind": "clip", "z": 1, "assetId": "slate", "slides": { "assetIds": ["slate"] } }),
    ] {
        let (code, errors, _) = with(bad.clone());
        assert_eq!(code, 2, "{bad}");
        assert!(
            errors
                .iter()
                .any(|e| e.contains("schema validation failed")),
            "{bad}: {errors:?}"
        );
    }
}

/// SPEC v0.4.44 row 4: the engine's load check refuses by the names this
/// report uses. Both read `nbe_core::unbuilt`; this pins it end to end: what
/// preflight reports as an error for an unbuilt feature or a manifest that
/// does not validate, the load check refuses with, word for word, and none of
/// preflight's warnings refuses a load.
#[test]
fn the_engines_load_check_refuses_by_the_names_preflight_reports() {
    let read = |pkg: &Path| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(pkg.join("manifest.json")).unwrap()).unwrap()
    };
    let pkg = package(|m| {
        m["scenes"][1]["elements"] =
            serde_json::json!([{ "id": "x", "kind": "group", "z": 1, "children": ["gone"] }]);
        m["scenes"][1]["base"] = serde_json::json!("SCN");
        m["scenes"][0]["elements"] = serde_json::json!([
            { "id": "bg", "kind": "camera", "z": 0, "cameraId": "main",
              "chromaKey": { "enabled": true, "color": "custom" } }
        ]);
        m["features"] = serde_json::json!({ "ndi": { "enabled": true } });
        m["transitions"] = serde_json::json!([{ "id": "T_DVE", "kind": "dve" }]);
        m["assets"][0]["pulldown"] = serde_json::json!({ "mode": "pattern", "pattern": [2, 3] });
    });
    let (code, errors, warnings) = run(pkg.path());
    assert_eq!(code, 2, "{errors:?}");
    let refusals = nbe_core::unbuilt::load_refusals(&read(pkg.path()));
    assert_eq!(refusals.len(), 4, "{refusals:?}");
    for r in &refusals {
        assert!(
            errors.contains(r),
            "preflight reports {r:?} word for word: {errors:?}"
        );
    }
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings.iter().all(|w| !refusals.contains(w)),
        "a warning never refuses"
    );

    let bad = package(|m| {
        m.as_object_mut().unwrap().remove("control");
    });
    let (code, errors, _) = run(bad.path());
    assert_eq!(code, 2, "{errors:?}");
    let refusals = nbe_core::unbuilt::load_refusals(&read(bad.path()));
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    assert!(errors.contains(&refusals[0]), "{refusals:?} in {errors:?}");
}
