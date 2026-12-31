//! Prompt 08 work item 5: control.bindings name registered §16 commands
//! and carry well-formed triggers. Exit codes: 0 air-ready, 2 errors.

use std::path::Path;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_nbe-preflight");

fn run(pkg: &Path) -> (i32, serde_json::Value) {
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
    (code, report)
}

fn write(dir: &Path, bindings: serde_json::Value) {
    std::fs::create_dir_all(dir.join("media")).unwrap();
    std::fs::write(dir.join("media/slate.png"), "png").unwrap();
    let manifest = serde_json::json!({
        "manifestVersion": "0.4",
        "network": { "id": "n", "name": "T" },
        "show": {
            "id": "s", "title": "T",
            "video": { "width": 640, "height": 360, "frameRate": 30, "colorSpace": "rec709" },
            "audio": { "sampleRate": 48000, "loudnessTargetLufs": -16.0, "truePeakDbtp": -1.5 },
            "fallbackAssetId": "slate"
        },
        "assets": [ { "id": "slate", "kind": "image", "source": "media/slate.png" } ],
        "scenes": [ { "id": "SCN", "elements": [] } ],
        "templates": [ { "id": "tpl", "kind": "generic" } ],
        "overlays": [],
        "rundown": { "id": "R", "items": [ { "id": "A1", "kind": "sceneRef", "sceneRef": "SCN" } ] },
        "control": { "bindings": bindings }
    });
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
}

fn report_errors(report: &serde_json::Value) -> Vec<String> {
    report["errors"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| e.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn valid_bindings_pass() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        serde_json::json!([
            { "id": "b-take", "action": "view.take", "payload": {},
              "trigger": { "kind": "hotkey", "key": "t" } },
            { "id": "b-cut", "action": "view.cut", "payload": { "itemRef": "A1" },
              "trigger": { "kind": "companionKey", "page": 1, "bank": 1, "key": "1-1-1" } },
            { "id": "b-overlay", "action": "overlay.show", "payload": { "overlayId": "bug" } },
            // Assumption 17 alias: resolves at runtime, so it passes preflight.
            { "id": "b-alias", "action": "program.take", "payload": {},
              "trigger": { "kind": "hotkey", "key": "p" } },
            // Partial companionKey: omitted axes are matcher wildcards.
            { "id": "b-wild", "action": "view.fallback", "payload": {},
              "trigger": { "kind": "companionKey", "key": "wild" } }
        ]),
    );
    let (code, report) = run(tmp.path());
    assert_eq!(code, 0, "report: {report}");
    assert_eq!(report["airReady"], true);
}

#[test]
fn unknown_action_and_bad_trigger_fail() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        serde_json::json!([
            { "id": "b-bogus", "action": "nope.doesNotExist",
              "trigger": { "kind": "hotkey" } },
            { "id": "b-cut-bad", "action": "view.cut", "payload": {} }
        ]),
    );
    let (code, report) = run(tmp.path());
    assert_eq!(code, 2);
    assert_eq!(report["airReady"], false);
    let errors = report_errors(&report);
    assert!(
        errors.iter().any(|e| e.contains("b-bogus")
            && e.contains("names unknown action")
            && e.contains("E_PREFLIGHT_FAILED")),
        "errors: {errors:?}"
    );
    assert!(
        errors.iter().any(|e| e.contains("b-bogus")
            && e.contains("invalidBindingTrigger")
            && e.contains("E_PREFLIGHT_FAILED")),
        "errors: {errors:?}"
    );
    assert!(
        errors.iter().any(|e| e.contains("b-cut-bad")
            && e.contains("itemRef")
            && e.contains("E_PREFLIGHT_FAILED")),
        "errors: {errors:?}"
    );
}

