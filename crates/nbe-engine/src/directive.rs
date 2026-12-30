//! Directive intake (Prompt 03 Step 3/3a/4a): apply control-plane directives
//! to the engine's clock/state, verify fallback residency at show.load, and
//! acknowledge independently of the command path.

use crate::belt::Item;
use crate::entrance::{Entrance, Showing};
use crate::lock::LockExt;
use crate::media::{GivenMedia, Landing, Picture};
use crate::page::{PageAct, PageLevel};
use crate::render::{VIEW_H, VIEW_W};
use crate::state::{FallbackSlate, RecordState, SharedEngineState, SharedOutgoing, StreamState};
use nbe_protocol::{DirectiveFrame, EngineFrame, ItemEvent, ResyncViewItemEnd, TakePayload};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::time::sleep;
use tracing::{debug, info};

/// GOP length assumed when the manifest does not declare one; feeds the
/// §12.8 read-ahead minimum.
/// SPEC §6.2's keyframe bound: one source of truth with preflight's clip demand
/// (§12.11.1), so the window the engine allocates is the window preflight counts.
const DEFAULT_GOP_FRAMES: u32 = nbe_core::loop_cache::HOUSE_GOP_FRAMES;

/// One string to shape off the render thread: element id, content, colour,
/// and the element's box (normalized x, y, w, h).
/// (element id, content, colour, box, the text's inset in px inside its backing).
type TextJob = (String, String, [f32; 4], [f32; 4], f32);

/// How long a command waits for its text to be shaped and uploaded before it
/// publishes anyway. Shaping a line is milliseconds; this bound only matters
/// if the worker is stuck, and then the layer draws nothing and is counted.
const TEXT_PREP_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Debug, Error)]
pub enum DirectiveError {
    #[error("no package loaded: {0}")]
    NoPackage(String),
    #[error("fallback slate not resident: {0}")]
    FallbackMissing(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid directive: {0}")]
    Invalid(String),
    #[error("E_FORBIDDEN_STATE: {0}")]
    ForbiddenState(String),
    #[error("E_NO_HARDWARE_ENCODER: {0}")]
    NoHardwareEncoder(String),
    /// The record thread did not finish within the bounded wait
    /// (`E_RECORD_TIMEOUT`, engine-local — the spec's stop failure modes
    /// predate the threaded take). File kept as-is, take force-abandoned.
    #[error("E_RECORD_TIMEOUT: {0}")]
    Timeout(String),
    /// The requested geometry exceeds what the record path can sustain
    /// (`E_UNSUPPORTED`, engine-local — the spec has no resolution ceiling for
    /// recording). See [`check_record_resolution`].
    #[error("E_UNSUPPORTED: {0}")]
    Unsupported(String),
    #[error("E_DISK: {0}")]
    Disk(String),
}

impl DirectiveError {
    /// The refusal's error token, for `directiveRefused` (2026-12-02). Every
    /// token this returns is a registered `ErrorCode`: an `Invalid` whose
    /// message starts with a *registered* token (`E_BAD_PAYLOAD: ...`,
    /// `E_AAC_UNAVAILABLE: ...` via `finish_err`) keeps it; an unregistered
    /// leading word is not honoured and the refusal is `E_BAD_PAYLOAD`
    /// (the retired `E_INVALID` spelling is gone — hardening N10).
    pub fn code(&self) -> String {
        match self {
            DirectiveError::NoPackage(_) => "E_NO_PACKAGE".into(),
            DirectiveError::FallbackMissing(_) => "E_FALLBACK_MISSING".into(),
            DirectiveError::Io(_) => "E_IO".into(),
            DirectiveError::Invalid(m) => leading_registered_token(m)
                .unwrap_or("E_BAD_PAYLOAD")
                .to_string(),
            DirectiveError::ForbiddenState(_) => "E_FORBIDDEN_STATE".into(),
            DirectiveError::NoHardwareEncoder(_) => "E_NO_HARDWARE_ENCODER".into(),
            DirectiveError::Timeout(_) => "E_RECORD_TIMEOUT".into(),
            DirectiveError::Unsupported(_) => "E_UNSUPPORTED".into(),
            DirectiveError::Disk(_) => "E_DISK".into(),
        }
    }

    /// The refusal's words without its token.
    pub fn reason(&self) -> String {
        let full = match self {
            DirectiveError::NoPackage(m) => format!("no package loaded: {m}"),
            DirectiveError::FallbackMissing(m) => format!("fallback slate not resident: {m}"),
            DirectiveError::Io(e) => format!("io: {e}"),
            DirectiveError::Invalid(m)
            | DirectiveError::ForbiddenState(m)
            | DirectiveError::NoHardwareEncoder(m)
            | DirectiveError::Timeout(m)
            | DirectiveError::Unsupported(m)
            | DirectiveError::Disk(m) => m.clone(),
        };
        // Strip the token only for `Invalid`, whose messages carry tokens
        // by convention, and only when registered (i.e. honoured as the
        // code); an unregistered leading word stays in the reason, where
        // its words are preserved verbatim. Other variants' words are
        // theirs, leading token-shaped or not.
        let token = if matches!(self, DirectiveError::Invalid(_)) {
            leading_registered_token(&full)
        } else {
            None
        };
        match token {
            Some(t) => full[t.len()..]
                .trim_start_matches(':')
                .trim_start()
                .to_string(),
            None => full,
        }
    }
}

/// The leading token of `m`, only when it is a registered error code.
fn leading_registered_token(m: &str) -> Option<&'static str> {
    let t = leading_token(m)?;
    t.parse::<nbe_protocol::ErrorCode>()
        .ok()
        .map(|c| c.as_str())
}

/// `E_SOMETHING` at the start of `m`, followed by `:`.
fn leading_token(m: &str) -> Option<&str> {
    let end = m.find(':')?;
    let t = &m[..end];
    (t.len() > 2
        && t.starts_with("E_")
        && t[2..].chars().all(|c| c.is_ascii_uppercase() || c == '_'))
    .then_some(t)
}

/// Tracks the currently playing timed item so a superseding take cancels its
/// end event. Uses a generation counter: any new take bumps the generation,
/// and the spawned end-task checks "am I still the current playback?" before
/// emitting. Without this the `itemEvent: end` fires for the superseded take
/// even after a new take replaced it — a documented guarantee that must exist.
pub struct PlaybackTracker {
    /// The playing item, if any, and the generation. The generation only ever
    /// moves forward — through [`Self::clear`] as well as [`Self::begin`] — so
    /// a timer from before a clear can never become current again by matching
    /// a restarted count.
    current: Mutex<(Option<String>, u64)>,
}

impl PlaybackTracker {
    fn new() -> Self {
        Self {
            current: Mutex::new((None, 0)),
        }
    }
    /// Publish a new playing item; returns the generation for the timer.
    fn begin(&self, item_ref: &str) -> u64 {
        let mut cur = self.current.locked();
        cur.1 += 1;
        cur.0 = Some(item_ref.to_string());
        cur.1
    }
    /// Nothing is playing any more (a recall of an empty View): every pending
    /// end is superseded.
    fn clear(&self) {
        let mut cur = self.current.locked();
        cur.1 += 1;
        cur.0 = None;
    }
    /// True if (item_ref, generation) is still the recorded playback.
    fn is_current(&self, item_ref: &str, generation: u64) -> bool {
        let cur = self.current.locked();
        cur.0.as_deref() == Some(item_ref) && cur.1 == generation
    }
}

/// `view.ftb`'s ramp when its payload names none: one second at 30 fps
/// (SPEC §16.2, v0.4.20 row 1).
pub const FTB_DEFAULT_FRAMES: u64 = 30;

/// How long a resync waits for the render loop's package sync before it
/// applies anyway (`await_package_sync`). The control plane allows a resync
/// 10 s (`REISSUE_WAIT_MS`); CI's longest sync seen was 2.2 s.
pub const RESYNC_SYNC_WAIT: Duration = Duration::from_secs(8);

/// What the audio path keeps for each rundown item, rebuilt with the package
/// index and whenever an element or a scene changes.
struct ItemAudio {
    /// What a take of the item plays.
    sources: std::collections::BTreeMap<String, Vec<crate::scene::ElementAudio>>,
    /// The items that play audio of their own.
    own: std::collections::BTreeSet<String>,
    /// The items that have the show's microphone off.
    no_mic: std::collections::BTreeSet<String>,
}

#[derive(Clone)]
pub struct DirectiveHandler {
    state: SharedEngineState,
    outgoing: SharedOutgoing,
    playing: Arc<PlaybackTracker>,
}

impl DirectiveHandler {
    pub fn new(state: SharedEngineState, outgoing: SharedOutgoing) -> Self {
        Self {
            state,
            outgoing,
            playing: Arc::new(PlaybackTracker::new()),
        }
    }

    /// Apply a directive; advance the last-applied stateVersion on success.
    pub async fn apply(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        // v0.4.46 row 92: which guests are heard from here on, and which no
        // longer. It comes with whatever changed that, a take above all; the
        // rest is the command's own.
        let doors = read_given::<std::collections::BTreeMap<String, bool>>(d, "letIn")?;
        let mut own = None;
        if doors.is_some() {
            let mut rest = d.clone();
            if let Some(payload) = rest.payload.as_object_mut() {
                payload.remove("letIn");
            }
            own = Some(rest);
        }
        let d = own.as_ref().unwrap_or(d);
        match d.command.as_str() {
            // `show.load` decodes every video asset in the package — seconds of
            // blocking CPU work. Run inline on the async directive path it owned
            // the runtime: a measured 4.02 s load let no other task run at all,
            // so `show.start` could not be applied and the telemetry pump could
            // not tick. That is the whole of "R5: the clock does not start
            // promptly" — the clock was never the defect. `MasterClock` is
            // `(now - epoch) * rate` and runs from the instant `start()` is
            // called; it read 0 because `show.start` had not been applied yet,
            // and it jumped to 150 because five seconds of it had gone
            // unobserved. Blocking work belongs on the blocking pool.
            "show.load" => {
                let handler = self.clone();
                let frame = d.clone();
                tokio::task::spawn_blocking(move || handler.on_show_load(&frame))
                    .await
                    .map_err(|e| DirectiveError::Invalid(format!("show.load panicked: {e}")))??;
                // Acknowledged only once the package is renderable, as a
                // resync is (#245): the next command must not wait behind
                // the render loop's sync of this package (2026-11-29,
                // show-load-ack.e2e.ts: 885 ms locally without this wait).
                self.await_package_sync("show.load").await;
            }
            // SPEC v0.4.44 row 3: an unloaded show goes off air. Acknowledged,
            // as a load is, only once the render loop has dropped the package.
            "show.unload" => {
                self.on_show_unload();
                self.await_package_sync("show.unload").await;
            }
            "show.start" => self.on_show_start(d)?,
            "show.stop" => self.on_show_stop(d).await?,
            "view.take" | "view.cut" => self.on_take(d)?,
            "view.fallback" => self.on_fallback(d)?,
            "view.ftb" => self.on_ftb(d),
            "overlay.show" | "overlay.hide" => self.on_overlay(d)?,
            "soundboard.play"
            | "soundboard.stop"
            | "soundboard.stopAll"
            | "audio.bus.set"
            | "audio.duck"
            | "audio.talkback"
            | "audio.dynamics.set"
            | "audio.compressor.set"
            | "audio.analyzer.set"
            | "guest.mute" => self.on_audio(d)?,
            "audio.sceneLevel.set" => self.on_scene_level(d)?,
            "record.start" => {
                // SPEC v0.4.40 row 5: a take that ended on its own is cleared
                // first, so START on FAILED is a fresh start.
                crate::record::feed::clear_ended_take(&self.state);
                self.on_record_start(d)?
            }
            "record.stop" => self.on_record_stop(d).await?,
            "stream.start" => {
                // SPEC v0.4.40 row 5: a start on a stream that is not
                // publishing is a fresh start. The control plane sends one
                // only when the operator is shown FAILED; the old session
                // closes first, so §9.1's one live stream still holds.
                if self.stream_replaceable() {
                    info!("stream.start: replacing a stream that is not publishing (fresh start)");
                    // Not publishing: there is no audience to drain to.
                    self.on_stream_stop(d, false).await?;
                }
                self.on_stream_start(d)?
            }
            "stream.stop" => self.on_stream_stop(d, true).await?,
            "stream.dump" => self.on_stream_dump()?,
            "stream.place.set" => self.on_stream_places(d)?,
            "marker.add" => self.on_marker_add(d)?,
            "caption.cue" => self.on_caption_cue(d)?,
            "captions.set" => self.set_captions(read(d)?),
            "snapshot.recall" => self.on_recall(d)?,
            "graphic.show" => self.on_graphic_show(d).await?,
            "graphic.update" => self.on_graphic_update(d).await?,
            "graphic.hide" => self.on_graphic_hide(d),
            "breaking.show" => self.on_breaking_show(d).await?,
            "breaking.hide" => self.on_breaking_hide(),
            "ticker.override" => self.on_ticker_items(read(d)?).await,
            "ticker.set" => self.on_ticker_look(read(d)?),
            "clock.configure" => self.on_clock_configure(d).await?,
            "element.toggle" | "element.set" => self.on_element(d).await?,
            "slides.step" => self.on_slides_step(d)?,
            "item.stop" => self.on_item_stop(d),
            "preview.set" => self.on_preview_set(d),
            "preview.play" => self.on_preview_play(d),
            "view.tbar" => self.on_tbar(d)?,
            "guest.connect" => self.on_guest_connect(d)?,
            "guest.disconnect" => self.on_guest_disconnect(d),
            // All it says is in its `letIn`.
            "guest.backstage" => {}
            "guest.placeholder" => self.on_guest_placeholder(d)?,
            "input.set" => self.on_input_set(d)?,
            "webcam.set" => {
                let on = d.payload.get("on").and_then(|v| v.as_bool());
                let on = on.ok_or_else(|| {
                    DirectiveError::Invalid("E_BAD_PAYLOAD: webcam.set: no `on`".into())
                })?;
                self.set_webcam(on).map_err(DirectiveError::Invalid)?;
            }
            "browser.open" => self.on_browser_open(d)?,
            "browser.control" => self.on_browser_control(d)?,
            "browser.close" => self.on_browser_close(d)?,
            nbe_protocol::command::RUNDOWN_ITEMS => {
                let missing = |key| {
                    DirectiveError::Invalid(format!(
                        "E_BAD_PAYLOAD: rundown.items names no `{key}`"
                    ))
                };
                let added = read_given(d, "added")?.ok_or_else(|| missing("added"))?;
                let graphics = read_given(d, "graphics")?.ok_or_else(|| missing("graphics"))?;
                let changes = Changes {
                    media: read_given(d, "media")?,
                    scenes: read_given(d, "scenes")?,
                    patches: given_patches(d)?,
                };
                // v0.4.46 row 78: the item in the Preview leaves the show with
                // this, and another is there in the same moment, or none.
                if let Some(preview) = d.payload.get("preview") {
                    match preview.as_str() {
                        Some(item) => self.stage(item),
                        None => *self.state.preview_item.locked() = None,
                    }
                }
                self.set_added(added, changes, true)?;
                self.sync_cameras_aside();
                self.close_cameras_that_leave();
                self.set_item_graphics(graphics).await;
            }
            nbe_protocol::command::ELEMENT_PATCHES => self.on_element_patches(d)?,
            nbe_protocol::command::RESYNC => self.on_resync(d).await?,
            other => {
                // SPEC v0.4.44 row 1: a directive with no engine route is
                // refused, never acknowledged. Before, it was logged at debug
                // and acknowledged as applied, so the control plane's belief
                // that it aired had nothing behind it. The control plane
                // forwards only routed commands; this is the engine's half,
                // and `directiveRefused` (§5.9.3) carries it back.
                tracing::warn!(command = other, "directive refused: no engine route");
                return Err(DirectiveError::Unsupported(format!(
                    "no engine route for {other}: nothing was applied"
                )));
            }
        }
        // Ack every applied directive (SPEC 5.9.3: appliedStateVersion is the
        // engine's most recent applied stateVersion — the honest signal for
        // /status and the show.stop grace window). One emission point, called
        // exactly once per applied directive. WU8 ordering note: record.stop
        // finalizes its file INSIDE its handler above, so this ack is only
        // observable after the file + sidecar are complete.
        self.hear_as_wanted();
        if let Some(doors) = doors {
            // A take in the hand has no length: the hand is on it.
            let over = if d.command == "view.take" {
                let going = self.state.transition.locked();
                going
                    .as_ref()
                    .filter(|t| t.hand.is_none())
                    .map_or(0, |t| t.duration_frames)
            } else {
                0
            };
            for (guest_id, in_show) in doors {
                self.let_guest_in(guest_id, in_show, over);
            }
        }
        self.state.set_last_applied(d.state_version);
        self.ack(d.state_version);
        Ok(())
    }

