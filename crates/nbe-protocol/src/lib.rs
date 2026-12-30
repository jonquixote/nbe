//! nbe-protocol: the Rust mirror of the NBE wire protocol.
//!
//! Normative source: SPEC v0.4 (`docs/spec.v0.4.md`) — Section 5.4 (command
//! envelope), 5.4.1 (server-push frames), 5.9 (the render channel), 16
//! (command API and error registry).
//!
//! The label is the DOCUMENT revision. The wire `v` field stays `"0.3"`,
//! deliberately decoupled: v0.4 adds fields and removes a reserved hook, which
//! is patch-class on the wire, and bumping `v` would break every deployed
//! client for a change none of them can observe (§5.4).
//!
//! This crate is a **mirror**, not a second definition. The TypeScript control
//! plane (`packages/control-plane/src/protocol.ts`) and this crate both
//! conform to the spec; `tests/mirror.rs` audits both against the spec tables
//! and against each other, so a command or error code added on one side and
//! forgotten on the other fails the build.
//!
//! Nothing here performs I/O or holds state. It is types and their JSON
//! representation, so the render node (`nbe-engine`) and any future Rust
//! client speak the same bytes the control plane emits.

use serde::{Deserialize, Serialize};

/// Protocol version carried by every frame (`v`).
pub const PROTOCOL_VERSION: &str = "0.3";

/// Default local endpoint path (SPEC 5.3).
pub const WS_PATH: &str = "/nbe/v0.3";

/// Default local port (SPEC 5.3).
pub const DEFAULT_PORT: u16 = 8462;

// ---------------------------------------------------------------------------
// Roles (SPEC 5.3)
// ---------------------------------------------------------------------------

/// Connection role. The token is authoritative; `X-NBE-Role` must match it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Monitor,
    Operator,
    Producer,
    Admin,
    Render,
}

// ---------------------------------------------------------------------------
// Error registry (SPEC Section 16)
// ---------------------------------------------------------------------------

/// The Section 16 error registry, complete. Every variant's serialized form is
/// the exact code string; `tests/mirror.rs` audits this against the spec table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ErrorCode {
    #[serde(rename = "E_BAD_PAYLOAD")]
    BadPayload,
    #[serde(rename = "E_FORBIDDEN_STATE")]
    ForbiddenState,
    #[serde(rename = "E_NOT_FOUND")]
    NotFound,
    #[serde(rename = "E_ASSET_MISSING")]
    AssetMissing,
    #[serde(rename = "E_DECODE")]
    Decode,
    #[serde(rename = "E_ENGINE")]
    Engine,
    #[serde(rename = "E_VERSION_CONFLICT")]
    VersionConflict,
    #[serde(rename = "E_UNSUPPORTED")]
    Unsupported,
    #[serde(rename = "E_UNSUPPORTED_FEATURE")]
    UnsupportedFeature,
    #[serde(rename = "E_AUTH")]
    Auth,
    #[serde(rename = "E_NO_HARDWARE_ENCODER")]
    NoHardwareEncoder,
    #[serde(rename = "E_NETWORK")]
    Network,
    #[serde(rename = "E_PREFLIGHT_FAILED")]
    PreflightFailed,
    #[serde(rename = "E_AUDIO")]
    Audio,
    #[serde(rename = "E_DISK")]
    Disk,
    #[serde(rename = "E_TIMEOUT")]
    Timeout,
    #[serde(rename = "E_TURN")]
    Turn,
    #[serde(rename = "E_ICE")]
    Ice,
    /// New in SPEC v0.3.2: distinct from `ForbiddenState` on purpose — the
    /// command was well-formed and permitted, merely too frequent.
    #[serde(rename = "E_RATE_LIMITED")]
    RateLimited,
    /// New in SPEC v0.4.5: no zero-copy frame chain on this machine, so there
    /// is no lawful streaming path (§0.1 assumption 24 as ratified in v0.4.4
    /// gives the readback allowance to recording and to no other output).
    /// Distinct from `NoHardwareEncoder`: the encoder can be present and the
    /// chain absent.
    #[serde(rename = "E_NO_ZEROCOPY")]
    NoZeroCopy,
    /// A restarted control plane whose journal says a show was running is
    /// waiting (at most 15 s) for the render node's hello to adopt it; every
    /// command but the reads is refused until then. Retry after the hello.
    /// New in v0.4.12 (review4's §16 draft for #131's lock).
    #[serde(rename = "E_RECOVERING")]
    Recovering,
    /// `graphic.show`/`breaking.show` arrived with no show loaded.
    /// Distinct from `NotFound` (an entity the package does not declare):
    /// the recovery is to load a show first. Registered in the N10
    /// registry completion, ahead of C3's ack semantics making engine
    /// refusal codes client-visible.
    #[serde(rename = "E_NO_PACKAGE")]
    NoPackage,
    /// The fallback asset could not be read into residency at
    /// `show.load`; the load is refused.
    #[serde(rename = "E_FALLBACK_MISSING")]
    FallbackMissing,
    /// An `io::Error` surfaced as the engine's `Io` refusal on the
    /// directive path. Distinct from `Disk`, the write/fullness
    /// failure of recording and persistence.
    #[serde(rename = "E_IO")]
    Io,
    /// The record thread did not finish within its bounded stop wait
    /// (file kept as-is, take force-abandoned). Distinct from `Timeout`,
    /// which the spec reserves for async network boundaries.
    #[serde(rename = "E_RECORD_TIMEOUT")]
    RecordTimeout,
    /// AAC encoding was refused or failed (probe, open, or mid-stream);
    /// there is no PCM-substitution path. Already a stable in-tree token
    /// (`record/mod.rs` Display, `finish_err`), promoted to the registry.
    #[serde(rename = "E_AAC_UNAVAILABLE")]
    AacUnavailable,
    /// The inputs cannot become a recording (no units, no IDR, odd
    /// audio, absurd geometry). Already a stable in-tree token
    /// (`record/mod.rs` Display, `finish_err`), promoted likewise.
    #[serde(rename = "E_RECORD_INPUT")]
    RecordInput,
}

impl ErrorCode {
    /// Every code, in registry order. Used by the enum audit.
    pub const ALL: &'static [ErrorCode] = &[
        ErrorCode::BadPayload,
        ErrorCode::ForbiddenState,
        ErrorCode::NotFound,
        ErrorCode::AssetMissing,
        ErrorCode::Decode,
        ErrorCode::Engine,
        ErrorCode::VersionConflict,
        ErrorCode::Unsupported,
        ErrorCode::UnsupportedFeature,
        ErrorCode::Auth,
        ErrorCode::NoHardwareEncoder,
        ErrorCode::Network,
        ErrorCode::PreflightFailed,
        ErrorCode::Audio,
        ErrorCode::Disk,
        ErrorCode::Timeout,
        ErrorCode::Turn,
        ErrorCode::Ice,
        ErrorCode::RateLimited,
        ErrorCode::NoZeroCopy,
        ErrorCode::Recovering,
        ErrorCode::NoPackage,
        ErrorCode::FallbackMissing,
        ErrorCode::Io,
        ErrorCode::RecordTimeout,
        ErrorCode::AacUnavailable,
        ErrorCode::RecordInput,
    ];

    /// The wire string, e.g. `"E_BAD_PAYLOAD"`.
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCode::BadPayload => "E_BAD_PAYLOAD",
            ErrorCode::ForbiddenState => "E_FORBIDDEN_STATE",
            ErrorCode::NotFound => "E_NOT_FOUND",
            ErrorCode::AssetMissing => "E_ASSET_MISSING",
            ErrorCode::Decode => "E_DECODE",
            ErrorCode::Engine => "E_ENGINE",
            ErrorCode::VersionConflict => "E_VERSION_CONFLICT",
            ErrorCode::Unsupported => "E_UNSUPPORTED",
            ErrorCode::UnsupportedFeature => "E_UNSUPPORTED_FEATURE",
            ErrorCode::Auth => "E_AUTH",
            ErrorCode::NoHardwareEncoder => "E_NO_HARDWARE_ENCODER",
            ErrorCode::Network => "E_NETWORK",
            ErrorCode::PreflightFailed => "E_PREFLIGHT_FAILED",
            ErrorCode::Audio => "E_AUDIO",
            ErrorCode::Disk => "E_DISK",
            ErrorCode::Timeout => "E_TIMEOUT",
            ErrorCode::Turn => "E_TURN",
            ErrorCode::Ice => "E_ICE",
            ErrorCode::RateLimited => "E_RATE_LIMITED",
            ErrorCode::NoZeroCopy => "E_NO_ZEROCOPY",
            ErrorCode::Recovering => "E_RECOVERING",
            ErrorCode::NoPackage => "E_NO_PACKAGE",
            ErrorCode::FallbackMissing => "E_FALLBACK_MISSING",
            ErrorCode::Io => "E_IO",
            ErrorCode::RecordTimeout => "E_RECORD_TIMEOUT",
            ErrorCode::AacUnavailable => "E_AAC_UNAVAILABLE",
            ErrorCode::RecordInput => "E_RECORD_INPUT",
        }
    }
}

