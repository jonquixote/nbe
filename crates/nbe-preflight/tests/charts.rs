//! SPEC v0.4.46 row 70, §7.20: what preflight says of a chart. One whose
//! numbers cannot be read would air as nothing, and is refused; what there is
//! to choose of one that can is in the report, for the board.

use std::path::Path;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_nbe-preflight");
const RAIN: &str = "year,Rain,Heat\n2000,1,30\n2010,4,31\n2020,2,33\n";

fn run(pkg: &Path) -> (i32, serde_json::Value) {
    let out = Command::new(BIN)
        .arg("--package-path")
        .arg(pkg)
        .output()
        .expect("run preflight");
    let said = std::fs::read_to_string(pkg.join("preflight_report.json")).expect("report written");
    (
        out.status.code().expect("exit code"),
        serde_json::from_str(&said).expect("report parses"),
    )
}

fn has(report: &serde_json::Value, list: &str, needles: [&str; 2]) -> bool {
    let all = report[list].as_array().unwrap();
    all.iter()
        .filter_map(|m| m.as_str())
        .any(|m| needles.iter().all(|n| m.contains(n)))
}

/// A show whose one scene has `element` over a picture of its own, and whose
/// chart is `file`, with `text` in it.
fn package(file: &str, text: Option<&str>, element: serde_json::Value) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("media")).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([9, 9, 9, 255]))
        .save(dir.path().join("media/slate.png"))
        .unwrap();
    if let Some(text) = text {
        std::fs::write(dir.path().join("media").join(file), text).unwrap();
    }
    let manifest = serde_json::json!({
        "manifestVersion": "0.4",
        "network": { "id": "n", "name": "T" },
        "show": {
            "id": "s", "title": "T",
            "video": { "width": 640, "height": 360, "frameRate": 30, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16.0, "truePeakDbtp": -1.5 },
            "fallbackAssetId": "slate"
        },
        "assets": [
            { "id": "slate", "kind": "image", "source": "media/slate.png", "format": "png" },
            { "id": "rain", "kind": "chart", "source": format!("media/{file}") }
        ],
        "templates": [],
        "scenes": [{ "id": "SCN", "elements": [
            { "id": "back", "kind": "clip", "z": 0, "assetId": "slate" }, element
        ] }],
        "rundown": { "id": "R", "items": [{ "id": "A1", "kind": "sceneRef", "sceneRef": "SCN" }] },
        "control": { "bindings": [] }
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    dir
}

fn chart(of: &str) -> serde_json::Value {
    serde_json::json!({ "id": "graph", "kind": "chart", "z": 1, "assetId": of,
        "chart": { "look": "combined", "lines": ["Rain"] },
        "frame": { "heading": "Rain" } })
}

#[test]
fn a_chart_that_can_be_read_is_in_the_report_with_its_lines() {
    let pkg = package("rain.csv", Some(RAIN), chart("rain"));
    let (code, report) = run(pkg.path());
    assert!(code < 2, "{report:#}");
    let assets = report["assets"].as_array().unwrap();
    let of = |id: &str| assets.iter().find(|a| a["id"] == id).unwrap();
    let lines = of("rain")["chart"]["lines"].as_array().unwrap();
    let names: Vec<&str> = lines.iter().filter_map(|l| l["name"].as_str()).collect();
    assert_eq!(names, ["Rain", "Heat"]);
    assert!(of("slate").get("chart").is_none_or(|c| c.is_null()));
}

#[test]
fn a_chart_with_nothing_to_draw_is_refused_and_one_that_is_missing_can_be_opened_without() {
    let bad = package("rain.json", Some("{\"series\": 3}"), chart("rain"));
    let (code, report) = run(bad.path());
    assert_eq!(code, 2);
    assert!(
        has(&report, "errors", ["\"rain\"", "is no chart"]),
        "{report:#}"
    );

    // One whose file is gone is not aired with; the show can be opened without it.
    let gone = package("rain.csv", None, chart("rain"));
    let (code, report) = run(gone.path());
    assert_eq!(code, 2);
    assert_eq!(report["missing"][0]["kind"], "chart", "{report:#}");
    assert_eq!(report["canOpen"], true, "{report:#}");
}

#[test]
fn only_a_chart_shows_a_chart_and_it_shows_nothing_else() {
    let of = |element| {
        let pkg = package("rain.csv", Some(RAIN), element);
        run(pkg.path())
    };
    for (element, says) in [
        (chart("slate"), "is not a chart"),
        (chart("snow"), "does not declare"),
        (
            serde_json::json!({ "id": "graph", "kind": "clip", "z": 1, "assetId": "rain" }),
            "only an element of kind",
        ),
    ] {
        let (code, report) = of(element);
        assert_eq!(code, 2, "{says}: {report:#}");
        assert!(has(&report, "errors", ["\"graph\"", says]), "{report:#}");
    }
    // It has no background to take out: said, and the show goes on.
    let mut keyed = chart("rain");
    keyed["chromaKey"] = serde_json::json!({ "enabled": true });
    let (code, report) = of(keyed);
    assert_eq!(code, 1, "{report:#}");
    assert!(
        has(&report, "warnings", ["chromaKeyChart", "\"graph\""]),
        "{report:#}"
    );
}