    fn let_guest_in(&self, guest_id: String, in_show: bool, over_frames: u64) {
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::LetGuestIn {
                guest_id,
                in_show,
                over_frames,
            });
    }

    /// `captions.set`, and a resync's `captions`.
    fn set_captions(&self, how: crate::record::captions::InStream) {
        crate::record::captions::set_in_stream(how);
        self.state.hearing.locked().wanted = how.hear;
    }

    /// v0.4.46 row 85: what is said is written down while the show runs. A
    /// start, a stop, a resync and the operator's word each may change that.
    fn hear_as_wanted(&self) {
        let (runs, rate) = (self.state.is_running(), self.state.house_rate());
        let mut desk = self.state.hearing.locked();
        let tap = desk.sync(runs, rate, crate::hear::scribe_program);
        *self.state.voice_tap.locked() = tap;
    }

    fn on_show_load(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let path = d
            .payload
            .get("packagePath")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DirectiveError::Invalid("show.load missing packagePath".into()))?;
        // v0.4.46 row 30: what the operator added to this show, read before
        // anything is let go of for the new one.
        let added = read_given(d, "addedItems")?;
        let changes = Changes {
            media: read_given(d, "addedMedia")?,
            scenes: read_given(d, "changedScenes")?,
            patches: given_patches(d)?,
        };
        let graphics = read_given(d, "sceneGraphics")?;
        let ticker = read_given::<GivenTicker>(d, "ticker")?;
        // v0.4.46 row 39: before a device is opened.
        if let Some(inputs) = read_given(d, "inputs")? {
            self.state.live.devices.set_all(inputs);
        }
        let missing: Vec<String> = read_given(d, "missingAssets")?.unwrap_or_default();
        let result = self.load_package(path, &missing);
        // v0.4.46 row 38: nothing of it is on the air yet to have it off.
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::MicClosed(false));
        // SPEC v0.4.8 row 5: the load's identity is this directive's
        // stateVersion, the control plane's load generation for the package.
        // Recorded only when the load worked: a failed one leaves the engine
        // not holding this identity, so a resync naming it retries the load.
        if result.is_ok() {
            self.record_load(path, d.state_version);
            if let Some(added) = added {
                self.set_added(added, changes, false)?;
            }
            self.sync_live(|_| false);
            if let Some(graphics) = graphics {
                self.put_item_graphics(graphics);
            }
            // v0.4.46 row 71: before a monitor asks for its first pictures.
            if let Some(GivenTicker { items, look }) = ticker {
                self.on_ticker_look(look);
                self.set_ticker_items(items);
            }
        }
        result
    }

    /// The operator's added items are now exactly these (v0.4.46 row 30): the
    /// index a take resolves in, what each item plays, and its captions. And
    /// so is what `changes` names of the files put into the show (row 36), whose
    /// scenes are here at once and their pictures when they are ready, of the
    /// scenes that are not as written (row 37), and of the elements' changes.
    /// `softly`: what of it is on a monitor comes and goes (row 65); a load and
    /// a resync say how the show stands, and it stands so at once.
    fn set_added(
        &self,
        added: Vec<crate::scene::AddedItem>,
        changes: Changes,
        softly: bool,
    ) -> Result<(), DirectiveError> {
        let Changes {
            media,
            scenes,
            patches,
        } = changes;
        let count = added.len();
        let showing = self.showing();
        let (audio, captions) = {
            let mut pkg = self.state.package.locked();
            let Some(index) = pkg.as_mut() else {
                return Err(DirectiveError::ForbiddenState(
                    "rundown.items: no show package loaded".into(),
                ));
            };
            let before = if softly {
                index.before(&showing)
            } else {
                index.before(&Showing::default())
            };
            index.set_added_items(added, |id| showing.items.iter().any(|s| s == id));
            if let Some(scenes) = scenes {
                index.set_changed_scenes(scenes);
            }
            if let Some(media) = &media {
                self.set_media(index, media, |id| before.shows(id));
                index.lay_changed_scenes();
            }
            let rate = self.state.house_rate();
            let mut glide = None;
            if let Some(patches) = patches {
                index.replace_element_patches(patches);
                glide = Some(Entrance::usual(rate).frames_in);
            }
            index.soften(before, glide, rate);
            (Self::item_audio_of(index), index.item_captions.clone())
        };
        crate::record::captions::set_items(captions);
        self.refresh_item_audio(audio);
        self.ask_for_frames();
        info!(count, "the operator's added items are in the show");
        if media.is_some() {
            self.report_media();
            self.prepare_media_aside();
        }
        Ok(())
    }

    /// What draws now, read before the package's lock is taken: the items on
    /// the monitors, one that is still leaving in a transition among them, and
    /// the overlays that are up.
    fn showing(&self) -> Showing {
        let mut items: Vec<String> = Vec::new();
        items.extend(self.state.view_item.locked().clone());
        items.extend(self.state.preview_item.locked().clone());
        let now = self.state.master_frame();
        if let Some(t) = self.state.transition.locked().as_ref() {
            if !t.is_complete(now.unwrap_or(0)) {
                items.extend(t.from_item.clone());
                // One whose take is going back is on neither monitor (row 80).
                items.push(t.to_item.clone());
            }
        }
        // By the next frame, which is the first to show a change.
        let next = now.map_or(0, |f| f + 1);
        let stopped = self.state.view_hold.locked().as_ref().map(|(_, at)| *at);
        let start = self.state.preview_item_start_frame.load(Ordering::SeqCst);
        let cue = *self.state.preview_cue.locked();
        let overlays = self.state.overlays.locked();
        Showing {
            items,
            overlays: overlays.keys().cloned().collect(),
            held: [
                stopped.map_or(0, |at| next.saturating_sub(at)),
                cue.clip_t0(start, next) - start,
            ],
            now,
        }
    }

    /// The files in the show are now exactly these, and any an item still
    /// draws, or that is `leaving` a scene: what is gone leaves the index, the
    /// libraries and the card.
    fn set_media(
        &self,
        index: &mut crate::scene::PackageIndex,
        given: &[GivenMedia],
        leaving: impl Fn(&str) -> bool,
    ) {
        let mut shelf = self.state.media.shelf.locked();
        let change = shelf.set(given, |id| {
            index.is_media_shown_by_an_item(id) || leaving(id)
        });
        let mut sounds = Vec::new();
        for id in &change.gone {
            if !index.remove_media(id) {
                continue; // refused below, an earlier time
            }
            self.state.video.locked().assets.remove(id);
            sounds.extend(self.state.audio_assets.locked().remove(id));
            self.state.media.land(Landing::Gone(id.clone()));
        }
        for m in &change.new {
            if !index.add_media(&m.id, m.kind) {
                shelf.refuse(&m.id, "The show has something of this name already.");
            }
        }
        let kept = shelf.reports().into_iter().map(|r| r.id);
        index.take_back(kept.filter(|id| !given.iter().any(|g| g.id == *id)));
        drop(shelf);
        if !change.gone.is_empty() || !change.new.is_empty() {
            info!(gone = ?change.gone, new = change.new.len(), "the files in the show changed");
        }
        if !sounds.is_empty() {
            self.state.media.sounds.fetch_add(1, Ordering::SeqCst);
            // The audio thread lets go of them in its next cycle. The last to
            // hold one frees it, which for a long clip is hundreds of
            // megabytes: not there.
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(1));
                drop(sounds);
            });
        }
    }

    /// Every file, and how far it has come, to the control plane.
    fn report_media(&self) {
        self.outgoing.push(EngineFrame::Media {
            v: nbe_protocol::PROTOCOL_VERSION.to_string(),
            media: self.state.media.shelf.locked().reports(),
        });
    }

    /// Work through the files not prepared yet, on a thread of their own, one
    /// at a time. Nothing waits for it: not this directive, not the next.
    fn prepare_media_aside(&self) {
        if !self.state.media.shelf.locked().begin_work() {
            return; // it takes the new ones too
        }
        let handler = self.clone();
        let started = std::thread::Builder::new()
            .name("nbe-media".into())
            .spawn(move || handler.prepare_media());
        if let Err(e) = started {
            tracing::error!(err = %e, "the thread that prepares files did not start");
        }
    }

    fn prepare_media(&self) {
        loop {
            let wanted = self.media_on_the_buses();
            let next = self.state.media.shelf.locked().next(&wanted);
            let Some((given, turn)) = next else { return };
            let started = std::time::Instant::now();
            let card = self.state.media.card();
            let prepare = || crate::media::prepare(&given, self.state.house_rate(), card.as_ref());
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(prepare))
                .unwrap_or_else(|_| Err("It cannot be read.".into()));
            let report = match made {
                Ok(made) => match self.take_in(&given, turn, made) {
                    Some(report) => report,
                    None => continue, // taken out of the show meanwhile
                },
                Err(reason) => nbe_protocol::MediaReport {
                    id: given.id.clone(),
                    state: nbe_protocol::MediaState::Failed,
                    transform: None,
                    duration_frames: None,
                    has_audio: false,
                    chart: None,
                    reason: Some(reason),
                },
            };
            info!(
                media = %given.id,
                state = ?report.state,
                frames = report.duration_frames,
                sound = report.has_audio,
                reason = report.reason.as_deref(),
                elapsed_ms = started.elapsed().as_millis() as u64,
                "a file for the show is prepared"
            );
            let failed = report.state == nbe_protocol::MediaState::Failed;
            if self.state.media.shelf.locked().settle(turn, report) {
                self.report_media();
                if failed {
                    self.missing_on_air(&given.id);
                }
            }
        }
    }

    /// A file that cannot be shown while it is all that the View shows: an
    /// engine came back mid-show and the file has gone since. The slate and
    /// `missing`, as for a package that did not load, and not a black View.
    fn missing_on_air(&self, id: &str) {
        let Some(item_ref) = self.state.view_item.locked().clone() else {
            return;
        };
        let nothing_is_left = {
            let pkg = self.state.package.locked();
            pkg.as_ref().is_some_and(|index| {
                let scene = index.scene_of(&item_ref);
                scene.is_some_and(|s| index.assets_in(s).contains(&id) && index.waits_whole(s))
            })
        };
        if nothing_is_left {
            self.state
                .engage_fallback(crate::state::FallbackSource::Held);
            self.outgoing.push(EngineFrame::ItemEvent {
                v: nbe_protocol::PROTOCOL_VERSION.to_string(),
                item_ref,
                event: ItemEvent::Missing,
                detail: Some("mediaFailed".to_string()),
            });
        }
    }

    /// The files on the View and in the Preview: they are prepared before the
    /// others (an engine that came back mid-show).
    fn media_on_the_buses(&self) -> Vec<String> {
        let items = [
            self.state.view_item.locked().clone(),
            self.state.preview_item.locked().clone(),
        ];
        let pkg = self.state.package.locked();
        let Some(index) = pkg.as_ref() else {
            return Vec::new();
        };
        items
            .iter()
            .flatten()
            .filter_map(|item| index.scene_of(item))
            .flat_map(|scene| index.assets_in(scene))
            .map(str::to_string)
            .collect()
    }

    /// The microphone and the cameras the show's scenes have run, and no other
    /// camera. The ids are read once it is this call's turn, and a load
    /// publishes its package before it asks, so the last to run always leaves
    /// the devices of the show there is. A show forgotten meanwhile leaves
    /// none on. One that is to have another device than it runs on is given it
    /// aside (v0.4.46 row 39).
    fn sync_cameras(&self, on_air: bool) {
        let live = &self.state.live;
        let turn = live.cameras_turn.locked();
        let since = live.stops();
        let ids = {
            let pkg = self.state.package.locked();
            pkg.as_ref().map(crate::scene::PackageIndex::camera_ids)
        };
        let Some(ids) = ids else { return };
        let mic = live.ensure_mics(&ids, since, &|| self.mic_into_graph());
        let mut changes = live.ensure_cameras(&ids, on_air, since, &|| self.report_devices());
        drop(turn);
        self.report_devices();
        changes.extend(mic);
        for change in changes {
            let handler = self.clone();
            let started = std::thread::Builder::new()
                .name("nbe-device-change".into())
                .spawn(move || handler.change_device(&change, since));
            if let Err(e) = started {
                tracing::error!(err = %e, "the thread that opens a device did not start");
            }
        }
    }

    fn change_device(&self, change: &crate::live::Change, since: u64) {
        let live = &self.state.live;
        if change.input == crate::devices::MIC {
            live.change_mic(change, since, &|| self.mic_into_graph());
        } else {
            live.change_camera(change, since);
        }
        self.report_devices();
    }

    /// The cameras and microphones there are, and what each input has, to the
    /// control plane.
    fn report_devices(&self) {
        self.outgoing.push(self.state.live.devices.frame());
    }

    /// What is connected to this Mac now ([`crate::devices::watch`]). An input
    /// whose device has come back has it again.
    pub fn on_connected(&self, connected: crate::devices::Connected) {
        if self.state.live.devices.connect(connected) {
            self.report_devices();
            self.sync_cameras(true);
        }
    }

    /// `input.set` (v0.4.46 row 39): the operator chose an input's device, or
    /// how its picture stands. Nothing waits for the device.
    fn on_input_set(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let bad = |why: String| DirectiveError::Invalid(format!("E_BAD_PAYLOAD: input.set: {why}"));
        let Some(input) = d.payload.get("input").and_then(|v| v.as_str()) else {
            return Err(bad("no `input`".into()));
        };
        let setting: nbe_protocol::InputSetting =
            serde_json::from_value(d.payload.clone()).map_err(|e| bad(e.to_string()))?;
        let live = &self.state.live;
        live.devices
            .set(input, setting)
            .map_err(|why| DirectiveError::Invalid(format!("E_NOT_FOUND: {why}")))?;
        self.sync_devices_aside();
        Ok(())
    }

    /// The show is a camera in other programs, or no longer (v0.4.46 row 51).
    /// Nothing waits for that camera; its pictures are made here, off the
    /// render thread.
    fn set_webcam(&self, on: bool) -> Result<(), String> {
        use nbe_protocol::{WebcamReport, WebcamState};
        let is_on = self.state.webcam.locked().is_some();
        if is_on == on {
            return Ok(());
        }
        let devices = &self.state.live.devices;
        let report = |state, reason| WebcamReport { state, reason };
        if !on {
            *self.state.webcam.locked() = None;
            devices.webcam_turned(report(WebcamState::Off, None));
            self.report_devices();
            return Ok(());
        }
        let turn = devices.webcam_turned(report(WebcamState::Opening, None));
        let handler = self.clone();
        let says = move |r| {
            if handler.state.live.devices.webcam_says(turn, r) {
                handler.report_devices();
            }
        };
        let (device, rate) = (self.state.render_device(), self.state.house_rate());
        let open = self.state.webcam_open.locked().clone();
        let started = crate::webcam::Webcam::start(device, rate, open, says);
        let refused = started.map(|w| *self.state.webcam.locked() = Some(w));
        if let Err(why) = &refused {
            devices.webcam_turned(report(WebcamState::Failed, Some(why.clone())));
        }
        self.report_devices();
        refused.map_err(|why| format!("E_NOT_FOUND: the show cannot be a camera: {why}"))
    }

    /// The audio graph has the show's microphone as it is now: open, another
    /// one, or none.
    fn mic_into_graph(&self) {
        let mic = self.state.live.show_mic();
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::SetMic(
                mic.map(crate::audio_control::AudioInput),
            ));
    }

    /// A show has loaded, with what a hand changed of it. Its cameras run from
    /// here on (PR C), so a take of one finds frames already arriving; a web
    /// page that was open stays open when the show has it, or it is `named`,
    /// and closes when not (v0.4.46 row 28).
    fn sync_live(&self, named: impl Fn(&str) -> bool) {
        self.sync_cameras(false);
        // Closed with the package's lock let go: the render thread takes it.
        let open = self.state.live.open_pages();
        let kept: Vec<String> = {
            let pkg = self.state.package.locked();
            let Some(index) = pkg.as_ref() else { return };
            open.into_iter()
                .filter(|id| index.has_browser(id) || named(id))
                .collect()
        };
        self.state
            .live
            .close_pages(|id| kept.iter().any(|k| k == id));
    }

    /// [`Self::sync_cameras`] with nothing waiting for it: a device takes up
    /// to a second to open, and the next directive may be a take.
    fn sync_cameras_aside(&self) {
        let ids = {
            let pkg = self.state.package.locked();
            pkg.as_ref().map(crate::scene::PackageIndex::camera_ids)
        };
        if ids.is_some_and(|ids| !self.state.live.runs_exactly(&ids)) {
            self.sync_devices_aside();
        }
    }

    /// A camera that was taken out of the show on the air is seen until it has
    /// left the picture, and closed then (v0.4.46 row 65); at once when the
    /// clock stops, since nothing leaves any more.
    fn close_cameras_that_leave(&self) {
        let until = |index: &crate::scene::PackageIndex| index.camera_leaves_until();
        let Some(mut last) = self.state.package.locked().as_ref().and_then(until) else {
            return;
        };
        const LOOK: f64 = 0.25;
        let handler = self.clone();
        let started = std::thread::Builder::new()
            .name("nbe-camera-leaves".into())
            .spawn(move || {
                let state = &handler.state;
                loop {
                    let now = state.master_frame();
                    let ahead = last.saturating_sub(now.unwrap_or(last)) as f64;
                    let wait = (ahead / state.house_rate() as f64).clamp(0.02, LOOK);
                    std::thread::sleep(std::time::Duration::from_secs_f64(wait));
                    let now = state.master_frame();
                    let mut pkg = state.package.locked();
                    let Some(index) = pkg.as_mut() else { return };
                    index.forget_what_left(now);
                    match index.camera_leaves_until() {
                        Some(later) => last = later,
                        None => break,
                    }
                }
                handler.sync_cameras(false);
            });
        if let Err(e) = started {
            tracing::error!(err = %e, "the thread that closes a camera did not start");
        }
    }

    fn sync_devices_aside(&self) {
        let handler = self.clone();
        let started = std::thread::Builder::new()
            .name("nbe-cameras".into())
            .spawn(move || handler.sync_cameras(true));
        if let Err(e) = started {
            tracing::error!(err = %e, "the thread that opens cameras did not start");
        }
    }

    /// A prepared file joins the show: its picture, its sound, its shape. The
    /// render thread has it when this returns its report. `None` when it left
    /// the show while it was being prepared.
    fn take_in(
        &self,
        given: &GivenMedia,
        turn: u64,
        made: crate::media::Prepared,
    ) -> Option<nbe_protocol::MediaReport> {
        let id = &given.id;
        let media = &self.state.media;
        let crate::media::Prepared {
            picture,
            sound,
            report,
            mut textures,
        } = made;
        let (landed, has_landed) = std::sync::mpsc::channel();
        let on_the_card = !textures.is_empty();
        {
            let shelf = media.shelf.locked();
            if !shelf.holds(id, turn) {
                return None;
            }
            match &picture {
                Picture::Clip(asset) => {
                    if let (true, Some(to)) = (on_the_card, asset.normalized) {
                        let window = textures.split_off(asset.frames.len());
                        media.land(Landing::Clip {
                            id: id.clone(),
                            head: textures,
                            window,
                            length: report.duration_frames.unwrap_or(0),
                            file: given.file.clone(),
                            to,
                            landed,
                        });
                    }
                }
                Picture::Still(_) => {
                    if let Some(picture) = textures.pop() {
                        media.land(Landing::Still {
                            id: id.clone(),
                            picture,
                            landed,
                        });
                    }
                }
                Picture::Chart(_) => {
                    if on_the_card {
                        media.land(Landing::Chart {
                            id: id.clone(),
                            strips: std::mem::take(&mut textures),
                            landed,
                        });
                    }
                }
                Picture::None => {}
            }
            if let Some(sound) = sound {
                self.state.audio_assets.locked().insert(id.clone(), sound);
                media.sounds.fetch_add(1, Ordering::SeqCst);
            }
        }
        // The next frame takes it in. No answer: a new show threw it away.
        if on_the_card && has_landed.recv().is_err() {
            return None;
        }
        let showing = self.showing();
        let audio = {
            let mut pkg = self.state.package.locked();
            let index = pkg.as_mut()?;
            let before = index.before(&showing);
            let shelf = media.shelf.locked();
            if !shelf.holds(id, turn) {
                return None;
            }
            // In the library only now: a clip the draw lacks and the library
            // has is uploaded by the render thread itself.
            match picture {
                Picture::Clip(asset) => {
                    let lasts = asset.clip_samples();
                    index.periods.extend(lasts.map(|n| (id.clone(), n)));
                    self.state.video.locked().assets.insert(id.clone(), *asset);
                }
                Picture::Still(img) => {
                    index.images.insert(id.clone(), img);
                }
                Picture::Chart(data) => {
                    index.charts.insert(id.clone(), data);
                }
                Picture::None => {}
            }
            let rect = match report.transform {
                Some(b) => [b.x as f32, b.y as f32, b.w as f32, b.h as f32],
                None => crate::scene::FULL_RECT,
            };
            index.place_media(id, rect, report.has_audio);
            index.soften(before, None, self.state.house_rate());
            index.begin_late(id, &showing);
            Self::item_audio_of(index)
        };
        self.ask_for_frames();
        // Its sound is new to every item that shows it: one already on the
        // View (an engine that came back) starts to sound where it should be.
        self.refresh_item_audio(audio);
        Some(report)
    }

    /// The graphics given to items are now exactly these (v0.4.46 row 34). The
    /// words that are new are shaped first, so what is on the View goes from
    /// the old to the new with no frame between. Blocking: off the runtime.
    fn put_item_graphics(&self, given: Vec<crate::graphics::GivenGraphic>) {
        let count = given.len();
        let rate = self.state.house_rate();
        let (built, jobs) = {
            let pkg = self.state.package.locked();
            let Some(index) = pkg.as_ref() else { return };
            let built = crate::graphics::build_given(index, given, rate);
            let held: Vec<&crate::graphics::RuntimeGraphic> =
                index.item_graphics.values().flatten().collect();
            let jobs: Vec<TextJob> = built
                .values()
                .flatten()
                .filter(|g| !held.contains(g))
                .filter_map(text_job)
                .collect();
            (built, jobs)
        };
        // A box's raster is at most the View, so a refusal is the worker's
        // own failure, which it logs; the layer then draws nothing.
        let _ = self.prepare_text_here(&jobs);
        if let Some(index) = self.state.package.locked().as_mut() {
            index.item_graphics = built;
        }
        info!(count, "the scenes' own graphics are in the show");
    }

    /// [`Self::put_item_graphics`], from the runtime.
    async fn set_item_graphics(&self, given: Vec<crate::graphics::GivenGraphic>) {
        let handler = self.clone();
        let _ = tokio::task::spawn_blocking(move || handler.put_item_graphics(given)).await;
    }

    /// The package load: `show.load`'s body, shared with a resync that
    /// reconciles (SPEC v0.4.8 row 5), so the two cannot drift. Runs on the
    /// blocking pool in both cases.
    ///
    /// `missing`: the assets it is loaded without (v0.4.46 row 44), whose
    /// files are not looked for.
    fn load_package(&self, path: &str, missing: &[String]) -> Result<(), DirectiveError> {
        self.state
            .package_load_attempts
            .fetch_add(1, Ordering::SeqCst);
        // SPEC v0.4.44 row 4: the manifest is read and checked FIRST, before
        // anything moves. "Validity was already decided by the control
        // plane's preflight" held only for a load the control plane checked;
        // a resync's reload of a package changed on disk since, or a control
        // plane that skipped preflight, reached here unchecked, and its
        // unbuilt parts aired as nothing. A package that does not pass is
        // refused by preflight's own names (`E_PREFLIGHT_FAILED`, as the
        // control plane refuses it), and the engine is left holding no
        // package: the control plane believes in the one it named, so
        // nothing of the previous show may stay on air in its place, and the
        // next resync naming it retries (§5.9.4 rule 4).
        let root = std::path::Path::new(path);
        let manifest = match read_manifest(root).and_then(|m| check_load(path, &m).map(|()| m)) {
            Ok(m) => m,
            Err(e) => {
                self.unload_package();
                return Err(e);
            }
        };
        // [RI-8] release-then-rebuild, FIRST: a load→load with no stop in
        // between must not stack the previous show's sessions onto the cap.
        // Outstanding leases go stale (epoch bump) and their Drop is a no-op.
        self.state.sessions.release_all();
        // No cross-show pollution: a newly loaded show never inherits the
        // previous show's markers.
        crate::record::markers::clear();
        crate::record::captions::clear();
        *self.state.package_path.locked() = Some(path.to_string());
        let fallback = load_fallback_asset(path)?;
        *self.state.fallback.locked() = Some(fallback);

        // Prompt 04: index the package and decode its image assets here, at
        // load time — never in the render loop (SPEC §7.13). The manifest
        // passed the load check above.
        let mut index = crate::scene::PackageIndex::build(&manifest, root);
        index.load_without(missing);

        // Record what the show asked for; the cap is applied at publish time
        // (SPEC §10.1.1), so the order of probe and load does not matter.
        self.state.set_requested_quality(index.requested_quality);

        // The telemetry pump measures `recordSpaceMib` against this target.
        // `show.outputs.record.directory`, resolved against the package root
        // when relative; `None` when the package declares no record target.
        let record_dir = manifest
            .get("show")
            .and_then(|s| s.get("outputs"))
            .and_then(|o| o.get("record"))
            .and_then(|r| r.get("directory"))
            .and_then(|v| v.as_str())
            .map(|d| {
                let p = std::path::Path::new(d);
                if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    root.join(p)
                }
            });
        *self.state.record_dir.locked() = record_dir;

        // B1 (SPEC v0.4.7 candidate): the `audioLevel` rules' watches. The
        // crossing is computed here, in the engine, on the audio block — the
        // control plane only ever sees 1 Hz levels. A rule whose params do not
        // read is skipped LOUDLY: preflight refuses it before load, so one
        // arriving here means a package preflight never saw.
        let rules: Vec<nbe_core::manifest::AutomationRule> = manifest
            .get("automation")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .unwrap_or_else(|e| {
                tracing::error!(err = %e, "show.load: automation rules do not parse; no audioLevel watches");
                None
            })
            .unwrap_or_default();
        let (watches, errors) = nbe_core::automation::audio_level_watches(&rules);
        for e in &errors {
            tracing::error!(err = %e, "show.load: audioLevel rule skipped (preflight should have refused it)");
        }
        info!(
            watches = watches.len(),
            "show.load: audioLevel watches installed"
        );
        *self.state.audio_level_watches.locked() = Arc::new(watches);

        // Prompt 05: decode the package's video assets here, at load time.
        // A genuine decode failure IS a fault — unlike Prompt 04's scope
        // boundary — and is reported as `itemEvent: decodeError` so the
        // control plane can drive the item to ERROR (SPEC §5.9.3, §17.3).
        let mut library = crate::video::VideoLibrary::default();
        for (asset_id, kind) in &index.asset_kind {
            if (kind != "video" && kind != "alphaVideo") || index.loaded_without(asset_id) {
                continue;
            }
            let Some(src) = index.asset_source.get(asset_id) else {
                continue;
            };
            let declared = index.declared_loop_period.get(asset_id).copied();
            // SPEC §12.4's table, with this asset's declared ceiling where the
            // manifest declares one — the same constructor preflight uses.
            let budget = index.loop_budget(asset_id);
            // Determinism item 12, step 2, as preflight has had since #160: a
            // decoder starved on a loaded machine (a code in
            // `TRANSIENT_DECODE_CODES`) is retried once after 500 ms; a
            // corrupt file is not. Without it a starved decode at load left
            // the item nothing to draw: black on air. This runs off the
            // runtime (`show.load` and a resync's load are `spawn_blocking`).
            let path = root.join(src);
            let mut attempts = 0u32;
            let loaded = crate::decode::retry_transient(
                || {
                    attempts += 1;
                    crate::video::load_video_asset(
                        asset_id,
                        &path,
                        &self.state.sessions,
                        budget,
                        declared,
                        DEFAULT_GOP_FRAMES,
                    )
                },
                Duration::from_millis(500),
            );
            if attempts > 1 {
                tracing::warn!(
                    asset = %asset_id,
                    recovered = loaded.is_ok(),
                    "video asset: the decoder was starved; retried once after 500 ms"
                );
            }
            match loaded {
                Ok(asset) => {
                    info!(
                        asset = %asset_id,
                        frames = asset.frames.len(),
                        rate = asset.source_frame_rate,
                        "video asset decoded"
                    );
                    library.assets.insert(asset_id.clone(), asset);
                }
                Err(e) => {
                    // The full reason — path and platform error — stays in the
                    // engine's log. The frame that crosses the render channel
                    // carries a stable token instead, the same discipline the
                    // control plane uses for auth failures (SPEC §5.3).
                    tracing::error!(asset = %asset_id, err = %e, "video asset failed to decode");
                    library.failures.insert(asset_id.clone(), e.to_string());
                    self.state
                        .decode_failures_total
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);

                    // `itemEvent` is addressed to a rundown Item, because that
                    // is what the §17.3 state machine tracks. Reporting an
                    // asset id here would produce a fault the control plane
                    // cannot attribute to anything.
                    let affected = index.items_using_asset(asset_id);
                    if affected.is_empty() {
                        // F1/F2. This branch used to be a `warn!` and nothing
                        // else: deleting the line left the suite green, because
                        // a log line is not an effect. The count is the effect —
                        // it is the only evidence an unattributable decode
                        // failure happened, since no Item will ever go ERROR
                        // for it.
                        self.state
                            .unattributable_decode_failures_total
                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        tracing::warn!(
                            asset = %asset_id,
                            "decode failure affects no rundown item; counted, not reported as an itemEvent"
                        );
                    }
                    for item_ref in affected {
                        self.outgoing.push(EngineFrame::ItemEvent {
                            v: nbe_protocol::PROTOCOL_VERSION.to_string(),
                            item_ref,
                            event: ItemEvent::DecodeError,
                            detail: Some(e.kind_token().to_string()),
                        });
                    }
                }
            }
        }
        // The files put into the old show go with it (v0.4.46 row 36), before
        // the libraries they are in: one still being prepared finds no show.
        self.state.media.clear();
        let lasts = |(id, a): (&String, &crate::video::VideoAsset)| {
            a.clip_samples().map(|n| (id.clone(), n))
        };
        index.periods = library.assets.iter().filter_map(lasts).collect();
        *self.state.video.locked() = library;

        // SPEC §8.4: soundboard and clip audio are RAM-resident from
        // `show.load`. A trigger that reads disk cannot meet AC-13's 20 ms,
        // and a take that decodes cannot meet §7.13.
        let audio_started = std::time::Instant::now();
        let mut audio_assets = std::collections::BTreeMap::new();
        for (asset_id, src) in &index.asset_source {
            if index.loaded_without(asset_id) {
                continue;
            }
            match nbe_decode::decode_audio(&root.join(src)) {
                Ok(Some(track)) => {
                    info!(
                        asset = %asset_id,
                        frames = track.frames(),
                        "audio asset resident"
                    );
                    audio_assets.insert(asset_id.clone(), Arc::new(track.samples));
                }
                // No audio track is normal media, not a fault.
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!(asset = %asset_id, err = %e, "audio decode failed");
                }
            }
        }
        let audio_asset_count = audio_assets.len();
        *self.state.audio_assets.locked() = audio_assets;

        // The item→asset walk happens HERE, once, not on the take path.
        // Residency is keyed by asset id and a take carries an item ref; every
        // package used in testing named them the same string, so the mismatch
        // was invisible until the dress show (item `A1`, asset `A1_clip`) made
        // every bus read -120 dBFS with the whole audio stack working.
        // SPEC §7.2: the package declares the house rate the show was authored
        // at. The engine takes its rate from NBE_HOUSE_RATE and nothing
        // reconciled the two, so a 25 fps package loaded on a 30 fps engine
        // mapped every non-house-rate asset against the wrong denominator with
        // no path detecting it. Loud, because the picture is wrong in a way an
        // operator will see and not be able to explain.
        if let Some(declared) = index.declared_house_rate {
            let running = self.state.house_rate();
            if declared != running {
                tracing::error!(
                    declared,
                    running,
                    "package house rate does not match the engine's; timed items \
                     and non-house-rate assets will play at the wrong speed"
                );
            }
        }

        // SPEC §8.2's note (v0.4.8 row 14): the master limiter's ceiling is
        // the show's `truePeakDbtp`, in force from `show.load` (L1).
        let (dbtp, source) = match index.declared_true_peak_dbtp {
            Some(dbtp) => (dbtp, "show"),
            None => (crate::limiter::DEFAULT_CEILING_DBTP, "default"),
        };
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::SetLimiterCeiling {
                dbtp,
                source,
            });
        // SPEC §8.2 #1 (U6): the master compressor, the show's or `gentle`
        // (the operator's ruling of 2026-12-06), in force from `show.load`.
        let (settings, source) = match &index.declared_compressor {
            Some(v) => match crate::compressor::from_manifest(v) {
                Ok(s) => (s, "show"),
                Err(e) => {
                    tracing::error!(err = %e, "show.audio.compressor refused; the default preset applies");
                    (crate::compressor::default_settings(), "default")
                }
            },
            None => (crate::compressor::default_settings(), "default"),
        };
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::SetCompressor {
                settings,
                source,
            });
        // SPEC §8.2 #3 (U7): the auto-level, OFF unless the show turns it on
        // (the operator's rule of 2026-12-07: new audio processing ships off),
        // toward the show's target.
        // v0.4.39: the target is chosen here, once, from the show's override,
        // else its destination profile, else streaming-16 labelled as the
        // default; nothing changes it until the next load.
        let target = match crate::autolevel::resolve_target(
            index.declared_loudness_profile.as_deref(),
            index.declared_loudness_target_override_lufs,
        ) {
            Ok(t) => t,
            Err(e) => {
                tracing::error!(err = %e, "show.audio.loudnessProfile refused; the default target applies");
                crate::autolevel::resolve_target(None, index.declared_loudness_target_override_lufs)
                    .expect("no profile always resolves")
            }
        };
        info!(
            target_lufs = target.lufs,
            profile = target.profile.unwrap_or("none"),
            source = target.source,
            measured = false,
            "loudness target in force"
        );
        let (enabled, source) = match index.declared_auto_level {
            Some(on) => (on, "show"),
            None => (false, "default"),
        };
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::SetAutoLevel {
                enabled,
                target_lufs: target.lufs,
                source,
                profile: target.profile,
                target_source: target.source,
            });
        // U7's meter: the show's integrated loudness runs from its load.
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::ResetProgramLoudness {
                reason: "show.load",
            });

        let ItemAudio {
            sources: item_audio,
            own,
            no_mic,
        } = Self::item_audio_of(&index);
        info!(items = item_audio.len(), "item audio resolved");
        // R32 (c): the load's audio sources, built: how many, and how long the
        // decode and the item walk took, so a slow reload names its phase.
        info!(
            assets = audio_asset_count,
            items = item_audio.len(),
            sources = item_audio.values().map(|v| v.len()).sum::<usize>(),
            elapsed_ms = audio_started.elapsed().as_millis() as u64,
            "audio sources built"
        );
        self.state.set_items_with_own_audio(own);
        self.state.set_items_without_mic(no_mic);
        *self.state.item_audio.locked() = item_audio;
        // v0.4.46 row 17: a load starts the library at the operator's level
        // in every item.
        self.state.library_levels.locked().clear();
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::LibraryLevelNow {
                gain_db: None,
            });

        let faces: Vec<Vec<u8>> = index
            .font_order
            .iter()
            .filter_map(|id| index.fonts.get(id).cloned())
            .collect();
        // v0.4.42 row 4: the package's item captions, and a fresh airing log.
        crate::record::captions::set_package(Some(index.item_captions.clone()));
        *self.state.package.locked() = Some(index);
        let generation = self.state.package_generation.fetch_add(1, Ordering::SeqCst) + 1;
        // A new package's text worker gets its faces now, tagged with this
        // load's generation, so a graphic shown before the render loop's own
        // package sync is shaped with the right face (the sync's repeat of the
        // same generation is a no-op). Runtime graphics belong to the old show.
        if let Some(prep) = self.state.text_prep() {
            prep.set_fonts(generation, faces);
        }
        self.ask_for_frames();
        *self.state.graphics.locked() = crate::graphics::GraphicsRuntime::default();
        self.state.slides.locked().clear();
        self.state.set_view_item(None);
        *self.state.view_hold.locked() = None;
        *self.state.preview_item.locked() = None;
        *self.state.transition.locked() = None;
        *self.state.sting.locked() = None;
        // Release parity (PR #34's fix round): the control plane's
        // `loadPackage` clears `fallbackActive`, so the engine lets go of the
        // operator's slate here too — a new show must not air under the old
        // show's slate. Never the watchdog's: its release is its recovery.
        self.state.release_operators_fallback();
        // SPEC §7.16: a new show does not open in the old show's black.
        self.state.set_ftb(false);
        info!(path, "show.load: package indexed, fallback resident");
        Ok(())
    }

    fn on_show_start(&self, _d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let before = self.state.clock_state();
        self.state.start_clock();
        // One line per show.start: a run whose clock still read STOPPED 11 s
        // after the ack (recall e2e, 2026-11-30) had nothing to say whether
        // the directive reached the engine.
        info!(was = ?before, now = ?self.state.clock_state(), "show.start: master clock started");
        Ok(())
    }

    /// show.stop arrives with the quiesce stop directives already emitted by
    /// the control plane (SPEC §5.9.5). The engine applies them; the ack is
    /// emitted by `apply` on the way out, once output stopping is real.
    ///
    /// WU-pipe quiescence (§16.1 table — `quiesceOutputs` defaults true,
    /// `force` defaults false), per live output (record take and/or stream
    /// session — WU4 mirrors the record arms for the stream):
    /// * `(true, false)` with a live output: graceful internal `record.stop` /
    ///   `stream.stop` (record's bounded 1.5 s finish on the blocking pool
    ///   beside the stream's bounded 800 ms close — concurrent, inside the
    ///   §16.1 2 s window for the ack pump + WS flush). Finish errors
    ///   propagate — the show still stops but the ack is withheld, never a
    ///   silent ack. With both outputs live both are stopped; the first
    ///   failure wins the withheld ack.
    /// * `(_, true)`: immediate stop — the take is ABANDONED (file kept
    ///   as-is, no finish, no sidecar) and the stream session dropped as-is, a
    ///   warning is logged, the show stops.
    /// * `(false, false)` with a live output: refused `E_FORBIDDEN_STATE` —
    ///   told not to quiesce and not forced, so nothing is finalized and the
    ///   show keeps running.
    /// * A `Recording`/`Live` state with no session (the test seams) carries
    ///   no outputs and stops the show directly.
    ///
    /// [RI-8] unload-at-next-load: release decode sessions but retain package
    /// residency (video rings, image textures, audio assets) until the next
    /// show.load replaces it.
    async fn on_show_stop(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        self.on_show_stop_inner(d).await
    }

    /// `show.stop` implementation (async only so the stream quiescence can
    /// await the transport without blocking the executor; the record half is
    /// byte-identical behavior — no record-path change).
    async fn on_show_stop_inner(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        // Single-scope liveness read (TOCTOU note): each output's state +
        // session are read under one scope, session-then-state (the single lock
        // order — see `on_stream_stop`), so the pair cannot describe different
        // takes. A take landing after this still cannot corrupt: every quiesce
        // arm re-checks by taking the session (`None` = already gone = `Ok`).
        let (record_active, stream_active) = {
            let record_session = self.state.record_session.locked();
            let record_state = self.state.record_state.locked();
            let stream_session = self.state.stream_session.locked();
            let stream_state = self.state.stream_state.locked();
            (
                *record_state == RecordState::Recording && record_session.is_some(),
                *stream_state == StreamState::Live && stream_session.is_some(),
            )
        };
        if record_active || stream_active {
            let quiesce = payload_bool(&d.payload, "quiesceOutputs", true);
            let force = payload_bool(&d.payload, "force", false);
            match (quiesce, force) {
                (false, false) => {
                    return Err(DirectiveError::ForbiddenState(
                        "show.stop: quiesceOutputs=false with active outputs and no force".into(),
                    ));
                }
                (_, true) => {
                    if record_active {
                        self.state.detach_take();
                        if let Some(mut s) = self.state.record_session.locked().take() {
                            s.abandon();
                        }
                        crate::record::markers::clear();
                        crate::record::captions::clear();
                        tracing::warn!(
                            "show.stop: force stop, recording abandoned as-is (no finish)"
                        );
                        *self.state.record_state.locked() = RecordState::Idle;
                    }
                    if stream_active {
                        if let Some(mut s) = self.state.stream_session.locked().take() {
                            s.abandon();
                        }
                        tracing::warn!("show.stop: force stop, stream abandoned as-is (no close)");
                        *self.state.stream_state.locked() = StreamState::Idle;
                        *self.state.stream_tap_selection.locked() = None;
                        *self.state.stream_tap.locked() = None;
                    }
                }
                (true, false) => {
                    // Concurrent teardowns: the sequential worst case (1500 ms
                    // record + 1805 ms stream = 3.3 s; the stream's half is
                    // R11's 1005 ms thread-exit backstop then the transport's
                    // 800 ms, `record/stream.rs`) exceeds the §16.1 2 s
                    // window, so the record finish runs on the blocking pool
                    // while the stream close awaits: the worst case is
                    // max(1500, 1805) = 1805 ms — first failure still wins
                    // the withheld ack, both arms still warn. The record body
                    // is byte-identical behavior, moved verbatim.
                    // ~~(1500 ms record + 800 ms stream = 2.3 s)~~ (§2c,
                    // 2026-10-14: written before R11's backstop; it undercounted
                    // the stream half.) Since v0.4.8 row 6 this arm is the
                    // stop: the control plane sends `show.stop` alone.
                    let handler = self.clone();
                    let record_join = tokio::task::spawn_blocking(move || {
                        handler.quiesce_record_for_show_stop(record_active)
                    });
                    let stream_result = if stream_active {
                        let mut session = self.state.stream_session.locked().take();
                        let result = match session.as_mut() {
                            Some(s) => s.stop_and_close().await.map(|_| ()).map_err(stream_err),
                            None => Ok(()),
                        };
                        *self.state.stream_state.locked() = StreamState::Idle;
                        // A stopped stream publishes no selection; the next
                        // start publishes fresh (see `on_stream_start`).
                        *self.state.stream_tap_selection.locked() = None;
                        *self.state.stream_tap.locked() = None;
                        match &result {
                            Ok(()) => {
                                info!("show.stop: stream quiesced");
                            }
                            Err(e) => {
                                tracing::warn!(err = %e, "show.stop: stream teardown failed");
                            }
                        }
                        Some(result)
                    } else {
                        None
                    };
                    let record_result = match record_join.await {
                        Ok(r) => r,
                        Err(e) => {
                            // A panicked/join-failed task is still a failure:
                            // route it through the shared cleanup path (stop
                            // clock, release sessions, clear transition) below
                            // rather than short-circuiting past it. Holds the
                            // error, does not return early.
                            Some(Err(DirectiveError::Invalid(format!(
                                "show.stop: record quiesce task failed: {e}"
                            ))))
                        }
                    };
                    // First failure wins. The show still stops, but the ack is
                    // withheld: a window with no graceful shutdown behind it.
                    // The transition clears on every exit from this arm, not
                    // just the Ok path — a failed finalize must not leave
                    // stale t0s for the next start either.
                    let first_err = record_result
                        .and_then(|r| r.err())
                        .or_else(|| stream_result.and_then(|r| r.err()));
                    if let Some(e) = first_err {
                        self.state.clock.locked().stop();
                        self.state.sessions.release_all();
                        *self.state.transition.locked() = None;
                        *self.state.sting.locked() = None;
                        return Err(e);
                    }
                }
            }
        } else {
            if *self.state.record_state.locked() == RecordState::Recording {
                // Session-less Recording (the test seam): no outputs to quiesce.
                *self.state.record_state.locked() = RecordState::Idle;
            }
            if *self.state.stream_state.locked() == StreamState::Live {
                // Session-less Live (the test seam): no outputs to quiesce.
                *self.state.stream_state.locked() = StreamState::Idle;
            }
        }
        self.state.clock.locked().stop();
        self.state.sessions.release_all();
        // A stopped show holds no transition: the clock restarts from zero on
        // the next start, so in-flight t0s would resume stale. Start-without-
        // load re-arms from a clean slate; load replaces state wholesale.
        *self.state.transition.locked() = None;
        *self.state.sting.locked() = None;
        // Outputs are stubs in this prompt; the protocol shape is the point.
        Ok(())
    }

    /// The record half of `show.stop` graceful quiescence, on the blocking pool
    /// (see the concurrent-teardowns note in `on_show_stop_inner`): the bounded
    /// 1.5 s `stop_and_finish` wait never stalls the executor while the stream
    /// close awaits beside it. Body is the old sequential arm verbatim —
    /// `None` (take landed after the liveness read, or already gone) quiesces
    /// to `Ok`, exactly as before.
    fn quiesce_record_for_show_stop(
        &self,
        record_active: bool,
    ) -> Option<Result<(), DirectiveError>> {
        if !record_active {
            return None;
        }
        let mut session = self.state.record_session.locked().take();
        // The tap stays attached through the finish (as `on_record_stop`): the
        // thread cuts the take's audio at its last frame, so the driver must
        // still be able to push that far. Detached after.
        let result = match session.as_mut() {
            Some(s) => s
                .stop_and_finish(crate::record::RECORD_STOP_TIMEOUT)
                .map(|_| ())
                .map_err(session_err),
            None => {
                crate::record::markers::clear();
                crate::record::captions::clear();
                Ok(())
            }
        };
        self.state.detach_take();
        *self.state.record_state.locked() = RecordState::Idle;
        match &result {
            Ok(()) => {
                crate::record::markers::clear();
                crate::record::captions::clear();
                info!("show.stop: recording quiesced");
            }
            Err(DirectiveError::Timeout(_)) => {
                tracing::warn!(
                    "show.stop: graceful record shutdown timed out; take force-abandoned, file kept as-is"
                );
            }
            Err(e) => {
                crate::record::markers::clear();
                crate::record::captions::clear();
                tracing::warn!(err = %e, "show.stop: recording finalize failed");
            }
        }
        Some(result)
    }

    fn on_take(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        self.apply_take(d, true)?;
        // The control plane's `take` clears `previewItem` when the item it put
        // on air was the one in preview (`state.ts`); the Preview bus follows.
        if let Some(taken) = d.target.get("itemRef").and_then(|v| v.as_str()) {
            let mut preview = self.state.preview_item.locked();
            if preview.as_deref() == Some(taken) {
                *preview = None;
            }
        }
        // v0.4.46 row 75: the scene that comes after it, in the same moment.
        if let Some(next) = d.payload.get("thenPreview").and_then(|v| v.as_str()) {
            self.stage(next);
        }
        Ok(())
    }

    /// How a take's wipe opens (v0.4.46 row 61). A picture the show does not
    /// have is the shape under it: an edge, when none is named.
    fn opening_of(
        &self,
        command: &str,
        p: &nbe_protocol::TakePayload,
    ) -> Result<crate::scene::Opening, DirectiveError> {
        let shape = match p.shape.as_deref() {
            None => crate::scene::WipeShape::default(),
            Some(w) => crate::scene::WipeShape::parse(w).ok_or_else(|| {
                DirectiveError::Invalid(format!(
                    "{command}: unknown wipe shape {w:?} (edge, diagonal, circle, clock, doors, blinds)"
                ))
            })?,
        };
        let softness = p.softness.unwrap_or(0.0);
        if !(0.0..=1.0).contains(&softness) {
            return Err(DirectiveError::Invalid(format!(
                "{command}: softness {softness} is not between 0 and 1"
            )));
        }
        let there = |id: &String| {
            let package = self.state.package.locked();
            let there = package.as_ref().is_some_and(|i| i.images.contains_key(id));
            if !there {
                tracing::warn!(asset = %id, "a wipe's picture is not in the show; it goes without");
            }
            there
        };
        Ok(crate::scene::Opening {
            shape,
            picture: p.matte_asset_id.clone().filter(there),
            softness: softness as f32,
        })
    }

    /// The take's application: the View, the transition, the clip bus's
    /// source (the media arm) and the playback generation. Shared by a take
    /// and a recall so the two cannot drift. `release_held` is the one
    /// difference — the release-parity invariant (§10.3): the operator's slate
    /// comes down exactly where the control plane's clear reaches the engine.
    /// A take clears `fallbackActive`; a recall does not (`state.ts`
    /// `recallSnapshot` never touches it), so a recall leaves `Held` up.
    fn apply_take(&self, d: &DirectiveFrame, release_held: bool) -> Result<(), DirectiveError> {
        let p: TakePayload = read(d)?;
        let item_ref = d
            .target
            .get("itemRef")
            .and_then(|v| v.as_str())
            .or_else(|| d.target.get("sceneId").and_then(|v| v.as_str()));
        if let Some(r) = item_ref {
            // Prompt 04 Step 2: the transition the control plane already
            // resolved (SPEC §16.2 — never re-resolved here) takes effect on
            // the NEXT frame boundary, never mid-frame.
            let previous = self.state.view_item.locked().clone();
            let kind = match p.transition.as_deref() {
                Some("mix") => crate::scene::TransitionKind::Mix,
                // v0.4.43 row 1 (build order C1).
                Some("wipe") => crate::scene::TransitionKind::Wipe,
                // v0.4.43 row 2 (build order C2).
                Some("sting") => crate::scene::TransitionKind::Sting,
                // v0.4.46 row 18 (sheet 1 A9, the visual half).
                Some("move") => crate::scene::TransitionKind::Move,
                // v0.4.46 row 20 (sheet 1 C3).
                Some("slide") => crate::scene::TransitionKind::Slide,
                Some("swipe") => crate::scene::TransitionKind::Swipe,
                Some("dip") => crate::scene::TransitionKind::Dip,
                _ => crate::scene::TransitionKind::Cut,
            };
            // A wipe's edge direction; `right` when the payload names none
            // (the control plane resolves the preset's).
            let direction = match p.direction.as_deref() {
                None => crate::scene::WipeDirection::default(),
                Some(w) => crate::scene::WipeDirection::parse(w).ok_or_else(|| {
                    DirectiveError::Invalid(format!(
                        "{}: unknown wipe direction {w:?} (right, left, down, up)",
                        d.command
                    ))
                })?,
            };
            // How a wipe opens (v0.4.46 row 61).
            let opening = self.opening_of(&d.command, &p)?;
            // A dip's colour (v0.4.46 row 20); black when the payload names
            // none (the control plane resolves the preset's).
            let color = match p.color.as_deref() {
                None => crate::scene::DIP_BLACK,
                Some(c) => crate::scene::parse_dip_color(c).ok_or_else(|| {
                    DirectiveError::Invalid(format!(
                        "{}: dip colour {c:?} is not #rrggbb",
                        d.command
                    ))
                })?,
            };
            // A move's easing (v0.4.46 row 18), a slide's and a swipe's (row
            // 20); `easeInOut` when the payload names none (the control plane
            // resolves the preset's).
            let easing = match p.easing.as_deref() {
                None => crate::scene::MoveEasing::default(),
                Some(e) => crate::scene::MoveEasing::parse(e).ok_or_else(|| {
                    DirectiveError::Invalid(format!(
                        "{}: unknown move easing {e:?} (linear, easeIn, easeOut, easeInOut)",
                        d.command
                    ))
                })?,
            };
            // The TRANSITION's length. It is never the item's: that is
            // `item_duration_frames`, below (SPEC v0.4.8 row 2).
            let transition_frames =
                p.transition_duration_frames
                    .unwrap_or(if kind.is_timed() { 15 } else { 0 });
            let start_frame = self.state.master_frame().map(|f| f + 1).unwrap_or(0);
            // v0.4.43 row 2: a sting. Its clip is a plain clip of the
            // package; it plays from `start_frame`, and the View cuts at its
            // cut point, which is where the incoming item goes on air. A
            // sting with no clip, one that is not a plain clip, or no cut
            // point is refused before anything changes (the control plane
            // refuses it first).
            let sting = if kind == crate::scene::TransitionKind::Sting {
                let asset = p.sting_asset_id.as_deref().ok_or_else(|| {
                    DirectiveError::Invalid(format!("{}: a sting needs stingAssetId", d.command))
                })?;
                let length = self.sting_length_frames(asset).ok_or_else(|| {
                    DirectiveError::Invalid(format!(
                        "{}: sting asset {asset:?} is not a plain video clip of the package",
                        d.command
                    ))
                })?;
                // A cut point at or past the sting's end cuts on its last
                // frame: the control plane cannot see a clip's length, and a
                // refusal here would leave it believing a take that never
                // aired. Preflight refuses a preset's (`badSting`).
                let asked = p.cut_point_frame.ok_or_else(|| {
                    DirectiveError::Invalid(format!("{}: a sting needs cutPointFrame", d.command))
                })?;
                let cut = asked.min(length - 1);
                if cut != asked {
                    tracing::warn!(
                        asset,
                        asked,
                        length,
                        "sting cut point past its end; cutting on its last frame"
                    );
                }
                Some((asset.to_string(), cut))
            } else {
                None
            };
            // v0.4.46 row 9: a take the operator's hand holds (the T-bar) is
            // a timed take at the hand's position (a mix, a wipe; a move since
            // row 18; a slide, a swipe or a dip since row 20); the control
            // plane sends no other.
            let hand = match p.hand_position {
                None => None,
                Some(h) if !h.is_finite() || !(0.0..=1.0).contains(&h) => {
                    return Err(DirectiveError::Invalid(format!(
                        "{}: handPosition {h} is not between 0 and 1",
                        d.command
                    )));
                }
                Some(h) if kind.is_timed() => Some(crate::scene::Hand::At(h as f32)),
                Some(_) => {
                    return Err(DirectiveError::Invalid(format!(
                        "{}: a take the hand holds is a mix, a wipe, a move, a slide, a swipe or a dip",
                        d.command
                    )));
                }
            };
            // The frame the incoming item goes on air: the take's boundary,
            // or a sting's cut point.
            let on_air_frame = start_frame + sting.as_ref().map_or(0, |(_, cut)| *cut);
            // Step 1 mid-mix rule. UNRATIFIED spec-correction candidate: a
            // PROPOSED NEW ROW for §17.3 (draft, NOT in the spec file — §17.3
            // today has no mid-transition row at all: every row starts from a
            // steady item state (READY/ARMED/LIVE/PLAYING/...) and no row
            // covers a take landing while a `mix` is still in flight on the
            // same bus. That absence is the point of the proposal):
            //
            //   "A take whose transition is `mix`, landing while a `mix` is
            //    still in flight on the same bus, starts from the currently
            //    displayed blended state: the interrupted transition's two
            //    layers (from@1.0, to@α_frozen, α frozen at the last blended
            //    frame) composite beneath the new to_item at its fresh α,
            //    and the underlay is dropped when the new transition
            //    completes. A take whose transition is `cut` keeps instant
            //    semantics mid-mix (a cut is supposed to snap). Boundary
            //    discipline is unchanged on every path: start_frame =
            //    master+1, never mid-frame."
            //
            // Mechanism choice: freeze-at-take (this site) + composite in
            // `scene_for`'s mix branch, rather than flattening pixels. The
            // underlay keeps item refs with their own t0s, so video timelines
            // (§12.1) and the completed-mix drop read the same clocks as any
            // ordinary mix; freezing pixels would have forked a second,
            // unclocked picture path. Chained interrupts EXTEND the flat
            // underlay by one frozen layer instead of nesting: the visible
            // frame IS the flattened top blend, and the nested Transition
            // shells beneath it carry nothing the render path can reach (see
            // `scene::Underlay`), so they are dropped, not wrapped.
            let frozen_frame = start_frame.saturating_sub(1);
            let previous_transition = self.state.transition.locked().clone();
            // v0.4.43 row 1: a wipe is timed as a mix is, and the same rule
            // holds across the two: a mix or a wipe landing while a mix or a
            // wipe is in flight starts from the displayed state. An
            // interrupted wipe's incoming item freezes whole over the part
            // of the frame it had revealed (its clip), not at an alpha.
            let underlay = match kind {
                crate::scene::TransitionKind::Mix | crate::scene::TransitionKind::Wipe => {
                    match &previous_transition {
                        // v0.4.46 row 18: an interrupted move is not frozen
                        // (its picture is per element, not one item at one
                        // alpha): it snaps done, and the new take starts
                        // from its incoming item, whole. A slide, a swipe
                        // and a dip too (row 20: two items moved, or a
                        // colour between them).
                        Some(old)
                            if old.kind.freezes_when_interrupted()
                                && !old.is_complete(frozen_frame) =>
                        {
                            // Collapse: reuse the already-frozen layers verbatim
                            // (they ARE the displayed composite's base), then
                            // append the outgoing transition's to_item at its
                            // frozen α. When the old transition has no underlay
                            // its from_item is the genuine base; when it HAS one
                            // its from_item is stale (see the construction note
                            // below) and the frozen layers already cover it.
                            let mut layers = match &old.underlay {
                                Some(u) => u.layers.clone(),
                                None => old
                                    .from_item
                                    .as_deref()
                                    .map(|from| crate::scene::FrozenLayer {
                                        item: from.to_string(),
                                        alpha: 1.0,
                                        t0: old.from_t0(frozen_frame),
                                        clip: None,
                                        mask: None,
                                    })
                                    .into_iter()
                                    .collect(),
                            };
                            // Back-to-back take (old progress still 0.0): pushing the
                            // to_item would carry a dead zero-alpha layer for the
                            // whole new mix, so skip it. If nothing remains (no
                            // from_item either — the interrupted transition had
                            // rendered nothing yet), there is no underlay at all
                            // and the new mix starts clean, exactly as a fresh
                            // take would.
                            let frozen = old.progress(frozen_frame);
                            if frozen > 0.0 {
                                let (alpha, clip, mask) = old.incoming_at(frozen_frame);
                                layers.push(crate::scene::FrozenLayer {
                                    item: old.to_item.clone(),
                                    alpha,
                                    t0: old.start_frame,
                                    clip,
                                    mask,
                                });
                            }
                            // Bound: every chained interrupt appends exactly one
                            // layer, so adversarial take rates grow the composite
                            // linearly (and squeeze the shared MAX_LAYERS draw
                            // budget overlays rely on). Past the cap, drop the
                            // oldest NON-base layer — the base (index 0) is the
                            // continuity anchor and is never the one to go. The
                            // cap sits far above human rates (WS dispatch admits
                            // ~5 takes/s; a 20-frame mix spans <1 s), so it fires
                            // only as insurance, and the drop is logged loudly.
                            const MAX_UNDERLAY_LAYERS: usize = 8;
                            while layers.len() > MAX_UNDERLAY_LAYERS {
                                layers.remove(1);
                                tracing::warn!(
                                    "underlay layer cap hit; dropping oldest non-base frozen layer"
                                );
                            }
                            (!layers.is_empty()).then_some(crate::scene::Underlay { layers })
                        }
                        _ => None,
                    }
                }
                // A cut landing mid-mix snaps: overwrite, no underlay (GAP-8).
                // A sting is a cut at its cut point, under its clip.
                // A move landing mid-mix snaps the mix done and moves from
                // its incoming item (v0.4.46 row 18); a slide, a swipe or a
                // dip the same (row 20).
                crate::scene::TransitionKind::Cut
                | crate::scene::TransitionKind::Sting
                | crate::scene::TransitionKind::Move
                | crate::scene::TransitionKind::Slide
                | crate::scene::TransitionKind::Swipe
                | crate::scene::TransitionKind::Dip => None,
            };
            // SPEC §12.1: the incoming item's timeline starts at the frame it
            // goes on air, and the outgoing item keeps reading from its own
            // start for the length of a mix.
            let previous_start = self
                .state
                .view_item_start_frame
                .load(std::sync::atomic::Ordering::SeqCst);
            // v0.4.43 row 2: a take landing before the previous take's
            // transition has begun (a sting before its cut point; two takes
            // in one frame) starts from what is displayed, the previous
            // transition's outgoing item, not the item it never put on air.
            // The hold of a stopped item (`item.stop`) goes with it into the
            // transition: the View's next item is not a stopped one.
            let hold = self.state.view_hold.locked().take();
            let (previous, previous_start, was_held) = match &previous_transition {
                Some(old) if frozen_frame < old.start_frame => {
                    (old.from_item.clone(), old.from_start_frame, old.from_hold)
                }
                _ => (previous, previous_start, None),
            };
            let previous_hold = hold
                .filter(|(item, _)| Some(item) == previous.as_ref())
                .map(|(_, at)| at)
                .or(was_held);
            *self.state.transition.locked() = Some(crate::scene::Transition {
                // STALE-UNDER-UNDERLAY (harmless by construction): while the
                // new transition carries an `underlay`, `scene_for` composites
                // the frozen layers and never reads this — it names the old
                // to_item, not the displayed blend — and after the transition
                // completes the whole struct is ignored until the next take
                // overwrites it. Recorded for the plain (no-underlay) mix
                // path, which does read it.
                from_item: previous,
                from_start_frame: previous_start,
                from_hold: previous_hold,
                to_item: r.to_string(),
                kind,
                direction,
                opening,
                // A sting is a cut at its cut point: no length of its own.
                duration_frames: if sting.is_some() {
                    0
                } else {
                    transition_frames
                },
                start_frame: on_air_frame,
                underlay,
                hand,
                easing,
                color,
            });
            if let Some((asset_id, _)) = &sting {
                *self.state.sting.locked() = Some(crate::scene::StingPlay {
                    asset_id: asset_id.clone(),
                    start_frame,
                });
                self.state
                    .push_audio_command(crate::audio_control::AudioCommand::StingAudio {
                        asset_id: asset_id.clone(),
                        t0: start_frame,
                    });
            }
            self.state.set_view_item(Some(r.to_string()));
            self.state
                .view_item_start_frame
                .store(on_air_frame, std::sync::atomic::Ordering::SeqCst);
            crate::record::captions::note_airing(Some(r), on_air_frame, on_air_frame);
            // §13.4.1's take/cut row, made true on the engine (PR #34's fix
            // round): a take clears the fallback flag, exactly as the control
            // plane's `take` clears `fallbackActive` — the operator's slate
            // (`Held`) comes down with the content that replaces it. The
            // watchdog's slate does NOT: lateness is not cured by new content,
            // and its release is the watchdog's recovery (K = 30 on-time
            // frames). One release path per source, through WU8's atomic
            // source tracking. A recall is not a clear site, so it skips this.
            if release_held {
                self.state.release_operators_fallback();
            }

            // SPEC §8.7.3: the take's audio object decides what the clip bus
            // does. `follow` takes the item's own audioPolicy (AFV).
            let mode = p
                .audio
                .as_ref()
                .and_then(|a| a.transition.as_deref())
                .unwrap_or("follow");
            let ramp_ms = p.audio.as_ref().and_then(|a| a.ramp_ms).unwrap_or(10.0) as f32;
            // §8.7.5: a video mix crossfades audio over the same duration;
            // a wipe, timed as a mix is, does the same (v0.4.43 row 1).
            // §8.7.6: a video cut still ramps, never steps.
            let crossfade_frames = if kind.is_timed() {
                p.audio
                    .as_ref()
                    .and_then(|a| a.duration_frames)
                    .unwrap_or(transition_frames)
            } else {
                0
            };
            self.state.push_audio_command(
                // Audio mid-mix honesty: a take REPLACES the clip-bus source —
                // it restarts through silence via `swap_source_through_silence`
                // — rather than crossfading out of the current video blend.
                // So a mid-mix take queues a FRESH TakeItem for the new item
                // at the new t0 (below), never a continuation of the
                // in-flight one; the graph drops the old source first and the
                // new item's audio starts clean.
                crate::audio_control::AudioCommand::TakeItem {
                    item_ref: r.to_string(),
                    // Resolved from the map built at load. `None` is a
                    // legitimate answer — a graphic-only scene has no audio —
                    // and is distinct from "the lookup missed", which is what
                    // used to happen silently.
                    sources: self
                        .state
                        .item_audio
                        .locked()
                        .get(r)
                        .cloned()
                        .unwrap_or_default(),
                    t0: on_air_frame,
                    mode: mode.to_string(),
                    ramp_ms,
                    crossfade_frames,
                    library_db: self.state.library_level(r),
                    mic_closed: self.state.closes_mic(r),
                },
            );
            // A take starts the item anew: a clip that failed on an earlier
            // take of it may end normally this time (review4 step 8).
            self.state.failed_items.locked().remove(r);
            let generation = self.playing.begin(r);
            // SPEC v0.4.8 row 2: a timed item ends at ITS duration, counted
            // from the apply point (the take and the recall start the item
            // now), on a cut and a mix alike. This used to read the
            // transition's `durationFrames`, so a cut never ended and a mix
            // ended a timed item at the mix's length. An untimed item carries
            // no duration and never ends: nothing in the engine signals end of
            // file.
            // A sting puts the item on air at its cut point (v0.4.43 row 2),
            // so its duration counts from there.
            if let Some(frames) = p.item_duration_frames {
                let to_air = (on_air_frame - start_frame) as u32;
                self.schedule_done(r.to_string(), frames as u32 + to_air, generation);
            }
        }
        Ok(())
    }

    /// A sting's length in house frames (v0.4.43 row 2): its clip's own
    /// length at the house rate, rounded up. `None` when the asset is not a
    /// resident plain clip (a loop, an image, an unknown id).
    fn sting_length_frames(&self, asset_id: &str) -> Option<u64> {
        let video = self.state.video.locked();
        let asset = video.get(asset_id)?;
        let clip = asset.clip.as_ref()?;
        let source = asset.source_frame_rate as f64;
        if source <= 0.0 || clip.length_frames == 0 {
            return None;
        }
        let house = self.state.house_rate() as f64;
        Some((clip.length_frames as f64 * house / source).ceil() as u64)
    }

    /// Audio directives (SPEC §16.8). The graph lives on the audio thread; the
    /// directive path only publishes intent, which is why this never blocks.
    fn on_audio(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        // v0.4.46 row 45: a web page's own level is the page's.
        if d.payload.get("browserId").is_some() {
            let id = self.browser_id(d)?;
            let page = self.open_page_of(id)?;
            page.set_level(page.level().with(&d.payload));
            return Ok(());
        }
        // H2: a refusal (the queue full, the audio thread stopped) is counted
        // and logged in the state; the reply is unchanged.
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::from_directive(d)?);
        Ok(())
    }

    /// Output commands, WU-pipe unified (SPEC §16.14): `record.start` carries
    /// `{ outputId? }` ONLY. Show, episode, geometry, and rate derive from the
    /// loaded package + engine — the retired `show`/`episode`/`width`/
    /// `height`/`fps`/`startTimestamp` payload fields are NOT read (extra
    /// fields are ignored, never rejected, so an older control plane keeps
    /// working while its naming fields stop mattering). `outputId` selects
    /// the (single) configured record target and names the episode filename
    /// component; the show component reads the package manifest
    /// (`show.title`, else `show.id`); geometry is the View (`VIEW_W/H` — the
    /// loop's ONE encoder records what is on air); rate is the house rate;
    /// the timestamp is generated.
    ///
    /// The start path PROBES for a hardware encoder without opening a stream
    /// (SPEC precondition); the recording encoder opens later, on the record
    /// thread. The handler stays non-blocking: session open only reserves the
    /// path and spawns the thread.
    ///
    /// Refusals: `E_FORBIDDEN_STATE` when the show is not RUNNING or a
    /// recording is already active (the refused second start preserves the
    /// live pipeline but still resets chapters for the next take);
    /// `Invalid` when no record directory is configured or the path cannot be
    /// reserved (`E_DISK` inside); `E_DISK` early when the target is
    /// unwritable/full (admission probe, before the take owns anything);
    /// `E_UNSUPPORTED` when the record geometry exceeds 1920x1080 (see
    /// [`check_record_resolution`]); `E_NO_HARDWARE_ENCODER` when the probe
    /// fails (forced or genuine). A successful start reserves the path, spawns
    /// the thread, zeroes `record_tap_ms` + `skipped_record_frames`, and flips
    /// to Recording.
    fn on_record_start(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        // The drill's late acks (2026-11-24): a re-sent record.start acked 2.0
        // to 2.7 s after the restarted engine's resync on CI. These times say
        // which step holds it.
        let started = Instant::now();
        if !self.state.is_running() {
            return Err(DirectiveError::ForbiddenState(
                "record.start requires a running show".into(),
            ));
        }
        // Fresh marker list per recording: a new take never inherits the
        // previous take's chapters. Resets on every start attempt while the
        // show runs — including a refused second start — and only there
        // (never while stopped).
        crate::record::markers::clear();
        crate::record::captions::clear();
        // Defined behavior: a second start while Recording is refused — the
        // live pipeline is preserved.
        if *self.state.record_state.locked() == RecordState::Recording {
            return Err(DirectiveError::ForbiddenState(
                "record.start while already recording".into(),
            ));
        }
        let dir = self.state.record_dir.locked().clone();
        let Some(dir) = dir else {
            return Err(DirectiveError::Invalid(
                "record.start: no record directory (show.outputs.record.directory not configured)"
                    .into(),
            ));
        };
        // Resolution ceiling: the loop records what is on air (VIEW_W/H).
        check_record_resolution(VIEW_W, VIEW_H)?;
        // Admission (the user's ruling of 2026-12-01): the final directory is
        // created here and only it; a missing parent, an unmounted volume, an
        // unwritable target or less than MIN_RECORD_FREE_MIB free refuses
        // (E_DISK), loudly in the log, before the take owns anything.
        crate::record::prepare_record_dir(&dir).map_err(|e| {
            tracing::error!(err = %e, dir = %dir.display(), "record.start refused: the record directory");
            finish_err(e)
        })?;
        // SPEC §16.14 precondition, wired (no dead variant): probe, no stream.
        if !crate::record::session::encoder_available() {
            return Err(DirectiveError::NoHardwareEncoder(
                "record.start: no hardware H.264 encoder available".into(),
            ));
        }
        let episode = d
            .payload
            .get("outputId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("episode")
            .to_string();
        let show = record_show_name(&self.state);
        let fps = self.state.house_rate();
        let start_timestamp = default_timestamp();
        // The shared tap: published here, attached to the live graph by the
        // audio driver, drained by the record thread.
        let tap = Arc::new(crate::record::AudioTap::new().with_parts(self.take_parts()));
        let open_started = Instant::now();
        let session = crate::record::RecordSession::open(
            &dir,
            &show,
            &episode,
            &start_timestamp,
            VIEW_W,
            VIEW_H,
            fps,
            tap.clone(),
            self.state.skipped_record_frames.clone(),
        )
        .map_err(finish_err)?;
        // U7's meter: a take's integrated loudness runs from its start.
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::ResetProgramLoudness {
                reason: "record.start",
            });

        // ZERO-COPY Phase 3b, step 5 — THE MIGRATION. This is the first point
        // at which telemetry's claim and the frame path's behaviour are the
        // same statement: the path is probed, chosen by the published table,
        // published for telemetry, and built, all here.
        //
        // The probe is honest: it builds the whole chain at the take's geometry
        // and keeps it (as the pool) or fails. A `None` device — a headless
        // engine, or a build where the render loop has not run — is a machine
        // with no chain, and the table's answer for that is `CpuReadback` /
        // `ProbeUnavailable`, which is a lawful take under the v0.4.2
        // allowance and not a failure.
        let mut session = session;
        // WU2 — the manifest's `outputs.record.tapPath` override (SPEC
        // v0.4.5). `auto` (or an absent/unreadable field) leaves the table
        // speaking; `cpuReadback` restricts the take to CPU and reports
        // `Override`. A restricted take builds no pool: the shared take pool
        // (G1 sizing — record bound + stream bound + drawn, five 1080p
        // surfaces) is VRAM the take must not use. Alone that saves the pool;
        // alongside a live stream the loop still holds the stream's own
        // same-sized pool (the stream leg falls back to its own surface when
        // the CPU take has none to share), so the restriction redirects who
        // the surfaces serve rather than saving them. `None` here is exactly
        // `select`'s behavior, so takes without the field are bit-identical
        // to before.
        let open_ms = open_started.elapsed().as_secs_f64() * 1000.0;
        let override_path = record_tap_override(&self.state);
        let device = self.state.render_device();
        let pool_started = Instant::now();
        let pool = if override_path == Some(crate::record::tap_path::TapPath::CpuReadback) {
            None
        } else {
            device.and_then(|d| {
                match crate::record::shared_zerocopy_pool(&d) {
                    Ok(p) => Some(Arc::new(p)),
                    Err(e) => {
                        // Loud, because a silent fallback to the readback path is
                        // exactly the event `record_tap_reason` exists to expose.
                        tracing::warn!(err = %e, "record.start: zero-copy unavailable, falling back to CPU readback");
                        None
                    }
                }
            })
        };
        let selection = crate::record::tap_path::select_with_override(
            pool.is_some(),
            VIEW_H,
            crate::record::tap_path::Consumer::Record,
            override_path,
        );
        if let Some(pool) = pool {
            session.set_surface_pool(pool);
        }
        info!(
            path = selection.path.as_str(),
            reason = ?selection.reason,
            open_ms,
            pool_ms = pool_started.elapsed().as_secs_f64() * 1000.0,
            total_ms = started.elapsed().as_secs_f64() * 1000.0,
            "record.start: frame path selected"
        );
        // Published for the §10.1 tick. Not cleared at stop: the field is per
        // take and reads as the path the LAST take used, which is the answer an
        // operator asking "what did that take do?" needs. `"none"` stays the
        // answer only for a machine that has never recorded.
        *self.state.record_tap_selection.locked() = Some(selection);
        // SPEC §9.6 (v0.4.22 row 1): program or clean, for this take.
        let clean = record_source(&self.state) == nbe_core::manifest::RecordSource::Clean;
        self.state
            .record_clean
            .store(clean, std::sync::atomic::Ordering::SeqCst);

        // Fresh counters per take: the loop accumulates into these for the
        // take's lifetime, so a new take starts from zero (set before the
        // state flip, while the loop still sees Idle).
        *self.state.record_tap_ms.locked() = 0.0;
        self.state.skipped_record_frames.reset();
        *self.state.record_tap.locked() = Some(tap);
        *self.state.record_session.locked() = Some(session);
        *self.state.record_state.locked() = RecordState::Recording;
        let here: Vec<String> = self
            .state
            .live
            .guest_names
            .locked()
            .keys()
            .cloned()
            .collect();
        for source in here {
            if let Some(guest_id) = crate::live::guest_of_source(&source) {
                self.record_guest(guest_id);
            }
        }
        Ok(())
    }

    /// While there is a take, a guest who is here has a file of their own
    /// beside it (v0.4.46 row 94). Without one the show's goes on as it is.
    fn record_guest(&self, guest_id: &str) {
        let source = crate::live::guest_source_id(guest_id);
        let Some(mailbox) = self.state.live.mailbox(&source) else {
            return;
        };
        let name = self.state.live.guest_names.locked().get(&source).cloned();
        let name = name.map(|n| n.locked().clone()).unwrap_or_default();
        let state = Arc::downgrade(&self.state);
        let clock = Arc::new(move || state.upgrade()?.master_frame());
        let way = match self.state.record_session.locked().as_mut() {
            Some(take) => take.guests.of(guest_id, &name, clock),
            None => return,
        };
        match way {
            Ok((pictures, tap)) => {
                mailbox.copy_to(Some(pictures));
                self.state
                    .push_audio_command(crate::audio_control::AudioCommand::TapGuest {
                        guest_id: guest_id.to_string(),
                        tap: crate::audio_control::GuestTap(tap),
                    });
            }
            Err(e) => {
                tracing::warn!(guest = %guest_id, err = %e, "record: a guest has no file of their own");
            }
        }
    }

    /// `record.stop` ends the take gracefully: signal + bounded wait for the
    /// record thread — the file + sidecar are complete before `apply()` emits
    /// the ack — then returns the state machine to Idle. Requires an active
    /// recording (`E_FORBIDDEN_STATE` while Idle). A session-less `Recording`
    /// (the test seam) flips with nothing to finish and preserves the marker
    /// store: only the session owner (the thread's finish/abandon paths and
    /// the successful-stop path below) clears markers, so a second stop that
    /// finds no session cannot empty the take's chapters. A failed finish
    /// still ends the recording (no pipeline remains to continue with) but
    /// withholds the ack: `apply()` only acks on `Ok`. A timed-out wait takes
    /// the force path (file kept as-is, warning logged) and likewise withholds
    /// the ack.
    ///
    /// Concurrency note: the state check and the session take hold the session
    /// guard continuously (one acquisition), so two concurrent stops cannot
    /// both take the session — the loser finds `None` and clears nothing. Two
    /// separate mutexes (`record_state`, `record_session`) cannot be acquired
    /// atomically, so the residual is documented, not eliminated: a stop that
    /// observes `Recording` while a start is still publishing may take `None`
    /// and flip to Idle just as the start publishes its session, orphaning it
    /// (its thread still exits via the frames-gone path; the file stays
    /// as-is). In practice the loop never issues concurrent record stops (one
    /// directive stream) and starts/stops are sequential. What IS
    /// deterministic — a session-less stop preserves markers — is pinned by
    /// test; the rest is documented here.
    ///
    /// **The wait runs on the blocking pool (R37).** `main` drives the
    /// directive path and the render loop on one thread (one `LocalSet`), so
    /// a stop that waited here held the loop: after a long take the finish
    /// took 55–65 ms and a master frame was never drawn. The handler awaits
    /// the finish instead, and the thread draws while the file is written.
    /// The ack still follows the finish: `apply()` returns only once the file
    /// and its sidecar are complete, and the directive stream stays in order
    /// (the next directive is applied after this one returns).
    async fn on_record_stop(&self, _d: &DirectiveFrame) -> Result<(), DirectiveError> {
        // Hold the session guard across the state check + take: one
        // acquisition, so a concurrent stop cannot interleave between them.
        // The guard is dropped before the wait below.
        let session = {
            let mut session_guard = self.state.record_session.locked();
            if *self.state.record_state.locked() != RecordState::Recording {
                return Err(DirectiveError::ForbiddenState(
                    "record.stop requires an active recording".into(),
                ));
            }
            // The tap stays attached through the finish: the thread cuts the
            // take's audio at its last video frame (`record/align.rs`), so the
            // driver must still be able to push that far, however late it is
            // running. Audio past that frame is dropped by the cut, not by a
            // detach whose timing depends on the driver. Detached below.
            // Taken, not borrowed: the wait runs without holding any state lock.
            session_guard.take()
        };
        // Ownership decides clearing: only the session owner clears markers.
        let owned = session.is_some();
        let result = match session {
            Some(mut s) => match tokio::task::spawn_blocking(move || {
                s.stop_and_finish(crate::record::RECORD_STOP_TIMEOUT)
                    .map(|_| ())
            })
            .await
            {
                Ok(finished) => finished.map_err(session_err),
                // The take still ends below: no pipeline remains to continue with.
                Err(e) => Err(DirectiveError::Invalid(format!(
                    "record.stop: the finish panicked: {e}"
                ))),
            },
            // No session to own the take: flip to Idle, clear nothing. Only
            // the session owner clears markers (thread finish/abandon paths,
            // successful stop below); the next start/load clears anyway.
            None => Ok(()),
        };
        self.state.detach_take();
        *self.state.record_state.locked() = RecordState::Idle;
        match &result {
            Ok(()) if owned => {
                crate::record::markers::clear();
                crate::record::captions::clear();
                info!("record.stop: take finished");
            }
            Ok(()) => {
                info!("record.stop: session-less stop; markers preserved");
            }
            Err(DirectiveError::Timeout(_)) => {
                // The detached take's late finish owns its marker snapshot —
                // clearing here would empty its sidecar — so only the next
                // start/load clears.
                tracing::warn!(
                    "record.stop: graceful shutdown timed out; take force-abandoned, file kept as-is"
                );
            }
            Err(e) => {
                crate::record::markers::clear();
                crate::record::captions::clear();
                tracing::warn!(err = %e, "record.stop: take finalize failed");
            }
        }
        result
    }

    /// Output commands, WU4 (SPEC §16.14): `stream.start` carries
    /// `{ outputId?, url? }`. The endpoint resolves per WU3
    /// ([`resolve_stream_url`]): the command's `url` overrides the manifest's
    /// `show.outputs.stream.url` for the run; neither present is refused
    /// `E_BAD_PAYLOAD`-shaped (before the encoder and chain probes, so that
    /// refusal is hardware-free).
    ///
    /// Preconditions, in order — **decided deliberately (PR #30 repair round)
    /// and pinned by `stream_start_refusal_order_is_config_then_chain_then_encoder`**:
    ///
    /// 1. show RUNNING (`E_FORBIDDEN_STATE`);
    /// 2. no live stream already (`E_FORBIDDEN_STATE` — §9.1's exactly-one-live
    ///    ceiling; the live session is preserved);
    /// 3. endpoint resolved (`E_BAD_PAYLOAD`);
    /// 4. the manifest's `outputs.stream.tapPath` is not `cpuReadback`
    ///    (`E_NO_ZEROCOPY`) — a configuration refusal, so it is decided before
    ///    any probe and is the same answer on every machine;
    /// 5. a zero-copy chain is available (`E_NO_ZEROCOPY`, loudly — v0.4.4's
    ///    ratified rescope gives the readback allowance to recording only);
    /// 6. a hardware encoder answers the SPEC probe (`E_NO_HARDWARE_ENCODER`).
    ///
    /// **Why this order.** ~~The chain refusal is the SPEC's claim — "this
    /// output has no lawful path on this machine" — and the encoder refusal
    /// is this build's. The law's answer is reported first.~~ That was wrong
    /// (§2c): §9.2's hardware-only encode is spec law too, so both refusals
    /// come from the spec, and §16.14 lists its preconditions without an
    /// evaluation order (encoder first, as it happens). The order rests on
    /// two honest grounds instead. A configuration refusal (`cpuReadback`) is
    /// the same answer on every machine, so it is decided before any probe.
    /// And config → chain → encoder is the only order the CI runner — a Metal
    /// adapter, no H.264 encoder — can observe: with the encoder probe first,
    /// every chain and configuration refusal was unreachable there; the first
    /// version of this function shipped that way and
    /// `stream_tap_path_cpu_readback_is_refused_no_zerocopy` failed on CI (run
    /// 35878301689) while passing on a machine with an encoder. ~~Because a
    /// test now pins an order §16.14 never states, the order is drafted as an
    /// UNRATIFIED candidate in `docs/v0.5-outline.md` §7.~~ **§16.14 states
    /// this order as law since v0.4.6** (ratified 2026-09-25, on these two
    /// grounds and no others); the test is its guard.
    ///
    /// A successful start opens the [`crate::record::stream::StreamSession`],
    /// publishes the selection (`select_stream`'s gate, then
    /// `select_with_override` with the manifest's `outputs.stream.tapPath` —
    /// the B2 stream side, record-WU2 shape), and flips to Live. The transport
    /// dials in WU5; WU4 owns the bookkeeping the ack waits for.
    /// DUMP (spec v0.4.46 row 14): what the live stream's delay holds never
    /// reaches the audience. Refused with no delayed stream: nothing is held.
    fn on_stream_dump(&self) -> Result<(), DirectiveError> {
        let session = self.state.stream_session.locked();
        match session.as_ref() {
            Some(s) if s.dump() => {
                info!(
                    delay_ms = s.params().delay_ms,
                    "stream.dump: the delay's hold is dropped"
                );
                Ok(())
            }
            Some(_) => Err(DirectiveError::ForbiddenState(
                "stream.dump: the stream runs with no delay, so nothing is held".into(),
            )),
            None => Err(DirectiveError::ForbiddenState(
                "stream.dump: no stream is live".into(),
            )),
        }
    }

    /// The places the live stream goes to from here on (v0.4.46 row 42): one
    /// switched on or off, or given another key. The rest go on untouched.
    fn on_stream_places(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let places = stream_places(&d.payload)?;
        if places.is_empty() {
            return Err(DirectiveError::Invalid(
                "E_BAD_PAYLOAD: stream.place.set names no place".into(),
            ));
        }
        let output = stream_manifest_output(&self.state);
        let own = output.as_ref().and_then(|o| o.url.as_deref());
        let places = crate::record::places::with_the_shows_own(places, own);
        // With no stream live there is nothing to change: the control plane
        // has them, for the next.
        let session = self.state.stream_session.locked();
        let most = most_video_kbps(&d.payload);
        let live = session
            .as_ref()
            .is_some_and(|s| s.change_places(&places, most));
        let ids: Vec<_> = places.iter().map(|p| p.id.as_str()).collect();
        info!(places = ?ids, live, "stream: its places were changed");
        Ok(())
    }

    fn on_stream_start(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let started = Instant::now();
        if !self.state.is_running() {
            return Err(DirectiveError::ForbiddenState(
                "stream.start requires a running show".into(),
            ));
        }
        // v0.4.46 row 15: a stopped delayed stream still sending its audience
        // the end holds the destination; a start waits for it.
        if let Some(until) = *self.state.stream_drain_until.locked() {
            let left = until.saturating_duration_since(Instant::now());
            return Err(DirectiveError::ForbiddenState(format!(
                "stream.start: the last stream is still sending its audience the end ({} s left)",
                left.as_secs() + 1
            )));
        }
        // Defined behavior: a second start while Live is refused — the live
        // session is preserved (§9.1 ceiling: exactly one live stream).
        if *self.state.stream_state.locked() == StreamState::Live {
            return Err(DirectiveError::ForbiddenState(
                "stream.start while already live".into(),
            ));
        }
        // A non-string `url` is a malformed endpoint (E_BAD_PAYLOAD), never
        // silent: falling back to the manifest would publish somewhere the
        // operator did not name. Missing/null/empty stays silent per WU3.
        let command_url = match d.payload.get("url") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(s)) => Some(s.as_str()),
            Some(_) => {
                return Err(DirectiveError::Invalid(
                    "E_BAD_PAYLOAD: stream.start url must be a string".into(),
                ));
            }
        };
        // Spec v0.4.46 row 14: how far behind the audience runs, whole
        // seconds, at most a minute; absent or 0 is live.
        let delay_ms = match d.payload.get("delaySeconds") {
            None | Some(serde_json::Value::Null) => 0,
            Some(v) => match v.as_u64() {
                Some(s) if s <= crate::record::delay::MAX_DELAY.as_secs() => (s * 1000) as u32,
                _ => {
                    return Err(DirectiveError::Invalid(
                        "E_BAD_PAYLOAD: stream.start delaySeconds must be a whole number of seconds, 0 to 60".into(),
                    ));
                }
            },
        };
        // One manifest read for the whole start: url, tapPath, bitrates.
        let output = stream_manifest_output(&self.state);
        // WU3 call site: the manifest answers when the command is silent.
        let manifest_url = output.as_ref().and_then(|o| o.url.as_deref());
        // v0.4.46 row 42: the places the operator set, unless the command
        // names an address of its own.
        use crate::record::places::{with_the_shows_own, StreamPlace, OF_THE_COMMAND, OF_THE_SHOW};
        let (one, mut places) = match command_url.map(str::trim) {
            None | Some("") => (OF_THE_SHOW, stream_places(&d.payload)?),
            Some(_) => (OF_THE_COMMAND, Vec::new()),
        };
        if !places.is_empty() {
            places = with_the_shows_own(places, manifest_url);
        }
        if places.is_empty() {
            places.push(StreamPlace {
                id: one.into(),
                url: resolve_stream_url(manifest_url, command_url)?,
            });
        }
        // (4) B2 stream side — the manifest's `outputs.stream.tapPath` override
        // (SPEC v0.4.5). A `cpuReadback` restriction is unlawful for streaming
        // (no readback allowance covers this output) and is refused on the
        // `E_NO_ZEROCOPY` path — never an Override-live selection. A
        // CONFIGURATION refusal: decided before any probe, identical on every
        // machine.
        let override_path = stream_tap_override(output.as_ref());
        if override_path == Some(crate::record::tap_path::TapPath::CpuReadback) {
            tracing::warn!("stream.start: cpuReadback override refused (no lawful readback path for streaming)");
            return Err(stream_err(
                crate::record::stream::StreamError::NoChain(
                    "stream.start refused: cpuReadback tapPath is unlawful for streaming; \
                     streaming shares frames with the encoder without CPU readback (§0.1 assumption 24)"
                        .into(),
                ),
            ));
        }
        // (5) The refusal row: no chain, no lawful path (never a silent
        // fallback to the readback the spec forbids this output). Answered
        // before the encoder probe for the reasons in the doc comment above
        // (~~"the SPEC's claim, so it is answered before this build's encoder
        // probe"~~ — both are the spec's). The probe IS the stream's pool:
        // kept on success, owned by the session.
        let pool = crate::record::stream::probe_stream_pool(&self.state.render_device());
        let capable = pool.is_some();
        if crate::record::tap_path::select_stream(capable).is_none() {
            tracing::warn!("stream.start: zero-copy chain unavailable, refusing (no readback fallback for streaming)");
            return Err(stream_err(
                crate::record::stream::StreamError::NoChain(
                    "stream.start refused: machine has no zero-copy chain; \
                     streaming shares frames with the encoder without CPU readback (§0.1 assumption 24)"
                        .into(),
                ),
            ));
        }
        // (6) SPEC §16.14 precondition, wired: a hardware H.264 encoder
        // (§9.2 — spec law, like the chain; ~~"this build's hardware
        // encoder"~~ was the old refusal-order framing, corrected above).
        if !crate::record::session::encoder_available() {
            return Err(DirectiveError::NoHardwareEncoder(
                "stream.start: no hardware H.264 encoder available".into(),
            ));
        }
        let selection = crate::record::tap_path::select_with_override(
            capable,
            VIEW_H,
            crate::record::tap_path::Consumer::Stream,
            override_path,
        );
        info!(
            path = selection.path.as_str(),
            reason = ?selection.reason,
            total_ms = started.elapsed().as_secs_f64() * 1000.0,
            "stream.start: frame path selected"
        );
        // Published for the §10.1 tick's stream side (WU5 wires the field; the
        // shape is the record `record_tap_selection` one). Cleared on every
        // stop path: a stopped stream publishes no selection, and the next
        // start publishes fresh.
        *self.state.stream_tap_selection.locked() = Some(selection);
        // Fresh counters per stream: the loop accumulates into these for the
        // stream's lifetime, so a new stream starts from zero (set before the
        // state flip, while the loop still sees Idle) — the record-start shape.
        *self.state.stream_tap_ms.locked() = 0.0;
        self.state.skipped_stream_frames.reset();
        // §9.4 at the show's geometry and rate, with the manifest's bitrates.
        let params = crate::record::stream::StreamParams::new(
            crate::render::VIEW_W,
            VIEW_H,
            self.state.house_rate(),
        )
        .with_output(output.as_ref())
        .with_most_video_kbps(most_video_kbps(&d.payload))
        .with_delay_ms(delay_ms)
        .with_captions();
        // Spawns the publisher (it dials in the background) and the stream
        // thread (it opens the encoders on itself) — nothing here waits on
        // either.
        let mut session = crate::record::stream::StreamSession::open_places(
            places,
            selection,
            params,
            self.state.skipped_stream_frames.clone(),
        );
        if let Some(pool) = pool {
            session.set_surface_pool(Arc::new(pool));
        }
        // The audio driver attaches the stream's tap on its next cycle.
        *self.state.stream_tap.locked() = Some(session.tap());
        *self.state.stream_session.locked() = Some(session);
        // §10.1 `streamTransportState` (v0.4.6): from here on a session-less
        // tick reads "closed", not the never-started "none" stub.
        self.state
            .stream_transport_opened
            .store(true, Ordering::SeqCst);
        *self.state.stream_state.locked() = StreamState::Live;
        Ok(())
    }

    /// `stream.stop` closes the live session BEFORE `apply()` emits the ack —
    /// the record `stop_and_finish` shape. Requires a live stream
    /// (`E_FORBIDDEN_STATE` while Idle). A session-less `Live` (the test seam)
    /// flips with nothing to close. A failed teardown still ends the live
    /// state (no pipeline remains to continue with) but withholds the ack:
    /// `apply()` only acks on `Ok`.
    ///
    /// Concurrency note: the state check and the session take hold the session
    /// guard continuously (one acquisition) — the record `on_record_stop`
    /// shape — so two concurrent stops cannot both take the session.
    /// Async so the bounded transport wait (tokio sleep) never blocks the
    /// executor — `stream.stop` must not stall the ack window (bounded-wait
    /// assertion in `tests/prompt10_rtmp.rs`).
    /// A stream that is Live by its state but whose publisher is not: it is
    /// redialling or closed, or no session holds it. A live publisher is
    /// never replaced.
    fn stream_replaceable(&self) -> bool {
        let session = self.state.stream_session.locked();
        if *self.state.stream_state.locked() != StreamState::Live {
            return false;
        }
        !matches!(
            session.as_ref().map(|s| s.publisher_state()),
            Some(crate::record::rtmp::PublisherState::Live)
        )
    }

    ///
    /// `drain` (v0.4.46 row 15, the operator's END STREAM): a stream running
    /// behind is taken off the loop at once and the stop is acknowledged at
    /// once, and the stream closes on its own task once the audience has
    /// been sent everything made before the stop (the delay, at most a
    /// minute: never on the directive path, which runs one at a time).
    async fn on_stream_stop(&self, _d: &DirectiveFrame, drain: bool) -> Result<(), DirectiveError> {
        // Take the session under one short sync scope (state check + take
        // atomically, so concurrent stops cannot interleave); the guard is
        // dropped BEFORE the await below, so this future stays Send and the
        // executor never blocks on a std MutexGuard.
        //
        // Lock order (global, session before state — never state-then-session):
        // the session guard is acquired first and the state read nests inside
        // it. The feed leg (`main.rs`) holds the session only across bounded
        // `try_send`s and never nests a state lock inside, so a stop racing
        // the feed waits boundedly instead of deadlocking.
        let mut session = {
            let mut session_guard = self.state.stream_session.locked();
            if *self.state.stream_state.locked() != StreamState::Live {
                return Err(DirectiveError::ForbiddenState(
                    "stream.stop requires a live stream".into(),
                ));
            }
            // Taken, not borrowed: the close runs without holding any state lock.
            session_guard.take()
        };
        if drain && session.as_ref().is_some_and(|s| !s.delay().is_zero()) {
            let mut s = session.take().expect("checked above");
            let delay = s.delay();
            *self.state.stream_drain_until.locked() = Some(Instant::now() + delay);
            *self.state.stream_state.locked() = StreamState::Idle;
            *self.state.stream_tap_selection.locked() = None;
            *self.state.stream_tap.locked() = None;
            info!(
                delay_ms = delay.as_millis() as u64,
                "stream.stop: the audience is behind; the stream closes once they have seen the end"
            );
            let state = self.state.clone();
            tokio::spawn(async move {
                let result = s.drain_and_close().await;
                *state.stream_drain_until.locked() = None;
                match result {
                    Ok(()) => info!("stream.stop: drained and closed"),
                    Err(e) => tracing::warn!(err = %e, "stream.stop: drained, teardown failed"),
                }
            });
            return Ok(());
        }
        let result = match session.as_mut() {
            Some(s) => s.stop_and_close().await.map(|_| ()).map_err(stream_err),
            // No session to own the close: flip to Idle, close nothing.
            None => Ok(()),
        };
        *self.state.stream_state.locked() = StreamState::Idle;
        *self.state.stream_tap_selection.locked() = None;
        *self.state.stream_tap.locked() = None;
        match &result {
            Ok(()) => {
                info!("stream.stop: session closed");
            }
            Err(e) => {
                tracing::warn!(err = %e, "stream.stop: teardown failed");
            }
        }
        result
    }

    /// `marker.add` (SPEC §16.11, `[RI-5]`): requires an active recording —
    /// while Idle the marker would be recorded nowhere, so accept-but-ignore
    /// is silent loss and is refused with `E_FORBIDDEN_STATE` instead. While
    /// Recording the marker lands in the process-wide
    /// [`crate::record::markers`] store with the master frame; the sidecar
    /// writer snapshots it at finish.
    /// Frame rule: `master_frame() + 1` — the marker takes effect on the NEXT
    /// frame boundary, the same discipline as a take (`on_take`) and an
    /// overlay (`on_overlay`), never mid-frame.
    /// Timecode rule: the verbatim `timecode` string is kept as given; `frame`
    /// is the authority for ordering/chapters.
    fn on_marker_add(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        if *self.state.record_state.locked() != RecordState::Recording {
            return Err(DirectiveError::ForbiddenState(
                "marker.add requires an active recording".into(),
            ));
        }
        let name = d
            .payload
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| DirectiveError::Invalid("marker.add missing name".into()))?;
        let timecode = d
            .payload
            .get("timecode")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        crate::record::markers::add(crate::record::markers::Marker {
            name: name.to_string(),
            frame: self.state.master_frame().map(|f| f + 1).unwrap_or(0),
            timecode,
        });
        Ok(())
    }

    /// `caption.cue` (SPEC §16.11, v0.4.42 rows 2 and 3): a caption for the
    /// take's WebVTT sidecar (`record::captions`), starting on the next frame
    /// boundary, as a marker does. The live sidecar beside the stream is the
    /// control plane's, timed from the stream's base frame this engine
    /// reports (`streamBaseFrame`), so a cue while only a stream is live is
    /// accepted and kept nowhere here. With neither a take nor a stream it
    /// would be kept nowhere at all: refused `E_FORBIDDEN_STATE`, for the
    /// marker's reason. The control plane validated the text (one or two
    /// lines) and the duration; the engine needs text, and takes the duration
    /// it is given (4000 ms when absent).
    fn on_caption_cue(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let recording = *self.state.record_state.locked() == RecordState::Recording;
        let streaming = *self.state.stream_state.locked() == StreamState::Live;
        if !recording && !streaming {
            return Err(DirectiveError::ForbiddenState(
                "caption.cue requires an active recording or a live stream".into(),
            ));
        }
        let text = d
            .payload
            .get("text")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| DirectiveError::Invalid("caption.cue missing text".into()))?;
        let duration_ms = d
            .payload
            .get("durationMs")
            .and_then(|v| v.as_u64())
            .unwrap_or(4000);
        let words: Vec<crate::record::captions::Word> = read_given(d, "words")?.unwrap_or_default();
        let next = self.state.master_frame().map(|f| f + 1).unwrap_or(0);
        let cue = crate::record::captions::Cue {
            text: text.to_string(),
            // Said when its first word was, where that is known.
            frame: words.first().map_or(next, |w| w.frame),
            duration_ms,
            until_frame: None,
            words,
        };
        if streaming {
            crate::record::captions::say_in_stream(cue.clone());
        }
        if recording {
            crate::record::captions::add(cue);
        }
        Ok(())
    }

    /// SPEC §7.14, §16.2: the slate over the View, or off it again. The item on
    /// air stays there under it and goes on (v0.4.46 row 73), so that it is as
    /// it was when the slate goes; its captions stop for as long.
    fn on_fallback(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let at = self.state.master_frame().map(|f| f + 1).unwrap_or(0);
        if d.payload.get("on").and_then(|v| v.as_bool()) == Some(false) {
            self.state.release_operators_fallback();
            self.note_view_airing(at);
            return Ok(());
        }
        self.state
            .engage_fallback(crate::state::FallbackSource::Held);
        crate::record::captions::note_airing(None, at, at);
        Ok(())
    }

    /// The View's item is aired from `at`: its captions with it, unless it is
    /// stopped or the operator's slate covers it.
    fn note_view_airing(&self, at: u64) {
        let start = self
            .state
            .view_item_start_frame
            .load(std::sync::atomic::Ordering::SeqCst);
        let stopped = self.state.view_hold.locked().is_some();
        let covered = self
            .state
            .fallback_held_by(crate::state::FallbackSource::Held);
        let item = self.state.view_item.locked().clone();
        let item = item.filter(|_| !stopped && !covered);
        crate::record::captions::note_airing(item.as_deref(), start, at);
    }

    /// Overlay show/hide (SPEC §7.10). The control plane already validated the
    /// overlay against the package; the engine is lenient and tracks on-air
    /// state only. The animation keys off the master clock at the frame *after*
    /// the command lands — the same boundary discipline as a take — and a take
    /// never touches these timelines.
    /// SPEC §16.2, §7.16 (v0.4.20 row 1): fade the whole View to black, or
    /// back, over `durationFrames` (30 when absent) of the master clock, from
    /// the level it shows now. The View's last stage: above the scene, the
    /// overlays, the graphics and the fallback slate. The Preview is
    /// untouched.
    fn on_ftb(&self, d: &DirectiveFrame) {
        let on = d
            .payload
            .get("on")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let frames = d
            .payload
            .get("durationFrames")
            .and_then(|v| v.as_u64())
            .unwrap_or(FTB_DEFAULT_FRAMES);
        let now = self.state.master_frame().unwrap_or(0);
        self.state.fade_to_black(on, frames, now);
        info!(on, frames, now, "view.ftb");
    }

    fn on_overlay(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let Some(overlay_id) = d
            .target
            .get("overlayId")
            .and_then(|v| v.as_str())
            .or_else(|| d.payload.get("overlayId").and_then(|v| v.as_str()))
        else {
            return Ok(());
        };
        let show = d.command == "overlay.show";
        // The declared enter/exit duration lives in the loaded package index;
        // without one, a single frame is the honest fallback (no animation).
        // payload.animation.durationFrames, when present, overrides the package
        // bound for that show/hide. Easing and delayFrames, if carried, are
        // ignored: overlay animations are linear alpha ramps (see records doc
        // entry c).
        let override_frames = d
            .payload
            .get("animation")
            .and_then(|a| a.get("durationFrames"))
            .and_then(|v| v.as_u64())
            .filter(|v| *v >= 1);
        let frames = if let Some(o) = override_frames {
            o
        } else {
            let pkg = self.state.package.locked();
            match pkg.as_ref() {
                Some(idx) if show => idx
                    .overlay_enter_frames
                    .get(overlay_id)
                    .copied()
                    .unwrap_or(1),
                Some(idx) => idx
                    .overlay_exit_frames
                    .get(overlay_id)
                    .copied()
                    .unwrap_or(1),
                None => 1,
            }
        };
        // Read the clock before locking `overlays` so no lock is held across
        // the clock acquire (keeps the lock order clock-after-overlays
        // direction failed-friendlier).
        let next_frame = self.state.master_frame().map(|f| f + 1).unwrap_or(1);
        let mut overlays = self.state.overlays.locked();
        match (show, overlays.get(overlay_id).copied()) {
            // Show on an on-air overlay is a no-op only when it is Steady or
            // Entering. A show during an Exit revives the overlay: the control
            // plane re-adds and forwards (its `visibleOverlays` was already
            // deleted on hide), so the engine must flip it back to Enter rather
            // than let it drop at exit-complete — otherwise the two layers
            // disagree about the overlay's fate.
            (true, Some(ov)) if ov.on_air && ov.phase != crate::state::OverlayPhase::Exit => {}
            (false, Some(ov)) if ov.phase == crate::state::OverlayPhase::Exit => {} // hide already hiding
            (false, None) => {} // hide on hidden: idle no-op
            (true, _) => {
                overlays.insert(
                    overlay_id.to_string(),
                    crate::state::OverlayRuntime {
                        on_air: true,
                        anim_start: next_frame,
                        duration_frames: frames,
                        phase: crate::state::OverlayPhase::Enter,
                    },
                );
            }
            (false, Some(_)) => {
                overlays.insert(
                    overlay_id.to_string(),
                    crate::state::OverlayRuntime {
                        on_air: true,
                        anim_start: next_frame,
                        duration_frames: frames,
                        phase: crate::state::OverlayPhase::Exit,
                    },
                );
            }
        }
        Ok(())
    }

    async fn on_resync(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        // The instant the snapshot's `masterFrame` was true (it is the frame
        // at the send, and the wire is milliseconds): taken before the package
        // load below, which can take seconds (v0.4.16 row 1).
        let received = std::time::Instant::now();
        // R32 (c): the resync's arrival, so a log shows where an unapplied one
        // stopped (the apply's own line is "show.resync applied").
        info!(sv = d.state_version, "show.resync received");
        let snapshot = &d.payload;
        // SPEC v0.4.8 row 3: the on-air timed item's end, read BEFORE anything
        // is applied. An end that does not read, or that names an item other
        // than the snapshot's `viewItem`, refuses the resync, as an unreadable
        // take payload refuses a take, and nothing moves.
        let view_item_end = match snapshot.get("viewItemEnd") {
            None => None,
            Some(v) => {
                let end: ResyncViewItemEnd = serde_json::from_value(v.clone()).map_err(|e| {
                    DirectiveError::Invalid(format!("show.resync: viewItemEnd does not read: {e}"))
                })?;
                let view = snapshot.get("viewItem").and_then(|v| v.as_str());
                if view != Some(end.item_ref.as_str()) {
                    return Err(DirectiveError::Invalid(format!(
                        "show.resync: viewItemEnd names `{}`, but the snapshot's View is {view:?}",
                        end.item_ref
                    )));
                }
                Some(end)
            }
        };
        // v0.4.44 row 5: the elements' on-air changes, also read before
        // anything applies. A patch that does not read refuses the resync.
        let element_patches = match snapshot.get("elementPatches") {
            None => None,
            Some(v) => Some(read_element_patches(&d.command, v)?),
        };
        // v0.4.46 row 30: and the items the operator added.
        let added_items = read_given(d, "addedItems")?;
        // v0.4.46 row 44: what a package loaded here now is without.
        let missing: Vec<String> = read_given(d, "missingAssets")?.unwrap_or_default();
        let changes = Changes {
            media: read_given(d, "addedMedia")?,
            scenes: read_given(d, "changedScenes")?,
            patches: None, // below, as before there were such scenes
        };
        // v0.4.46 row 34: the graphics given to items, and the ones up over
        // every scene.
        let scene_graphics = read_given(d, "sceneGraphics")?;
        // v0.4.46 row 39: what the operator set of the inputs.
        let inputs = read_given(d, "inputs")?;
        // v0.4.46 row 51: and whether the show is a camera in other programs.
        let webcam = read_given(d, "webcam")?;
        let held_graphics = read_given::<Vec<HeldGraphic>>(d, "graphics")?;
        // v0.4.46 row 71: and what the ticker has on.
        let ticker = read_given::<GivenTicker>(d, "ticker")?;
        // v0.4.46 row 83: and whether the captions go out in the stream.
        if let Some(how) = read_given(d, "captions")? {
            self.set_captions(how);
        }
        let breaking = read_given::<Option<BreakingWords>>(d, "breaking")?;
        // v0.4.46 row 38: the faders and the mutes, and the library's level in
        // each item that has its own.
        let buses = read_given::<std::collections::BTreeMap<String, GivenBus>>(d, "audioBuses")?;
        let library_levels = read_given(d, "libraryLevels")?;
        // v0.4.46 row 55: and what music does under a voice, or by the hand.
        let ducking = read_given::<GivenDucking>(d, "ducking")?;
        let guests =
            read_given::<std::collections::BTreeMap<String, GivenGuest>>(d, "guestLevels")?;
        // v0.4.46 row 62: which picture each slideshow on the View was at.
        let slides = read_given::<Vec<GivenSlides>>(d, "slides")?;
        // v0.4.46 row 84: since when each clip on it had played.
        let clips = read_given::<Vec<nbe_protocol::ClipReport>>(d, "clips")?;
        // SPEC v0.4.8 row 5: the package identity, also read before anything
        // applies. A load generation with no path refuses the resync.
        let package = nbe_protocol::ResyncPackage::read(serde_json::json!({
            "packagePath": snapshot.get("packagePath").cloned().unwrap_or(serde_json::Value::Null),
            "packageLoadStateVersion": snapshot
                .get("packageLoadStateVersion")
                .cloned()
                .unwrap_or(serde_json::Value::Null),
        }))
        .map_err(|e| {
            DirectiveError::Invalid(format!(
                "show.resync: the package identity does not read: {e}"
            ))
        })?;
        // The package lands FIRST: the View, the overlays and the end all
        // reference its content. A load failure is not fatal (a refused resync
        // would drop the connection, and every reconnect would retry the load):
        // the rest of the snapshot still applies, and the on-air item is
        // reported missing below.
        // SPEC v0.4.44 row 3: a snapshot whose `packagePath` is null is a
        // control plane that holds no package. It unloaded, perhaps while
        // this engine was away or with its `show.unload` dropped, so an
        // engine still holding one unloads it here, first, as `show.unload`
        // does; the rest of the snapshot then clears the View. An absent key
        // says nothing (the snapshot convention), and a path with no
        // generation (an older control plane) reconciles nothing.
        let was_on_air = self.state.view_item.locked().clone();
        let generation = self.state.package_generation.load(Ordering::SeqCst);
        let names_no_package = snapshot.get("packagePath").is_some_and(|v| v.is_null());
        let unloadable = if names_no_package {
            if self.holds_a_package() {
                info!("show.resync: the snapshot names no package; unloading the one held");
                self.unload_package();
            }
            false
        } else {
            self.reconcile_package(&package, missing).await
        };
        self.await_package_sync("show.resync").await;
        // v0.4.46 row 38: an engine that restarted has every bus at unity and
        // none muted. It has the operator's mutes before the microphone, which
        // `sync_live` below puts into the graph; and that one is closed until
        // it is known whether the item on the air has it off.
        let fresh = self.state.package_generation.load(Ordering::SeqCst) != generation;
        let set = |bus: String, guest_id: Option<String>, level: GivenBus| {
            self.state
                .push_audio_command(crate::audio_control::AudioCommand::BusSet {
                    bus,
                    guest_id,
                    gain_db: level.gain_db,
                    muted: level.muted,
                });
        };
        for (bus, level) in buses.into_iter().flatten() {
            set(bus, None, level);
        }
        if let Some(duck) = ducking {
            self.state
                .push_audio_command(crate::audio_control::AudioCommand::Duck {
                    enabled: duck.enabled,
                    depth_db: Some(duck.depth_db),
                    attack_ms: Some(duck.attack_ms),
                    release_ms: Some(duck.release_ms),
                });
            self.state
                .push_audio_command(crate::audio_control::AudioCommand::UnderVoice {
                    depth_db: duck.under_voice_db,
                });
        }
        // Row 52: and each guest's, of those this engine has.
        for (id, guest) in guests.into_iter().flatten() {
            if let Some(in_show) = guest.let_in {
                self.let_guest_in(id.clone(), in_show, 0);
            }
            set("guest".into(), Some(id.clone()), guest.own);
            if let Some(heard) = guest.heard {
                set("guestReturn".into(), Some(id), heard);
            }
        }
        if let Some(levels) = library_levels.filter(|_| self.holds_a_package()) {
            *self.state.library_levels.locked() = levels;
        }
        if fresh {
            self.state
                .push_audio_command(crate::audio_control::AudioCommand::MicClosed(true));
        }
        // v0.4.46 row 30: the added items, the whole set, before the View and
        // the Preview name one of them.
        if let Some(added) = added_items.filter(|_| self.holds_a_package()) {
            self.set_added(added, changes, false)?;
        }
        if let Some(inputs) = inputs {
            self.state.live.devices.set_all(inputs);
        }
        if let Some(Err(why)) = webcam.map(|on| self.set_webcam(on)) {
            tracing::error!(why, "the show as a camera did not start");
        }
        let (handler, pages) = (self.clone(), snapshot.get("browserPages").cloned());
        let named = move |id: &str| pages.as_ref().is_some_and(|p| p.get(id).is_some());
        let _ = tokio::task::spawn_blocking(move || handler.sync_live(named)).await;
        if let Some(given) = scene_graphics.filter(|_| self.holds_a_package()) {
            self.set_item_graphics(given).await;
        }
        let show_state = snapshot
            .get("showState")
            .and_then(|v| v.as_str())
            .unwrap_or("STOPPED");
        // SPEC §5.9.4 (v0.4.16 row 1): a running show's clock continues. The
        // snapshot's `masterFrame` is the frame the show's clock reads now by
        // the control plane's reckoning. A render node whose clock is stopped
        // (a restarted engine) starts it there, so the View item's `t0`, which
        // the control plane holds in that clock, still means the same moment,
        // and nothing on air jumps. A node whose clock already runs (a
        // reconnect, an adoption) keeps its own: its epoch beats any estimate.
        // Without it the restarted clock began at 0 and the item sat about 170
        // frames before its own start (the failover drill, 2026-11-23).
        match show_state {
            "RUNNING" => match snapshot.get("masterFrame").and_then(|v| v.as_u64()) {
                Some(frame) => self.state.start_clock_at(frame, received),
                None => self.state.start_clock(),
            },
            _ => self.state.clock.locked().stop(),
        }
        // The snapshot is the control plane's state, so it reconciles the flag
        // both ways (PR #34's fix round): `true` engages the operator's slate,
        // `false` releases it — a take or a load the engine missed during an
        // outage is replayed here. Never the watchdog's slate.
        // SPEC §5.9.4, §7.16 (v0.4.20 row 1): the View's fade to black, at
        // once and with no ramp.
        if let Some(on) = snapshot.get("ftbActive").and_then(|v| v.as_bool()) {
            self.state.set_ftb(on);
        }
        match snapshot.get("fallbackActive").and_then(|v| v.as_bool()) {
            Some(true) => self
                .state
                .engage_fallback(crate::state::FallbackSource::Held),
            Some(false) => self.state.release_operators_fallback(),
            None => {}
        }
        // The snapshot is authoritative about BOTH buses, including when a bus
        // is empty. Reading only the naming case left the previous item on air
        // after a show.stop resync said nothing was.
        let now = self.state.master_frame().unwrap_or(0);
        if snapshot.get("viewItem").is_some() {
            let view = snapshot
                .get("viewItem")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            // A stopped item's hold (`item.stop`) survives a resync only while
            // the snapshot still puts that item on the View.
            {
                let mut hold = self.state.view_hold.locked();
                if hold.as_ref().map(|(item, _)| Some(item.as_str())) != Some(view.as_deref()) {
                    *hold = None;
                }
            }
            self.state.set_view_item(view.clone());
            // SPEC §5.9.4 (v0.4): the snapshot carries `viewItemStartFrame` —
            // §12.1's `t0` — so a resynced timed item resumes where it
            // actually is. v0.3's snapshot said WHAT was on air but not SINCE
            // WHEN, so this guessed `now`, and a clip forty seconds in jumped
            // back to zero on air. Falling back to `now` when the field is
            // absent keeps a v0.3 control plane working, badly, rather than
            // not at all.
            let t0 = snapshot
                .get("viewItemStartFrame")
                .and_then(|v| v.as_u64())
                .unwrap_or(now);
            self.state
                .view_item_start_frame
                .store(t0, std::sync::atomic::Ordering::SeqCst);
            // v0.4.42 row 4: the item's captions run on its own timeline from
            // here, unless it is a stopped item the resync left held.
            // Noted on the next frame boundary, as a take's is.
            let held = self.state.view_hold.locked().is_some();
            let at = self.state.master_frame().map(|f| f + 1).unwrap_or(0);
            crate::record::captions::note_airing(if held { None } else { view.as_deref() }, t0, at);
        }
        // SPEC v0.4.8 row 3: re-establish the on-air timed item's end through
        // the take's own generation machinery. Until this, a resync re-applied
        // the View but never its end, so an engine restart left a timed item
        // on air for good and autoFollow stopped there. `begin` supersedes any
        // end still pending (a resync on a healthy engine), so exactly one end
        // is ever pending; zero frames fires on receipt (the item's duration
        // elapsed during the outage). With no end the generation is left
        // alone: an untimed item never ends, and a resync that carries none
        // cannot cancel an end that is pending.
        if let Some(end) = view_item_end {
            let generation = self.playing.begin(&end.item_ref);
            self.schedule_done(end.item_ref, end.remaining_frames as u32, generation);
        }
        // A resync supersedes any transition the engine was mid-way through:
        // the snapshot is the state, not a waypoint toward it. Unconditional —
        // an absent viewItem key means an empty bus, which holds no transition
        // either (and the old key-gated placement stranded one there).
        *self.state.transition.locked() = None;
        *self.state.sting.locked() = None;
        if snapshot.get("previewItem").is_some() {
            let preview = snapshot
                .get("previewItem")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            *self.state.preview_item.locked() = preview;
            self.state
                .preview_item_start_frame
                .store(now, std::sync::atomic::Ordering::SeqCst);
            // The Preview's clip is cued afresh: on its first frame, running
            // only when the control plane says it runs (v0.4.46 row 4).
            let mut cue = crate::state::PreviewCue::cued(now);
            if snapshot.get("previewPlaying").and_then(|v| v.as_bool()) == Some(true) {
                cue.play(now);
            }
            *self.state.preview_cue.locked() = cue;
        }
        // §5.9.4 (v0.4, implemented here per step 5's mandate): `visibleOverlays`
        // is a full snapshot, not a patch. A present array — including an empty
        // one — replaces the on-air set wholesale; an absent key leaves it alone.
        if let Some(visible) = snapshot.get("visibleOverlays").and_then(|v| v.as_array()) {
            let ids = visible
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            self.replace_overlays(ids, now);
        }
        // A slideshow that this node has not shown yet (it started anew) is at
        // the picture it was at: one of the View item since that is on, one of
        // an overlay since now.
        let on_air = self.state.view_item_start_frame.load(Ordering::SeqCst);
        {
            let mut walks = self.state.slides.locked();
            walks.told();
            for s in slides.into_iter().flatten() {
                for t0 in [on_air, now] {
                    let of = (s.scene_id.clone(), s.element_id.clone());
                    walks.resume(of, t0, s.asset_id.clone());
                }
            }
        }
        // v0.4.44 row 5: `elementPatches` is the whole set, as
        // `visibleOverlays` is: present (even empty) replaces what the engine
        // held, absent leaves it. After the package lands, which a reload
        // starts with none. A dropped `element.toggle` heals here, audio and
        // all.
        if let Some(patches) = element_patches {
            let audio = {
                let mut pkg = self.state.package.locked();
                pkg.as_mut().map(|index| {
                    index.replace_element_patches(patches);
                    index.resume_clips(clips.unwrap_or_default());
                    Self::item_audio_of(index)
                })
            };
            self.state.clips.locked().told();
            self.state.hearing.locked().news.locked().tell_again();
            if let Some(audio) = audio {
                self.refresh_item_audio(audio);
            }
        }
        // v0.4.46 row 38: and the item on the air is heard, from where it is,
        // as a take of it is; before, an engine that restarted was silent
        // until the next one. Not when the operator stopped it, or it failed.
        if fresh || *self.state.view_item.locked() != was_on_air {
            let view = snapshot.get("viewItem").and_then(|v| v.as_str());
            let item_state = view
                .and_then(|v| snapshot.get("itemStates")?.get(v)?.as_str())
                .unwrap_or("PLAYING");
            let silent = matches!(item_state, "READY" | "MISSING" | "ERROR")
                || self.state.view_hold.locked().is_some();
            self.hear_view_item(
                !silent,
                self.state.view_item_start_frame.load(Ordering::SeqCst),
                0,
            );
        }
        // v0.4.46 row 34: what is up over every scene, the whole set. Before,
        // a restarted engine had none of it while every board showed it up.
        if self.holds_a_package() {
            if let Some(held) = held_graphics {
                self.replace_held_graphics(held).await;
            }
            match breaking {
                Some(Some(words)) => self.show_breaking(words).await?,
                Some(None) => self.on_breaking_hide(),
                None => {}
            }
            if let Some(GivenTicker { items, look }) = ticker {
                self.on_ticker_look(look);
                self.on_ticker_items(items).await;
            }
        }
        // v0.4.46 row 28: the open web pages, the whole set, once the package
        // that has them is there.
        if let Some(pages) = snapshot.get("browserPages").and_then(|v| v.as_object()) {
            let see_through = snapshot.get("browserSeeThrough").and_then(|v| v.as_array());
            self.reconcile_pages(pages, snapshot.get("browserLevels"), see_through);
        }
        // SPEC v0.4.8 row 5: the package the snapshot names is not loaded, so
        // the on-air item cannot render. Say so through the surface the
        // protocol already has: `itemEvent missing`, which the control plane
        // turns into MISSING and `fallbackActive` (`markMissing`), and the
        // engine's slate to match, generated, since no package means no
        // packaged slate. With no item on air nothing is reported, and the
        // slate stays where the snapshot put it.
        if unloadable {
            if let Some(item_ref) = snapshot.get("viewItem").and_then(|v| v.as_str()) {
                self.state
                    .engage_fallback(crate::state::FallbackSource::Held);
                self.outgoing.push(EngineFrame::ItemEvent {
                    v: nbe_protocol::PROTOCOL_VERSION.to_string(),
                    item_ref: item_ref.to_string(),
                    event: ItemEvent::Missing,
                    detail: Some("packageNotLoaded".to_string()),
                });
            }
        }
        // v0.4.46 row 36: a file that was given up on before the View named it.
        // They are prepared from the moment the added items are there, and the
        // show's cameras, which take up to a second to open, come before the
        // View: whoever gave the file up found nothing on it to say so for.
        let given_up = self.state.media.shelf.locked().failed();
        given_up.iter().for_each(|id| self.missing_on_air(id));
        self.report_devices();
        // v0.4.46 row 11: a resync ends talkback. The control plane that sent
        // it believes no one is talking (state.ts `resyncSnapshot`), so a
        // control plane that restarted cannot leave the mic off the air.
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::Talkback {
                on: false,
                guest_id: None,
            });
        self.state.set_last_applied(d.state_version);
        info!(sv = d.state_version, "show.resync applied");
        Ok(())
    }

    /// Reconcile the engine's package with the snapshot's (SPEC v0.4.8 row 5).
    /// Returns true when the package the snapshot names did not load.
    ///
    /// - No identity (no generation, an older control plane): nothing. A
    ///   snapshot naming no package never reaches here: it unloads
    ///   (v0.4.44 row 3, in [`Self::on_resync`]).
    /// - Equal to the load the engine holds: nothing. A blip reconnect costs
    ///   zero and never touches media the engine is rendering.
    /// - Anything else (different, none loaded, or a load that failed, which
    ///   the engine never holds): `show.load`'s own body, on the blocking
    ///   pool, its load check included: a package that does not pass is
    ///   refused by preflight's names, as `show.load` refuses it (v0.4.44
    ///   row 4).
    ///
    /// The retry rule (the user's word of 2026-10-09): a resync at an identity
    /// whose load failed retries it, so a package put back on disk heals on
    /// the next resync, with no stop, load and start and no engine restart.
    /// It cannot loop: a resync comes only from a connect or a `SeqGap`
    /// (`channel.rs`), and a failed load is neither, so each resync makes at
    /// most one attempt. A failure clears every remain of any previous
    /// package (`forget_package`), so no path through here can leave the
    /// previous show renderable: there is no early return past the failure.
    /// The failover drill's late acks (7 CI sightings by 2026-11-29). A
    /// restarted engine acknowledged its resync right after the package load,
    /// while the render thread still had the load's sync ahead of it: every
    /// clip and loop ring uploaded in one frame.
    /// - The directive reader shares that thread, so the control plane's
    ///   re-sent record.start waited for that frame, and missed its 2 s ack
    ///   window.
    /// - [CI-read] main 365dc7a's drill: R21 "previous_tick_ms=2229.6"
    ///   between the resync's ack and record.start, against a 2239 ms wait.
    ///
    /// So the resync is applied, and acknowledged, only once its package is
    /// renderable: this waits for the render loop's sync of the current
    /// generation. While it waits, the reader yields, so the render loop runs
    /// the sync.
    /// - Only with a running render loop (`run_loop_active`): tests that apply
    ///   a resync and then draw by hand never wait.
    /// - Bounded by `RESYNC_SYNC_WAIT`; past it the resync applies anyway,
    ///   logged.
    ///
    /// `show.load` waits the same way (2026-11-29): an operator's next
    /// command after a load hit the same frame (`show-load-ack.e2e.ts`).
    async fn await_package_sync(&self, command: &'static str) {
        use std::sync::atomic::Ordering;
        if !self.state.run_loop_active.load(Ordering::SeqCst) {
            return;
        }
        let target = self.state.package_generation.load(Ordering::SeqCst);
        let started = Instant::now();
        while self.state.synced_generation.load(Ordering::SeqCst) < target {
            if started.elapsed() >= RESYNC_SYNC_WAIT {
                tracing::warn!(
                    target,
                    command,
                    waited_ms = started.elapsed().as_millis() as u64,
                    "the render loop has not synced the package; applying anyway"
                );
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let waited = started.elapsed();
        if waited >= Duration::from_millis(5) {
            info!(
                target,
                command,
                waited_ms = waited.as_secs_f64() * 1000.0,
                "waited for the render loop's package sync"
            );
        }
    }

    async fn reconcile_package(
        &self,
        package: &nbe_protocol::ResyncPackage,
        missing: Vec<String>,
    ) -> bool {
        let Some((path, version)) = package.identity() else {
            return false;
        };
        if let Some(current) = self.state.loaded_package.locked().as_ref() {
            if current.path == path && current.load_state_version == version {
                return false;
            }
        }
        // R32 (c): said before the reload starts, so a reload that never
        // finishes is visible in the log, with the identity it reloads for.
        let held = self
            .state
            .loaded_package
            .locked()
            .as_ref()
            .map(|p| p.load_state_version);
        info!(path, version, held = ?held, "show.resync: the package identity differs from the load held; reloading");
        let started = std::time::Instant::now();
        let handler = self.clone();
        let owned = path.to_string();
        let result = tokio::task::spawn_blocking(move || handler.load_package(&owned, &missing))
            .await
            .map_err(|e| DirectiveError::Invalid(format!("the package load panicked: {e}")))
            .and_then(|r| r);
        match result {
            Ok(()) => {
                info!(
                    path,
                    version,
                    elapsed_ms = started.elapsed().as_millis() as u64,
                    "show.resync: the package was reloaded"
                );
                self.record_load(path, version);
                false
            }
            Err(e) => {
                tracing::error!(path, err = %e, "show.resync: the package did not load; the on-air item is reported missing");
                self.forget_package();
                true
            }
        }
    }

    /// The identity of a package load that worked, a command's or a resync's.
    fn record_load(&self, path: &str, load_state_version: u64) {
        // v0.4.46 row 50: what the operator chose to show of this Mac was for
        // the show they had. One loaded now has not been given it, whatever it
        // calls its elements.
        let shares = self.state.live.screen_shares();
        let live = &self.state.live;
        live.close_pages(|id| !shares.iter().any(|s| s == id));
        *self.state.loaded_package.locked() = Some(crate::state::LoadedPackage {
            path: path.to_string(),
            load_state_version,
        });
    }

    /// `show.unload` (SPEC v0.4.44 row 3; §10.3 release parity). The control
    /// plane's `unloadPackage` drops its package, View, preview, overlays,
    /// `fallbackActive` and `ftbActive`; this is the same on air. Until this
    /// route the engine had none: it ignored the directive (later refused
    /// it, v0.4.44 row 1), so after an unload the old View stayed on air,
    /// the held slate with it, under a control plane that said nothing was
    /// loaded.
    ///
    /// The package goes as a failed reload's does ([`Self::unload_package`]);
    /// the View clears through a recall's cut to nothing, so the clip bus
    /// goes silent; the operator's slate is released (never the watchdog's);
    /// the clock stops, as the control plane's show is `UNLOADED`. Outputs
    /// are not touched: they are their own commands.
    fn on_show_unload(&self) {
        self.unload_package();
        self.clear_view(&TakePayload::default());
        *self.state.preview_item.locked() = None;
        self.state.overlays.locked().clear();
        self.state.release_operators_fallback();
        self.state.set_ftb(false);
        self.state.clock.locked().stop();
        info!("show.unload applied: no package is loaded and nothing of it is on air");
    }

    /// Whether the engine holds anything of a package. Every load sets the
    /// path first (`load_package`), a failed one keeps it (with, perhaps, its
    /// packaged slate), and only an unload clears it, so the path alone says.
    fn holds_a_package(&self) -> bool {
        self.state.package_path.locked().is_some()
    }

    /// No package: `show.unload`'s, and a resync's that names none. The decode
    /// sessions are released (as a load releases them first), everything a
    /// package leaves renderable goes ([`Self::forget_package`]), and so does
    /// its path, which record and stream read their show settings from.
    fn unload_package(&self) {
        self.state.sessions.release_all();
        self.forget_package();
        *self.state.package_path.locked() = None;
    }

    /// After a failed reconciliation: nothing of any previous package stays
    /// renderable or audible, and the engine holds no load, so the next
    /// resync retries. The index, the packaged slate, the media and the
    /// per-show watches go; the generation moves so the render loop and the
    /// audio driver drop what they uploaded.
    fn forget_package(&self) {
        self.state.media.clear();
        *self.state.loaded_package.locked() = None;
        *self.state.package.locked() = None;
        crate::record::captions::set_package(None);
        *self.state.fallback.locked() = None;
        *self.state.video.locked() = crate::video::VideoLibrary::default();
        self.state.audio_assets.locked().clear();
        self.state.item_audio.locked().clear();
        self.state.set_items_with_own_audio(Default::default());
        self.state.set_items_without_mic(Default::default());
        *self.state.audio_level_watches.locked() = Arc::new(Vec::new());
        *self.state.record_dir.locked() = None;
        *self.state.graphics.locked() = crate::graphics::GraphicsRuntime::default();
        self.state.live.stop_all();
        self.mic_into_graph();
        *self.state.view_hold.locked() = None;
        self.state.package_generation.fetch_add(1, Ordering::SeqCst);
    }

    /// `visibleOverlays` as a full snapshot, not a patch: the on-air set is
    /// replaced wholesale. The overlays land steady — authoritative state, not
    /// an animation. Shared by `show.resync` and `snapshot.recall` (whose
    /// control-plane side clears the animation phase for the same reason:
    /// `state.ts` `recallSnapshot`).
    fn replace_overlays(&self, ids: Vec<String>, now: u64) {
        let mut overlays = self.state.overlays.locked();
        overlays.clear();
        for id in ids {
            overlays.insert(
                id,
                crate::state::OverlayRuntime {
                    on_air: true,
                    anim_start: now,
                    duration_frames: 1,
                    phase: crate::state::OverlayPhase::Steady,
                },
            );
        }
    }

    /// `snapshot.recall` (§16.11). The control plane restored a snapshot's
    /// View state wholesale; this applies what the audience sees of it. Until
    /// the Prompt 13 re-plan's P1 fix the engine did not route the command at
    /// all, so a recall moved the control plane's `viewItem` while the old
    /// View stayed on air.
    ///
    /// The control plane resolves everything (§5.9.1, `commands/state.ts`):
    /// - `target.itemRef` is present only when the recalled item is not the
    ///   one already on air. A name applies as a cut through the take's own
    ///   application ([`Self::apply_take`]): cut-class (immediate, never a
    ///   transition), starting now as a take does, with the clip bus's source
    ///   swapped and a new playback generation, so the outgoing item's pending
    ///   end is dropped. `null` means the snapshot's View was empty.
    /// - `payload` carries the take's resolution (`resolveTransition` on a
    ///   cut) and `visibleOverlays`, the snapshot's on-air set, wholesale.
    ///
    /// The operator's slate is NOT released: a recall does not clear the
    /// control plane's `fallbackActive`, and release parity (§10.3) puts the
    /// engine's release only where that clear reaches it. The preview half of
    /// the snapshot stays control-plane-only: the engine routes no preview
    /// writer (`preview.set`, `scene.arm` — queued for the shell work).
    fn on_recall(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let p: TakePayload = read(d)?;
        match d.target.get("itemRef") {
            Some(serde_json::Value::String(_)) => self.apply_take(d, false)?,
            Some(serde_json::Value::Null) => self.clear_view(&p),
            _ => {}
        }
        if let Some(visible) = p.visible_overlays {
            self.replace_overlays(visible, self.state.master_frame().unwrap_or(0));
        }
        Ok(())
    }

    /// A recall of a snapshot whose View was empty: the cut-class application
    /// of nothing. The View and any transition clear, the playback generation
    /// moves on so the outgoing item's pending end is dropped, and the clip bus
    /// goes silent through the take's own path — a `TakeItem` with no asset is
    /// the silent source (`audio_control.rs`), so the previous item is not left
    /// audible under an empty View. Its `item_ref` is empty: there is no item,
    /// and the audio path does not read it.
    fn clear_view(&self, p: &TakePayload) {
        let start_frame = self.state.master_frame().map(|f| f + 1).unwrap_or(0);
        *self.state.transition.locked() = None;
        *self.state.view_hold.locked() = None;
        self.state.set_view_item(None);
        self.state
            .view_item_start_frame
            .store(start_frame, std::sync::atomic::Ordering::SeqCst);
        crate::record::captions::note_airing(None, start_frame, start_frame);
        self.playing.clear();
        let ramp_ms = p.audio.as_ref().and_then(|a| a.ramp_ms).unwrap_or(10.0) as f32;
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::TakeItem {
                item_ref: String::new(),
                sources: Vec::new(),
                t0: start_frame,
                mode: "follow".to_string(),
                ramp_ms,
                crossfade_frames: 0,
                library_db: self.state.library_level_on_view(),
                mic_closed: self.state.view_closes_mic(),
            });
    }

    /// Shape and upload text off the render thread, and wait until it is ready
    /// (SPEC §6.5, §7.13; [`crate::text_prep`]). Each job is
    /// `(element id, content, colour)`. Runs on the blocking pool:
    /// the directive task waits, the render thread never does. Returns false
    /// when any job did not finish within its bound; the caller publishes
    /// anyway, and the render loop draws that layer as nothing and counts it
    /// rather than shaping on the frame path.
    ///
    /// `Err` when the worker REFUSED a job (review4 step 1: a text too large
    /// for a texture, or one the GPU or the worker failed on): it will never
    /// be ready, and a caller that can refuse its command does.
    async fn prepare_text(&self, jobs: Vec<TextJob>) -> Result<bool, String> {
        if jobs.is_empty() {
            return Ok(true);
        }
        let handler = self.clone();
        tokio::task::spawn_blocking(move || handler.prepare_text_here(&jobs))
            .await
            .unwrap_or(Ok(false))
    }

    /// [`Self::prepare_text`] on a thread that may wait.
    fn prepare_text_here(&self, jobs: &[TextJob]) -> Result<bool, String> {
        let Some(prep) = self.state.text_prep() else {
            return Ok(true);
        };
        if jobs.is_empty() {
            return Ok(true);
        }
        let started = std::time::Instant::now();
        let n = jobs.len();
        let outcome = (|| {
            let mut all_ready = true;
            for (id, content, color, rect, inset_px) in jobs {
                match prep.prepare_checked(
                    id,
                    content,
                    *color,
                    crate::text_prep::TextBox {
                        rect: *rect,
                        inset_px: *inset_px,
                    },
                    TEXT_PREP_TIMEOUT,
                ) {
                    crate::text_prep::PrepOutcome::Ready => {}
                    crate::text_prep::PrepOutcome::TimedOut => all_ready = false,
                    crate::text_prep::PrepOutcome::Refused(why) => {
                        return Err(format!("{id}: {why}"));
                    }
                }
            }
            Ok(all_ready)
        })();
        let ok = matches!(outcome, Ok(true));
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        if let Err(why) = &outcome {
            tracing::warn!(jobs = n, elapsed_ms, reason = %why, "text refused; nothing changed on air");
        } else if ok {
            info!(jobs = n, elapsed_ms, "text prepared off the render thread");
        } else {
            tracing::warn!(
                jobs = n,
                elapsed_ms,
                "text not prepared within its bound; the layer draws nothing until it is"
            );
        }
        outcome
    }

    /// Have the words of frames shaped before they are seen (§7.19): those on a
    /// monitor are waited for, all of them together for as long as one text is
    /// at the most, and the others are asked for. What is late comes when it is
    /// ready: until then the words before it are drawn.
    async fn shape_frames(&self, (seen, others): FrameWords) {
        let Some(prep) = self.state.text_prep() else {
            return;
        };
        if !seen.is_empty() {
            let (prep, until) = (prep.clone(), Instant::now() + TEXT_PREP_TIMEOUT);
            let shape = move || {
                for line in &seen {
                    match until.saturating_duration_since(Instant::now()) {
                        Duration::ZERO => prep.request_said(line),
                        left => drop(prep.prepare_said(line, left)),
                    }
                }
            };
            let _ = tokio::task::spawn_blocking(shape).await;
        }
        others.iter().for_each(|line| prep.request_said(line));
    }

    /// Ask for the words of every frame in the show, and wait for none.
    fn ask_for_frames(&self) {
        let Some(prep) = self.state.text_prep() else {
            return;
        };
        let words = match self.state.package.locked().as_ref() {
            Some(index) => index.framed_words(None),
            None => return,
        };
        words.iter().for_each(|line| prep.request_said(line));
    }

    /// Publish a runtime graphic once its text exists, up for `seconds` from
    /// then when it has a time.
    async fn publish_graphic(&self, mut g: crate::graphics::RuntimeGraphic, seconds: Option<f64>) {
        // A graphic's raster is its box (at most the View), so a size refusal
        // cannot happen here; a GPU or worker failure is logged by
        // `prepare_text`, and the graphic is published as before: the layer
        // draws nothing rather than the command failing.
        let _ = self.prepare_text(text_job(&g).into_iter().collect()).await;
        info!(element = %g.element_id, template = %g.template_id, seconds, "graphic on air");
        let now = self.state.master_frame().unwrap_or(0);
        if let Some(s) = seconds {
            g.out_after = Some(now + 1 + crate::graphics::frames_of(s, self.state.house_rate()));
        }
        let mut rt = self.state.graphics.locked();
        // One whose time is up draws nothing; it is let go of here.
        rt.graphics
            .retain(|_, old| crate::graphics::still_up(now, 0, old.out_after) > 0.0);
        rt.graphics.insert(g.element_id.clone(), g);
    }

    /// Up over every scene are exactly these graphics, beside the breaking
    /// banner (a resync's `graphics`, v0.4.46 row 34).
    async fn replace_held_graphics(&self, held: Vec<HeldGraphic>) {
        let ids: Vec<String> = held.iter().map(|g| g.element_id.clone()).collect();
        for g in held {
            let built = {
                let pkg = self.state.package.locked();
                let Some(index) = pkg.as_ref() else { return };
                crate::graphics::build_graphic(index, &g.template_id, &g.element_id, g.fields, g.z)
            };
            self.publish_graphic(built, g.seconds).await;
        }
        self.state
            .graphics
            .locked()
            .graphics
            .retain(|id, _| id == crate::graphics::BREAKING_ID || ids.contains(id));
    }

    /// `graphic.show` (SPEC §16.5): a template's graphic on air, its text
    /// shaped before the ack. The element id defaults as the control plane
    /// defaults it (`<templateId>-graphic`), so both sides key it alike.
    async fn on_graphic_show(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let template_id = d
            .payload
            .get("templateId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DirectiveError::Invalid("graphic.show missing templateId".into()))?
            .to_string();
        let element_id = d
            .payload
            .get("elementId")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{template_id}-graphic"));
        let fields = d
            .payload
            .get("fields")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let z = d.payload.get("z").and_then(|v| v.as_i64());
        let g = {
            let pkg = self.state.package.locked();
            let idx = pkg
                .as_ref()
                .ok_or_else(|| DirectiveError::NoPackage("graphic.show".into()))?;
            crate::graphics::build_graphic(idx, &template_id, &element_id, fields, z)
        };
        self.publish_graphic(g, seconds_of(d)?).await;
        Ok(())
    }

    /// `graphic.update` (SPEC §16.5): fields merged over the on-air graphic's.
    /// A graphic not on air is the control plane's `E_NOT_FOUND`, refused
    /// before it is forwarded; one arriving anyway changes nothing.
    async fn on_graphic_update(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let Some(element_id) = d.payload.get("elementId").and_then(|v| v.as_str()) else {
            return Err(DirectiveError::Invalid(
                "graphic.update missing elementId".into(),
            ));
        };
        let Some(mut g) = self
            .state
            .graphics
            .locked()
            .graphics
            .get(element_id)
            .cloned()
        else {
            debug!(element = element_id, "graphic.update: not on air");
            return Ok(());
        };
        if let Some(patch) = d.payload.get("fields").and_then(|v| v.as_object()) {
            for (k, v) in patch {
                g.fields.insert(k.clone(), v.clone());
            }
        }
        self.publish_graphic(g, None).await;
        Ok(())
    }

    /// `graphic.hide` (SPEC §16.5): by element id, or every graphic of a template.
    fn on_graphic_hide(&self, d: &DirectiveFrame) {
        let element_id = d.payload.get("elementId").and_then(|v| v.as_str());
        let template_id = d.payload.get("templateId").and_then(|v| v.as_str());
        let mut rt = self.state.graphics.locked();
        rt.graphics.retain(|id, g| {
            id == crate::graphics::BREAKING_ID
                || !(Some(id.as_str()) == element_id
                    || template_id.is_some_and(|t| g.template_id == t))
        });
    }

    /// `breaking.show` (SPEC §16.5): the package's breaking-banner template
    /// on air with the headline (and subhead).
    async fn on_breaking_show(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let word = |key: &str| d.payload.get(key).and_then(|v| v.as_str());
        self.show_breaking(BreakingWords {
            headline: word("headline").unwrap_or_default().to_string(),
            subhead: word("subhead").map(str::to_string),
            seconds: seconds_of(d)?,
        })
        .await
    }

    async fn show_breaking(&self, words: BreakingWords) -> Result<(), DirectiveError> {
        let mut fields = serde_json::Map::new();
        if !words.headline.is_empty() {
            fields.insert("headline".into(), words.headline.into());
        }
        if let Some(subhead) = words.subhead {
            fields.insert("subhead".into(), subhead.into());
        }
        let g = {
            let pkg = self.state.package.locked();
            let idx = pkg
                .as_ref()
                .ok_or_else(|| DirectiveError::NoPackage("breaking.show".into()))?;
            let Some(template) = idx.breaking_template() else {
                debug!("breaking.show: the package declares no breaking template");
                return Ok(());
            };
            crate::graphics::build_graphic(
                idx,
                template,
                crate::graphics::BREAKING_ID,
                fields,
                None,
            )
        };
        self.publish_graphic(g, words.seconds).await;
        Ok(())
    }

    fn on_breaking_hide(&self) {
        self.state
            .graphics
            .locked()
            .graphics
            .remove(crate::graphics::BREAKING_ID);
    }

    /// `ticker.override` (SPEC §16.7a): the items every declared ticker shows,
    /// whole and in their order. When they are to be there at once, the
    /// pictures of the first of them are made before they are; any other list
    /// is taken up behind what is on.
    async fn on_ticker_items(&self, given: GivenItems) {
        let handler = self.clone();
        let _ = tokio::task::spawn_blocking(move || handler.set_ticker_items(given)).await;
    }

    /// The same, on a thread that may wait.
    fn set_ticker_items(&self, given: GivenItems) {
        let items: Arc<[Item]> = given.items.into_iter().map(Item::from).collect();
        if let (true, Some(prep)) = (given.at_once, self.state.text_prep()) {
            let size: [u32; 2] = prep.view_size().into();
            let mut strips = Vec::new();
            if let Some(pkg) = self.state.package.locked().as_ref() {
                for e in pkg.declared_tickers() {
                    let inset = crate::scene::text_inset_px(e.backing, e.backing_padding_px);
                    let rect = crate::text_prep::inset_rect(e.rect, inset, size[0], size[1]);
                    let color = e.color.unwrap_or([1.0; 4]);
                    let band = crate::belt::Band::of(rect, color, size);
                    let first = crate::belt::first(&items, band);
                    strips.extend(first.into_iter().map(|s| (e.id.clone(), s)));
                }
            }
            let until = Instant::now() + TEXT_PREP_TIMEOUT;
            for (id, spec) in strips {
                // What is late, or cannot be made, the belt sees to.
                let left = until.saturating_duration_since(Instant::now());
                let _ = prep.prepare_strip(&id, spec, left);
            }
        }
        let mut rt = self.state.graphics.locked();
        rt.ticker.items = items;
        rt.ticker.at_once += u64::from(given.at_once);
        if let Some(source) = given.source {
            rt.ticker.source = source;
        }
    }

    /// `ticker.set` (SPEC §16.7a): how fast it goes, whether it does, and how
    /// its items come.
    fn on_ticker_look(&self, given: GivenLook) {
        let mut rt = self.state.graphics.locked();
        rt.ticker.speed = given
            .speed
            .filter(|s| s.is_finite())
            .map(|s| s.clamp(0.0, crate::belt::FASTEST));
        rt.ticker.paused = given.paused;
        rt.ticker.way = given.way;
    }

    /// `element.toggle` and `element.set` (SPEC §16.5, v0.4.44 row 5): a
    /// declared element's visibility, opacity or box, changed on air from the
    /// next frame until the next load. The control plane sends a toggle
    /// resolved, with the `visible` it decided, so a replay or a resync can
    /// never flip it twice. Every element with the id changes, in every scene
    /// and overlay that declares one; with a `scope` (a scene id, v0.4.46
    /// row 22), that scene's element only.
    ///
    /// Refused, changing nothing: no package; an element the package does not
    /// declare, or the scope does not (or a scope that is no scene); a patch
    /// that does not read; `chromaKey` and `transform.crop` (nothing draws
    /// them); a `transform` on a graphic, ticker or clock
    /// ([`crate::scene::ElementSpec::box_fixed_on_air`]).
    ///
    /// What an item plays follows what it shows (`drawn_elements`, D4): a
    /// hidden clip is not heard. So the items' audio is rebuilt from the
    /// patched index, and the View item's is re-issued when it changed.
    async fn on_element(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let command = d.command.as_str();
        let element_id = d
            .payload
            .get("elementId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                DirectiveError::Invalid(format!("E_BAD_PAYLOAD: {command} names no elementId"))
            })?;
        let scope = match d.payload.get("scope") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => Some(v.as_str().ok_or_else(|| {
                DirectiveError::Invalid(format!(
                    "E_BAD_PAYLOAD: {command}: scope is not a scene id"
                ))
            })?),
        };
        let patch = if command == "element.toggle" {
            let visible = d
                .payload
                .get("visible")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| {
                    DirectiveError::Invalid(
                        "E_BAD_PAYLOAD: element.toggle carries no resolved `visible`".into(),
                    )
                })?;
            crate::scene::ElementPatch {
                visible: Some(visible),
                ..Default::default()
            }
        } else {
            crate::scene::ElementPatch::read(
                d.payload.get("patch").unwrap_or(&serde_json::Value::Null),
            )
            .map_err(|r| DirectiveError::Invalid(format!("{}: {command}: {}", r.code, r.reason)))?
        };
        // How long it takes to go where it is to be (v0.4.46 row 65); what
        // comes and goes does it as it always does.
        let over = match d.payload.get("overFrames") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => Some(
                v.as_u64()
                    .filter(|n| (1..=600).contains(n))
                    .ok_or_else(|| {
                        DirectiveError::Invalid(format!(
                            "E_BAD_PAYLOAD: {command}: overFrames is not a number from 1 to 600"
                        ))
                    })?,
            ),
        };
        let showing = self.showing();
        let words: FrameWords = {
            let pkg = self.state.package.locked();
            let Some(index) = pkg.as_ref() else {
                return Err(DirectiveError::ForbiddenState(format!(
                    "{command}: no show package loaded"
                )));
            };
            let refusal = {
                // The elements the change lands on: the scope's own, or every
                // one with the id.
                let named: Vec<&crate::scene::ElementSpec> = match scope {
                    Some(s) => index
                        .scenes
                        .get(s)
                        .into_iter()
                        .flatten()
                        .filter(|e| e.id == element_id)
                        .collect(),
                    None => index.elements_named(element_id).collect(),
                };
                if named.is_empty() {
                    Some(match scope {
                        Some(s) if !index.scenes.contains_key(s) => {
                            format!("E_NOT_FOUND: {command}: no scene {s} in the loaded package")
                        }
                        Some(s) => format!(
                            "E_NOT_FOUND: {command}: scene {s} declares no element {element_id}"
                        ),
                        None => format!(
                            "E_NOT_FOUND: {command}: no element {element_id} in the loaded package"
                        ),
                    })
                } else if !patch.frame.is_empty()
                    && named
                        .iter()
                        .any(|e| e.box_fixed_on_air() || e.kind == "group")
                {
                    Some(format!(
                        "E_UNSUPPORTED_FEATURE: {command}: element {element_id} is no picture to put in a frame; nothing changed"
                    ))
                } else if !patch.chart.is_empty() && named.iter().any(|e| !e.is_chart()) {
                    Some(format!(
                        "E_UNSUPPORTED_FEATURE: {command}: element {element_id} is no chart; nothing changed"
                    ))
                } else if patch.at_end.is_some() && named.iter().any(|e| e.kind != "clip") {
                    Some(format!(
                        "E_UNSUPPORTED_FEATURE: {command}: element {element_id} is no video that ends; nothing changed"
                    ))
                } else if patch.rect.is_some() || patch.crop.is_some() || patch.key.is_some() {
                    named.iter().find(|e| e.box_fixed_on_air()).map(|e| {
                        format!(
                            "E_UNSUPPORTED_FEATURE: {command}: element {element_id} is a {}, {}; nothing changed",
                            e.kind,
                            if patch.rect.is_some() {
                                "whose box cannot move on air in this build"
                            } else {
                                "which is no picture to take a background out of, or to show a part of"
                            }
                        )
                    })
                } else {
                    None
                }
            };
            if let Some(why) = refusal {
                return Err(DirectiveError::Invalid(why));
            }
            // Its words are broken into other lines when its box is another.
            let other = !patch.frame.is_empty() || !patch.chart.is_empty() || patch.rect.is_some();
            let words = match other {
                true => index.framed_words(Some((element_id, scope, &patch))),
                false => Vec::new(),
            };
            let seen = index.scenes_shown(&showing);
            words.into_iter().partition(|line| match line.scene() {
                "" => !showing.overlays.is_empty(),
                scene => seen.contains(&scene),
            })
        };
        self.shape_frames(words).await;
        let showing = self.showing();
        let audio = {
            let mut pkg = self.state.package.locked();
            let Some(index) = pkg.as_mut() else {
                return Err(DirectiveError::ForbiddenState(format!(
                    "{command}: no show package loaded"
                )));
            };
            let mut before = index.before(&showing);
            index.patch_element(element_id, scope, &patch);
            if patch.visible == Some(true) {
                for (scene, element) in self.played_out(scope, element_id) {
                    index.play_again(&mut before, scene.as_deref(), &element);
                }
            }
            index.soften(before, over, self.state.house_rate());
            Self::item_audio_of(index)
        };
        info!(element = element_id, scope, ?patch, "{command} applied");
        self.refresh_item_audio(audio);
        Ok(())
    }

    /// The clips on the View with this id, in `scope` or in any scene, that
    /// are over (v0.4.46 row 84): shown once more, they play once more.
    fn played_out(&self, scope: Option<&str>, element: &str) -> Vec<(Option<String>, String)> {
        let now = self.state.master_frame().unwrap_or(0);
        let clips = self.state.clips.locked();
        let its = clips.of(scope, element).filter(|c| c.is_over(now));
        its.map(|c| (c.scene.clone(), c.element.clone())).collect()
    }

    /// `slides.step` (SPEC §16.5, v0.4.46 row 62): a slideshow goes on, back or
    /// to one of its pictures, on the View when it is there and else in the
    /// Preview. The control plane knows whether it is on either; one that is
    /// about to be drawn there takes the step when it is.
    fn on_slides_step(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct Asked {
            element_id: String,
            scope: Option<String>,
            by: Option<i64>,
            asset_id: Option<String>,
        }
        let bad =
            |why: String| DirectiveError::Invalid(format!("E_BAD_PAYLOAD: {}: {why}", d.command));
        let asked: Asked =
            serde_json::from_value(d.payload.clone()).map_err(|e| bad(e.to_string()))?;
        let step = match (asked.by, asked.asset_id) {
            (Some(1), None) => crate::slides::Step::On,
            (Some(-1), None) => crate::slides::Step::Back,
            (None, Some(id)) => crate::slides::Step::To(id),
            _ => return Err(bad("name `by`, 1 or -1, or an assetId".into())),
        };
        let mut walks = self.state.slides.locked();
        walks.step(asked.scope.as_deref(), &asked.element_id, step);
        Ok(())
    }

    /// `element.patches` (v0.4.46 row 33): every element's changes, the whole
    /// set, as a resync carries them. What an undo or a redo leaves.
    fn on_element_patches(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let patches = read_element_patches(
            &d.command,
            d.payload.get("patches").unwrap_or(&serde_json::Value::Null),
        )?;
        let count = patches.len();
        let showing = self.showing();
        let audio = {
            let mut pkg = self.state.package.locked();
            let Some(index) = pkg.as_mut() else {
                return Err(DirectiveError::ForbiddenState(format!(
                    "{}: no show package loaded",
                    d.command
                )));
            };
            let rate = self.state.house_rate();
            let before = index.before(&showing);
            index.replace_element_patches(patches);
            index.soften(before, Some(Entrance::usual(rate).frames_in), rate);
            Self::item_audio_of(index)
        };
        self.ask_for_frames();
        info!(count, "every element's changes replaced");
        self.refresh_item_audio(audio);
        Ok(())
    }

    /// What each item plays, which have audio of their own and which have the
    /// microphone off, from the index as it stands.
    fn item_audio_of(index: &crate::scene::PackageIndex) -> ItemAudio {
        let sources = index.item_audio_map();
        ItemAudio {
            own: index.items_with_own_audio(&sources),
            no_mic: index.items_without_mic(),
            sources,
        }
    }

    /// Publish rebuilt item audio (an element change, v0.4.44 row 5): the
    /// maps a take reads, and, when the View item's sources changed, its
    /// audio re-issued at its own start through the take's path, a 10 ms
    /// swap through silence. A held item (`item.stop`) and a failed one stay
    /// silent. During a transition the re-issue lands as a cut.
    fn refresh_item_audio(&self, to: ItemAudio) {
        let map = to.sources;
        let view = self.state.view_item.locked().clone();
        let changed = {
            let mut current = self.state.item_audio.locked();
            let changed = view.as_ref().is_some_and(|v| current.get(v) != map.get(v));
            *current = map;
            changed
        };
        self.state.set_items_with_own_audio(to.own);
        self.state.set_items_without_mic(to.no_mic);
        let Some(item) = view else {
            return;
        };
        let closed = self.state.closes_mic(&item);
        let mic_changed = closed != self.state.mic_closed();
        let held = self.state.view_hold.locked().is_some();
        let failed = self.state.failed_items.locked().contains(&item);
        if held || failed || !changed {
            // Its own sounds stay as they are; the microphone is not one.
            if mic_changed {
                self.state
                    .push_audio_command(crate::audio_control::AudioCommand::MicClosed(closed));
            }
            return;
        }
        let t0 = self.state.view_item_start_frame.load(Ordering::SeqCst);
        info!(item = %item, t0, "the View item's audio changed with an element; re-issued");
        self.hear_view_item(true, t0, 0);
    }

    /// The item on the View is heard as it is now, by the take's path, as a
    /// cut, or over `crossfade_frames`: its own sounds from its start `t0`,
    /// unless it is `plays`ing none, the library at its level, and the
    /// microphone as it has it.
    fn hear_view_item(&self, plays: bool, t0: u64, crossfade_frames: u64) {
        let view = self.state.view_item.locked().clone();
        let own = |item: &String| self.state.item_audio.locked().get(item).cloned();
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::TakeItem {
                sources: view
                    .as_ref()
                    .filter(|_| plays)
                    .and_then(own)
                    .unwrap_or_default(),
                item_ref: view.unwrap_or_default(),
                t0,
                mode: "follow".to_string(),
                ramp_ms: 10.0,
                crossfade_frames,
                library_db: self.state.library_level_on_view(),
                mic_closed: self.state.view_closes_mic(),
            });
    }

    /// `clock.configure` (SPEC §16.13): the configuration merged over the
    /// clock's current one; the face it shows next frame is shaped first.
    async fn on_clock_configure(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let Some(element_id) = d.payload.get("elementId").and_then(|v| v.as_str()) else {
            return Err(DirectiveError::Invalid(
                "clock.configure missing elementId".into(),
            ));
        };
        let patch = d.payload.get("clock").cloned().unwrap_or_default();
        let (base, color, rect, inset_px) = {
            let pkg = self.state.package.locked();
            let Some(e) = pkg
                .as_ref()
                .and_then(|idx| idx.declared_element(element_id))
            else {
                debug!(element = element_id, "clock.configure: no such clock");
                return Ok(());
            };
            let Some(declared) = e.clock.clone() else {
                debug!(element = element_id, "clock.configure: not a clock");
                return Ok(());
            };
            (
                declared,
                e.color.unwrap_or([1.0, 1.0, 1.0, 1.0]),
                e.rect,
                crate::scene::text_inset_px(e.backing, e.backing_padding_px),
            )
        };
        let current = self
            .state
            .graphics
            .locked()
            .clock_overrides
            .get(element_id)
            .cloned()
            .unwrap_or(base);
        let spec = crate::graphics::merge_clock(&current, &patch);
        let next_frame = self.state.master_frame().map(|f| f + 1).unwrap_or(0);
        let face = crate::render::clock_face_for_test(&spec, next_frame, self.state.house_rate());
        // A clock face is one short line in its box; as for a graphic, a
        // refusal is logged and the configuration still applies.
        let _ = self
            .prepare_text(vec![(element_id.to_string(), face, color, rect, inset_px)])
            .await;
        self.state
            .graphics
            .locked()
            .clock_overrides
            .insert(element_id.to_string(), spec);
        Ok(())
    }

    /// `item.stop` (SPEC §16.4): the playing item on the View stops. Its
    /// picture freezes from the next frame boundary — the frame it showed
    /// holds, as a stopped deck holds, and the control plane's `viewItem` is
    /// unchanged (§13.4.1's `item.stop` row: `itemState` only). Its audio is
    /// cut with a 10 ms ramp and its pending end event is dropped. An item not
    /// on the View changes nothing here. The next take or cut releases the
    /// hold by putting another item up.
    fn on_item_stop(&self, d: &DirectiveFrame) {
        let Some(item) = d.payload.get("itemId").and_then(|v| v.as_str()) else {
            return;
        };
        if self.state.view_item.locked().as_deref() != Some(item) {
            return;
        }
        let at = self.state.master_frame().map(|f| f + 1).unwrap_or(0);
        info!(item, at, "item.stop: the View holds the stopped item");
        *self.state.view_hold.locked() = Some((item.to_string(), at));
        // A stopped item's captions stop with it (v0.4.42 row 4).
        crate::record::captions::note_airing(None, at, at);
        self.playing.clear();
        self.hear_view_item(false, at, 0);
    }

    /// `guest.connect` (SPEC §16.9; PR D): start the guest's session — its
    /// picture into a live layer, its audio onto its own bus, its mix-minus
    /// return out to the media server (`guest.rs`). A guest already connected
    /// is restarted with the new URL.
    fn on_guest_connect(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let guest_id = d
            .payload
            .get("guestId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DirectiveError::Invalid("guest.connect missing guestId".into()))?;
        let whip_url = d
            .payload
            .get("whipUrl")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DirectiveError::Invalid("guest.connect missing whipUrl".into()))?;
        let routes = crate::guest::routes(whip_url).ok_or_else(|| {
            DirectiveError::Invalid(format!(
                "guest.connect: no media server path in {whip_url:?}"
            ))
        })?;
        let source = crate::live::guest_source_id(guest_id);
        self.state.live.remove_video_source(&source);
        let mailbox = Arc::new(crate::live::FrameMailbox::default());
        let (input, producer) = crate::live::LiveAudio::new();
        let (return_producer, return_consumer) = crate::audio_ring::ring(48_000);
        let name = d.payload.get("displayName").and_then(|v| v.as_str());
        let name = Arc::new(Mutex::new(name.unwrap_or_default().to_string()));
        let session = crate::guest::GuestSession::start(
            guest_id,
            name.clone(),
            routes,
            mailbox.clone(),
            (input.clone(), producer),
            return_consumer,
        );
        self.state
            .live
            .guest_audio
            .locked()
            .insert(source.clone(), input.clone());
        let names = &self.state.live.guest_names;
        names.locked().insert(source.clone(), name);
        self.state
            .live
            .add_video_source(source, mailbox, Box::new(session));
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::UpsertGuest {
                guest_id: guest_id.to_string(),
                input: crate::audio_control::AudioInput(input),
                feed: crate::audio_control::GuestReturnFeed(Arc::new(Mutex::new(Some(
                    return_producer,
                )))),
            });
        self.record_guest(guest_id);
        Ok(())
    }

    /// The tracks a take has beside the whole show's (v0.4.46 row 91): what
    /// the show is made of, and each guest by the name they have now, whether
    /// the show has a place for them or they are here without one.
    fn take_parts(&self) -> Vec<(crate::record::PartOf, String)> {
        use crate::audio::BusId;
        use crate::record::PartOf;
        let bus = |id, title: &str| (PartOf::Bus(id), title.to_string());
        let mut parts = vec![
            bus(BusId::Mic, "Microphone"),
            bus(BusId::Clip, "Videos and pages"),
            bus(BusId::Music, "Music"),
            bus(BusId::Sfx, "Sounds"),
        ];
        let package = self.state.package.locked();
        let mut guests = package.as_ref().map(|p| p.guest_ids()).unwrap_or_default();
        drop(package);
        let names = self.state.live.guest_names.locked();
        guests.extend(names.keys().filter_map(|source| {
            let id = crate::live::guest_of_source(source)?;
            Some(id.to_string())
        }));
        let later = if guests.is_empty() {
            "Guests"
        } else {
            "Other guests"
        };
        for id in guests {
            let name = names.get(&crate::live::guest_source_id(&id));
            let name = name.map(|n| n.locked().clone()).unwrap_or_default();
            let title = if name.is_empty() {
                format!("Guest {id}")
            } else {
                name
            };
            parts.push((PartOf::Guest(id), title));
        }
        parts.push((PartOf::OtherGuests, later.to_string()));
        parts
    }

    /// `guest.placeholder` with a `name` (v0.4.46 row 90): what the viewers
    /// read of this guest from now on, where their picture would be.
    fn on_guest_placeholder(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let word = |key| d.payload.get(key).and_then(|v| v.as_str());
        let (Some(guest_id), Some(name)) = (word("guestId"), word("name")) else {
            return Err(DirectiveError::Invalid(
                "E_BAD_PAYLOAD: guest.placeholder: `guestId` and `name` are needed".into(),
            ));
        };
        let source = crate::live::guest_source_id(guest_id);
        match self.state.live.guest_names.locked().get(&source) {
            Some(theirs) => *theirs.locked() = name.to_string(),
            None => {
                return Err(DirectiveError::Invalid(format!(
                    "guest.placeholder: {guest_id} is not connected"
                )))
            }
        }
        Ok(())
    }

    /// The `browserId` a web page command names, which the package must have.
    fn browser_id<'d>(&self, d: &'d DirectiveFrame) -> Result<&'d str, DirectiveError> {
        let id = d
            .payload
            .get("browserId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DirectiveError::Invalid(format!("{} missing browserId", d.command)))?;
        let known = self
            .state
            .package
            .locked()
            .as_ref()
            .is_some_and(|p| p.has_browser(id));
        // One that is open stays so when it is taken out of its last scene
        // (v0.4.46 row 37), and can be steered and closed.
        if !known && self.state.live.page(id).is_none() {
            return Err(DirectiveError::Invalid(format!(
                "E_NOT_FOUND: no web page {id} in the loaded show"
            )));
        }
        Ok(id)
    }

    /// Open `url` in the web page `id` (v0.4.46 row 28). Never blocks: the
    /// helper starts and the page loads on their own time, and the telemetry
    /// line says how it goes.
    fn open_page(
        &self,
        id: &str,
        url: &str,
        level: PageLevel,
        see_through: bool,
    ) -> Result<(), DirectiveError> {
        if !crate::page::is_page_address(url) {
            // The address is not repeated: it may hold a private link.
            return Err(DirectiveError::Invalid(
                "E_BAD_PAYLOAD: a web page opens http and https addresses".into(),
            ));
        }
        let program = crate::page::helper_program().ok_or_else(|| {
            DirectiveError::Unsupported(
                "this Mac has no web page helper: start the show with `nbe up`, which builds it"
                    .into(),
            )
        })?;
        let rate = self.state.house_rate();
        let live = &self.state.live;
        if live.open_page(id, url, program, rate, level, see_through) {
            self.hear_page(id);
        }
        Ok(())
    }

    /// The page `id` has a new helper, and its sound with it: a View that
    /// plays the page takes it up (v0.4.46 row 45). A held or failed item
    /// stays silent.
    fn hear_page(&self, id: &str) {
        let sound = crate::live::page_audio_id(id);
        let Some(item) = self.state.view_item.locked().clone() else {
            return;
        };
        let plays = {
            let audio = self.state.item_audio.locked();
            let of = audio.get(&item);
            of.is_some_and(|a| a.iter().any(|e| e.asset_id == sound))
        };
        let held = self.state.view_hold.locked().is_some();
        let failed = self.state.failed_items.locked().contains(&item);
        if plays && !held && !failed {
            let t0 = self.state.view_item_start_frame.load(Ordering::SeqCst);
            self.hear_view_item(true, t0, 0);
        }
    }

    /// `browser.open` (SPEC §16.9a, v0.4.46 row 28).
    fn on_browser_open(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let id = self.browser_id(d)?;
        let url = d
            .payload
            .get("url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DirectiveError::Invalid("browser.open missing url".into()))?;
        // Row 88: as the operator last had this address.
        let see_through = d.payload.get("seeThrough").and_then(|v| v.as_bool());
        self.open_page(id, url, PageLevel::default(), see_through.unwrap_or(false))
    }

    /// `browser.control`: back, forward, fill and the rest, in the page that
    /// is open.
    fn on_browser_control(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let id = self.browser_id(d)?;
        let act = d
            .payload
            .get("action")
            .and_then(|v| v.as_str())
            .and_then(PageAct::named)
            .ok_or_else(|| {
                DirectiveError::Invalid(
                    "E_BAD_PAYLOAD: browser.control names no action a web page has".into(),
                )
            })?;
        self.open_page_of(id)?.act(act);
        Ok(())
    }

    fn open_page_of(&self, id: &str) -> Result<Arc<crate::page::Page>, DirectiveError> {
        self.state
            .live
            .page(id)
            .ok_or_else(|| DirectiveError::ForbiddenState(format!("the web page {id} is not open")))
    }

    /// `browser.close`: the page and its helper end; its layer draws nothing.
    fn on_browser_close(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let id = self.browser_id(d)?;
        self.state.live.close_pages(|open| open != id);
        Ok(())
    }

    /// A resync's `browserPages` (v0.4.46 row 28): the whole set of open
    /// pages, id to address. A page this engine has stays where its links
    /// have led; one it lacks opens; one the snapshot lacks closes. A page
    /// that cannot open is logged and does not refuse the resync. Each is as
    /// loud as `levels` has it, a new one from its first sound (row 45), and
    /// without its background if `see_through` has it (row 88).
    fn reconcile_pages(
        &self,
        pages: &serde_json::Map<String, serde_json::Value>,
        levels: Option<&serde_json::Value>,
        see_through: Option<&Vec<serde_json::Value>>,
    ) {
        // One that is of this Mac where the snapshot has a web page, or the
        // other way about, is not the one it means.
        let shares = self.state.live.screen_shares();
        self.state.live.close_pages(|id| {
            let of_this_mac = shares.iter().any(|s| s == id);
            let meant = pages.get(id).and_then(|url| url.as_str());
            meant.is_some_and(|url| (url == crate::page::SCREEN) == of_this_mac)
        });
        for (id, url) in pages {
            let known = self
                .state
                .package
                .locked()
                .as_ref()
                .is_some_and(|p| p.has_browser(id));
            let given = levels.and_then(|l| l.get(id));
            let level = given.map_or_else(PageLevel::default, |l| PageLevel::default().with(l));
            let clear = see_through.is_some_and(|ids| ids.iter().any(|i| i == id.as_str()));
            if let Some(page) = self.state.live.page(id) {
                page.set_level(level);
                if page.is_seen_through() != clear {
                    page.act(PageAct::SeeThrough(clear));
                }
                continue;
            }
            if !known {
                continue;
            }
            let url = url.as_str().unwrap_or_default();
            if let Err(e) = self.open_page(id, url, level, clear) {
                tracing::warn!(page = %id, error = %e, "show.resync: a web page did not open again");
            }
        }
    }

    /// `guest.disconnect` (SPEC §16.9): stop the guest's session and remove
    /// its bus and return feed. A guest on the View is then a lost live
    /// source (the slate), as when its browser leaves.
    fn on_guest_disconnect(&self, d: &DirectiveFrame) {
        let Some(guest_id) = d.payload.get("guestId").and_then(|v| v.as_str()) else {
            return;
        };
        let source = crate::live::guest_source_id(guest_id);
        self.state.live.remove_video_source(&source);
        self.state.live.guest_audio.locked().remove(&source);
        self.state.live.guest_names.locked().remove(&source);
        self.state
            .push_audio_command(crate::audio_control::AudioCommand::RemoveGuest {
                guest_id: guest_id.to_string(),
            });
    }

    /// `preview.set` (SPEC §16.2): the Preview bus shows the item from the next
    /// frame boundary. Before this the Preview bus moved only on a resync.
    fn on_preview_set(&self, d: &DirectiveFrame) {
        if let Some(item) = d.payload.get("itemRef").and_then(|v| v.as_str()) {
            self.stage(item);
        }
    }

    /// `item` is in the Preview from the next frame boundary.
    fn stage(&self, item: &str) {
        let start = self.state.master_frame().map(|f| f + 1).unwrap_or(0);
        *self.state.preview_item.locked() = Some(item.to_string());
        self.state
            .preview_item_start_frame
            .store(start, std::sync::atomic::Ordering::SeqCst);
        // v0.4.46 row 4: a clip waits on its first frame until played.
        *self.state.preview_cue.locked() = crate::state::PreviewCue::cued(start);
    }

    /// `preview.play` (v0.4.46 row 4): run the Preview's clip from the frame
    /// it waits on (`playing: true`), or pause it on the frame it shows
    /// (`false`), from the next frame boundary. A live input or a loop on the
    /// Preview runs whatever this says.
    /// v0.4.46 row 9: the T-bar moves the take the hand holds to `position`,
    /// on or back. A move with no take in the hand (a take or a cut since
    /// replaced it) changes nothing. Row 80: with `overFrames` the hand has let
    /// go, and it goes there by itself, over as many frames. With `back` the
    /// take is given back: the item that was on the View is there again, as if
    /// it had never left, and `thenPreview` waits in the Preview.
    fn on_tbar(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Back {
            item_ref: Option<String>,
            remaining_frames: Option<u32>,
        }
        let back: Option<Back> = d
            .payload
            .get("back")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| DirectiveError::Invalid(format!("{}: back: {e}", d.command)))?;
        let over = d.payload.get("overFrames").map(|v| {
            v.as_u64().filter(|n| *n <= 600).ok_or_else(|| {
                DirectiveError::Invalid(format!("{}: overFrames must be 0 to 600", d.command))
            })
        });
        let over = over.transpose()?;
        let position = d
            .payload
            .get("position")
            .and_then(|v| v.as_f64())
            .filter(|p| p.is_finite() && (0.0..=1.0).contains(p))
            .ok_or_else(|| {
                DirectiveError::Invalid(format!("{}: position must be 0 to 1", d.command))
            })? as f32;
        let start = self.state.master_frame().map(|f| f + 1).unwrap_or(0);
        // The item that comes back is the View's before the transition may say
        // it is through: there is no frame between the two that draws the other.
        let was = self
            .state
            .transition
            .locked()
            .as_ref()
            .map(|t| (t.from_start_frame, t.from_hold));
        if let Some(back) = &back {
            let was = was.unwrap_or((start, None));
            let playing = self.give_back(back.item_ref.as_deref(), was, start, over);
            if let (Some(item), Some(left)) = (&back.item_ref, back.remaining_frames) {
                self.schedule_done(item.clone(), left, playing);
            }
            match d.payload.get("thenPreview").and_then(|v| v.as_str()) {
                Some(item) => self.stage(item),
                None => *self.state.preview_item.locked() = None,
            }
        }
        let mut transition = self.state.transition.locked();
        match transition.as_mut() {
            Some(t) => match t.hand {
                Some(hand @ crate::scene::Hand::At(_)) => {
                    t.hand = Some(match over {
                        Some(frames) => crate::scene::Hand::Going {
                            from: hand.position(start),
                            to: position,
                            start,
                            frames,
                        },
                        None => crate::scene::Hand::At(position),
                    });
                }
                _ => tracing::info!(position, "view.tbar: no take in the hand; nothing moves"),
            },
            None => tracing::info!(position, "view.tbar: no take in the hand; nothing moves"),
        }
        Ok(())
    }

    /// `item` is on the View again, from the frame it went on air (and stopped
    /// at the frame it was stopped at), picture and sound; the sound goes over
    /// in the frames the picture takes. One that is stopped, or whose clip
    /// failed, is as silent as it was. The generation its end is counted by:
    /// the end of the item that is given up is not this one's.
    fn give_back(
        &self,
        item: Option<&str>,
        (t0, hold): (u64, Option<u64>),
        now: u64,
        over: Option<u64>,
    ) -> u64 {
        self.state
            .view_item_start_frame
            .store(t0, std::sync::atomic::Ordering::SeqCst);
        *self.state.view_hold.locked() = item.map(String::from).zip(hold);
        self.state.set_view_item(item.map(String::from));
        self.note_view_airing(now);
        let failed = item.is_some_and(|i| self.state.failed_items.locked().contains(i));
        self.hear_view_item(hold.is_none() && !failed, t0, over.unwrap_or(0));
        match item {
            Some(item) => self.playing.begin(item),
            None => {
                self.playing.clear();
                0
            }
        }
    }

    /// `audio.sceneLevel.set` (v0.4.46 row 17): the library's own level in
    /// one item (`gainDb`), or back to the operator's (`null`). Heard at that
    /// item's next take, over the transition's length; heard now, over a
    /// fader's ramp, when the item is the one on the View.
    fn on_scene_level(&self, d: &DirectiveFrame) -> Result<(), DirectiveError> {
        let p = &d.payload;
        let item = p
            .get("itemId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DirectiveError::Invalid(format!("{}: itemId is required", d.command)))?;
        if p.get("bus").and_then(|v| v.as_str()) != Some("sfx") {
            return Err(DirectiveError::Invalid(format!(
                "{}: bus must be \"sfx\" (the library)",
                d.command
            )));
        }
        let gain_db = match p.get("gainDb") {
            Some(serde_json::Value::Null) => None,
            Some(v) => Some(
                v.as_f64()
                    .filter(|g| g.is_finite() && (-60.0..=12.0).contains(g))
                    .ok_or_else(|| {
                        DirectiveError::Invalid(format!(
                            "{}: gainDb must be -60 to 12, or null",
                            d.command
                        ))
                    })? as f32,
            ),
            None => {
                return Err(DirectiveError::Invalid(format!(
                    "{}: gainDb is required (null returns the item to the operator's level)",
                    d.command
                )))
            }
        };
        {
            let mut levels = self.state.library_levels.locked();
            match gain_db {
                Some(g) => levels.insert(item.to_string(), g),
                None => levels.remove(item),
            };
        }
        if self.state.view_item.locked().as_deref() == Some(item) {
            self.state
                .push_audio_command(crate::audio_control::AudioCommand::LibraryLevelNow {
                    gain_db,
                });
        }
        info!(item, gain_db, "library level in an item set");
        Ok(())
    }

    fn on_preview_play(&self, d: &DirectiveFrame) {
        let Some(playing) = d.payload.get("playing").and_then(|v| v.as_bool()) else {
            return;
        };
        let now = self.state.master_frame().map(|f| f + 1).unwrap_or(0);
        let mut cue = self.state.preview_cue.locked();
        if playing {
            cue.play(now);
        } else {
            cue.pause(now);
        }
    }

    /// The Section 5.9.5 ack: emitted only after the engine has executed the
    /// quiesce-triggering directive's effect.
    fn ack(&self, state_version: u64) {
        self.outgoing.push(EngineFrame::AppliedStateVersion {
            v: nbe_protocol::PROTOCOL_VERSION.to_string(),
            state_version,
        });
    }

    fn schedule_done(&self, item_ref: String, duration_frames: u32, generation: u64) {
        let state = self.state.clone();
        let outgoing = self.outgoing.clone();
        let tracker = self.playing.clone();
        let rate = state.clock.locked().house_rate();
        tokio::spawn(async move {
            let ms = (duration_frames as f64 / rate as f64 * 1000.0) as u64;
            sleep(Duration::from_millis(ms)).await;
            if !state.is_running() {
                return;
            }
            // A superseding take bumped the generation; do not emit a stale end.
            if !tracker.is_current(&item_ref, generation) {
                return;
            }
            // Its clip failed on the View (review4 step 8): the item is in
            // ERROR, and an `end` for a dead clip would only contradict it.
            if state.failed_items.locked().contains(&item_ref) {
                return;
            }
            outgoing.push(EngineFrame::ItemEvent {
                v: nbe_protocol::PROTOCOL_VERSION.to_string(),
                item_ref,
                event: ItemEvent::End,
                detail: None,
            });
        });
    }
}