impl std::str::FromStr for ErrorCode {
    type Err = ();
    /// The registry membership test: a wire string is a code only if it is
    /// in `ALL`. The engine's refusal tokens are constrained by this, so
    /// an unregistered word in a message can never become a wire code.
    fn from_str(s: &str) -> Result<Self, ()> {
        ErrorCode::ALL
            .iter()
            .copied()
            .find(|c| c.as_str() == s)
            .ok_or(())
    }
}

// ---------------------------------------------------------------------------
// Command names (SPEC Section 16)
// ---------------------------------------------------------------------------

/// Every Section 16 command name, plus the directive-only `show.resync`.
///
/// The render node matches on these rather than on free strings, so a
/// directive naming a command this build does not know is a parse error
/// instead of a silently ignored frame.
pub mod command {
    /// The complete Section 16 command surface, audited against the spec.
    pub const ALL: &[&str] = &[
        // 16.1 show
        "show.load",
        "show.preflight",
        "show.start",
        "show.stop",
        "show.unload",
        // v0.4.46 row 21: the show's planned length, for the timing lane.
        "show.length.set",
        // v0.4.10 row 6: review4 case C's third choice, admin-only.
        "show.adopt",
        // Approved 2026-11-12 (sprint E; the operator-shell draft's finding 1):
        // read-only, the rundown and its states for an operator surface.
        "show.getState",
        // 16.2 view/preview
        "preview.set",
        // v0.4.46 row 4: run or pause the Preview's clip.
        "preview.play",
        "view.take",
        "view.cut",
        "view.fallback",
        "view.ftb",
        // v0.4.46 row 9: the T-bar, a take the operator's hand holds.
        "view.tbar",
        // 16.3 scene
        "scene.arm",
        "scene.apply",
        // 16.4 item (sequence.* retired with `sequenceRef` in v0.4)
        "item.arm",
        "item.unarm",
        "item.stop",
        "item.reset",
        // 16.4a the running order (v0.4.46 row 30)
        "rundown.move",
        "rundown.skip",
        "rundown.add",
        "asset.set",
        "rundown.remove",
        "rundown.graphic",
        "scene.set",
        "transition.set",
        "rundown.restore",
        "edit.undo",
        "edit.redo",
        // 16.5 element/graphic
        "element.toggle",
        "element.set",
        "slides.step",
        "graphic.show",
        "graphic.hide",
        "graphic.update",
        "breaking.show",
        "breaking.hide",
        // 16.6 overlay
        "overlay.show",
        "overlay.hide",
        // 16.7 ticker
        "ticker.setSource",
        "ticker.override",
        "ticker.clearOverride",
        "ticker.refreshRss",
        // 16.7a (v0.4.46 row 71)
        "ticker.set",
        "ticker.skip",
        "ticker.feed.set",
        // 16.10a routines
        "routine.set",
        "routine.remove",
        "routine.run",
        "routine.stop",
        "routine.watch",
        // 16.8 soundboard/audio
        "soundboard.play",
        "soundboard.stop",
        "soundboard.stopAll",
        "audio.bus.set",
        "audio.sceneLevel.set",
        "audio.duck",
        "audio.dynamics.set",
        "audio.compressor.set",
        "audio.analyzer.set",
        "audio.talkback",
        "guest.mute",
        "guest.backstage",
        "guest.message",
        // 16.9 guest
        "guest.connect",
        "guest.disconnect",
        "guest.setLayout",
        "guest.placeholder",
        "guest.configureReturn",
        "guest.getTurn",
        "guest.link",
        "guest.revokeLink",
        // 16.9a web pages (v0.4.46 row 28)
        "browser.open",
        "browser.control",
        "browser.close",
        // 16.9b the inputs (v0.4.46 row 39)
        "input.set",
        // 16.9c the show as a camera (v0.4.46 row 51)
        "webcam.set",
        // 16.10 automation
        "automation.enable",
        "automation.disable",
        "automation.hold",
        // 16.11 snapshot/marker
        "snapshot.save",
        "snapshot.recall",
        "marker.add",
        "caption.cue",
        "captions.set",
        // 16.12 plugin
        "plugin.reload",
        // 16.13 clock
        "clock.configure",
        // 16.14 output
        "record.start",
        "record.stop",
        "stream.start",
        "stream.stop",
        "stream.dump",
        "stream.place.set",
        "chat.set",
        // 16.15 system
        "system.status",
        "system.telemetry.subscribe",
        "system.telemetry.unsubscribe",
    ];

    /// SPEC §5.9.4: directive-only. No client may issue it, so it is
    /// deliberately absent from `ALL`.
    pub const RESYNC: &str = "show.resync";

    /// v0.4.46 row 30: directive-only, as [`RESYNC`] is. The items the
    /// operator added to the show, the whole set.
    pub const RUNDOWN_ITEMS: &str = "rundown.items";

    /// v0.4.46 row 33: directive-only, as [`RESYNC`] is. Every element's
    /// changes, the whole set: what an undo or a redo leaves.
    pub const ELEMENT_PATCHES: &str = "element.patches";

    /// True when `name` is a Section 16 command.
    pub fn is_known(name: &str) -> bool {
        ALL.contains(&name)
    }
}

// ---------------------------------------------------------------------------
// Command envelope and responses (SPEC 5.4)
// ---------------------------------------------------------------------------

/// Client-to-server command envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub v: String,
    pub id: String,
    pub command: String,
    pub payload: serde_json::Value,
    #[serde(
        rename = "baseStateVersion",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub base_state_version: Option<u64>,
}

/// Server response, success or error (SPEC 5.4). `status` discriminates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Response {
    Ok {
        v: String,
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "stateVersion")]
        state_version: u64,
        data: serde_json::Value,
    },
    Error {
        v: String,
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "stateVersion")]
        state_version: u64,
        error: ErrorBody,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: ErrorCode,
    pub message: String,
}

// ---------------------------------------------------------------------------
// Server-push frames (SPEC 5.4.1)
// ---------------------------------------------------------------------------

/// Frames the control plane initiates. Not responses: no `requestId`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum PushFrame {
    #[serde(rename = "stateChange")]
    StateChange {
        v: String,
        #[serde(rename = "stateVersion")]
        state_version: u64,
        changed: Vec<String>,
        state: serde_json::Value,
    },
    #[serde(rename = "telemetry")]
    Telemetry { v: String, data: serde_json::Value },
    /// SPEC §5.4.1, v0.4.21 row 1: a rundown item's state changed (`from`
    /// null: new to the rundown; `to` null: left it).
    #[serde(rename = "itemStatus")]
    ItemStatus {
        v: String,
        #[serde(rename = "itemRef")]
        item_ref: String,
        from: Option<String>,
        to: Option<String>,
        #[serde(rename = "stateVersion")]
        state_version: u64,
    },
    /// SPEC §5.4.1, v0.4.44 row 9: a command that replied `applied: false`
    /// got its directive's outcome after the reply; sent to its sender only.
    /// `forRequest` is the command's request id (no `requestId`: a frame with
    /// one is a response). Refused: `code`, `reason`, and what was undone
    /// (`restored`) and left (`conflicted`).
    #[serde(rename = "commandOutcome")]
    CommandOutcome {
        v: String,
        #[serde(rename = "forRequest")]
        for_request: String,
        command: String,
        #[serde(rename = "stateVersion")]
        state_version: u64,
        /// `applied` or `refused`.
        outcome: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        restored: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conflicted: Option<Vec<String>>,
    },
}

// ---------------------------------------------------------------------------
// The render channel (SPEC 5.9)
// ---------------------------------------------------------------------------

/// Control plane → render node (SPEC 5.9.1).
///
/// `seq` is per-connection and resets to 0 on every (re)connect: a fresh
/// connection starting at 0 means "joined here", never "lost N directives"
/// (SPEC 5.9.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectiveFrame {
    pub v: String,
    pub kind: DirectiveKind,
    pub seq: u64,
    #[serde(rename = "stateVersion")]
    pub state_version: u64,
    pub command: String,
    pub target: serde_json::Value,
    pub payload: serde_json::Value,
}

