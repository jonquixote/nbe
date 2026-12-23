//! The Mac stays awake while a show runs (SPEC v0.4.46 row 47, §11.7).
//!
//! An operator on a Stream Deck, or talking to a camera, does not touch the
//! Mac. On battery it slept with a show running (Finding R14); on mains it
//! turned its display off, and with that the board went dark and a web page
//! on the air stood still, as macOS draws no window on a display that is off.

use crate::lock::LockExt;
use crate::state::{EngineState, RecordState, SharedEngineState, StreamState};
use nbe_decode::awake::Awake;
use std::sync::{Arc, Weak};
use std::time::Duration;

/// Sleep takes a minute at the least, so this is soon enough.
const LOOK: Duration = Duration::from_secs(1);

/// Whether the Mac may not fall asleep by itself now: a show runs, what it
/// sent or recorded is still being finished, or a page is open.
pub fn needed(state: &EngineState) -> bool {
    state.is_running()
        || *state.stream_state.locked() != StreamState::Idle
        || *state.record_state.locked() != RecordState::Idle
        || !state.live.open_pages().is_empty()
}

/// Keeps it so for as long as there is an engine, on a thread of its own: the
/// call goes to another process, and no frame waits for that.
pub fn spawn(state: &SharedEngineState) {
    let state = Arc::downgrade(state);
    let kept = std::thread::Builder::new()
        .name("awake".into())
        .spawn(move || keep(state));
    if let Err(e) = kept {
        tracing::error!(error = %e, "the Mac cannot be kept awake for the show");
    }
}

fn keep(state: Weak<EngineState>) {
    let mut held: Option<Awake> = None;
    let mut refused = false;
    while let Some(state) = state.upgrade() {
        if !needed(&state) {
            held = None;
            refused = false;
        } else if held.is_none() {
            match Awake::hold("A show is running (NBE)") {
                Ok(a) => held = Some(a),
                Err(code) if !refused => {
                    refused = true;
                    tracing::error!(code, "macOS does not keep the Mac awake for the show");
                }
                Err(_) => {}
            }
        }
        drop(state);
        std::thread::sleep(LOOK);
    }
}