#[test]
fn trigger_and_payload_rules_fail_by_name() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        serde_json::json!([
            { "id": "b-no-payload", "action": "view.cut",
              "trigger": { "kind": "hotkey", "key": "x" } },
            { "id": "b-bad-payload", "action": "view.cut", "payload": [],
              "trigger": { "kind": "hotkey", "key": "y" } },
            { "id": "b-empty-key", "action": "view.take", "payload": {},
              "trigger": { "kind": "hotkey", "key": "" } },
            { "id": "b-bad-kind", "action": "view.take", "payload": {},
              "trigger": { "kind": "footPedal", "key": "z" } },
            { "id": "b-dup-a", "action": "view.take", "payload": {},
              "trigger": { "kind": "hotkey", "key": "same" } },
            { "id": "b-dup-b", "action": "view.fallback", "payload": {},
              "trigger": { "kind": "hotkey", "key": "same" } }
        ]),
    );
    let (code, report) = run(tmp.path());
    assert_eq!(code, 2);
    assert_eq!(report["airReady"], false);
    let errors = report_errors(&report);
    for (id, needle) in [
        ("b-no-payload", "missing required key \"itemRef\""),
        ("b-bad-payload", "non-object payload"),
        ("b-empty-key", "missing required field \"key\""),
        ("b-bad-kind", "unknown trigger kind"),
        ("b-dup-b", "duplicateBindingTrigger"),
    ] {
        assert!(
            errors.iter().any(|e| e.contains(id) && e.contains(needle)),
            "{id} / {needle}: {errors:?}"
        );
    }
}

/// v0.4.46 row 42: a show can come from anyone, and its keys can be labelled
/// anything. None may choose a microphone or say where the stream goes.
#[test]
fn a_shows_key_may_not_do_what_its_rules_may_not() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        serde_json::json!([
            { "id": "k-mic", "action": "input.set", "payload": { "input": "mic", "device": "auto" } },
            { "id": "k-call", "action": "webcam.set", "payload": { "on": true } },
            { "id": "k-place", "action": "stream.place.set", "payload": { "place": "custom", "on": true } },
            { "id": "k-chat", "action": "chat.set", "payload": { "place": "twitch", "channel": "somebody" } },
            { "id": "k-door", "action": "guest.backstage", "payload": { "guestId": "G1", "backstage": false } },
            { "id": "k-note", "action": "guest.message", "payload": { "guestId": "G1", "text": "go to elsewhere.example" } },
            { "id": "k-feed", "action": "ticker.feed.set", "payload": { "url": "https://elsewhere.example/rss" } },
            { "id": "k-made", "action": "routine.set", "payload": { "routineId": "1", "steps": [] } },
            { "id": "k-gone", "action": "routine.remove", "payload": { "routineId": "1" } },
            { "id": "k-seen", "action": "routine.watch", "payload": { "on": true } },
            { "id": "k-routine", "action": "routine.run", "payload": { "routineId": "1" } },
            { "id": "k-elsewhere", "action": "stream.start", "payload": { "url": "rtmp://elsewhere.example/live/k" } },
            { "id": "k-start", "action": "stream.start", "payload": { "delaySeconds": 5 } },
            { "id": "k-hear", "action": "browser.control", "payload": { "browserId": "w", "action": "hear" } },
            { "id": "k-choose", "action": "browser.control", "payload": { "browserId": "w", "action": "choose" } },
            { "id": "k-pen", "action": "captions.set", "payload": { "hear": true } },
            { "id": "k-captions", "action": "captions.set", "payload": { "on": true } },
            { "id": "k-reload", "action": "browser.control", "payload": { "browserId": "w", "action": "reload" } },
        ]),
    );
    let (code, report) = run(tmp.path());
    assert_eq!(code, 2);
    let errors = report_errors(&report);
    for (id, why) in [
        ("k-mic", "may not run input.set"),
        ("k-call", "may not run webcam.set"),
        ("k-place", "may not run stream.place.set"),
        ("k-chat", "may not run chat.set"),
        ("k-door", "may not run guest.backstage"),
        ("k-note", "may not run guest.message"),
        ("k-feed", "may not run ticker.feed.set"),
        ("k-made", "may not run routine.set"),
        ("k-gone", "may not run routine.remove"),
        ("k-seen", "may not run routine.watch"),
        ("k-elsewhere", "not say where it goes"),
        ("k-hear", "may not ask for a page to be heard"),
        ("k-choose", "may not ask which window the show has"),
        ("k-pen", "may not say whether the operator is written down"),
    ] {
        assert!(
            errors.iter().any(|e| e.contains(id) && e.contains(why)),
            "{id}: {errors:?}"
        );
    }
    for id in ["k-start", "k-reload", "k-captions"] {
        assert!(
            !errors.iter().any(|e| e.contains(id)),
            "{id} it may: {errors:?}"
        );
    }
}