/// The single-variant tag of a directive frame; present so an unknown `kind`
/// fails to parse rather than being read as a directive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DirectiveKind {
    #[serde(rename = "directive")]
    Directive,
}

/// The resolved payload of a directive that puts an item on the View:
/// `view.take` (the control plane's cut also arrives as one) and
/// `snapshot.recall` (SPEC §5.9.1: fully resolved, never re-resolved by the
/// engine).
///
/// Two durations travel in it, and they are different things. The collision
/// between them was a defect (SPEC v0.4.8 row 2). The engine scheduled an
/// item's end from the one field, which was the transition's length. A cut
/// carried none, so it never ended, and a mix ended a timed item at the mix's
/// length.
/// - [`Self::transition_duration_frames`] is the TRANSITION's length, §16.2's
///   `durationFrames` as `resolveTransition` resolved it. A cut has none.
/// - [`Self::item_duration_frames`] is the ITEM's own duration, the §16.4
///   `durationFrames` of a timed item. An untimed item has none, and never
///   ends.
///
/// The wire keeps §16.2's `durationFrames` for the transition and names the
/// item's duration `itemDurationFrames`, so neither can be read as the other.
/// Mirrored by `TakeDirectivePayloadSchema` in `protocol.ts`, which the control
/// plane parses its own take payloads through before it sends them.
///
/// Strict on both sides: an unknown key is refused here, as the TypeScript
/// schema refuses it (`deny_unknown_fields`, as `Envelope` and
/// `DirectiveFrame` above).
/// Until PR #37's fix-forward the engine ignored one, so a misspelt item
/// duration read cleanly as "untimed" and the item silently never ended (the
/// two-key pass's M8: the renamed key failed only by its effects).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TakePayload {
    /// `cut` | `mix` | … (§16.2). Absent means a cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<String>,
    /// The transition's length in frames.
    #[serde(
        rename = "durationFrames",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub transition_duration_frames: Option<u64>,
    /// A wipe's edge direction: `right` | `left` | `down` | `up` (v0.4.43
    /// row 1). Absent means `right`; carried only with `transition: "wipe"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// How a wipe opens (v0.4.46 row 61): `edge` (the default), `diagonal`,
    /// `circle`, `clock`, `doors` or `blinds`. Carried only with
    /// `transition: "wipe"`, as the next two are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    /// How wide a wipe's edge is, 0 (hard) to 1 of the whole way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub softness: Option<f64>,
    /// A picture of the package in place of the shape: its dark parts first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matte_asset_id: Option<String>,
    /// A sting's clip: a plain (not looping) video asset of the package
    /// (v0.4.43 row 2). Carried only with `transition: "sting"`, which needs
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sting_asset_id: Option<String>,
    /// The sting's cut point: the frame of the sting, counted from its first
    /// at the house rate, on which the View cuts to the incoming item (v0.4.43
    /// row 2). Only with a sting, which needs one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_point_frame: Option<u64>,
    /// The item's own duration in frames, timed items only (v0.4.8 row 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_duration_frames: Option<u64>,
    /// The take's audio (§8.7.3, §16.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<TakeAudio>,
    /// `snapshot.recall` only: the snapshot's on-air overlays, wholesale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_overlays: Option<Vec<String>>,
    /// A take the operator's hand holds (the T-bar, v0.4.46 row 9): a mix or
    /// a wipe whose progress is this position, 0 to 1, not the clock's;
    /// `view.tbar` moves it on, and 1 completes it. Absent for a timed take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_position: Option<f64>,
    /// A move's easing (v0.4.46 row 18): `linear`, `easeIn`, `easeOut` or
    /// `easeInOut`; absent means `easeInOut`. Carried only with
    /// `transition: "move"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<String>,
    /// A dip's colour (v0.4.46 row 20): `#rrggbb`; absent means black.
    /// Carried only with `transition: "dip"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The item that is in the Preview from this take on (v0.4.46 row 75),
    /// cued as `preview.set` cues one. Absent: a take of what was in the
    /// Preview leaves it empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub then_preview: Option<String>,
}

/// A take's audio object (§16.2): the mode, its ramp, and a crossfade length
/// when it differs from the video's. Strict, as [`TakePayload`] is and as the
/// TypeScript schema's audio object is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TakeAudio {
    /// `follow` | `crossfade` | `cut` | `mute`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<String>,
    /// The audio crossfade's length in frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_frames: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp_ms: Option<f64>,
}

/// `show.resync`'s `viewItemEnd` (SPEC v0.4.8 row 3, §5.9.4): the on-air
/// timed item's end, re-established on a restarted engine.
///
/// The engine has no package and its tick names no `viewItem`, so the control
/// plane computes this. `remaining_frames` is the item's own
/// `itemDurationFrames` (v0.4.8 row 2) less the wall-clock time since the
/// control plane's take, rounded up to a whole frame and clamped at zero.
/// Zero means the duration elapsed during the outage, and the end fires on
/// receipt. Present only while the item is timed and still `PLAYING`, so an
/// item that already ended is never ended twice. Before this, `on_resync`
/// re-applied the View but never scheduled its end: an engine restart left a
/// timed item on air for good, and autoFollow stopped there.
///
/// Strict, as the take payload is: an unknown key, or an end that names an
/// item other than the snapshot's `viewItem`, refuses the resync before it
/// applies anything. Mirrored by `ResyncViewItemEndSchema` in `protocol.ts`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResyncViewItemEnd {
    /// The on-air item the remaining time belongs to; equals the snapshot's
    /// `viewItem`.
    pub item_ref: String,
    /// Frames left until the item's end, at the house rate. Zero ends it on
    /// receipt.
    pub remaining_frames: u64,
}

/// `show.resync`'s package identity (SPEC v0.4.8 row 5, §5.9.4): which package
/// the show runs on, and the control plane's load generation for it.
///
/// `package_load_state_version` is the `stateVersion` at which the control
/// plane last applied `show.load`. A `show.load` directive is forwarded at that
/// same version, so the engine knows the generation of the load IT applied, and
/// the two compare directly. Equal path and generation: the engine already
/// runs this show's package. Different, or none loaded: the engine missed a
/// load (an engine restart, or a stop-load-start while it was away; §5.9.4
/// rule 4 never replays one) and reloads before the rest of the resync
/// applies. The content is trusted as-is, as `show.load` trusts it: no
/// fingerprint.
///
/// Read through [`ResyncPackage::read`]. A generation with no path does not
/// read. A path with no generation is the shape a control plane from before
/// this row sends: no identity, so nothing is reconciled, as before. Mirrored
/// by `ResyncPackageSchema` in `protocol.ts`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResyncPackage {
    /// The package the show runs on; `None` when the control plane has none
    /// loaded.
    pub package_path: Option<String>,
    /// The control plane's load generation: the `stateVersion` of its last
    /// `show.load`.
    #[serde(default)]
    pub package_load_state_version: Option<u64>,
}

impl ResyncPackage {
    /// Parse and validate the pair. A generation without a path is refused.
    pub fn read(value: serde_json::Value) -> Result<Self, String> {
        let p: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if p.package_path.is_none() && p.package_load_state_version.is_some() {
            return Err("a load generation with no package path".into());
        }
        Ok(p)
    }

    /// The identity to reconcile against: `(path, generation)`, or `None` when
    /// the snapshot names no package (the engine unloads instead: v0.4.44
    /// row 3) or no generation (an older control plane).
    pub fn identity(&self) -> Option<(&str, u64)> {
        match (&self.package_path, self.package_load_state_version) {
            (Some(path), Some(version)) => Some((path.as_str(), version)),
            _ => None,
        }
    }
}

/// The stub a telemetry field carries before its subsystem has run. §10.1.1:
/// a consumer must never see a missing field.
pub fn tap_none() -> String {
    "none".to_string()
}

/// `streamBufferMs` with no stream session: **no measurement exists** (SPEC
/// §10.1, ratified v0.4.6). Negative milliseconds are impossible, so the
/// sentinel can never collide with a live session's honest `0.0` — "the
/// buffer is empty" — which is the distinction it exists to make diagnosable.
pub const STREAM_BUFFER_NO_SESSION_MS: f64 = -1.0;

