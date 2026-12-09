//! The Preview publish (SPEC §9.6.4, AC-20; v0.4.42 row 6; build order B3b).
//!
//! `/nbe/v0.3/whep/preview` needs a Preview feed on the local media server,
//! and the Preview had none: the board's Preview is §5.8's thumbnail
//! exception, loopback pixels, never video. With `NBE_PREVIEW_PUBLISH`
//! naming an `rtmp://` target on this machine, the engine opens one
//! video-only [`StreamSession`] at start and holds it for its lifetime: the
//! Preview bus, drawn into the session's own pool surfaces (960x540, the
//! Preview's size), encoded on the stream thread at a monitor's 2.5 Mbps and
//! published over RTMP. The render loop's share is the stream's: a surface
//! retarget before the draw and one bounded `try_send` after it.
//!
//! - Off unless the variable is set. A target that is not `rtmp://` on
//!   loopback is refused at start, by name: the Preview leaves this machine
//!   only through the control plane's token check (`/nbe/v0.3/whep/preview`).
//! - No zero-copy chain or no hardware encoder: refused at start, by name; the
//!   engine runs on without it.
//! - It follows the Preview's own rate: every frame at rung 0, every other
//!   from rung 1 (a frame the Preview did not draw is counted `NoDraw`, never
//!   encoded twice). `stream.start`/`stream.stop` and `show.stop` never touch
//!   it.

use crate::lock::LockExt;
use std::sync::Arc;

use crate::record::rtmp::parse_rtmp_url;
use crate::record::stream::{probe_preview_pool, StreamParams, StreamSession};
use crate::render::{PREVIEW_H, PREVIEW_W};
use crate::state::EngineState;

/// The variable naming the Preview publish's target.
pub const PREVIEW_PUBLISH_ENV: &str = "NBE_PREVIEW_PUBLISH";

/// Why the Preview publish did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewPublishError {
    /// Not an `rtmp://` URL, or not on this machine.
    Target(String),
    /// No zero-copy chain (the Preview cannot be shared with the encoder).
    NoChain,
    /// No hardware H.264 encoder.
    NoEncoder,
}

impl std::fmt::Display for PreviewPublishError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Target(why) => write!(f, "{PREVIEW_PUBLISH_ENV}: {why}"),
            Self::NoChain => write!(
                f,
                "{PREVIEW_PUBLISH_ENV}: no zero-copy chain; the Preview is not published"
            ),
            Self::NoEncoder => write!(
                f,
                "{PREVIEW_PUBLISH_ENV}: no hardware H.264 encoder; the Preview is not published"
            ),
        }
    }
}

/// The target, checked: `rtmp://` (never `rtmps://`) to a loopback host.
pub fn check_target(url: &str) -> Result<(), PreviewPublishError> {
    let parsed = parse_rtmp_url(url).map_err(|e| PreviewPublishError::Target(e.to_string()))?;
    if parsed.tls {
        return Err(PreviewPublishError::Target(
            "the Preview publishes to this machine's media server over rtmp://, not rtmps://"
                .into(),
        ));
    }
    let loopback = parsed.host == "localhost"
        || parsed
            .host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if !loopback {
        return Err(PreviewPublishError::Target(format!(
            "{} is not this machine: the Preview publishes to the local media server only",
            parsed.host
        )));
    }
    Ok(())
}

/// Open the Preview publish on `url` and hold it in `state`. Needs the
/// render device (call after the render loop is built).
pub fn open(state: &EngineState, url: &str, house_rate: u32) -> Result<(), PreviewPublishError> {
    check_target(url)?;
    let pool = probe_preview_pool(&state.render_device()).ok_or(PreviewPublishError::NoChain)?;
    if !crate::record::session::encoder_available() {
        return Err(PreviewPublishError::NoEncoder);
    }
    let selection = crate::record::tap_path::select_with_override(
        true,
        PREVIEW_H,
        crate::record::tap_path::Consumer::Stream,
        None,
    );
    let params = StreamParams::preview(PREVIEW_W, PREVIEW_H, house_rate);
    let mut session =
        StreamSession::open(url, selection, params, state.skipped_preview_frames.clone());
    session.set_surface_pool(Arc::new(pool));
    *state.preview_publish.locked() = Some(session);
    tracing::warn!(
        target = %url,
        width = PREVIEW_W,
        height = PREVIEW_H,
        bitrate_bps = params.video_bitrate_bps,
        "preview publish ON ({PREVIEW_PUBLISH_ENV}): the Preview, video only, to the local media server"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_target_is_rtmp_on_this_machine() {
        assert_eq!(check_target("rtmp://127.0.0.1:19350/nbe/preview"), Ok(()));
        assert_eq!(check_target("rtmp://localhost/nbe/preview"), Ok(()));
        for bad in [
            "rtmps://127.0.0.1/nbe/preview",
            "rtmp://192.168.1.10/nbe/preview",
            "rtmp://example.com/live/key",
            "http://127.0.0.1/nbe/preview",
            "",
        ] {
            assert!(check_target(bad).is_err(), "{bad}");
        }
    }
}