/// The fallback asset must be resident (here: read into memory) after load.
fn load_fallback_asset(package_path: &str) -> Result<FallbackSlate, DirectiveError> {
    let manifest_path = std::path::Path::new(package_path).join("manifest.json");
    let manifest: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(&manifest_path)
            .map_err(|e| DirectiveError::Invalid(format!("cannot open manifest: {e}")))?,
    )
    .map_err(|e| DirectiveError::Invalid(format!("manifest not valid JSON: {e}")))?;
    let fallback_id = manifest
        .get("show")
        .and_then(|s| s.get("fallbackAssetId"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| DirectiveError::Invalid("manifest has no fallbackAssetId".into()))?;
    let src = manifest
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|a| a.get("id").and_then(|v| v.as_str()) == Some(fallback_id))
        })
        .and_then(|a| a.get("source"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| DirectiveError::Invalid("fallback asset has no source".into()))?;
    let path = std::path::Path::new(package_path).join(src);
    let bytes = std::fs::read(&path)
        .map_err(|e| DirectiveError::FallbackMissing(format!("{}: {e}", path.display())))?;
    Ok(FallbackSlate { path, bytes })
}

/// What a directive carries under `key`, `None` when it says nothing: the
/// operator's added items and the graphics given to items (`rundown.items`, a
/// load, a resync; v0.4.46 rows 30, 34), and the graphics up over every scene.
fn read_given<T: serde::de::DeserializeOwned>(
    d: &DirectiveFrame,
    key: &str,
) -> Result<Option<T>, DirectiveError> {
    let Some(v) = d.payload.get(key) else {
        return Ok(None);
    };
    serde_json::from_value(v.clone()).map(Some).map_err(|e| {
        DirectiveError::Invalid(format!(
            "E_BAD_PAYLOAD: {}: {key} does not read: {e}",
            d.command
        ))
    })
}