/// The output device carrying program audio (the device-audio design record,
/// D5 and D6): the tick's device line.
///
/// `state` is one of:
/// - `"open"`: a device is carrying program audio, `name` at `rateHz`;
/// - `"null"`: the engine runs the silent sink by configuration
///   (`NBE_AUDIO_SINK=null`, what CI and every test harness set);
/// - `"absent"`: the engine wanted a device and has none (none found, the open
///   failed, or the rate guard refused it), `reason` says which;
/// - `"lost"`: the device went away mid-run; the engine continues silent
///   (SPEC §8.10's device loss) and tries to reopen it with backoff (U5);
///   the state reads `open` again when it does;
/// - `"none"`: no audio driver has reported. The §10.1.1 stub, never a device
///   state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceLine {
    pub state: String,
    pub name: Option<String>,
    pub rate_hz: Option<u32>,
    pub reason: Option<String>,
}

impl AudioDeviceLine {
    /// The §10.1.1 stub: no driver has reported.
    pub fn none() -> Self {
        Self {
            state: "none".into(),
            name: None,
            rate_hz: None,
            reason: None,
        }
    }

    pub fn open(name: &str, rate_hz: u32) -> Self {
        Self {
            state: "open".into(),
            name: Some(name.to_string()),
            rate_hz: Some(rate_hz),
            reason: None,
        }
    }

    pub fn null(reason: &str) -> Self {
        Self {
            state: "null".into(),
            name: None,
            rate_hz: None,
            reason: Some(reason.to_string()),
        }
    }

    pub fn absent(reason: &str) -> Self {
        Self {
            state: "absent".into(),
            name: None,
            rate_hz: None,
            reason: Some(reason.to_string()),
        }
    }

    pub fn lost(name: &str, reason: &str) -> Self {
        Self {
            state: "lost".into(),
            name: Some(name.to_string()),
            rate_hz: None,
            reason: Some(reason.to_string()),
        }
    }
}

/// The engine's take: whether a recording is running, and whether it has
/// ended without being asked to.
///
/// `state` is one of:
/// - `"recording"`: a take is running and its record thread is alive;
/// - `"failed"`: a take was started and not stopped, but its record thread
///   has ended on its own (a write to the file failed, or the thread
///   panicked). Nothing more is being recorded; the file keeps what was
///   written before. `reason` says why. It reads `"failed"` until a
///   `record.stop` or `show.stop` ends the take;
/// - `"none"`: no take is running. The §10.1.1 stub, never a take state.
///
/// Before this line the render node reported no record state at all
/// (§10.1.2: "the comparison covers the stream only"), so a take that died
/// mid-show was invisible until its `record.stop`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordTakeLine {
    pub state: String,
    pub reason: Option<String>,
    /// The guests with a file of their own beside the take (v0.4.46 row 94).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guests: Vec<RecordGuestLine>,
}

/// One guest's own file (v0.4.46 row 94).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordGuestLine {
    pub guest_id: String,
    /// Why it ended before the take; none while it is being written.
    pub ended: Option<String>,
}

impl RecordTakeLine {
    /// The §10.1.1 stub: no take is running.
    pub fn none() -> Self {
        Self {
            state: "none".into(),
            reason: None,
            guests: Vec::new(),
        }
    }

    pub fn recording() -> Self {
        Self {
            state: "recording".into(),
            reason: None,
            guests: Vec::new(),
        }
    }

    pub fn failed(reason: &str) -> Self {
        Self {
            state: "failed".into(),
            reason: Some(reason.to_string()),
            guests: Vec::new(),
        }
    }
}

/// The master limiter's ceiling in force (SPEC §8.2's note; the device-audio
/// design record's D5 amendment of 2026-10-23): its value in dBTP and its
/// source, `"show"` (the show's `truePeakDbtp`) or `"default"`. Read-only.
/// The master auto-level (SPEC v0.4.30 row 1; §8.2 #3, U7): on or off, its
/// target, the gain in force (dB, 0 when off), and the source, `"show"`
/// (the show's `audio.autoLevel`), `"default"` (off since v0.4.31), `"operator"` (switched by
/// `audio.dynamics.set`, v0.4.32) or `"none"` (no show
/// loaded yet: off).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLevelLine {
    pub enabled: bool,
    pub source: String,
    pub target_lufs: f64,
    pub gain_db: f64,
    /// The target's destination profile (v0.4.39): `"streaming-14"`,
    /// `"streaming-16"` or `"broadcast-23"`; `None` for an override with no
    /// profile, before any show, and from an older engine.
    #[serde(default)]
    pub profile: Option<String>,
    /// Where the target came from (v0.4.39): `"override"`, `"profile"`,
    /// `"default"` (streaming-16, chosen, not measured) or `"none"` (no show
    /// loaded yet, or an older engine).
    #[serde(default = "target_source_none")]
    pub target_source: String,
}

fn target_source_none() -> String {
    "none".into()
}

impl AutoLevelLine {
    /// Before any `show.load`: off.
    pub fn none() -> Self {
        Self {
            enabled: false,
            source: "none".into(),
            target_lufs: -16.0,
            gain_db: 0.0,
            profile: None,
            target_source: target_source_none(),
        }
    }
}

/// Music under a voice (§8.3, v0.4.46 row 55): how far down it goes while
/// somebody speaks, 0 for never, and how far down it is now, in dB.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnderVoiceLine {
    pub depth_db: f64,
    pub now_db: f64,
}

/// The master compressor in force (SPEC v0.4.29 row 1; §8.2 #1, U6): the
/// preset it started from, the parameters as applied, and the source,
/// `"show"` (the show's `audio.compressor`), `"default"` (the show names
/// none: `gentle`) or `"none"` (no show loaded yet: the graph's bypass).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressorLine {
    pub preset: String,
    pub source: String,
    pub threshold_dbfs: f64,
    pub ratio: f64,
    pub knee_db: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    /// The operator's one-click bypass (v0.4.32): the settings above stay in
    /// force but nothing is compressed. An older engine omits it: false.
    #[serde(default)]
    pub bypassed: bool,
}

impl CompressorLine {
    /// Before any `show.load`: the graph's bypass.
    pub fn none() -> Self {
        Self {
            preset: "off".into(),
            source: "none".into(),
            threshold_dbfs: 0.0,
            ratio: 1.0,
            knee_db: 0.0,
            attack_ms: 5.0,
            release_ms: 100.0,
            bypassed: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimiterCeilingLine {
    pub dbtp: f64,
    pub source: String,
}

impl LimiterCeilingLine {
    /// SPEC §8.2's default ceiling: what the graph runs before any `show.load`.
    pub fn default_ceiling() -> Self {
        Self {
            dbtp: -1.5,
            source: "default".into(),
        }
    }
}

/// What the engine has on air above the program picture: declared overlays,
/// runtime graphics, the breaking banner, the ticker's override, configured
/// clocks, and the Preview bus's item. Engine-owned and read-only, so a
/// command's effect on air is visible on the wire and not only in the control
/// plane's own state (the sprint ruling of 2026-11-12, PR A).
///
/// Always emitted, empty before anything is on air (§10.1.1's rule,
/// `record_tap_path`'s precedent).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayStateLine {
    /// Declared overlays on air (any phase, an exit included until it completes).
    pub overlays: Vec<String>,
    /// Runtime graphics on air (`graphic.show`), by element id.
    pub graphics: Vec<String>,
    /// The breaking banner (`breaking.show`).
    pub breaking: bool,
    /// `ticker.override`'s item count, and the ticker source.
    pub ticker_override_items: u32,
    pub ticker_source: String,
    /// Clock elements a `clock.configure` reconfigured.
    pub clocks_configured: Vec<String>,
    /// The Preview bus's item (`preview.set`).
    pub preview_item: Option<String>,
    /// Frames on which a command's text was needed and not yet prepared, so
    /// its layer was drawn as nothing rather than shaped on the render thread.
    pub text_prep_misses_total: u64,
}

/// One live input (a camera) as the engine sees it (sprint PR C): frames the
/// capture delivered, frames replaced before upload, frames uploaded, the
/// camera frame on the View, and the frame synchroniser's repeats and skips
/// while it was on the View. `ageMs` is how long ago the newest frame
/// arrived, -1 before the first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveInputLine {
    pub source: String,
    pub frames_in: u64,
    pub frames_overwritten: u64,
    pub frames_uploaded: u64,
    pub drawn_seq: u64,
    pub repeats: u64,
    pub skips: u64,
    pub age_ms: f64,
    /// The source's audio input — a camera's mic (`NBE_MICS`), a guest's
    /// audio (PR D): whether one runs, frames it delivered, frames the graph
    /// found missing (silence), and backlog frames dropped.
    pub mic: bool,
    pub mic_frames_in: u64,
    pub mic_underrun_frames: u64,
    pub mic_trimmed_frames: u64,
    /// It gives no picture (v0.4.46 row 73), by the judgement that puts the
    /// slate up when it fills the View.
    #[serde(default)]
    pub lost: bool,
}

/// One open web page (v0.4.46 row 28), as its helper last told it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserLine {
    pub browser_id: String,
    /// `"opening"` until the helper first answers, `"open"`, or
    /// `"restarting"` while a helper that ended is started again (the layer
    /// holds the last picture meanwhile).
    pub state: String,
    /// Where the page is now: its links move it. Empty before the first page.
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    /// A clip in the page fills the picture.
    pub filled: bool,
    /// The page is shown without its background (v0.4.46 row 88).
    #[serde(default)]
    pub see_through: bool,
    /// The operator's window onto the page is showing.
    pub controls_shown: bool,
    /// Why the page did not open, in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Whether what the page plays is in the show while it is on the View
    /// (v0.4.46 row 45), one of [`Self::SOUNDS`]. Absent until the helper has
    /// said, and from one that cannot hear its page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// The page plays something now, in the show or not.
    #[serde(default)]
    pub playing: bool,
    /// How many times its helper has been started again.
    pub restarts: u64,
}

