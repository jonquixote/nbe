//! SPEC v0.4.44 row 10 (split-brain finding C6): a panic while a lock is held
//! does not take the engine's other threads down with it.

use std::path::Path;
use std::sync::Arc;

use nbe_engine::state::EngineState;

/// A thread panics while it holds `view_item`'s lock, poisoning it. Before
/// C6 every `.lock().unwrap()` on that lock panicked from then on: the
/// channel's hello, sent first on every connection, among them, so the
/// engine could never tell a reconnecting control plane what it held.
#[test]
fn after_a_panic_while_a_state_lock_was_held_the_engine_still_answers_hello() {
    let state = Arc::new(EngineState::new(30));
    *state.view_item.lock().expect("a clean lock") = Some("A1".into());
    let held = state.clone();
    let joined = std::thread::spawn(move || {
        let _guard = held.view_item.lock().expect("a clean lock");
        panic!("a panic while view_item's lock is held (deliberate, C6's test)");
    })
    .join();
    assert!(joined.is_err(), "the thread panicked");
    assert!(
        state.view_item.is_poisoned(),
        "and view_item's lock is poisoned"
    );

    let hello = serde_json::to_value(nbe_engine::channel::hello(&state)).expect("hello serializes");
    assert_eq!(
        hello.pointer("/viewItem").and_then(|v| v.as_str()),
        Some("A1"),
        "hello answers, with the item as the panicking thread left it: {hello}"
    );
    assert!(!state.view_item.is_poisoned(), "and the poison is cleared");
}

/// No `.lock().unwrap()` comes back into the engine's own code: every lock
/// there is taken with `LockExt::locked` (tests may unwrap; a test's panic
/// is its failure).
#[test]
fn the_engines_own_code_takes_no_lock_with_unwrap() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    visit(&src, &mut found);
    assert!(
        found.is_empty(),
        "take these locks with `LockExt::locked` (SPEC v0.4.44 row 10): {found:#?}"
    );
}

fn visit(dir: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("read src") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            visit(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).expect("read a source file");
            // `.lock()` then `.unwrap()`, whitespace (a wrapped chain) between.
            let squeezed: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            let n = squeezed.matches(".lock().unwrap()").count();
            if n > 0 {
                found.push(format!("{}: {n}", path.display()));
            }
        }
    }
}