/// A bus as the operator has it (v0.4.46 row 38): what was never set is absent.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct GivenBus {
    gain_db: Option<f32>,
    muted: Option<bool>,
}

/// How music goes down: by the operator's hand, and under a voice (v0.4.46
/// row 55).
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct GivenDucking {
    enabled: bool,
    depth_db: f32,
    attack_ms: f32,
    release_ms: f32,
    under_voice_db: f32,
}

/// A connected guest's own bus, and that of what they hear if it was ever set
/// (v0.4.46 row 52).
#[derive(serde::Deserialize)]
struct GivenGuest {
    #[serde(flatten)]
    own: GivenBus,
    #[serde(rename = "return")]
    heard: Option<GivenBus>,
    /// Whether they are in the show, or backstage (v0.4.46 row 92).
    #[serde(rename = "letIn")]
    let_in: Option<bool>,
}

/// What of the show is not as its package was written, beside the added items;
/// `None` where a directive says nothing of it.
struct Changes {
    media: Option<Vec<GivenMedia>>,
    scenes: Option<Vec<crate::scene::ChangedScene>>,
    patches: Option<std::collections::HashMap<String, crate::scene::ElementPatch>>,
}

/// `elementPatches`, when `d` carries it (v0.4.46 row 37).
fn given_patches(
    d: &DirectiveFrame,
) -> Result<Option<std::collections::HashMap<String, crate::scene::ElementPatch>>, DirectiveError> {
    let given = d.payload.get("elementPatches");
    given
        .map(|v| read_element_patches(&d.command, v))
        .transpose()
}

