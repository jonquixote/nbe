/**
 * GENERATED FROM schemas/manifest.v0.4.json — do not edit (addendum 02a §1.4).
 * Regenerate: npm run gen:manifest-types.
 */

export type Id = string;
export type Pulldown =
  | {
      mode: "pattern";
      /**
       * @minItems 1
       */
      pattern: [number, ...number[]];
    }
  | {
      mode: "repeatNthSourceFrame";
      n: number;
    }
  | {
      mode: "repeatOnePerNSourceFrames";
      n: number;
    };
export type Item = {
  id: Id;
  kind: "sceneRef" | "clipRef" | "liveRef" | "slate";
  sceneRef?: Id;
  assetId?: Id;
  sourceId?: string;
  durationFrames?: number;
  /**
   * An item's planned length when it has no durationFrames (a live segment), in frames at the house rate (SPEC v0.4.46 row 21): the timing lane counts it. It never ends the item.
   */
  plannedFrames?: number;
  autoFollow?: boolean;
  audioPolicy?: "clip" | "bed" | "mute";
  /**
   * SPEC §10.6, v0.4.42 row 4: captions this item puts up while it is on the View, in frames from the item's start. A cue never outlives the item's time on air. Text: one or two lines split at \n, each 1-42 characters once trimmed, no other control character (preflight checks the lines).
   *
   * @maxItems 512
   */
  captions?: ItemCaption[];
  /**
   * SPEC v0.4.46 row 10: how this scene comes on air when the operator does not press a switch for it (the space bar, or a click with the View alone): a transition preset of the package, by its id. A pair in transitionFrom wins over it; it wins over the switch the operator picked.
   */
  transitionIn?: string;
  /**
   * SPEC v0.4.46 row 10: how this scene comes on air from a particular scene (a pair preset): the on-air item's id to a transition preset's id. The pair wins over transitionIn and over the switch the operator picked.
   */
  transitionFrom?: {
    [k: string]: Id;
  };
} & {
  id: Id;
  kind: "sceneRef" | "clipRef" | "liveRef" | "slate";
  sceneRef?: Id;
  assetId?: Id;
  sourceId?: string;
  durationFrames?: number;
  /**
   * An item's planned length when it has no durationFrames (a live segment), in frames at the house rate (SPEC v0.4.46 row 21): the timing lane counts it. It never ends the item.
   */
  plannedFrames?: number;
  autoFollow?: boolean;
  audioPolicy?: "clip" | "bed" | "mute";
  /**
   * SPEC §10.6, v0.4.42 row 4: captions this item puts up while it is on the View, in frames from the item's start. A cue never outlives the item's time on air. Text: one or two lines split at \n, each 1-42 characters once trimmed, no other control character (preflight checks the lines).
   *
   * @maxItems 512
   */
  captions?: ItemCaption[];
  /**
   * SPEC v0.4.46 row 10: how this scene comes on air when the operator does not press a switch for it (the space bar, or a click with the View alone): a transition preset of the package, by its id. A pair in transitionFrom wins over it; it wins over the switch the operator picked.
   */
  transitionIn?: string;
  /**
   * SPEC v0.4.46 row 10: how this scene comes on air from a particular scene (a pair preset): the on-air item's id to a transition preset's id. The pair wins over transitionIn and over the switch the operator picked.
   */
  transitionFrom?: {
    [k: string]: Id;
  };
};
export type Element = {
  id: Id;
  kind:
    | "videoLoop"
    | "clip"
    | "camera"
    | "guest"
    | "browser"
    | "graphic"
    | "ticker"
    | "clock"
    | "sceneRef"
    | "group"
    | "slideshow"
    | "card"
    | "chart"
    | "plugin";
  z: number;
  visible?: boolean;
  assetId?: Id;
  feedAssetId?: Id;
  cameraId?: string;
  guestId?: string;
  browserId?: Id;
  url?: string;
  templateId?: Id;
  fields?: {
    [k: string]: unknown;
  };
  loop?: LoopMetadata;
  transform?: Transform;
  opacity?: number;
  chromaKey?: ChromaKey;
  effects?: Effects;
  frame?: Frame;
  chart?: Chart;
  audio?: LayerAudio;
  clock?: ClockConfig;
  sceneRef?: Id;
  pluginId?: Id;
  children?: Id[];
  slides?: Slides;
  entrance?: Entrance;
  /**
   * What a clip does after its last picture (SPEC 12.8.2): that picture stays, the clip is seen no more until it is shown again, or it plays again from its first.
   */
  atEnd?: "stay" | "hide" | "again";
  enterAnimation?: Animation;
  exitAnimation?: Animation;
};

