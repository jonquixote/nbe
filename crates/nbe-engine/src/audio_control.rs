//! Audio intents: the bridge from the directive path to the audio graph
//! (Prompt 06 Step 2).
//!
//! The directive thread parses a frame into one of these and publishes it. The
//! owner of the graph applies them. Nothing here touches the graph, and nothing
//! here allocates on the audio thread's side of the boundary — SPEC §8.9's
//! rule is that control crosses as data, not as a call.

use crate::audio::{db_to_linear, AudioGraph, BusId, DEFAULT_RAMP_MS};
use crate::directive::DirectiveError;
use crate::lock::LockExt;
use nbe_protocol::DirectiveFrame;

/// A live audio input, a guest's or the show's microphone, compared by
/// identity (PR D).
#[derive(Debug, Clone)]
pub struct AudioInput(pub std::sync::Arc<crate::live::LiveAudio>);
impl PartialEq for AudioInput {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

/// A guest's return feed's producer end, handed to the graph once (PR D).
#[derive(Clone)]
pub struct GuestReturnFeed(
    pub std::sync::Arc<std::sync::Mutex<Option<crate::audio_ring::RingProducer>>>,
);
impl std::fmt::Debug for GuestReturnFeed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GuestReturnFeed")
    }
}
impl PartialEq for GuestReturnFeed {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Where a guest's voice is written down as it comes in (v0.4.46 row 94).
#[derive(Clone)]
pub struct GuestTap(pub std::sync::Arc<crate::record::AudioTap>);
impl std::fmt::Debug for GuestTap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GuestTap")
    }
}
impl PartialEq for GuestTap {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

/// One audio intent, parsed from a Section 16.8 directive.
#[derive(Debug, Clone, PartialEq)]
pub enum AudioCommand {
    Play {
        asset_id: String,
        gain_db: f32,
    },
    /// A sting's own audio (v0.4.43 row 2): its clip's track, on the sfx bus
    /// at unity, its first sample on master frame `t0`, the sting's first
    /// frame. A voice like a soundboard stab's: a later take does not stop it.
    StingAudio {
        asset_id: String,
        t0: u64,
    },
    Stop {
        playback_id: Option<u64>,
        asset_id: Option<String>,
    },
    StopAll,
    BusSet {
        bus: String,
        guest_id: Option<String>,
        gain_db: Option<f32>,
        muted: Option<bool>,
    },
    Duck {
        enabled: bool,
        depth_db: Option<f32>,
        attack_ms: Option<f32>,
        release_ms: Option<f32>,
    },
    /// Music goes down by itself while somebody speaks (v0.4.46 row 55), so
    /// far, in dB; 0 never.
    UnderVoice {
        depth_db: f32,
    },
    GuestMute {
        guest_id: String,
        muted: bool,
    },
    /// The library's level in the item on the View changed (v0.4.46 row
    /// 16): its own `gain_db`, or `None` for the operator's, heard now over
    /// a fader's ramp. A change for an item not on air waits for its take
    /// ([`AudioCommand::TakeItem`]'s `library_db`).
    LibraryLevelNow {
        gain_db: Option<f32>,
    },
    /// Talkback (v0.4.46 row 11): the mic talks to `guest_id`, or to every
    /// guest when none is named (`on`), or goes back to the program.
    Talkback {
        on: bool,
        guest_id: Option<String>,
    },
    /// The master limiter's ceiling for the loaded show (SPEC §8.2's note):
    /// its `truePeakDbtp`, or the spec default when it declares none.
    SetLimiterCeiling {
        dbtp: f64,
        /// `"show"` or `"default"`, for the log line that records it.
        source: &'static str,
    },
    /// The master auto-level for the loaded show (SPEC §8.2 #3, U7): off
    /// unless its `audio.autoLevel` is true, toward its loudness target.
    SetAutoLevel {
        enabled: bool,
        target_lufs: f64,
        /// `"show"` or `"default"`, for the log line and the tick.
        source: &'static str,
        /// The target's destination profile, if any (v0.4.39), for the tick.
        profile: Option<&'static str>,
        /// Where the target came from (v0.4.39): `"override"`, `"profile"`
        /// or `"default"`, for the tick.
        target_source: &'static str,
    },
    /// The master compressor for the loaded show (SPEC §8.2 #1, U6): its
    /// `audio.compressor`, or `gentle` when it names none.
    SetCompressor {
        settings: crate::compressor::CompressorSettings,
        /// `"show"` or `"default"`, for the log line and the tick.
        source: &'static str,
    },
    /// The operator's one-click on/off for a master dynamics processor
    /// (`audio.dynamics.set`, v0.4.32). The show's settings stay; off is a
    /// bypass, released without a step; `show.load` starts from the show's.
    SetDynamicsActive {
        processor: DynamicsProcessor,
        active: bool,
    },
    /// The operator's runtime change to the master compressor
    /// (`audio.compressor.set`, v0.4.34): over the settings in force.
    AdjustCompressor(crate::compressor::CompressorAdjust),
    /// The master spectrum analyzer on or off (`audio.analyzer.set`,
    /// v0.4.35). It reads the program and never changes it: the audio driver
    /// applies it to the engine state, the graph never sees it.
    SetAnalyzer {
        active: bool,
    },
    /// The program's integrated loudness starts again (U7's meter): at
    /// `show.load` and at each accepted `record.start`.
    ResetProgramLoudness {
        /// `"show.load"` or `"record.start"`, for the log line.
        reason: &'static str,
    },
    /// The show's microphone is open, or closed (v0.4.46 row 38).
    SetMic(Option<AudioInput>),
    /// The item on the air has it off, or not, with nothing else to say: what
    /// [`AudioCommand::TakeItem`]'s `mic_closed` says with a take.
    MicClosed(bool),
    /// A guest joined (PR D): its bus carries its live input, and its
    /// mix-minus return is pushed to its feed after every program block. They
    /// are backstage until [`AudioCommand::LetGuestIn`].
    UpsertGuest {
        guest_id: String,
        input: AudioInput,
        feed: GuestReturnFeed,
    },
    /// The viewers and the other guests hear a guest from now on, or no longer
    /// (v0.4.46 row 92).
    LetGuestIn {
        guest_id: String,
        in_show: bool,
        /// How long the transition that shows them takes, house frames; 0 for
        /// a cut and for everything else.
        over_frames: u64,
    },
    /// A guest's voice goes into their own file from now on (v0.4.46 row 94).
    TapGuest {
        guest_id: String,
        tap: GuestTap,
    },
    /// The take is over, and the guests' files with it.
    UntapGuests,
    /// A guest left: its bus and its return feed go.
    RemoveGuest {
        guest_id: String,
    },
    /// A take: put this item's audio on its buses at its `t0`, honouring the
    /// §8.7.3 audio mode.
    TakeItem {
        item_ref: String,
        /// What this item plays, one source per audible element of its scene
        /// (D4), resolved at load time from the package index. Empty means
        /// the item shows nothing audible — a graphic scene, legitimately
        /// silent.
        sources: Vec<crate::scene::ElementAudio>,
        t0: u64,
        /// `follow` | `crossfade` | `cut` | `mute` (SPEC §8.7.3).
        mode: String,
        ramp_ms: f32,
        /// Frames to crossfade over; 0 for a cut (SPEC §8.7.5/§8.7.6).
        crossfade_frames: u64,
        /// The library's level in this item (v0.4.46 row 17): the sfx bus,
        /// where the soundboard plays, moves to it over the take's ramp;
        /// `None` returns it to the operator's level.
        library_db: Option<f32>,
        /// The show as written has the microphone off in this item (v0.4.46
        /// row 38): it is not in the program while the item is on the air,
        /// and is there for talkback as in any other.
        mic_closed: bool,
    },
}

impl AudioCommand {
    pub fn from_directive(d: &DirectiveFrame) -> Result<Self, DirectiveError> {
        let p = &d.payload;
        let f32_of = |k: &str| p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32);
        let str_of = |k: &str| p.get(k).and_then(|v| v.as_str()).map(str::to_string);
        Ok(match d.command.as_str() {
            "soundboard.play" => AudioCommand::Play {
                asset_id: str_of("assetId").ok_or_else(|| {
                    DirectiveError::Invalid("soundboard.play needs assetId".into())
                })?,
                gain_db: f32_of("gainDb").unwrap_or(0.0),
            },
            "soundboard.stop" => AudioCommand::Stop {
                playback_id: p.get("playbackId").and_then(|v| v.as_u64()),
                asset_id: str_of("assetId"),
            },
            "soundboard.stopAll" => AudioCommand::StopAll,
            "audio.bus.set" => AudioCommand::BusSet {
                bus: str_of("bus")
                    .ok_or_else(|| DirectiveError::Invalid("audio.bus.set needs bus".into()))?,
                guest_id: str_of("guestId"),
                gain_db: f32_of("gainDb"),
                muted: p.get("muted").and_then(|v| v.as_bool()),
            },
            "audio.talkback" => AudioCommand::Talkback {
                on: p.get("on").and_then(|v| v.as_bool()).ok_or_else(|| {
                    DirectiveError::Invalid("audio.talkback needs on: true or false".into())
                })?,
                guest_id: str_of("guestId"),
            },
            "audio.duck" if p.get("trigger").and_then(|v| v.as_str()) == Some("voice") => {
                let on = p.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                let depth_db = f32_of("depthDb").unwrap_or(crate::under_voice::DEPTH_DB);
                AudioCommand::UnderVoice {
                    depth_db: if on { depth_db } else { 0.0 },
                }
            }
            "audio.duck" => AudioCommand::Duck {
                enabled: p.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false),
                depth_db: f32_of("depthDb"),
                attack_ms: f32_of("attackMs"),
                release_ms: f32_of("releaseMs"),
            },
            "audio.dynamics.set" => AudioCommand::SetDynamicsActive {
                processor: str_of("processor")
                    .as_deref()
                    .and_then(DynamicsProcessor::parse)
                    .ok_or_else(|| {
                        DirectiveError::Invalid(
                            "audio.dynamics.set needs processor: compressor or autoLevel".into(),
                        )
                    })?,
                active: p.get("active").and_then(|v| v.as_bool()).ok_or_else(|| {
                    DirectiveError::Invalid("audio.dynamics.set needs active".into())
                })?,
            },
            "audio.analyzer.set" => AudioCommand::SetAnalyzer {
                active: p.get("active").and_then(|v| v.as_bool()).ok_or_else(|| {
                    DirectiveError::Invalid("audio.analyzer.set needs active".into())
                })?,
            },
            "audio.compressor.set" => AudioCommand::AdjustCompressor(
                crate::compressor::CompressorAdjust::from_json(p)
                    .map_err(DirectiveError::Invalid)?,
            ),
            "guest.mute" => AudioCommand::GuestMute {
                guest_id: str_of("guestId")
                    .ok_or_else(|| DirectiveError::Invalid("guest.mute needs guestId".into()))?,
                muted: p.get("muted").and_then(|v| v.as_bool()).unwrap_or(false),
            },
            other => {
                return Err(DirectiveError::Invalid(format!(
                    "{other} is not an audio directive"
                )))
            }
        })
    }
}