/// How long a `graphic.show` or a `breaking.show` is for (v0.4.46 row 34).
fn seconds_of(d: &DirectiveFrame) -> Result<Option<f64>, DirectiveError> {
    read_given::<Option<f64>>(d, "seconds").map(Option::flatten)
}

/// A graphic up over every scene, as a resync carries it: `seconds` is what
/// is left of its time.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct HeldGraphic {
    element_id: String,
    template_id: String,
    fields: serde_json::Map<String, serde_json::Value>,
    z: Option<i64>,
    seconds: Option<f64>,
}

/// Where a slideshow on the View was, as a resync carries it.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct GivenSlides {
    scene_id: Option<String>,
    element_id: String,
    asset_id: Option<String>,
}

/// The breaking banner's words, and how long it is for.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BreakingWords {
    headline: String,
    subhead: Option<String>,
    seconds: Option<f64>,
}

/// `ticker.override`'s items, resolved (§16.7a).
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct GivenItems {
    items: Vec<GivenItem>,
    /// Whose they are, for this node's report.
    #[serde(default)]
    source: Option<String>,
    /// What is on and not among them goes at once. A list that a feed has
    /// changed is taken up behind it.
    #[serde(default = "yes")]
    at_once: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, serde::Deserialize)]
struct GivenItem {
    #[serde(default)]
    id: Option<String>,
    text: String,
    #[serde(default)]
    breaking: bool,
}