impl BrowserLine {
    /// `"heard"`; `"ask"`, when macOS has not been asked yet whether the
    /// helper may hear its page; `"refused"`, when it has said no.
    pub const SOUNDS: [&str; 3] = ["heard", "ask", "refused"];

    pub fn opening(browser_id: &str) -> Self {
        Self {
            browser_id: browser_id.to_string(),
            state: "opening".into(),
            loading: true,
            ..Self::default()
        }
    }
}

/// The Section 10.1 fields the render node owns (SPEC 10.1.1).
/// The master clock's state as the engine reports it (SPEC §11.4; on the
/// tick from v0.4.15 row 1). v1 implements STOPPED and RUNNING.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MasterClockState {
    Stopped,
    Running,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineTelemetry {
    /// `0` while the clock is STOPPED: `master_clock_state` tells the two
    /// apart (SPEC §10.1, v0.4.15 row 1).
    pub master_clock_frame: u64,
    /// The engine's own clock state (§11.4). Optional on read: an engine
    /// older than v0.4.15 sends none, and the control plane then falls back
    /// to its `showState`. This engine always sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master_clock_state: Option<MasterClockState>,
    pub dropped_frames_total: u64,
    pub render_gpu_time_ms: f64,
    pub decode_sessions: u32,
    pub vram_used_mib: f64,
    pub texture_cache_used_mib: f64,
    pub stream_buffer_ms: f64,
    /// The master frame the live stream's video PTS count from (its first
    /// video frame; PTS 0), while a stream session has one. The control
    /// plane times the live caption sidecar from it (SPEC §10.6, v0.4.42
    /// row 3). Absent with no stream session, and before its first frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_base_frame: Option<u64>,
    /// How far behind the audience the live stream runs, ms (spec v0.4.46
    /// row 14: its delay, set before it went live). Absent with no stream
    /// session or no delay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_delay_ms: Option<u64>,
    /// DUMPs the live stream has taken (spec v0.4.46 row 14). Absent with no
    /// delayed stream session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_dumps: Option<u64>,
    /// v0.4.46 row 15: a stopped delayed stream still sending its audience
    /// the end, ms until it closes. Absent when no drain runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_drain_left_ms: Option<u64>,
    /// v0.4.46 row 42: how each place the live stream goes to is doing, in
    /// the order given. Absent with no stream, and for one that was given an
    /// address of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stream_places: Vec<StreamPlaceLine>,
    pub record_space_mib: f64,
    pub master_clock_drift_ms: f64,
    pub fallback_active: bool,
    /// Who holds the slate (v0.4.46 row 73): `held` (the operator, or a file
    /// that is gone), `late` (this Mac fell behind), `draw` (the picture could
    /// not be drawn), `live:<source>` (a camera or a guest that fills the View
    /// is lost). Absent when nobody does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback_by: Vec<String>,
    pub degradation_rung: u32,
    /// The watchdog's fault counter (SPEC §10.3, v0.4.7): trips since the
    /// engine started. Additive and defaulted, `audioUnderrunsTotal`'s shape.
    #[serde(default)]
    pub watchdog_trips_total: u64,
    /// Watchdog recoveries: a tripped slate cleared after the on-time run
    /// (SPEC §10.3, v0.4.7). Trips − clears is 1 while the watchdog holds the
    /// slate.
    #[serde(default)]
    pub watchdog_clears_total: u64,
    /// The clip read-ahead's misses: clip frames the View drew held because
    /// they were not yet resident (SPEC §12.8.1 rule 4, §10.1, v0.4.8 row 12).
    /// Additive and defaulted, `watchdogTripsTotal`'s shape.
    #[serde(default)]
    pub read_ahead_misses_total: u64,
    /// Video assets that failed to decode at `show.load`, since the engine
    /// started (SPEC §10.1, v0.4.14 row 1). A failure a rundown Item uses is
    /// also an `itemEvent: decodeError`. Additive and defaulted,
    /// `readAheadMissesTotal`'s shape.
    #[serde(default)]
    pub decode_failures_total: u64,
    /// The subset no rundown Item uses: no Item will ever go ERROR for
    /// these, so this count is the only evidence they happened.
    #[serde(default)]
    pub unattributable_decode_failures_total: u64,
    /// The **effective** profile from the startup probe, capped by the
    /// manifest's requested profile (SPEC §10.1.1, §10.5). `None` before the
    /// probe has run — the control plane then reports the requested profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_profile: Option<QualityProfile>,
    /// Audio callbacks the engine could not fill in time (SPEC §8.10). The
    /// audio equivalent of `dropped_frames_total`.
    #[serde(default)]
    pub audio_underruns_total: u64,
    /// Measured audio-to-master-clock drift in milliseconds (SPEC §8.9).
    #[serde(default)]
    pub audio_drift_ms: f64,
    /// Per-bus peak level in dBFS, so an operator can see which bus is hot
    /// without opening a meter bridge (SPEC §10.1).
    #[serde(default)]
    pub bus_peak_dbfs: std::collections::BTreeMap<String, f64>,
    /// Which frame path the record tap is using — `"zeroCopy"` or
    /// `"cpuReadback"` — and why it was chosen.
    ///
    /// ZERO-COPY Phase 2. Which path is live is **operational state**, not an
    /// implementation detail: SPEC §0.1 assumption 24 forbids CPU readback for
    /// outputs, v0.4.2 grants recording one scoped allowance, and an operator
    /// who cannot see which path is running cannot tell a machine that chose
    /// zero-copy from one that silently fell back to the allowance. Additive and
    /// optional; `None` before a record take has selected a path.
    ///
    /// **§10.1 fields, RATIFIED as v0.4.4 on 2026-09-21** — the same shape
    /// `intentSource` took before v0.4.1 ratified it. Superseded status kept
    /// per §2c: recorded as a wire-addition candidate, unratified, from
    /// ZERO-COPY Phase 2 until the migration made the mechanism run.
    ///
    /// **Always emitted, stubbed `"none"` before any take has selected a path.**
    /// It shipped `Option` + `skip_serializing_if` in Phase 2, absent until
    /// selection, on the reasoning that absence meant "no take yet". §10.1.1
    /// forbids that: *"The emitted field shape is always complete. A telemetry
    /// consumer MUST never see a missing field, whatever the engine's state — an
    /// absent field and a stubbed field are different failures and only one of
    /// them is diagnosable."* The distinction Phase 2 wanted survives as
    /// `"none"` against `"cpuReadback"`, which is strictly more diagnosable than
    /// a key that is not there.
    #[serde(default = "tap_none")]
    pub record_tap_path: String,
    #[serde(default = "tap_none")]
    pub record_tap_reason: String,
    /// The stream transport's own state — `"live"`, `"reconnecting"` or
    /// `"closed"` — so a redial is visible on the wire (SPEC §10.1, **ratified
    /// in v0.4.6**).
    ///
    /// Distinct from `streamState`, which is the control plane's and "as
    /// commanded": that one stays `live` through a redial by design (§9.5 —
    /// local playout never follows the socket), so before this field no
    /// telemetry consumer could see the redial at all. This one says what the
    /// socket is doing.
    ///
    /// **Always emitted, stubbed `"none"` before any stream has started** —
    /// the `record_tap_path` precedent (§10.1.1). `"none"` is not a transport
    /// state, so an engine that never streamed stays distinguishable from one
    /// whose transport closed. After a stream stops it reads `"closed"`.
    #[serde(default = "tap_none")]
    pub stream_transport_state: String,
    /// The take: running, failed on its own, or none ([`RecordTakeLine`]).
    /// Always emitted, stubbed `"none"` with no take running (§10.1.1).
    #[serde(default = "RecordTakeLine::none")]
    pub record_take: RecordTakeLine,
    /// The output device carrying program audio (the device-audio design
    /// record, D5 and D6). Always emitted, stubbed `"none"` before the audio
    /// driver reports: §10.1.1's rule, `record_tap_path`'s precedent.
    #[serde(default = "AudioDeviceLine::none")]
    pub audio_device: AudioDeviceLine,
    /// The master limiter's ceiling in force, value and source (D5's
    /// amendment). Always emitted: before any `show.load` it reads SPEC §8.2's
    /// default, which is what the graph runs.
    #[serde(default = "LimiterCeilingLine::default_ceiling")]
    pub audio_limiter_ceiling: LimiterCeilingLine,
    /// What is on air above the program picture ([`OverlayStateLine`]).
    #[serde(default)]
    pub overlay_state: OverlayStateLine,
    /// Live inputs (cameras), one line each; empty when none run.
    #[serde(default)]
    pub live_inputs: Vec<LiveInputLine>,
    /// The open web pages (v0.4.46 row 28), one line each; empty with none.
    /// Defaulted on read, so an older engine's tick still parses.
    #[serde(default)]
    pub browsers: Vec<BrowserLine>,
    /// The soundboard voices playing now, oldest first; empty when none
    /// play (SPEC §10.1, the user's ruling of 2026-12-04: "sound playing"
    /// state for the board). Always emitted (§10.1.1); an empty list is the
    /// stub. Defaulted on read, so an older engine's tick still parses.
    #[serde(default)]
    pub soundboard_voices: Vec<SoundboardVoiceLine>,
    /// The engine process's CPU over the last tick window, percent of one
    /// core (every thread summed, so 200 is two cores busy). SPEC v0.4.26
    /// row 1, for the operator's health panel. Always emitted (§10.1.1);
    /// `NO_MEASUREMENT` (-1) on the first tick, before a window exists, and
    /// on read from an older engine.
    #[serde(default = "no_measurement")]
    pub engine_cpu_percent: f64,
    /// Each frame's timed work (the draw, the record handoff, the stream's
    /// send) over the frames since the last tick, in ms: the slowest, and the
    /// mean. Against the frame budget (1000 / house rate), how close the
    /// engine runs to dropping. Wall time, not GPU occupancy. -1 with no
    /// frame in the window.
    #[serde(default = "no_measurement")]
    pub frame_work_ms_max: f64,
    #[serde(default = "no_measurement")]
    pub frame_work_ms_mean: f64,
    /// The GPU the engine renders on (SPEC v0.4.27 row 1). Always emitted;
    /// `None` only on read from an older engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<GpuLine>,
    /// The program's loudness per ITU-R BS.1770-4, read on what leaves the
    /// master limiter (SPEC v0.4.28 row 1; §8.2 #3, U7's meter), in LUFS:
    /// the last 400 ms, the last 3 s, and gated since `show.load` or the
    /// last `record.start`. `NO_MEASUREMENT` (-1) until a window is full or
    /// a block passes the gate; silence reads -70 (the absolute gate).
    #[serde(default = "no_measurement")]
    pub program_momentary_lufs: f64,
    #[serde(default = "no_measurement")]
    pub program_short_term_lufs: f64,
    #[serde(default = "no_measurement")]
    pub program_integrated_lufs: f64,
    /// The program's highest true peak (BS.1770-4 Annex 2) since the last
    /// tick, in dBTP (§8.2 #4); -120 for silence, -1 before the first block.
    #[serde(default = "no_measurement")]
    pub program_true_peak_dbtp: f64,
    /// The master compressor in force ([`CompressorLine`]). Always emitted;
    /// defaulted to the bypass on read from an older engine.
    #[serde(default = "CompressorLine::none")]
    pub audio_compressor: CompressorLine,
    /// The master compressor's most gain reduction since the last tick, dB
    /// (0 with none; held when no audio block rendered since).
    #[serde(default)]
    pub master_compressor_gr_db: f64,
    /// The master spectrum (v0.4.35): the last second's level in each ISO 266
    /// third-octave band, 25 Hz to 20 kHz (30), dB re a full-scale sine,
    /// floored at -120. Absent while the analyzer is off (its default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master_spectrum_db: Option<Vec<f64>>,
    /// The master auto-level ([`AutoLevelLine`]). Always emitted; defaulted
    /// to off on read from an older engine.
    #[serde(default = "AutoLevelLine::none")]
    pub audio_auto_level: AutoLevelLine,
    /// Music under a voice ([`UnderVoiceLine`]). Always emitted; off on read
    /// from an older engine.
    #[serde(default)]
    pub audio_under_voice: UnderVoiceLine,
    /// v0.4.39: this report's short-term reading counts for the loudness
    /// alerts (it exists and is over −70 LUFS). The same decision as
    /// [`Self::autolevel_may_act`]; false from an older engine.
    #[serde(default)]
    pub alert_counts_reading: bool,
    /// v0.4.39: the auto-level may move on this reading (the alerts' gate,
    /// and within 20 LU of the target).
    #[serde(default)]
    pub autolevel_may_act: bool,
    /// v0.4.39 row 4: whether the item on the View plays audio of its own (a
    /// clip or loop with a track, a camera's mic, an unmuted guest). Absent
    /// with nothing on the View, and from an older engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_item_has_audio: Option<bool>,
    /// v0.4.46 row 38: true while the item on the View has the show's
    /// microphone off, as the show is written. Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mic_closed: Option<bool>,
}