/// The master dynamics processors the operator can switch (v0.4.32).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynamicsProcessor {
    Compressor,
    AutoLevel,
}

impl DynamicsProcessor {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "compressor" => Some(Self::Compressor),
            "autoLevel" => Some(Self::AutoLevel),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compressor => "compressor",
            Self::AutoLevel => "autoLevel",
        }
    }
}

/// The microphone in an item that has it off: a `mute` take's level.
const MIC_CLOSED_DB: f32 = -60.0;

/// The buses an element's `audio.bus` can name (`LayerAudio.bus`), each fed
/// by the take (D4).
pub const ELEMENT_BUSES: [BusId; 5] = [
    BusId::Clip,
    BusId::Music,
    BusId::Sfx,
    BusId::Guest,
    BusId::Mic,
];

/// Apply intents to the graph. Called by the graph's owner, never by the
/// directive thread.
///
/// `library` supplies soundboard samples that were preloaded at show load —
/// nothing is read from disk here (SPEC §8.9).
/// How a take's audio mode maps to the clip bus (SPEC §8.7.3).
///
/// Returned rather than applied inline so the mapping is testable without a
/// graph: it is the part of the take that is easy to get subtly wrong.
pub fn take_gain_and_ramp(
    mode: &str,
    ramp_ms: f32,
    crossfade_frames: u64,
    house_rate: u32,
) -> (f32, f32) {
    let crossfade_ms = if crossfade_frames > 0 {
        crossfade_frames as f32 * 1000.0 / house_rate.max(1) as f32
    } else {
        0.0
    };
    match mode {
        // The item's audio is muted on air.
        "mute" => (-60.0, ramp_ms),
        // A linear crossfade over the video's own duration (§8.7.5): `Ramp`
        // advances in linear gain steps (`Ramp::advance` adds a fixed step
        // per sample frame toward the db_to_linear target) — spec-legal,
        // not equal-power. The ramp is the crossfade; the clip arrives at
        // unity across it.
        "crossfade" => (0.0, crossfade_ms.max(ramp_ms)),
        // A cut still ramps: §8.7.6 sets a 5 ms floor, which `Ramp` enforces.
        "cut" => (0.0, ramp_ms),
        // `follow` is AFV — the item's audioPolicy decides, and `clip` is the
        // default policy, so the clip bus comes up at unity.
        _ => (
            0.0,
            if crossfade_ms > 0.0 {
                crossfade_ms
            } else {
                ramp_ms
            },
        ),
    }
}