impl From<GivenItem> for Item {
    fn from(g: GivenItem) -> Self {
        let item = Self::plain(&g.text);
        Self {
            id: g.id.unwrap_or(item.id),
            breaking: g.breaking,
            ..item
        }
    }
}

#[derive(Debug, serde::Deserialize)]
struct GivenLook {
    /// Pixels a frame; none: the show's own.
    #[serde(default)]
    speed: Option<f32>,
    paused: bool,
    way: crate::belt::Way,
}

/// What a resync says of the ticker.
#[derive(Debug, serde::Deserialize)]
struct GivenTicker {
    #[serde(flatten)]
    items: GivenItems,
    #[serde(flatten)]
    look: GivenLook,
}

/// The words of frames and charts that are on a monitor, and the others.
type FrameWords = (Vec<crate::text_prep::Said>, Vec<crate::text_prep::Said>);

/// The text a graphic needs shaped, when it draws any.
fn text_job(g: &crate::graphics::RuntimeGraphic) -> Option<TextJob> {
    let layer = g.layer()?;
    let crate::scene::LayerSource::Text(t) = layer.source else {
        return None;
    };
    let crate::scene::TextContent::Static(text) = t.content else {
        return None;
    };
    Some((t.element_id, text, t.color, layer.rect, t.text_inset_px))
}