export interface Manifest {
  manifestVersion: "0.3" | "0.4";
  network: Network;
  channel?: Channel;
  show: Show;
  /**
   * @minItems 1
   */
  assets: [Asset, ...Asset[]];
  templates?: GraphicTemplate[];
  rundown: Sequence;
  control: Control;
  features?: Features;
  /**
   * @minItems 1
   */
  scenes: [Scene, ...Scene[]];
  overlays?: Overlay[];
  transitions?: TransitionPreset[];
  automation?: AutomationRule[];
  plugins?: Plugin[];
  qualityProfile?: "potato" | "consumer" | "pro" | "reference";
}
export interface Network {
  id: Id;
  name: string;
  logoAssetId?: Id;
  fallbackAudioAssetId?: Id;
}
export interface Channel {
  id: Id;
  name?: string;
  futureScheduler?: {
    [k: string]: unknown;
  };
  [k: string]: unknown;
}
export interface Show {
  id: Id;
  title: string;
  episodeCode?: string;
  video: VideoSpec;
  audio: AudioSpec;
  transitions?: TransitionDefaults;
  fallbackAssetId: Id;
  outputs?: OutputDefaults;
}
export interface VideoSpec {
  width: number;
  height: number;
  frameRate: 30 | 60;
  colorSpace: "rec709";
  aspectRatio?: "16:9";
}
export interface AudioSpec {
  sampleRate: 48000;
  loudnessTargetLufs: number;
  truePeakDbtp: number;
  defaultLanguage?: string;
  compressor?: CompressorSpec;
  /**
   * The master auto-level (SPEC §8.2 #3, U7): a slow gain (at most +6 dB up, 12 dB down, 0.5 dB/s) toward the show's loudness target (loudnessTargetOverrideLufs, else loudnessProfile's), frozen in pauses. Off unless true (v0.4.31, v0.4.39).
   */
  autoLevel?: boolean;
  /**
   * The destination profile that sets the loudness target (v0.4.39): streaming-14 (-14 LUFS, YouTube-style), streaming-16 (-16, the generic default) or broadcast-23 (-23). Absent: streaming-16, labelled as the default, not measured. Chosen at show.load; never changes mid-show.
   */
  loudnessProfile?: "streaming-14" | "streaming-16" | "broadcast-23";
  /**
   * The operator's override of the loudness target, LUFS (v0.4.39); wins over loudnessProfile. Read at show.load only.
   */
  loudnessTargetOverrideLufs?: number;
}
/**
 * The master compressor (SPEC §8.2 #1, U6): a preset, default gentle, with any parameter overridden. off is a bypass and ignores the overrides. Presets are starting points: chosen, not measured or tuned on real sources (v0.4.31).
 */