/// "No measurement exists" for a measured §10.1 field (v0.4.26): the
/// `streamBufferMs` sentinel's value and meaning, distinguishable from an
/// honest 0.
pub const NO_MEASUREMENT: f64 = -1.0;

fn no_measurement() -> f64 {
    NO_MEASUREMENT
}

/// One soundboard voice playing now: which trigger, which asset, how far in.
/// (No "stopping" flag: a stop's 10 ms ramp ends the voice inside the block
/// it lands in, so no tick could ever show one.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundboardVoiceLine {
    /// The trigger's playback id (the `soundboard.play` it came from).
    pub playback_id: u64,
    pub asset_id: String,
    /// Milliseconds played, and the asset's length.
    pub elapsed_ms: u64,
    pub duration_ms: u64,
}

/// The GPU the engine renders on (SPEC v0.4.27 row 1, the GPU investigation
/// of 2026-12-05): the operator's setting and what it got. On a dual-GPU Mac
/// the two can differ only when the asked-for kind is absent (then `kind`
/// says what was used instead).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuLine {
    /// `"discrete"`, `"integrated"` or `"auto"` (wgpu's own default).
    pub setting: String,
    /// Where the setting came from: `"NBE_GPU"`, `"WGPU_POWER_PREF"`, or
    /// `"default"` (an unrecognized `NBE_GPU` also reads `"default"`, and
    /// the engine logs the value it refused).
    pub source: String,
    /// The adapter's name; `"none"` before the GPU is up.
    pub adapter: String,
    /// `"discrete"`, `"integrated"`, `"virtual"`, `"cpu"`, `"other"`;
    /// `"none"` before the GPU is up.
    pub kind: String,
}

impl GpuLine {
    /// Before the render loop has opened a device.
    pub fn none(setting: &str, source: &str) -> Self {
        Self {
            setting: setting.into(),
            source: source.into(),
            adapter: "none".into(),
            kind: "none".into(),
        }
    }
}

/// SPEC §10.5 quality profiles, in ascending capability order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QualityProfile {
    Potato,
    Consumer,
    Pro,
    Reference,
}

impl QualityProfile {
    /// Every profile, ascending. Audited against the manifest schema enum.
    pub const ALL: &'static [QualityProfile] = &[
        QualityProfile::Potato,
        QualityProfile::Consumer,
        QualityProfile::Pro,
        QualityProfile::Reference,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            QualityProfile::Potato => "potato",
            QualityProfile::Consumer => "consumer",
            QualityProfile::Pro => "pro",
            QualityProfile::Reference => "reference",
        }
    }

    /// The effective profile never exceeds what the show requested
    /// (SPEC §10.1.1): fast hardware does not promote a `consumer` show.
    pub fn capped_by(self, requested: QualityProfile) -> QualityProfile {
        self.min(requested)
    }
}