/// Every element's changes, the whole set (`show.resync`'s `elementPatches`,
/// v0.4.44 row 5; `element.patches`): element id → patch, each read as
/// `element.set` reads one.
fn read_element_patches(
    command: &str,
    v: &serde_json::Value,
) -> Result<std::collections::HashMap<String, crate::scene::ElementPatch>, DirectiveError> {
    let Some(patches) = v.as_object() else {
        return Err(DirectiveError::Invalid(format!(
            "E_BAD_PAYLOAD: {command}: the elements' patches are not an object"
        )));
    };
    patches
        .iter()
        .map(|(id, p)| {
            crate::scene::ElementPatch::read(p)
                .map(|patch| (id.clone(), patch))
                .map_err(|r| {
                    DirectiveError::Invalid(format!(
                        "{}: {command}: patch {id}: {}",
                        r.code, r.reason
                    ))
                })
        })
        .collect()
}

/// The package's `manifest.json`, parsed.
fn read_manifest(root: &std::path::Path) -> Result<serde_json::Value, DirectiveError> {
    serde_json::from_reader(
        std::fs::File::open(root.join("manifest.json"))
            .map_err(|e| DirectiveError::Invalid(format!("cannot open manifest: {e}")))?,
    )
    .map_err(|e| DirectiveError::Invalid(format!("manifest not valid JSON: {e}")))
}

