//! Manifest model mirroring `schemas/manifest.v0.4.json`.
//! The schema file is normative; these types are the typed view of it.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub manifest_version: String,
    pub network: Network,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<Channel>,
    pub show: Show,
    pub assets: Vec<Asset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<GraphicTemplate>,
    pub rundown: Sequence,
    pub control: Control,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub features: Option<Features>,
    pub scenes: Vec<Scene>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlays: Vec<Overlay>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<TransitionPreset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<AutomationRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<Plugin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_profile: Option<QualityProfile>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum QualityProfile {
    Potato,
    Consumer,
    Pro,
    Reference,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Network {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_asset_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_audio_asset_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Channel {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub future_scheduler: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Show {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode_code: Option<String>,
    pub video: VideoSpec,
    pub audio: AudioSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitions: Option<TransitionDefaults>,
    pub fallback_asset_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<OutputDefaults>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VideoSpec {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub color_space: ColorSpace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u32", into = "u32")]
pub enum FrameRate {
    Fps30,
    Fps60,
}

impl From<u32> for FrameRate {
    fn from(v: u32) -> Self {
        match v {
            60 => Self::Fps60,
            _ => Self::Fps30,
        }
    }
}

impl From<FrameRate> for u32 {
    fn from(f: FrameRate) -> u32 {
        match f {
            FrameRate::Fps30 => 30,
            FrameRate::Fps60 => 60,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ColorSpace {
    #[serde(rename = "rec709")]
    Rec709,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioSpec {
    pub sample_rate: u32,
    #[serde(default = "default_loudness")]
    pub loudness_target_lufs: f64,
    #[serde(default = "default_true_peak")]
    pub true_peak_dbtp: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_language: Option<String>,
    /// The master compressor (SPEC §8.2 #1, U6): absent means `gentle`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compressor: Option<CompressorSpec>,
    /// The master auto-level (SPEC §8.2 #3, U7): absent means off (v0.4.31).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_level: Option<bool>,
    /// The destination profile that sets the loudness target (v0.4.39):
    /// `streaming-14`, `streaming-16` or `broadcast-23`; absent means
    /// streaming-16, labelled as the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness_profile: Option<String>,
    /// The operator's override of the target, LUFS (v0.4.39), read at load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness_target_override_lufs: Option<f64>,
}

/// `show.audio.compressor`: a preset and any parameter overridden.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompressorSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold_dbfs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knee_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_ms: Option<f64>,
}

fn default_loudness() -> f64 {
    -16.0
}

fn default_true_peak() -> f64 {
    -1.5
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum DefaultTake {
    #[default]
    Cut,
    Mix,
}

fn default_mix_duration() -> u32 {
    15
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransitionDefaults {
    #[serde(default)]
    pub default_take: DefaultTake,
    #[serde(default = "default_mix_duration")]
    pub mix_duration_frames: u32,
}

impl Default for TransitionDefaults {
    fn default() -> Self {
        Self {
            default_take: DefaultTake::default(),
            mix_duration_frames: default_mix_duration(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutputDefaults {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<RecordOutput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<StreamOutput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<PreviewOutput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordOutput {
    #[serde(default)]
    pub container: RecordContainer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<serde_json::Value>,
    /// Which frame path this output prefers (SPEC v0.4.5). `auto` is the
    /// published selection table's answer and the default, because the table
    /// is the product decision.
    #[serde(default)]
    pub tap_path: TapPathPreference,
    /// What the take records (SPEC §9.6, v0.4.22 row 1): the program, or the
    /// clean feed (the View without its overlays and graphics).
    #[serde(default)]
    pub source: RecordSource,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum RecordSource {
    #[default]
    Program,
    Clean,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum RecordContainer {
    #[default]
    FragmentedMp4,
    Matroska,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StreamOutput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<StreamProtocol>,
    /// The publish target, declared by the package (SPEC v0.4.5 §9.4).
    /// Optional: `stream.start`'s `url` can supply it instead, and a start with
    /// neither is `E_BAD_PAYLOAD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_bitrate_kbps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_bitrate_kbps: Option<u32>,
    /// See [`RecordOutput::tap_path`].
    #[serde(default)]
    pub tap_path: TapPathPreference,
}

/// A transport this build speaks.
///
/// **`Srt` and `Whip` were removed in SPEC v0.4.5** and the schema's enum
/// narrowed to match, so a manifest declaring either now fails schema
/// validation rather than loading into a variant nothing can serve. SRT is
/// deferred pending the `unsafe_code`-exemption policy decision (most SRT
/// stacks are libsrt bindings); WHIP remains a future contribution output
/// (§9.1 item 5). Both widen the enum again when they land.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StreamProtocol {
    Rtmp,
}

/// An output's frame-path preference (SPEC v0.4.5).
///
/// `Auto` defers to the published selection table; `CpuReadback` restricts to
/// the readback path. There is deliberately no `ZeroCopy` value: an override
/// may *restrict* but never *conjure* a capability the probe denied, which is
/// what `select_with_override` already enforces and what this enum's shape
/// makes unrepresentable rather than merely refused.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum TapPathPreference {
    #[default]
    Auto,
    CpuReadback,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewOutput {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub protocol: PreviewProtocol,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PreviewProtocol {
    #[default]
    Whep,
    Mjpeg,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Asset {
    pub id: String,
    pub kind: AssetKind,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<AssetFormat>,
    #[serde(default)]
    pub cadence: Cadence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_frame_rate: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_duration_frames: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pulldown: Option<Pulldown>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_: Option<LoopMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness: Option<LoudnessReport>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AssetKind {
    Video,
    AlphaVideo,
    Audio,
    Image,
    Font,
    Rss,
    Wasm,
    Wgsl,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AssetFormat {
    H264,
    Prores4444,
    HapAlpha,
    PngSequence,
    Aac,
    Pcm,
    Wav,
    Png,
    Svg,
    Ttf,
    Otf,
    Rss,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Cadence {
    #[default]
    Preserve,
    Interpolate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "mode", deny_unknown_fields)]
pub enum Pulldown {
    #[serde(rename = "pattern")]
    Pattern { pattern: Vec<u32> },
    #[serde(rename = "repeatNthSourceFrame")]
    RepeatNthSourceFrame { n: u32 },
    #[serde(rename = "repeatOnePerNSourceFrames")]
    RepeatOnePerNSourceFrames { n: u32 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LoopMetadata {
    pub period_frames: u32,
    #[serde(default)]
    pub t0_frames: u32,
    #[serde(default = "default_true")]
    pub seamless: bool,
    #[serde(default)]
    pub cache_policy: CachePolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_budget_mib: Option<u32>,
    #[serde(default)]
    pub texture_format: TextureFormat,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum CachePolicy {
    #[default]
    Auto,
    Vram,
    Stream,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum TextureFormat {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "nv12")]
    Nv12,
    #[serde(rename = "rgba8")]
    Rgba8,
    #[serde(rename = "nv12Alpha")]
    Nv12Alpha,
    #[serde(rename = "bc7")]
    Bc7,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LoudnessReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrated_lufs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub true_peak_dbtp: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness_range: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GraphicTemplate {
    pub id: String,
    pub kind: TemplateKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub font_asset_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<TemplateField>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TemplateKind {
    LowerThirdHeadline,
    LowerThirdName,
    BreakingBanner,
    Ticker,
    Generic,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TemplateField {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub multiline: bool,
    #[serde(default)]
    pub direction: TextDirection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum TextDirection {
    #[default]
    Auto,
    Ltr,
    Rtl,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Transform {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default = "default_one")]
    pub w: f64,
    #[serde(default = "default_one")]
    pub h: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Crop>,
}

fn default_one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Crop {
    #[serde(default)]
    pub u: f64,
    #[serde(default)]
    pub v: f64,
    #[serde(default)]
    pub w: f64,
    #[serde(default)]
    pub h: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChromaKey {
    pub enabled: bool,
    #[serde(default)]
    pub color: ChromaColor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_color_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub softness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spill_suppression: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_feather: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garbage_matte: Option<Transform>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ChromaColor {
    #[default]
    Green,
    Blue,
    Custom,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LayerAudio {
    #[serde(default)]
    pub bus: AudioBus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<f64>,
    #[serde(default)]
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum AudioBus {
    #[default]
    Clip,
    Guest,
    Sfx,
    Music,
    Mic,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClockConfig {
    #[serde(default)]
    pub mode: ClockMode,
    #[serde(default = "default_timezone")]
    pub timezone: String,
    #[serde(default)]
    pub format: ClockFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(default)]
    pub blink_colon: bool,
}

fn default_timezone() -> String {
    "local".to_string()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ClockMode {
    #[default]
    Wall,
    ShowElapsed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum ClockFormat {
    #[serde(rename = "HH:mm")]
    HhMm,
    #[default]
    #[serde(rename = "HH:mm:ss")]
    HhMmSs,
    #[serde(rename = "hh:mm A")]
    HhMmA,
    #[serde(rename = "locale")]
    Locale,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Control {
    pub bindings: Vec<ControlBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ControlBinding {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<BindingTrigger>,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BindingTrigger {
    pub kind: TriggerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bank: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TriggerKind {
    CompanionKey,
    Hotkey,
    Midi,
    WebButton,
    Osc,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Features {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ndi: Option<NdiFeature>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NdiFeature {
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Element {
    pub id: String,
    pub kind: ElementKind,
    pub z: i32,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_asset_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guest_id: Option<String>,
    /// Which web page a `browser` element shows, and the address the show
    /// gives it to start from (v0.4.46 row 28).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<HashMap<String, serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_: Option<LoopMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Transform>,
    #[serde(default = "default_one")]
    pub opacity: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chroma_key: Option<ChromaKey>,
    /// Its colours and its edges (v0.4.46 row 66).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<Effects>,
    /// The frame it wears; of a `card`, all there is (v0.4.46 row 69).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<LayerAudio>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<ClockConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<String>,
    /// The pictures of a `slideshow`, and how it goes (v0.4.46 row 62).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slides: Option<Slides>,
    /// How it comes into a scene and leaves it (v0.4.46 row 65).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrance: Option<Entrance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enter_animation: Option<Animation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_animation: Option<Animation>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ElementKind {
    VideoLoop,
    Clip,
    Camera,
    Guest,
    Browser,
    Graphic,
    Ticker,
    Clock,
    SceneRef,
    Group,
    Slideshow,
    Card,
    Plugin,
}

/// The frame a picture wears, or words alone (SPEC §7.19); what is not named
/// is not there.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Frame {
    /// Of its edge, how wide that is, and how round its corners are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub width: f64,
    pub corners: f64,
    /// Of its ground, and how much of that there is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
    pub opacity: f64,
    /// Of the band its heading is on; none: the heading is on the ground.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    pub shadow: f64,
    pub heading: String,
    pub text: String,
    /// All of the picture is seen; else it fills its place.
    pub whole: bool,
    pub font: FrameFont,
}

/// Whose letters the words of a frame are in.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FrameFont {
    #[default]
    House,
    Show,
}

/// How a picture looks beside what is in it (SPEC §7.18); at 0 each does nothing.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Effects {
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub warmth: f64,
    pub sharpness: f64,
    pub blur: f64,
    pub corners: f64,
}

/// How something comes into a picture, and leaves it the same way (SPEC §7.4).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entrance {
    pub kind: EntranceKind,
    /// Only a `cut` may leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_frames: Option<u32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EntranceKind {
    Cut,
    Fade,
    Slide,
    Grow,
}

/// Pictures of the show in one box, one after the other (SPEC §7.17).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Slides {
    pub asset_ids: Vec<String>,
    #[serde(default = "default_slide_seconds")]
    pub seconds: f64,
    #[serde(default)]
    pub change: SlideChange,
    #[serde(default = "default_slide_change")]
    pub change_seconds: f64,
    #[serde(default = "default_true", rename = "loop")]
    pub loop_: bool,
    #[serde(default)]
    pub hide_when_done: bool,
    #[serde(default)]
    pub by_hand: bool,
    #[serde(default)]
    pub fill: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SlideChange {
    Cut,
    #[default]
    Mix,
    Slide,
}

fn default_slide_seconds() -> f64 {
    5.0
}

fn default_slide_change() -> f64 {
    0.5
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Animation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_frames: Option<u32>,
    #[serde(default)]
    pub delay_frames: u32,
    #[serde(default)]
    pub easing: Easing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bezier: Option<[f64; 4]>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Easing {
    Linear,
    EaseIn,
    EaseOut,
    #[default]
    EaseInOut,
    CubicBezier,
    Spring,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scene {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default)]
    pub merge_mode: MergeMode,
    #[serde(default)]
    pub elements: Vec<Element>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<HashMap<String, serde_json::Value>>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum MergeMode {
    #[default]
    Inherit,
    Replace,
    Merge,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Overlay {
    pub id: String,
    #[serde(default)]
    pub elements: Vec<Element>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransitionPreset {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<TransitionKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_frames: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easing: Option<Easing>,
    /// A wipe's edge direction (SPEC v0.4.43 row 1), a slide's and a
    /// swipe's travel (v0.4.46 row 20); read only for those kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<WipeDirection>,
    /// A dip's colour, `#rrggbb` (SPEC v0.4.46 row 20); read only for `dip`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The opening a wipe makes, how wide its edge is and the picture it goes
    /// by in place of the shape (SPEC v0.4.46 row 61); read only for `wipe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<WipeShape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub softness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matte_asset_id: Option<String>,
    /// A sting's clip (SPEC v0.4.43 row 2); read only for `sting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sting_asset_id: Option<String>,
    /// A sting's cut point, in house frames from its first (SPEC v0.4.43
    /// row 2); read only for `sting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_point_frame: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element_overrides: Option<HashMap<String, serde_json::Value>>,
}

/// Which way a wipe's edge travels (SPEC v0.4.43 row 1): `right` reveals the
/// incoming item from the left edge.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WipeDirection {
    Right,
    Left,
    Down,
    Up,
}

/// The form of the opening a wipe makes (SPEC v0.4.46 row 61).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WipeShape {
    Edge,
    Diagonal,
    Circle,
    Clock,
    Doors,
    Blinds,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TransitionKind {
    Cut,
    Mix,
    Wipe,
    Sting,
    Move,
    /// SPEC v0.4.46 row 20.
    Slide,
    /// SPEC v0.4.46 row 20.
    Swipe,
    /// SPEC v0.4.46 row 20.
    Dip,
    Dve,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationRule {
    pub id: String,
    pub trigger: AutomationTrigger,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<HashMap<String, serde_json::Value>>,
    pub action: AutomationAction,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationTrigger {
    pub kind: AutomationTriggerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<HashMap<String, serde_json::Value>>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AutomationTriggerKind {
    MediaEnd,
    MediaStart,
    Timer,
    TimeOfDay,
    AudioLevel,
    Hotkey,
    RssKeyword,
    StreamHealth,
    StateChange,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationAction {
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<HashMap<String, serde_json::Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sequence {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// SPEC v0.4.46 row 21: the show's planned length in house frames. The
    /// board's timing lane counts back to it; nothing ends at it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_frames: Option<u32>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Item {
    pub id: String,
    pub kind: ItemKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_frames: Option<u32>,
    /// SPEC v0.4.46 row 21: a live item's planned length in house frames,
    /// for the timing lane. Unlike `duration_frames` it never ends the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned_frames: Option<u32>,
    #[serde(default)]
    pub auto_follow: bool,
    #[serde(default)]
    pub audio_policy: AudioPolicy,
    /// SPEC §10.6 (v0.4.42 row 4): captions the item puts up while it is on
    /// the View, in frames from its start. Each side derives them from the
    /// View's airing log; a cue never outlives the item's time on air.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captions: Vec<ItemCaption>,
    /// SPEC v0.4.46 row 10: the transition preset this scene comes on air
    /// by when the operator presses no switch for it (the board's space
    /// bar, or a click with the View alone). The control plane and the
    /// board read it; the engine never does (it draws the take it is sent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_in: Option<String>,
    /// SPEC v0.4.46 row 10: pair presets: the on-air item's id to the preset
    /// this scene comes on air by from it. Wins over `transition_in`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub transition_from: std::collections::BTreeMap<String, String>,
}

/// One caption of an item (`Item.captions`, v0.4.42 row 4). `text` follows
/// `caption.cue`'s rules (preflight checks them); `duration_frames` absent is
/// four seconds at the house rate.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemCaption {
    pub at_frame: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_frames: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    SceneRef,
    // `SequenceRef` was retired in v0.4 (§16.4) along with the schema's
    // `Item.kind` enum member. A variant the schema can no longer produce is a
    // parser that accepts what validation refuses — the drift `mirror.rs`
    // exists to catch, one layer down.
    ClipRef,
    LiveRef,
    Slate,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum AudioPolicy {
    #[default]
    Clip,
    Bed,
    Mute,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Plugin {
    pub id: String,
    pub kind: PluginKind,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default = "default_max_memory")]
    pub max_memory_mib: u32,
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
}

fn default_max_memory() -> u32 {
    64
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    Effect,
    Element,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PluginPermission {
    Network,
    Disk,
    Camera,
    Microphone,
}