export interface CompressorSpec {
  preset?: "gentle" | "medium" | "strong" | "voiceSoft" | "voice" | "voiceLoud" | "instruments" | "off";
  thresholdDbfs?: number;
  ratio?: number;
  kneeDb?: number;
  attackMs?: number;
  releaseMs?: number;
}
export interface TransitionDefaults {
  defaultTake?: "cut" | "mix";
  mixDurationFrames?: number;
}
export interface OutputDefaults {
  record?: {
    container?: "fragmentedMp4" | "matroska";
    directory?: string;
    isolation?: {
      enabled?: boolean;
      tracks?: string[];
      [k: string]: unknown;
    };
    tapPath?: "auto" | "cpuReadback";
    /**
     * SPEC §9.6 (v0.4.22 row 1): what the take records. `clean` is the View without its overlays and graphics.
     */
    source?: "program" | "clean";
  };
  stream?: {
    protocol?: "rtmp";
    url?: string;
    videoBitrateKbps?: number;
    audioBitrateKbps?: number;
    tapPath?: "auto" | "cpuReadback";
  };
  preview?: {
    enabled?: boolean;
    protocol?: "whep" | "mjpeg";
    path?: string;
  };
}
export interface Asset {
  id: Id;
  kind: "video" | "alphaVideo" | "audio" | "image" | "chart" | "font" | "rss" | "wasm" | "wgsl";
  source: string;
  sha256?: string;
  format?:
    | "h264"
    | "prores4444"
    | "hapAlpha"
    | "pngSequence"
    | "aac"
    | "pcm"
    | "wav"
    | "png"
    | "svg"
    | "ttf"
    | "otf"
    | "rss"
    | "json"
    | "csv";
  cadence?: "preserve" | "interpolate";
  sourceFrameRate?: number;
  expectedDurationFrames?: number;
  pulldown?: Pulldown;
  loop?: LoopMetadata;
  loudness?: LoudnessReport;
}
export interface LoopMetadata {
  periodFrames: number;
  t0Frames?: number;
  seamless?: boolean;
  cachePolicy?: "auto" | "vram" | "stream";
  vramBudgetMib?: number;
  textureFormat?: "auto" | "nv12" | "rgba8" | "nv12Alpha" | "bc7";
}
export interface LoudnessReport {
  integratedLufs?: number;
  truePeakDbtp?: number;
  loudnessRange?: number;
  measuredBy?: string;
}
export interface GraphicTemplate {
  id: Id;
  kind: "lowerThirdHeadline" | "lowerThirdName" | "breakingBanner" | "ticker" | "generic";
  fontAssetIds?: Id[];
  fields?: {
    name: string;
    label?: string;
    multiline?: boolean;
    direction?: "auto" | "ltr" | "rtl";
    maxLength?: number;
  }[];
}
export interface Sequence {
  id: Id;
  title?: string;
  label?: string;
  /**
   * The show's planned length, in frames at the house rate (SPEC v0.4.46 row 21): the board's timing lane counts back to it and says how heavy or light the rundown runs. The operator can set it live (show.length.set).
   */
  lengthFrames?: number;
  /**
   * @minItems 1
   */
  items: [Item, ...Item[]];
}
export interface ItemCaption {
  atFrame: number;
  text: string;
  durationFrames?: number;
}
export interface Control {
  bindings: ControlBinding[];
  companion?: {
    [k: string]: unknown;
  };
}
export interface ControlBinding {
  id: Id;
  description?: string;
  trigger?: {
    kind: "companionKey" | "hotkey" | "midi" | "webButton" | "osc";
    page?: number;
    bank?: number;
    key?: string;
  };
  action: string;
  payload?: {
    [k: string]: unknown;
  };
}
export interface Features {
  ndi?: {
    enabled?: boolean;
  };
}
export interface Scene {
  id: Id;
  name?: string;
  base?: Id;
  mergeMode?: "inherit" | "replace" | "merge";
  elements: Element[];
  audio?: {
    [k: string]: unknown;
  };
}
export interface Transform {
  x?: number;
  y?: number;
  w?: number;
  h?: number;
  crop?: {
    u?: number;
    v?: number;
    w?: number;
    h?: number;
  };
}
export interface ChromaKey {
  enabled: boolean;
  color?: "green" | "blue" | "custom";
  customColorHex?: string;
  tolerance?: number;
  softness?: number;
  spillSuppression?: number;
  edgeFeather?: number;
  garbageMatte?: Transform;
}
export interface Effects {
  brightness?: number;
  contrast?: number;
  saturation?: number;
  warmth?: number;
  sharpness?: number;
  blur?: number;
  corners?: number;
}
export interface Frame {
  color?: string;
  width?: number;
  corners?: number;
  panel?: string;
  opacity?: number;
  accent?: string | null;
  shadow?: number;
  heading?: string;
  text?: string;
  whole?: boolean;
  font?: "house" | "show";
}
export interface Chart {
  look?: "panels" | "combined";
  /**
   * @minItems 1
   * @maxItems 8
   */
  lines?:
    | [string]
    | [string, string]
    | [string, string, string]
    | [string, string, string, string]
    | [string, string, string, string, string]
    | [string, string, string, string, string, string]
    | [string, string, string, string, string, string, string]
    | [string, string, string, string, string, string, string, string]
    | null;
}
export interface LayerAudio {
  bus?: "clip" | "guest" | "sfx" | "music" | "mic";
  gainDb?: number;
  muted?: boolean;
}
export interface ClockConfig {
  mode?: "wall" | "showElapsed";
  timezone?: string;
  format?: "HH:mm" | "HH:mm:ss" | "hh:mm A" | "locale";
  locale?: string;
  blinkColon?: boolean;
}
export interface Slides {
  /**
   * @minItems 1
   * @maxItems 100
   */
  assetIds: [Id, ...Id[]];
  seconds?: number;
  change?: "cut" | "mix" | "slide";
  changeSeconds?: number;
  loop?: boolean;
  hideWhenDone?: boolean;
  byHand?: boolean;
  fill?: boolean;
}
export interface Entrance {
  kind: "cut" | "fade" | "slide" | "grow";
  durationFrames?: number;
}
export interface Animation {
  durationFrames?: number;
  delayFrames?: number;
  easing?: "linear" | "easeIn" | "easeOut" | "easeInOut" | "cubicBezier" | "spring";
  /**
   * @minItems 4
   * @maxItems 4
   */
  bezier?: [number, number, number, number];
}
export interface Overlay {
  id: Id;
  elements: Element[];
}
export interface TransitionPreset {
  id: Id;
  kind?: "cut" | "mix" | "wipe" | "sting" | "move" | "slide" | "swipe" | "dip" | "dve";
  durationFrames?: number;
  /**
   * How a move, a slide or a swipe travels over its length (SPEC v0.4.46 rows 18 and 20). The engine draws linear, easeIn, easeOut and easeInOut; absent means easeInOut, and cubicBezier and spring are drawn easeInOut (preflight warns).
   */
  easing?: "linear" | "easeIn" | "easeOut" | "easeInOut" | "cubicBezier" | "spring";
  /**
   * A sting's clip (SPEC v0.4.43 row 2): a video or alphaVideo asset with no loop, played full frame over the take. Read only for kind sting, which needs one (here or in the take).
   */
  stingAssetId?: string;
  /**
   * A sting's cut point (SPEC v0.4.43 row 2): the frame of the sting, counted from its first at the house rate, on which the View cuts to the incoming item. Read only for kind sting, which needs one (here or in the take).
   */
  cutPointFrame?: number;
  /**
   * A wipe's edge direction (SPEC v0.4.43 row 1): which way the edge travels. right reveals the incoming item from the left edge. A slide's and a swipe's travel the same way (SPEC v0.4.46 row 20): right brings the incoming scene in from the left. Read only for kinds wipe, slide and swipe; absent means right.
   */
  direction?: "right" | "left" | "down" | "up";
  /**
   * A dip's colour (SPEC v0.4.46 row 20): the colour the outgoing scene fades to and the incoming scene comes up from, #rrggbb. Read only for kind dip; absent means black.
   */
  color?: string;
  /**
   * The form of the opening a wipe makes (SPEC v0.4.46 row 61). Read only for kind wipe; absent means edge, a straight edge across the frame.
   */
  shape?: "edge" | "diagonal" | "circle" | "clock" | "doors" | "blinds";
  /**
   * How wide a wipe's edge is, 0 to 1 of the whole way (SPEC v0.4.46 row 61). Read only for kind wipe; absent means 0, a hard edge.
   */
  softness?: number;
  /**
   * A picture a wipe goes by in place of its shape (SPEC v0.4.46 row 61): an image asset, whose dark parts show the incoming scene first. Read only for kind wipe.
   */
  matteAssetId?: string;
  elementOverrides?: {
    [k: string]: unknown;
  };
}
export interface AutomationRule {
  id: Id;
  trigger: {
    kind:
      | "mediaEnd"
      | "mediaStart"
      | "timer"
      | "timeOfDay"
      | "audioLevel"
      | "hotkey"
      | "rssKeyword"
      | "streamHealth"
      | "stateChange";
    params?: {
      [k: string]: unknown;
    };
  };
  conditions?: {
    [k: string]: unknown;
  }[];
  action: {
    command: string;
    payload?: {
      [k: string]: unknown;
    };
  };
  enabled?: boolean;
}
export interface Plugin {
  id: Id;
  kind: "effect" | "element";
  source: string;
  version?: string;
  maxMemoryMib?: number;
  permissions?: ("network" | "disk" | "camera" | "microphone")[];
}
