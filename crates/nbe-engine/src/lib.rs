//! nbe-engine: wgpu compositor, audio graph, and master clock (SPEC 6, 7, 10).
//!
//! Prompt 03 scope: render-node command bridge — the WebSocket client to the
//! control plane, the master clock, the directive handler, telemetry out, and
//! the watchdog skeleton. No GPU work until Prompt 04.

pub mod analyzer;
pub mod audio;
pub mod audio_clock;
pub mod audio_control;
#[cfg(target_os = "macos")]
pub mod audio_device;
pub mod audio_driver;
pub mod audio_ring;
pub mod autolevel;
pub mod awake;
pub mod belt;
pub mod channel;
pub mod chart;
pub mod clips;
pub mod clock;
pub mod compressor;
pub mod devices;
/// Hardware decode lives in its own crate so `nbe-preflight` can use it
/// without pulling in wgpu. Re-exported here so engine paths read the same.
pub use nbe_decode as decode;
pub mod directive;
pub mod effects;
/// Hardware H.264 encode lives in `nbe-decode` (the `unsafe` crate); the
/// session surface is re-exported through `encode` (WU2).
pub mod encode;
pub mod entrance;
pub mod frame;
pub mod gpu;
pub mod graphics;
pub mod guest;
pub mod hear;
pub mod key;
pub mod limiter;
pub mod live;
pub mod lock;
pub mod loudness;
pub mod media;
pub mod page;
/// SPEC §12.5's budget decision lives in `nbe-core` so preflight and the
/// engine cannot disagree about it. Re-exported here for callers.
pub use nbe_core::loop_cache;
pub mod read_ahead;
pub mod record;
pub mod render;
pub mod scene;
pub mod slides;
pub mod state;
pub mod stood_still;
pub mod telemetry;
pub mod text;
pub mod text_prep;
pub mod thumbs;
pub mod tick;
pub mod under_voice;
pub mod video;
pub mod voice;
pub mod voice_card;
pub mod voice_sound;
pub mod watchdog;
pub mod webcam;