pub fn apply(
    graph: &mut AudioGraph,
    commands: Vec<AudioCommand>,
    library: &std::collections::BTreeMap<String, std::sync::Arc<Vec<f32>>>,
) {
    for cmd in commands {
        match cmd {
            AudioCommand::Play { asset_id, gain_db } => match library.get(&asset_id) {
                Some(samples) => {
                    let playback_id = graph.trigger(&asset_id, samples.clone(), gain_db);
                    // Step 6 (the user's ruling of 2026-11-19 23:30, log-only):
                    // one line per voice started, so a run whose bus meter
                    // never rose can tell a stab that never played from a
                    // peak no tick read.
                    tracing::info!(
                        asset = %asset_id,
                        playback_id,
                        gain_db,
                        samples = samples.len(),
                        at_sample = graph.rendered_samples(),
                        "soundboard trigger applied: a voice starts"
                    );
                }
                None => tracing::warn!(asset = %asset_id, "soundboard asset not resident"),
            },
            // A sting clip with no audio track plays silent: normal media.
            AudioCommand::StingAudio { asset_id, t0 } => {
                if let Some(samples) = library.get(&asset_id) {
                    let playback_id = graph.trigger_at(&asset_id, samples.clone(), 0.0, Some(t0));
                    tracing::info!(
                        asset = %asset_id,
                        playback_id,
                        t0,
                        at_sample = graph.rendered_samples(),
                        "sting audio applied: a voice starts at its first frame"
                    );
                }
            }
            AudioCommand::Stop {
                playback_id,
                asset_id,
            } => {
                graph.stop_voice(playback_id, asset_id.as_deref());
            }
            AudioCommand::StopAll => {
                graph.stop_all_voices();
            }
            AudioCommand::BusSet {
                bus,
                guest_id,
                gain_db,
                muted,
            } => {
                // SPEC §16.8 (v0.4.46 row 8): with a guestId, `guestReturn` is
                // what that guest hears (their return's own level, after the
                // mix-minus) and `guest` is that guest's own voice in the
                // program and the other returns. Before row 8 a guestReturn
                // level landed on the guest's own bus, so it changed what the
                // audience heard of them, and their return not at all.
                // `guestReturn` needs a guestId; other buses ignore one.
                let per_guest = match (bus.as_str(), guest_id.as_deref()) {
                    ("guestReturn", Some(gid)) => Some(graph.guest_return_level_mut(gid)),
                    ("guestReturn", None) => Some(None),
                    ("guest", Some(gid)) => Some(graph.guest_bus_mut(gid)),
                    _ => None,
                };
                if let Some(target) = per_guest {
                    if let Some(b) = target {
                        if let Some(db) = gain_db {
                            b.set_gain_db(db, DEFAULT_RAMP_MS);
                        }
                        if let Some(m) = muted {
                            b.set_muted(m, DEFAULT_RAMP_MS);
                        }
                    }
                    continue;
                }
                let Some(id) = BusId::parse(&bus) else {
                    tracing::warn!(bus = %bus, "unknown audio bus");
                    continue;
                };
                if let Some(db) = gain_db {
                    // v0.4.46 row 17: through the graph, so a swap in flight
                    // on this bus is not stranded, and an item on air with a
                    // level of its own keeps it.
                    graph.set_bus_operator_db(id, db, DEFAULT_RAMP_MS);
                }
                if let Some(m) = muted {
                    graph.bus_mut(id).set_muted(m, DEFAULT_RAMP_MS);
                }
            }
            AudioCommand::Duck {
                enabled,
                depth_db,
                attack_ms,
                release_ms,
            } => graph.set_duck(enabled, depth_db, attack_ms, release_ms),
            AudioCommand::UnderVoice { depth_db } => graph.set_under_voice(depth_db),
            AudioCommand::LibraryLevelNow { gain_db } => {
                graph.set_bus_scene_db(BusId::Sfx, gain_db, DEFAULT_RAMP_MS);
            }
            AudioCommand::Talkback { on, guest_id } => {
                graph.set_talkback(on.then_some(match guest_id {
                    Some(g) => crate::audio::TalkTarget::Guest(g),
                    None => crate::audio::TalkTarget::All,
                }))
            }
            AudioCommand::TakeItem {
                item_ref,
                sources,
                t0,
                mode,
                ramp_ms,
                crossfade_frames,
                library_db,
                mic_closed,
            } => {
                let house = graph.house_frame_rate();
                let (gain_db, ramp) = take_gain_and_ramp(&mode, ramp_ms, crossfade_frames, house);
                // What stays through the take moves with the picture: over the
                // transition's own length (a mix's or a wipe's frames, a cut's
                // ramp).
                let fade_ms = if crossfade_frames > 0 {
                    crossfade_frames as f32 * 1000.0 / house.max(1) as f32
                } else {
                    ramp_ms
                };
                // v0.4.46 row 17: the library's level is the incoming item's.
                // Recorded first, so a swap of the sfx bus below comes back up
                // to it; with no swap, the bus fades to it after the loop.
                graph.bus_mut(BusId::Sfx).set_scene_db_only(library_db);
                let mut sfx_swapped = false;
                graph
                    .bus_mut(BusId::Mic)
                    .set_scene_db_only(mic_closed.then_some(MIC_CLOSED_DB));
                // Every element bus is swapped through silence (§8.7.1): the
                // content changes, not just the level, so ramping the gain
                // alone would still step the waveform. Each source is resolved
                // by ASSET id, and only by asset id (the P0: the library is
                // keyed by asset, and resolving by `item_ref` took silently).
                for e in &sources {
                    if BusId::parse(&e.bus).is_none_or(|b| !ELEMENT_BUSES.contains(&b)) {
                        tracing::warn!(item = %item_ref, element = %e.element_id, bus = %e.bus,
                            "element audio names no programme bus; not played");
                    }
                }
                let feed_of = |bus: BusId| -> Vec<crate::audio::Source> {
                    sources
                        .iter()
                        .filter(|e| BusId::parse(&e.bus) == Some(bus))
                        .filter_map(|e| {
                            // A camera's mic (`live:camera:<id>`, PR C) is a
                            // running input, not a resident asset.
                            if let Some(live) = crate::live::live_audio(&e.asset_id) {
                                return Some(crate::audio::Source::Live {
                                    input: live,
                                    gain: db_to_linear(e.gain_db),
                                });
                            }
                            library
                                .get(&e.asset_id)
                                .map(|samples| crate::audio::Source::Pcm {
                                    samples: samples.clone(),
                                    t0: e.began.map_or(t0, |at| at.max(t0)),
                                    round: e.looping.then(|| {
                                        let whole = samples.len() / crate::audio::CHANNELS;
                                        e.period.unwrap_or(whole as u64)
                                    }),
                                    gain: db_to_linear(e.gain_db).into(),
                                })
                        })
                        .collect()
                };
                // The show's microphone is heard in every item, at unity or as
                // the item's own camera has it (v0.4.46 row 38).
                let own: Vec<_> = ELEMENT_BUSES.into_iter().flat_map(feed_of).collect();
                let mut mic = graph.mic_beside(&own);
                for bus in ELEMENT_BUSES {
                    let mut feed = feed_of(bus);
                    if bus == BusId::Mic {
                        feed.extend(mic.take());
                    }
                    if bus == BusId::Clip {
                        // The clip bus takes the item's audio mode, as it
                        // always has, and a silent item clears it rather than
                        // leaving the previous item audible under the new
                        // picture. The same ones from the same moment on play
                        // on: only how loud they are was changed.
                        if graph.move_levels(bus, &feed) {
                            graph.set_bus_level(bus, gain_db, fade_ms);
                        } else {
                            graph.swap_source_through_silence(bus, feed, gain_db, ramp);
                        }
                    } else if bus == BusId::Mic || !feed.is_empty() || graph.has_sources(bus) {
                        // Another element bus returns to the operator's level
                        // (`audio.bus.set`), muted only by a `mute` take: a take
                        // must not reset what the operator set on music or sfx.
                        let level = if mode == "mute" {
                            -60.0
                        } else {
                            graph.bus(bus).effective_gain_db()
                        };
                        if (bus == BusId::Mic && graph.plays(bus, &feed))
                            || graph.move_levels(bus, &feed)
                        {
                            graph.set_bus_level(bus, level, fade_ms);
                            continue;
                        }
                        graph.swap_source_through_silence(bus, feed, level, ramp);
                        sfx_swapped |= bus == BusId::Sfx;
                    }
                }
                if !sfx_swapped {
                    // The soundboard's voices keep playing.
                    graph.set_bus_scene_db(BusId::Sfx, library_db, fade_ms);
                }
            }
            AudioCommand::SetLimiterCeiling { dbtp, source } => {
                graph.set_limiter_ceiling_dbtp(dbtp);
                // The ceiling in force is recorded (the user's ruling L1).
                tracing::info!(
                    ceiling_dbtp = dbtp,
                    source,
                    latency_frames = graph.latency_frames(),
                    "master limiter ceiling in force"
                );
            }
            AudioCommand::SetAutoLevel {
                enabled,
                target_lufs,
                source,
                profile,
                target_source,
            } => {
                tracing::info!(
                    enabled,
                    target_lufs,
                    source,
                    profile = profile.unwrap_or("none"),
                    target_source,
                    "master auto-level in force"
                );
                graph.set_auto_level(enabled, target_lufs);
            }
            AudioCommand::SetCompressor { settings, source } => {
                tracing::info!(
                    preset = %settings.preset,
                    source,
                    threshold_dbfs = settings.threshold_dbfs,
                    ratio = settings.ratio,
                    knee_db = settings.knee_db,
                    attack_ms = settings.attack_ms,
                    release_ms = settings.release_ms,
                    "master compressor in force"
                );
                graph.set_compressor(settings);
            }
            AudioCommand::SetDynamicsActive { processor, active } => {
                tracing::info!(
                    processor = processor.as_str(),
                    active,
                    "master dynamics switched by the operator"
                );
                match processor {
                    DynamicsProcessor::Compressor => graph.set_compressor_bypassed(!active),
                    DynamicsProcessor::AutoLevel => graph.set_auto_level_active(active),
                }
            }
            AudioCommand::SetAnalyzer { active } => {
                tracing::info!(active, "master spectrum analyzer switched by the operator");
            }
            AudioCommand::AdjustCompressor(adjust) => {
                graph.adjust_compressor(&adjust);
                let s = graph.compressor_settings();
                tracing::info!(
                    preset = %s.preset,
                    threshold_dbfs = s.threshold_dbfs,
                    ratio = s.ratio,
                    knee_db = s.knee_db,
                    attack_ms = s.attack_ms,
                    release_ms = s.release_ms,
                    "master compressor adjusted by the operator"
                );
            }
            AudioCommand::ResetProgramLoudness { reason } => {
                graph.reset_program_loudness();
                tracing::info!(
                    reason,
                    "program loudness: the integrated measurement starts again"
                );
            }
            AudioCommand::GuestMute { guest_id, muted } => {
                if let Some(b) = graph.guest_bus_mut(&guest_id) {
                    b.set_muted(muted, DEFAULT_RAMP_MS);
                }
            }
            AudioCommand::SetMic(input) => {
                let open = input.is_some();
                graph.set_mic(input.map(|i| i.0));
                tracing::info!(open, "the show's microphone in the graph");
            }
            AudioCommand::MicClosed(closed) => {
                let level = closed.then_some(MIC_CLOSED_DB);
                graph.set_bus_scene_db(BusId::Mic, level, DEFAULT_RAMP_MS);
            }
            AudioCommand::UpsertGuest {
                guest_id,
                input,
                feed,
            } => {
                graph.upsert_guest(
                    &guest_id,
                    vec![crate::audio::Source::Live {
                        input: input.0,
                        gain: 1.0,
                    }],
                );
                graph.begin_backstage(&guest_id);
                if let Some(producer) = feed.0.locked().take() {
                    graph.set_guest_return(&guest_id, producer);
                }
                tracing::info!(guest = %guest_id, "guest bus and return feed in the graph");
            }
            AudioCommand::LetGuestIn {
                guest_id,
                in_show,
                over_frames,
            } => {
                // They come in with their picture, but no later than a second
                // on: somebody who is greeted answers at once.
                let house = graph.house_frame_rate().max(1);
                let picture_ms = over_frames as f32 * 1000.0 / house as f32;
                graph.let_guest_in(
                    &guest_id,
                    in_show,
                    picture_ms.clamp(DEFAULT_RAMP_MS, 1_000.0),
                );
                tracing::info!(guest = %guest_id, in_show, "a guest is heard, or backstage");
            }
            AudioCommand::TapGuest { guest_id, tap } => graph.tap_guest(&guest_id, tap.0),
            AudioCommand::UntapGuests => graph.clear_guest_taps(),
            AudioCommand::RemoveGuest { guest_id } => {
                graph.remove_guest(&guest_id);
                tracing::info!(guest = %guest_id, "guest bus removed");
            }
        }
    }
}