/// The load check (SPEC v0.4.44 row 4): `nbe_core::unbuilt::load_refusals`,
/// the table and the words preflight uses. Its warnings (what airs as
/// something plainer) are logged and never refuse.
fn check_load(path: &str, manifest: &serde_json::Value) -> Result<(), DirectiveError> {
    for f in nbe_core::unbuilt::unbuilt_findings(manifest) {
        if f.severity == nbe_core::unbuilt::Severity::Warning {
            tracing::warn!(path, "{}", f.message);
        }
    }
    let refused = nbe_core::unbuilt::load_refusals(manifest);
    if refused.is_empty() {
        return Ok(());
    }
    tracing::warn!(
        path,
        refusals = refused.len(),
        "show.load refused: the package does not pass the load check"
    );
    Err(DirectiveError::Invalid(format!(
        "E_PREFLIGHT_FAILED: {}",
        refused.join("; ")
    )))
}

/// A payload, typed. One that does not read is refused, not half-applied: the
/// control plane parses what it sends before sending it, so a malformed one is
/// a defect to surface, not an input to guess around.
fn read<T: serde::de::DeserializeOwned>(d: &DirectiveFrame) -> Result<T, DirectiveError> {
    serde_json::from_value(d.payload.clone()).map_err(|e| {
        DirectiveError::Invalid(format!("{}: the payload does not read: {e}", d.command))
    })
}

/// `show.stop` payload flag with a SPEC default (both default when absent:
/// `quiesceOutputs: true`, `force: false`).
fn payload_bool(payload: &serde_json::Value, key: &str, default: bool) -> bool {
    payload
        .get(key)
        .and_then(|v| v.as_bool())
        .unwrap_or(default)
}

/// Derive the show filename component from the loaded package (SPEC: the
/// `record.start` directive carries no naming — `{ outputId? }` only).
/// Reads `<packagePath>/manifest.json` `show.title` (else `show.id`); any
/// failure (no package, unreadable manifest) falls back to `"show"` with a
/// warning — naming must never refuse a take. Read at start time (not cached
/// at load) so `show.load` stays untouched by recording concerns.
fn record_show_name(state: &SharedEngineState) -> String {
    let path = state.package_path.locked().clone();
    let Some(path) = path else {
        return "show".into();
    };
    let manifest_path = std::path::Path::new(&path).join("manifest.json");
    let name = std::fs::read(&manifest_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|m| {
            m.get("show").and_then(|s| {
                s.get("title")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or_else(|| s.get("id").and_then(|v| v.as_str()).map(str::to_string))
            })
        })
        .filter(|s| !s.is_empty());
    match name {
        Some(n) => n,
        None => {
            tracing::warn!(
                path = %manifest_path.display(),
                "record.start: show name unreadable, falling back to \"show\""
            );
            "show".into()
        }
    }
}

/// WU2 — the record output's frame-path preference (`show.outputs.record`
/// `tapPath`, SPEC v0.4.5): `auto` (or an absent/unreadable field) defers to
/// the published selection table, `cpuReadback` restricts the take to CPU.
/// Read at start time (not cached at load) so `show.load` stays untouched by
/// recording concerns — the same shape as [`record_show_name`]. Returns the
/// override for [`crate::record::tap_path::select_with_override`]: `None`
/// means "no override, the table speaks".
fn record_tap_override(state: &SharedEngineState) -> Option<crate::record::tap_path::TapPath> {
    let path = state.package_path.locked().clone()?;
    let bytes = std::fs::read(std::path::Path::new(&path).join("manifest.json")).ok()?;
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let outputs: nbe_core::manifest::OutputDefaults =
        serde_json::from_value(manifest.get("show")?.get("outputs")?.clone()).ok()?;
    match outputs.record?.tap_path {
        nbe_core::manifest::TapPathPreference::CpuReadback => {
            Some(crate::record::tap_path::TapPath::CpuReadback)
        }
        nbe_core::manifest::TapPathPreference::Auto => None,
    }
}

/// SPEC §9.6 (v0.4.22 row 1): the loaded package's `outputs.record.source`,
/// read once per `record.start` as `tapPath` is. Program when no package or
/// no record output declares it.
fn record_source(state: &SharedEngineState) -> nbe_core::manifest::RecordSource {
    let read = || -> Option<nbe_core::manifest::RecordSource> {
        let path = state.package_path.locked().clone()?;
        let bytes = std::fs::read(std::path::Path::new(&path).join("manifest.json")).ok()?;
        let manifest: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        let outputs: nbe_core::manifest::OutputDefaults =
            serde_json::from_value(manifest.get("show")?.get("outputs")?.clone()).ok()?;
        Some(outputs.record?.source)
    };
    read().unwrap_or_default()
}

/// WU4 — the loaded package's stream output (`show.outputs.stream`), read
/// once per `stream.start` (not cached at load, so `show.load` stays untouched
/// by streaming concerns — the [`record_show_name`] shape). `None` when no
/// package is loaded or it declares no stream output.
fn stream_manifest_output(state: &SharedEngineState) -> Option<nbe_core::manifest::StreamOutput> {
    let path = state.package_path.locked().clone()?;
    let bytes = std::fs::read(std::path::Path::new(&path).join("manifest.json")).ok()?;
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let outputs: nbe_core::manifest::OutputDefaults =
        serde_json::from_value(manifest.get("show")?.get("outputs")?.clone()).ok()?;
    outputs.stream
}

/// WU4 — the stream output's frame-path preference (`tapPath`, SPEC v0.4.5):
/// `auto` (or no stream output) defers to the published selection table,
/// `cpuReadback` restricts the stream to CPU — which `stream.start` refuses.
fn stream_tap_override(
    output: Option<&nbe_core::manifest::StreamOutput>,
) -> Option<crate::record::tap_path::TapPath> {
    match output?.tap_path {
        nbe_core::manifest::TapPathPreference::CpuReadback => {
            Some(crate::record::tap_path::TapPath::CpuReadback)
        }
        nbe_core::manifest::TapPathPreference::Auto => None,
    }
}

/// WU3 — `stream.start` url precedence (SPEC v0.4.5 §9.4, §16.14): the
/// command's `url` OVERRIDES `outputs.stream.url` for the run; the manifest
/// answers when the command is silent; NEITHER present is refused.
///
/// Empty-string rule (decided in WU3, pinned by
/// `tests/stream_url_precedence.rs`): a missing, empty, or whitespace-only
/// `url` counts as SILENT, never as an endpoint — an empty string must not
/// become a valid publish target. Returned urls are trimmed.
///
/// Publish-target rule: the winner must parse as a COMPLETE RTMP publish target
/// — `rtmp://host[:port]/app/key`, scheme case-insensitive — by the same
/// [`crate::record::rtmp::parse_rtmp_url`] the publisher dials with (§9.4:
/// "the RTMP publish target, complete"). Anything else — a foreign scheme, no
/// app/key path, no host, a bad port, a missing stream key — is refused
/// `E_BAD_PAYLOAD`-shaped HERE, before any probe and before any session, with
/// the parser's reason in the message. A non-string `url` never reaches this
/// resolver: `on_stream_start` refuses it first.
///
/// ~~Scheme rule: the winner must be an `rtmp://` publish target
/// (case-insensitive match) — anything else is refused `E_BAD_PAYLOAD`-shaped
/// here, so garbage never goes Live with `publisher=None`.~~ Superseded in PR
/// #33's fix round (§2c). The scheme check let `rtmp://host/app` through: the
/// publisher's own parse then refused it at spawn, the session opened with NO
/// publisher, and `streamState` went live on a stream that published nothing.
/// v0.4.6's `streamTransportState` surfaced it (`"closed"` beside a live
/// stream). One parser now decides at both sites, so they cannot disagree.
///
/// The manifest's address is taken only when it is this Mac's (v0.4.46 row
/// 42).
///
/// The refusal is `E_BAD_PAYLOAD`-shaped: the engine has no dedicated
/// `BadPayload` variant, so — like `marker.add`'s missing name and
/// `record.start`'s missing record directory — it surfaces as
/// [`DirectiveError::Invalid`], with the `E_BAD_PAYLOAD` token in the message.
///
/// Wired at [`DirectiveHandler::apply`]'s `"stream.start"` arm, which calls
/// `resolve_stream_url(manifest_url, command_url)` where `manifest_url` is
/// the loaded package's `show.outputs.stream.url` and `command_url` is the
/// command's string `url` (or `None` when silent/non-string-refused), and
/// propagates the `Err` (which withholds the ack, like every other failed
/// handler).
pub fn resolve_stream_url(
    manifest_url: Option<&str>,
    command_url: Option<&str>,
) -> Result<String, DirectiveError> {
    let present = |s: &str| {
        let t = s.trim();
        (!t.is_empty()).then(|| t.to_string())
    };
    let (winner, of_the_show) = if let Some(url) = command_url.and_then(present) {
        (url, false)
    } else if let Some(url) = manifest_url.and_then(present) {
        (url, true)
    } else {
        return Err(DirectiveError::Invalid(
            "E_BAD_PAYLOAD: stream.start needs a publish target: neither \
             outputs.stream.url nor the command's url supplied one"
                .into(),
        ));
    };
    // The full parse, not a scheme check: the publisher dials with this same
    // parser, so an endpoint that resolves here is one it can spawn on.
    let target = crate::record::rtmp::parse_rtmp_url(&winner).map_err(|e| {
        let reason = match e {
            crate::record::rtmp::RtmpError::Parse(m) => m,
            other => other.to_string(),
        };
        DirectiveError::Invalid(format!(
            "E_BAD_PAYLOAD: stream.start url is not a complete rtmp[s]://host[:port]/app/key \
             publish target ({reason})"
        ))
    })?;
    // v0.4.46 row 42: a show can come from anyone. To a server that is not
    // this Mac's a stream goes by the operator's word alone; the control plane
    // refuses it first, and this is where it would be dialled.
    if of_the_show && !crate::record::places::is_this_mac(&target.host) {
        return Err(DirectiveError::Invalid(format!(
            "E_BAD_PAYLOAD: stream.start: the show's own address ({}) is not this Mac's",
            target.host
        )));
    }
    Ok(winner)
}

/// v0.4.46 row 42: `stream.start`'s `places`, `[{ id, url }]`, as the control
/// plane adds them. None given: empty. A place that is not one is refused by
/// its id, never with its address, which has the key in it.
fn stream_places(
    payload: &serde_json::Value,
) -> Result<Vec<crate::record::places::StreamPlace>, DirectiveError> {
    use crate::record::places::{StreamPlace, MAX_PLACES};
    let bad = |why: String| DirectiveError::Invalid(format!("E_BAD_PAYLOAD: {why}"));
    let given = match payload.get("places") {
        None | Some(serde_json::Value::Null) => return Ok(Vec::new()),
        Some(v) => v
            .as_array()
            .ok_or_else(|| bad("stream.start places must be a list".into()))?,
    };
    if given.len() > MAX_PLACES {
        return Err(bad(format!(
            "stream.start goes to {MAX_PLACES} places at the most, not {}",
            given.len()
        )));
    }
    let of = |p: &serde_json::Value| {
        let text = |key: &str| p.get(key).and_then(|v| v.as_str()).map(str::to_string);
        let id = text("id").ok_or_else(|| bad("a place of stream.start has no id".into()))?;
        let url = text("url").unwrap_or_default();
        crate::record::rtmp::parse_rtmp_url(&url)
            .map_err(|e| bad(format!("stream.start: the place {id}: {e}")))?;
        Ok(StreamPlace { id, url })
    };
    given.iter().map(of).collect()
}

/// The most video the places take (`maxVideoKbps`, v0.4.46 row 42).
fn most_video_kbps(payload: &serde_json::Value) -> Option<u32> {
    let kbps = payload.get("maxVideoKbps")?.as_u64()?;
    u32::try_from(kbps).ok().filter(|k| *k > 0)
}

/// Ceiling for the record path: 1920x1080. Refusing above it is deliberate —
/// the loop records what is on air via a View readback, and readback-alone
/// costs ≈48 ms at 4K, which exceeds any 30/60 fps frame budget before a
/// single sample is encoded. Recording above the ceiling would therefore shed
/// every frame by construction (the budget pre-check skips) while pretending
/// to record. Refused with engine-local `E_UNSUPPORTED`, loudly, before any
/// pipeline is reserved. (Step-0b answer-changer #3 made this law.)
pub const MAX_RECORD_WIDTH: u32 = 1920;
/// See [`MAX_RECORD_WIDTH`].
pub const MAX_RECORD_HEIGHT: u32 = 1080;

/// Enforce the record resolution ceiling ([`MAX_RECORD_WIDTH`]x[`MAX_RECORD_HEIGHT`]).
/// The View is exactly at-cap today, so this is a backstop against a future
/// geometry bump silently turning every take into shed frames — tested
/// directly, since the live path cannot currently exceed the ceiling.
pub fn check_record_resolution(width: u32, height: u32) -> Result<(), DirectiveError> {
    if width > MAX_RECORD_WIDTH || height > MAX_RECORD_HEIGHT {
        return Err(DirectiveError::Unsupported(format!(
            "record geometry {width}x{height} exceeds the {MAX_RECORD_WIDTH}x{MAX_RECORD_HEIGHT} ceiling; \
             4K readback-alone (~48ms) exceeds any 30/60fps budget"
        )));
    }
    Ok(())
}

/// Filename timestamp when the directive carries none: millisecond granularity
/// plus a per-process counter suffix, sanitizer-safe (the writer keeps
/// `[A-Za-z0-9._-]`). Second granularity truncated stop→restart takes in the
/// same second onto one filename (`File::create` truncates); this guarantees
/// distinct files for rapid takes.
fn default_timestamp() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("session-{millis}-{n}")
}

/// Writer/file failures underneath record stop/start keep their stable tokens
/// (`E_DISK`, `E_AAC_UNAVAILABLE`, `E_RECORD_INPUT`) — including `E_DISK`,
/// which has its own variant so the token survives instead of dissolving
/// into a bare io error.
fn finish_err(e: crate::record::RecordError) -> DirectiveError {
    match e {
        crate::record::RecordError::Disk(msg) => DirectiveError::Disk(msg),
        other => DirectiveError::Invalid(other.to_string()),
    }
}

/// Thread-take failures map the same way, plus the pipeline's own shapes:
/// no encoder (SPEC precondition, wired — no dead variant) and the bounded-
/// wait timeout (engine-local token, file kept, error surfaces).
fn session_err(e: crate::record::session::SessionError) -> DirectiveError {
    match e {
        crate::record::session::SessionError::NoEncoder(msg) => {
            DirectiveError::NoHardwareEncoder(msg)
        }
        crate::record::session::SessionError::Timeout(msg) => DirectiveError::Timeout(msg),
        crate::record::session::SessionError::Record(r) => finish_err(r),
    }
}

/// Stream session failures keep their stable tokens (`E_NO_ZEROCOPY`,
/// `E_NETWORK`) verbatim inside `Invalid` — the `E_BAD_PAYLOAD` convention
/// (no dedicated variant; the token in the message is the contract).
fn stream_err(e: crate::record::stream::StreamError) -> DirectiveError {
    DirectiveError::Invalid(e.to_string())
}

#[cfg(test)]
mod err_mapping_tests {
    use super::*;

    /// `finish_err`/`stream_err`/`session_err` are the paths that carry
    /// stable tokens verbatim into `Invalid`; now that `code()` only
    /// honours registered tokens, pin that each survives as itself.
    #[test]
    fn mapped_session_and_stream_errors_keep_their_registered_tokens() {
        use crate::record::session::SessionError;
        use crate::record::stream::StreamError;
        use crate::record::RecordError;

        assert_eq!(
            finish_err(RecordError::Aac("no aac".into())).code(),
            "E_AAC_UNAVAILABLE"
        );
        assert_eq!(
            finish_err(RecordError::Aac("no aac".into())).reason(),
            "no aac",
            "the honoured token is stripped from the reason"
        );
        assert_eq!(
            finish_err(RecordError::Input("no units".into())).code(),
            "E_RECORD_INPUT"
        );
        assert_eq!(
            finish_err(RecordError::Disk("full".into())).code(),
            "E_DISK"
        );
        assert_eq!(
            stream_err(StreamError::NoChain("forced".into())).code(),
            "E_NO_ZEROCOPY"
        );
        assert_eq!(
            stream_err(StreamError::Teardown("gone".into())).code(),
            "E_NETWORK"
        );
        assert_eq!(
            session_err(SessionError::NoEncoder("none".into())).code(),
            "E_NO_HARDWARE_ENCODER"
        );
        assert_eq!(
            session_err(SessionError::Timeout("stop".into())).code(),
            "E_RECORD_TIMEOUT"
        );
        assert_eq!(
            session_err(SessionError::Record(RecordError::Aac("no aac".into()))).code(),
            "E_AAC_UNAVAILABLE"
        );
    }
}