/// Why the engine is asking for a snapshot (SPEC 5.9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResyncReason {
    SeqGap,
    Reconnect,
    Internal,
}

/// Review4 step 8 (#126): the `detail` prefix of an `itemEvent decodeError`
/// for a clip that stopped decoding mid-play, after the engine's retries,
/// with the View holding its last frame. The control plane reads this exact
/// prefix to mark the item ERROR without the fallback (TypeScript's
/// `HELD_DETAIL_PREFIX`, pinned equal by the mirror audit).
pub const HELD_DETAIL_PREFIX: &str = "held:";

/// One rundown item in `show.getState`'s reply (§5), as the control plane
/// builds it (`showStateView` in `state.ts`). Mirrored here so a field added
/// on one side and not the other fails `mirror.rs`. Every field is on the
/// wire: an absent value is `null`, never a missing key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowStateItem {
    pub id: String,
    pub kind: String,
    pub duration_frames: Option<u64>,
    /// A live item's planned length in house frames, for the board's timing
    /// lane (v0.4.46 row 21); `null` without one. It never ends the item.
    /// Defaulted on read: an older control plane's item has none.
    #[serde(default)]
    pub planned_frames: Option<u64>,
    pub auto_follow: bool,
    /// §17.1: READY, ARMED, LIVE, PLAYING, DONE, MISSING, ERROR.
    pub state: String,
    /// The engine's words (they begin [`HELD_DETAIL_PREFIX`]) for a clip that
    /// failed on air and is held, the View keeping its last frame; `null`
    /// otherwise. Additive: an older reader ignores it.
    pub held_failure: Option<String>,
    /// The scene the item plays, by its id; `null` for an item without one
    /// (SPEC v0.4.25 row 1, board v2). Defaulted on read: an older control
    /// plane's item has none.
    #[serde(default)]
    pub scene_ref: Option<String>,
    /// The item plays a clip that runs once through, so on the Preview it
    /// waits on its first frame until `preview.play` (v0.4.46 row 4).
    /// Defaulted on read: an older control plane's item has none.
    #[serde(default)]
    pub clip: bool,
    /// The transition preset the scene comes on air by when no switch is
    /// pressed for it (v0.4.46 row 10); `null` without one. Defaulted on
    /// read: an older control plane's item has none.
    #[serde(default)]
    pub transition_in: Option<String>,
    /// Pair presets: the on-air item's id to a preset's id; wins over
    /// `transition_in` (v0.4.46 row 10); `null` without any. Defaulted on
    /// read.
    #[serde(default)]
    pub transition_from: Option<std::collections::BTreeMap<String, String>>,
    /// Left out of the show for now by the operator: it keeps its place and
    /// nothing goes on to it by itself (v0.4.46 row 30). Defaulted on read.
    #[serde(default)]
    pub skipped: bool,
    /// Put in the show by the operator, not by the package (v0.4.46 row 30).
    /// Defaulted on read.
    #[serde(default)]
    pub added: bool,
    /// The graphics that come in with it and go with it (v0.4.46 row 34).
    /// Defaulted on read.
    #[serde(default)]
    pub graphics: Vec<ShowStateItemGraphic>,
    /// The file put into the running show that it plays (v0.4.46 row 36);
    /// `null` for the package's own. Defaulted on read.
    #[serde(default)]
    pub media: Option<ShowStateItemMedia>,
}

/// A file put into the show, as its item says it: what the operator calls it,
/// its name in the show's media folder, and how far it has come.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowStateItemMedia {
    pub name: String,
    pub file: String,
    pub state: MediaState,
    pub reason: Option<String>,
}

/// A graphic of one item's own (v0.4.46 row 34): the words in a template's
/// fields, and the seconds it stays; `null` for as long as the item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowStateItemGraphic {
    pub template_id: String,
    pub fields: serde_json::Map<String, serde_json::Value>,
    pub seconds: Option<f64>,
}

/// Item lifecycle events only the engine can observe (SPEC 5.9.3). Without
/// these, the `PLAYING -> DONE` and `-> MISSING`/`ERROR` rows of Section 17.3
/// are unreachable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemEvent {
    End,
    DecodeError,
    DeviceLoss,
    Missing,
}

/// Which way a bus level crossed its threshold (`audioLevelCrossing`,
/// SPEC v0.4.7 candidate B1). Wire tokens `rising` / `falling`; mirrors
/// `nbe_core::automation::CrossingDirection`, which reads the same tokens from
/// a rule's params.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CrossingDirection {
    Rising,
    Falling,
}

/// Review4 step 7a (the user's ruling of 2026-11-16 23:45): what a render
/// node holds, sent as the first frame on every connection, before anything
/// else. A restarted control plane adopts from it (step 7b); any control
/// plane tells an engine restart from a reconnect by `engine_instance_id`
/// (review4 case E). A fact the engine does not hold is `null`, never a
/// placeholder. Mirrored by TypeScript's `EngineHelloFrameSchema`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineHello {
    /// Fixed for the life of the engine process; a new one means a new
    /// process (a restart), the same one a reconnect.
    pub engine_instance_id: String,
    /// Unix milliseconds at the process's start.
    pub started_at_ms: f64,
    /// The master clock is running.
    pub show_running: bool,
    /// `null` while the clock has never started.
    pub master_frame: Option<u64>,
    pub last_applied_state_version: u64,
    /// The load the engine applied (§5.9.4's load identity), `null` with none.
    pub package: Option<HelloPackage>,
    pub view_item: Option<String>,
    /// `null` exactly when `view_item` is.
    pub view_item_start_frame: Option<u64>,
    pub preview_item: Option<String>,
    /// On air, sorted.
    pub visible_overlays: Vec<String>,
    pub fallback_active: bool,
    pub recording: bool,
    /// The telemetry tick's token (§10.1, v0.4.6), including `"none"`.
    pub stream_transport_state: String,
}

/// `engineHello`'s package: the load identity §5.9.4's resync compares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloPackage {
    pub path: String,
    pub load_state_version: u64,
}

