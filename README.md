# NBE — News Broadcasting Engine

Manifest-driven live news playout system: a Rust/wgpu real-time compositor driven by a TypeScript control plane. Built for an independent, self-hosted worker news network.

**Status:** working end to end on the reference machine (Intel MacBook Pro, discrete AMD graphics): manifest-driven playout of clips, loops, graphics, ticker and clock; cut and mix takes; the overlay (DSK) level; fallback slate and fade to black; the full audio chain (buses, ducking, soundboard, compressor, limiter, auto-level to a loudness target); camera and WHIP guest inputs with mix-minus; recording and RTMP/RTMPS streaming; captions (`caption.cue` and an item's `captions[]`, WebVTT beside each take and served beside the stream); the program and the Preview over WHEP behind a controller token, on the LAN with `scripts/nbe up --lan`; automation; the macOS operator board and a Stream Deck XL through Companion. Not built yet: groups, sub-scenes, scene extension, wipe/sting/move/DVE transitions, chroma key and plugins. Preflight names any of these a package uses (SPEC §19.2.2). Normative spec: **SPEC v0.4** (`docs/spec.v0.4.md`; `SPEC.md` is the signpost) — the self-contained composable broadcast language: two-axis model, state-diff transitions, overlays, automation, plugins, quality profiles, abuse model. v0.4 is the midpoint review's revision: it corrects the target hardware to the Intel Mac with discrete graphics, adds the package resource model, and retires the `sequenceRef` hook.

## Specification

| Document | Role |
|---|---|
| `docs/spec.v0.4.md` | Current normative specification (v0.4, self-contained) |
| `docs/spec.v0.3.md` | Superseded (v0.3, patch level v0.3.3) |
| `SPEC.md` | Signpost to the current version |
| `schemas/manifest.v0.4.json` | Normative show-manifest JSON Schema (byte-exact artifact, CI-validated) |
| `schemas/manifest.v0.2.json` | Prior schema version |
| `VOCABULARY.md` | Canonical expandable vocabulary ledger |
| `docs/spec.v0.1.md` | Historical base specification (WNBE-era naming) |
| `docs/spec.v0.2.md` | Historical amendment document |

## Layout

| Path | Contents |
|---|---|
| `schemas/` | Normative manifest JSON Schemas |
| `crates/nbe-core` | Shared types, manifest model, rundown state machine, preflight report types |
| `crates/nbe-decode` | Hardware video decode (AVFoundation / VideoToolbox) |
| `crates/nbe-engine` | wgpu compositor, audio graph, master clock |
| `crates/nbe-preflight` | CI-runnable show-package validator |
| `crates/nbe-protocol` | WebSocket command API types (serde) |
| `packages/control-plane` | TypeScript/Node rundown engine + command bus, Companion bridge |
| `apps/nbe-macos` | Swift operator board (macOS) |
| `shows/first_show` | A complete synthesized show package (`scripts/make-first-show.py`) |
| `scripts/` | Fixture and show generators, soak drivers, maintenance |
| `tools/sysmon` | System sampler used by soaks |
| `agents/prompts` | Reproducible coding-agent prompts |
| `templates/graphics` | Engine-development graphics assets only; show templates and fonts live in each package |
| `tests/fixtures` | Seeded valid/invalid show packages (v0.2, v0.3, overlay, dress) |
| `tests/integration` | Placeholder; integration tests live in each crate's `tests/` and `packages/control-plane/src/*.e2e.ts` |
| `docs/` | Spec versions, design records, the soak protocol and findings register |

## Quickstart

Run a show on this Mac with one command:

```bash
scripts/nbe check   # read-only: disk, power, lid, sleep, ports, binaries; changes nothing
scripts/nbe up      # check, build the engine and the show checker if stale, start MediaMTX, the control
                    # plane, the engine, the Companion bridge and the board, load
                    # shows/first_show
scripts/nbe status  # what is running, and the show's state
scripts/nbe down    # stop everything and delete this session's tokens
```

That runs this checkout. `scripts/nbe-build stable` (main) and `scripts/nbe-build
latest` (what is checked out) make builds that are ready to run from any folder as
`~/.nbe/bin/nbe-stable` and `~/.nbe/bin/nbe-latest`; each says which build it is.

`scripts/nbe` with no command prints every option (`--show DIR`, `--audio
null`, `--no-deck`, `--no-board`, `--force`, …; `NBE_DRY_RUN=1 scripts/nbe up`
prints the plan and starts nothing). Session tokens live in `~/.nbe/tokens` (0600, never
printed); logs in `~/.nbe/run`. MediaMTX listens on 127.0.0.1 only: 19350 (RTMP, the
stream target), 8554 (RTSP, guest reads) and 8889 (WebRTC, guest publishes); it asks
the control plane about every publish and read, so a guest needs a link from
`guest.link` (SPEC §9.6.1). Reaching guests on other machines is a firewall step still
to come.

Developer checks:

```bash
cargo check --workspace
cargo run -p nbe-preflight -- --package-path ./tests/fixtures/valid_show
```

Weekly habit on the dev machine: `./scripts/clean-stale.sh` prunes stale
build artifacts (cargo-sweep when installed, else the incremental cache,
which stays empty under the workspace's `incremental = false`) and reports
reclaimed space.

## License

MIT OR Apache-2.0