/// Render node → control plane (SPEC 5.9.3). Accepted only from `render`-role
/// sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum EngineFrame {
    #[serde(rename = "engineTelemetry")]
    EngineTelemetry {
        v: String,
        ts: f64,
        /// Boxed: the tick is by far the largest frame (the device-audio
        /// record's device line and ceiling took it past clippy's
        /// `large_enum_variant`), and every other frame would otherwise carry
        /// its size. The wire is unchanged: `flatten` sees through the box.
        #[serde(flatten)]
        fields: Box<EngineTelemetry>,
    },
    #[serde(rename = "appliedStateVersion")]
    AppliedStateVersion {
        v: String,
        #[serde(rename = "stateVersion")]
        state_version: u64,
    },
    #[serde(rename = "itemEvent")]
    ItemEvent {
        v: String,
        #[serde(rename = "itemRef")]
        item_ref: String,
        event: ItemEvent,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    #[serde(rename = "resyncRequest")]
    ResyncRequest { v: String, reason: ResyncReason },
    /// A directive the engine refused (the user's ruling of 2026-12-02: the
    /// refusal's reason goes back to the control plane, logged there and shown
    /// in the shell). Before, a refused directive sent nothing: the control
    /// plane saw only a missing `appliedStateVersion`. No ack follows this: the
    /// engine's state did not change. A control plane that predates this
    /// frame answers it with an `invalid envelope` error, which the engine
    /// logs and ignores; the connection stands.
    #[serde(rename = "directiveRefused")]
    DirectiveRefused {
        v: String,
        /// The refused directive's stateVersion.
        #[serde(rename = "stateVersion")]
        state_version: u64,
        command: String,
        /// The error token (`E_DISK`, `E_FORBIDDEN_STATE`, ...).
        code: String,
        /// The engine's words for why, the token not repeated.
        reason: String,
    },
    /// Review4 step 7a: first on every connection (`EngineHello`).
    #[serde(rename = "engineHello")]
    EngineHello {
        v: String,
        #[serde(flatten)]
        fields: Box<EngineHello>,
    },
    /// A bus level crossed an `audioLevel` rule's threshold (SPEC v0.4.7,
    /// candidate B1 — ratified by the user's merge of Prompt 11's PR, never
    /// inside it). The crossing is computed in the engine, on the audio block
    /// (one block per house frame), because only the engine sees levels at
    /// that cadence: the §10.1 tick carries `busPeakDbfs` once a second,
    /// which cannot meet AC-25 #1's one frame. The control plane's evaluator
    /// matches the crossing to its rules — one evaluator, the `itemEvent`
    /// precedent.
    #[serde(rename = "audioLevelCrossing")]
    AudioLevelCrossing {
        v: String,
        /// Unix milliseconds, fractional, read when the crossing was computed
        /// on its block — `engineTelemetry`'s `ts`, at sub-millisecond
        /// resolution. The start of AC-25 #1's end-to-end measurement; the
        /// control plane's `observedAt` is on its own monotonic clock, so
        /// only a wall-clock stamp crosses the process boundary.
        ts: f64,
        /// The bus, named as `busPeakDbfs` names it.
        bus: String,
        #[serde(rename = "thresholdDbfs")]
        threshold_dbfs: f64,
        direction: CrossingDirection,
        /// The block's measured peak that crossed (never below the -120 dBFS
        /// meter floor, so always finite on the wire).
        #[serde(rename = "levelDbfs")]
        level_dbfs: f64,
        /// The master frame of the block in which it crossed.
        #[serde(rename = "masterFrame")]
        master_frame: u64,
    },
    /// Every bus's peak since the last of these, ten times a second (v0.4.46
    /// row 26): what a meter moves with. The tick's `busPeakDbfs` covers a
    /// whole second, so a light driven by it steps once a second, behind the
    /// voice it stands for. It is a picture of the moment and nothing else:
    /// the control plane hands it on and keeps none of it.
    #[serde(rename = "audioLevels")]
    AudioLevels {
        v: String,
        /// Named as in the tick, in dBFS, to a tenth.
        #[serde(rename = "busPeakDbfs")]
        bus_peak_dbfs: std::collections::BTreeMap<String, f64>,
        /// The tick's `masterSpectrumDb` over the newest 171 ms; absent
        /// while the analyzer is off.
        #[serde(
            rename = "masterSpectrumDb",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        master_spectrum_db: Option<Vec<f64>>,
    },
    /// Every file put into the running show, and how far each has come (SPEC
    /// v0.4.46 row 36): sent whole at every change, and after every resync. A
    /// file has a place in the show from the moment it is given one, and no
    /// picture until it is `ready`.
    #[serde(rename = "media")]
    Media { v: String, media: Vec<MediaReport> },
    /// The cameras and microphones connected to the render node, and what
    /// each of the show's inputs has of them (SPEC v0.4.46 row 39): sent
    /// whole at every change, and after every resync.
    #[serde(rename = "devices")]
    Devices {
        v: String,
        cameras: Vec<InputDevice>,
        microphones: Vec<InputDevice>,
        inputs: Vec<InputReport>,
        webcam: WebcamReport,
    },
    /// Where each slideshow is that is on the View or in the Preview (SPEC
    /// v0.4.46 row 62): sent whole at every change, and after every resync.
    #[serde(rename = "slides")]
    Slides {
        v: String,
        slides: Vec<SlidesReport>,
    },
    /// Every clip on the View that ends (SPEC v0.4.46 row 84): sent whole at
    /// every change, and after every resync.
    #[serde(rename = "clips")]
    Clips { v: String, clips: Vec<ClipReport> },
    /// What was said into the microphone since the last one (SPEC v0.4.46 row
    /// 85), and how it is with what writes it down: `off`, `missing`,
    /// `starting`, `on` or `stopped`.
    #[serde(rename = "heard")]
    Heard {
        v: String,
        hears: String,
        words: Vec<HeardWord>,
        /// Whoever spoke has stopped for a moment.
        pause: bool,
    },
}

/// One word, and when it was said, in master frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeardWord {
    pub word: String,
    pub frame: u64,
    pub frames: u64,
}

/// Since when a clip plays, and for how long (§12.8.2), in
/// [`EngineFrame::Clips`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipReport {
    /// The scene it is of; none for an overlay's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<String>,
    pub element_id: String,
    /// The master frame that shows its first picture.
    pub since_frame: u64,
    /// How many frames of the house it lasts.
    pub frames: u64,
}

/// Which picture of a slideshow is there (§7.17), in [`EngineFrame::Slides`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlidesReport {
    /// `view` or `preview`.
    pub on: String,
    /// The scene it is of; none for an overlay's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<String>,
    pub element_id: String,
    /// None when it is over, or has no picture there is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
}

/// A camera or a microphone, by the name macOS gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputDevice {
    /// The same one after it was unplugged, and after a restart.
    pub id: String,
    pub name: String,
}

/// How an input of the show stands with its device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputState {
    /// Being opened. What the input had before stays on until it is.
    Opening,
    On,
    /// Not connected; taken up again when it is.
    Unplugged,
    /// It would not start: `reason` says why. What the input had stays on.
    Failed,
    /// The operator wants none.
    Off,
}

/// One input of [`EngineFrame::Devices`]: `mic`, or `camera:<cameraId>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputReport {
    pub input: String,
    /// The device it has, or is to have; absent for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// That device's name, if it was ever connected in this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub state: InputState,
    /// Whether a device gives it a picture or a sound now: this one, or the one
    /// before, which stays until this one is there.
    pub runs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// How the show stands as a camera of this Mac (`webcam.set`, v0.4.46 row 51).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebcamState {
    #[default]
    Off,
    /// Turned on; the camera has had no picture yet.
    Opening,
    /// Other programs show it.
    On,
    /// This Mac has no camera to show it with; it is waited for.
    Missing,
    /// `reason` says why not; it is tried again.
    Failed,
}

/// The same, in [`EngineFrame::Devices`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WebcamReport {
    pub state: WebcamState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// One place the live stream goes to (`streamPlaces`, v0.4.46 row 42).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamPlaceLine {
    pub id: String,
    /// `live`, `reconnecting` or `closed`: this place's own connection.
    pub state: String,
    /// What was last wrong, until it has had the stream for a while:
    /// `unreachable`, `refused` (it answered, and did not take the stream) or
    /// `lost`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<String>,
    /// Pictures it had no room for while it was live.
    #[serde(default)]
    pub dropped: u64,
}

/// What the operator set of an input (`input.set`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InputSetting {
    /// A device's id, `auto` for the one macOS would give, `none` for no
    /// microphone. Absent: as the node was started (`NBE_CAMERAS`,
    /// `NBE_MICS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The camera's picture left to right as in a mirror.
    #[serde(default)]
    pub mirror: bool,
    /// How the microphone sounds (v0.4.46 row 56). A key left out is as it
    /// comes.
    #[serde(flatten)]
    pub sound: VoiceSound,
}

/// How the show's microphone sounds (v0.4.46 row 56): by default as it comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VoiceSound {
    /// The hiss, a fan and the like are taken out of it.
    #[serde(
        rename = "hissOff",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub hiss_off: bool,
    #[serde(default, skip_serializing_if = "Tone::is_natural")]
    pub tone: Tone,
    /// Its loud and its quiet words are brought together.
    #[serde(default, skip_serializing_if = "Even::is_off")]
    pub even: Even,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    #[default]
    Natural,
    Clear,
    Warm,
}

impl Tone {
    fn is_natural(&self) -> bool {
        *self == Self::Natural
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Even {
    #[default]
    Off,
    Gentle,
    Firm,
}

impl Even {
    fn is_off(&self) -> bool {
        *self == Self::Off
    }
}

/// How far one file has come on its way into the show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaState {
    /// Being read, decoded and put on the graphics card.
    Loading,
    /// It draws and sounds the moment it is taken.
    Ready,
    /// It will not: `reason` says why.
    Failed,
}

/// Where a picture lies in the View, as an element's `transform` says it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MediaBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// What there is to choose of a chart: its lines, and the cases each of them
/// has, when there is more than one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartFacts {
    pub title: String,
    pub lines: Vec<ChartLine>,
    pub cases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartLine {
    pub id: String,
    pub name: String,
}

/// One file of [`EngineFrame::Media`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaReport {
    pub id: String,
    pub state: MediaState,
    /// Once ready: its picture whole, as large as it fits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<MediaBox>,
    /// A clip's length in house frames; a still has none.
    #[serde(
        rename = "durationFrames",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub duration_frames: Option<u64>,
    #[serde(rename = "hasAudio")]
    pub has_audio: bool,
    /// Of a chart, once ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<ChartFacts>,
    /// Why it failed, for the operator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl EngineFrame {
    /// Every frame kind, for the enum audit.
    pub const KINDS: &'static [&'static str] = &[
        "engineTelemetry",
        "appliedStateVersion",
        "itemEvent",
        "resyncRequest",
        "audioLevelCrossing",
        "engineHello",
        "directiveRefused",
        "audioLevels",
        "media",
        "devices",
    ];
}
