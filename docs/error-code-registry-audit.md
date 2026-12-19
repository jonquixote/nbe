# Error-code registry audit (hardening N10, evidence for C1/C3/C4)

Date: 2026-12-14. Trees audited: `origin/main` (`5c8ab67`, #338) and the
split-brain stack tips `origin/sb-c1-unrouted` (#339), `origin/sb-c2-drops`
(#340), `origin/sb-unload` (#341). Method: enumerate the registry in all
three homes, enumerate every code actually emitted on each wire, and diff.
Companion evidence: `crates/nbe-protocol/tests/fixtures/command_payloads.json`
(shared per-command payload fixtures, this PR).

## The registry today: three homes, in exact agreement

21 codes, identical sets, already mirror-audited
(`crates/nbe-protocol/tests/mirror.rs`: `error_registry_matches_the_spec_exactly`,
`rust_and_typescript_agree_on_the_error_registry`):

`E_BAD_PAYLOAD`, `E_FORBIDDEN_STATE`, `E_NOT_FOUND`, `E_ASSET_MISSING`,
`E_DECODE`, `E_ENGINE`, `E_VERSION_CONFLICT`, `E_UNSUPPORTED`,
`E_UNSUPPORTED_FEATURE`, `E_AUTH`, `E_NO_HARDWARE_ENCODER`, `E_NETWORK`,
`E_PREFLIGHT_FAILED`, `E_AUDIO`, `E_DISK`, `E_TIMEOUT`, `E_TURN`, `E_ICE`,
`E_RATE_LIMITED`, `E_NO_ZEROCOPY`, `E_RECOVERING`.

Homes: SPEC §16 table (`docs/spec.v0.4.md` "Error code registry (normative)"),
`ErrorCode` in `crates/nbe-protocol/src/lib.rs` (enum + `ALL` + `as_str`),
`ErrorCodeSchema` in `packages/control-plane/src/protocol.ts`. The Swift
shell has no registry: `ErrorBody.code` is a free `String`
(`apps/nbe-macos/Sources/NBEProtocol/Frames.swift`), displayed, never
switched on exhaustively — it tolerates any code, which is why nothing
below breaks the board today. The control plane's own throws are
compiler-checked against the registry (`CpError.code: ErrorCode`), so
CP-originated command errors cannot drift. The drift is all on the
engine side of `directiveRefused`, whose code CP accepts as a free string
(`DirectiveRefusedFrameSchema.code: z.string()`, `protocol.ts`) and stores
for status/audit (`server.ts` `directiveRefused` handling,
`state.noteEngineRefusal`).

## Emitted but unregistered: the engine's refusal vocabulary

`DirectiveError::code()` (`crates/nbe-engine/src/directive.rs:63`) puts
these tokens on the wire today:

| Token | Variant | Registered neighbour | Gap |
|---|---|---|---|
| `E_NO_PACKAGE` | `NoPackage` | `E_NOT_FOUND` (entity in a package), `E_FORBIDDEN_STATE` (state precondition) | Neither says "no show is loaded"; recovery differs (load a show vs. fix the reference). |
| `E_FALLBACK_MISSING` | `FallbackMissing` | `E_ASSET_MISSING` | The slate asset exists in the package; it is not resident. Different operator action. |
| `E_IO` | `Io(#[from] io::Error)` | `E_DISK` (spec: disk *write* failed — recording/audit/journal) | Directive-path reads (manifest open) are not disk-full writes. |
| `E_INVALID` | `Invalid` fallback | `E_BAD_PAYLOAD` ("payload failed schema validation") | Same meaning, two spellings (see proposal). |
| `E_RECORD_TIMEOUT` | `Timeout` (record thread stop) | `E_TIMEOUT` | Spec reserves `E_TIMEOUT` for async network boundaries (TURN/WHIP/RSS). Conflating them sends the operator to the network for a stuck record thread. The code already documents this distinction in-tree. |
| `E_AAC_UNAVAILABLE` | via `finish_err` → `Invalid` leading token (record.start/stop, show.stop) | `E_AUDIO` | AAC encode refused (probe/open/mid-stream). The token is already documented in-tree as a stable wire token (`finish_err` comment, `record/mod.rs` Display). |
| `E_RECORD_INPUT` | via `finish_err` → `Invalid` leading token (same paths) | `E_BAD_PAYLOAD`, `E_AUDIO` | The inputs cannot become a recording (no units, no IDR, odd audio, absurd geometry). Also already a documented stable token in-tree. |

Registered reuse already happening: `E_FORBIDDEN_STATE`,
`E_NO_HARDWARE_ENCODER`, `E_DISK`, and — since #339 — `E_UNSUPPORTED` for
"no engine route", which is exactly right and needs no new code.

Two loose ends in the same function:

1. **Open-ended token extraction.** `Invalid(m)` keeps any leading
   `E_X:` token from its message (`leading_token`, `directive.rs:100`).
   Embedded tokens reaching the wire today: `E_BAD_PAYLOAD:` (direct
   literals, stream.start), `E_NO_ZEROCOPY:` / `E_NETWORK:`
   (`stream_err` wraps `StreamError`'s Display verbatim into `Invalid`)
   — all registered — and `E_AAC_UNAVAILABLE:` / `E_RECORD_INPUT:`
   (`finish_err` maps non-`Disk` `RecordError`s to
   `Invalid(other.to_string())`, so their Display tokens *become the
   wire code*, table above). The mechanism admits any future string as
   a wire code with no registry check anywhere on the path.
2. **`E_INVALID` is the fallback**, so most plain-word `Invalid`
   refusals ("show.load missing packagePath", …) surface as a code that
   exists nowhere in the registry, the spec, or either client enum.

Engine-local tokens that are **not** refusal codes (for completeness;
proposal below): `E_CLIP_DECODE` / `E_CLIP_MISSING` are a local variable
in `render.rs` embedded in the clip-failure itemEvent detail string
(`"held: E_CLIP_DECODE: clip … stopped decoding …"`), not an alert
`code` field. Two `kind_token()`s exist and are easily confused:
`DecodeError::kind_token()` (`nbe-decode`, values `noVideoTrack` /
`openFailed` / `decodeFailed`) is the one used at `directive.rs:450` as
an itemEvent detail; `RecordError::kind_token()` (`record/mod.rs`,
values `E_DISK` / `E_AAC_UNAVAILABLE` / `E_RECORD_INPUT`) has no
production callers — the record tokens reach the wire through the
`Display` + `finish_err` path in (1) above, not through `kind_token()`.

## The stack's deltas (audited tips #339–#341)

- **#339 (C1):** unrouted directives refuse `DirectiveError::Unsupported`
  → wire code `E_UNSUPPORTED` — already registered. No new code needed.
  CP-side refusals use `E_UNSUPPORTED_FEATURE` via `notBuilt`
  (`commands/element.ts`) — registered. ✓
- **#340 (C2):** no-render-node refusals are `E_ENGINE` with
  `details.reason = "noRenderNode"` (`dispatch.ts` step 5b, stack lines
  413–415), plus two programming-error `E_ENGINE` refusals (undeclared
  extra directives; >1 directive per version). Code registered ✓;
  the `reason` value is new unregistered taxonomy (see below).
- **#341 (show.unload):** no new codes; refusals ride existing paths.
- **C3 (ack semantics, not in any fetched ref at audit time):** per the
  coder's description, a command's error response will carry the
  engine's refusal code. That promotes the free-form `directiveRefused`
  code onto the operator wire as the command's `error.code` — at which
  point the seven unregistered tokens above become client-visible command
  codes, and `leading_token`'s open-endedness becomes a client-surface
  hole. The registry completion should land with or before C3.
- **C4 (load_package recheck):** `E_PREFLIGHT_FAILED` is already
  registered and already thrown CP-side (`commands/show.ts:50,99,102` on
  main). An engine-side recheck reusing it (via `Invalid`'s leading
  token, or a dedicated mapping) needs no registry change.

`details.reason` taxonomy — only two values ride **error details**
today: `recovering` (main, `server.ts`, with `E_RECOVERING`; spec'd) and
`noRenderNode` (#340 `dispatch.ts:415`, with `E_ENGINE`). One more rides
an *audit* detail on the stack: `backpressure` (#340 `server.ts:816`,
directive-drop audit rows). The other `reason`-shaped fields in the
tree are different carriers and should not be conflated with error
details: `seqGap` (with siblings `reconnect`, `internal`) is the
`resyncRequest` frame's enum (`protocol.ts` `ResyncRequestFrameSchema`);
`expired` / `revoked` are guest-link admit return values
(`guest-links.ts`), `confirmed` is a deck-guard onChange value; `hold`
is an internal automation parameter type (`"hold" | "unload"`, never
emitted as details); `index` is an internal recovery-decision field;
`loading` comes from `engineNotLoaded()`, whose caller keeps only its
`.message` for the `CpError` and drops the reason.

## Proposal (hybrid: register the directive vocabulary, map the duplicates)

1. **Add six codes to all three registry homes** (appended after
   `E_RECOVERING`, per precedent; the mirror audit compares sets, so
   order is free but keep the three in the same order). The spec's own
   precedent applies — `E_NO_ZEROCOPY` was promoted, not invented,
   because the token already existed in-tree with exactly this meaning;
   `E_AAC_UNAVAILABLE` and `E_RECORD_INPUT` are already documented in
   `finish_err` as stable tokens kept deliberately:
   - `E_NO_PACKAGE` — a directive arrived with no show loaded; load one first.
   - `E_FALLBACK_MISSING` — the fallback asset could not be read into residency at `show.load`; the load is refused (as merged in #348, SPEC v0.4.44 row 6).
   - `E_IO` — an `io::Error` surfaced as the engine's `Io` refusal on the directive path; distinct from `E_DISK`, a disk write/fullness failure (as merged in #348, SPEC v0.4.44 row 6).
   - `E_RECORD_TIMEOUT` — the record thread did not finish within its bounded wait (distinct from `E_TIMEOUT`, which stays reserved for async network boundaries).
   - `E_AAC_UNAVAILABLE` — AAC encoding was refused or failed (probe/open/mid-stream); there is no PCM fallback.
   - `E_RECORD_INPUT` — the inputs cannot become a recording (no units, no IDR, odd audio, absurd geometry).
2. **Retire `E_INVALID` by mapping, not registering:** `DirectiveError::code`
   for `Invalid` without a recognised leading token returns
   `E_BAD_PAYLOAD`. Constrain `leading_token` honouring to tokens in the
   registry (add an `ErrorCode::from_str` — none exists today, only
   `ALL` + `as_str`; unknown → `E_BAD_PAYLOAD`, original words preserved
   in `reason`). This closes the open-ended code space at the emitter,
   and the already-embedded registered tokens (`E_BAD_PAYLOAD`,
   `E_NO_ZEROCOPY`, `E_NETWORK`, plus the six above once registered)
   pass through unchanged.
3. **Constrain the CP receiver** (defence in depth, lands naturally with
   C3): `DirectiveRefusedFrameSchema.code` becomes a *transform* over
   the string — registry codes pass through, anything else maps to
   `E_ENGINE` with the original preserved (appended to the bounded,
   redacted `reason` or the audit detail; `noteEngineRefusal` has no
   details field today). A plain enum schema would be wrong here: an
   unknown code would fail the whole frame parse and drop the refusal
   silently, the opposite of the intent.
4. **Clip tokens are detail text, decide separately:**
   `E_CLIP_DECODE`/`E_CLIP_MISSING` sit inside the held-clip itemEvent
   detail string, which control-plane tests match on. They could map
   exactly onto registered `E_DECODE`/`E_ASSET_MISSING` (the
   `file_exists` branch already picks between those meanings) — worth
   doing when those consumers are checked, not silently. They are not
   refusal codes either way.
5. **`details.reason` gets a spec appendix** (one table: value → owning
   code → meaning, distinguishing error details from audit details and
   frame fields), starting with `recovering` (error, `E_RECOVERING`),
   `noRenderNode` (error, `E_ENGINE`, #340) and `backpressure` (audit
   detail, #340); new reasons land with their code in the same PR from
   then on.

Sequencing: (1)+(2) are one engine+protocol PR against the merged stack
(after #339–#341, with or before C3); the mirror audit already in tree
(`error_registry_matches_the_spec_exactly`,
`rust_and_typescript_agree_on_the_error_registry`) turns red if any of
the three homes is missed, which is the enforcement. Swift needs no
change (free string, display-only). No code in this audit PR: it is
evidence and proposal, per the hardening lane's rules; implementation
is the coder's call on the hybrid vs. register-all alternative.

## Companion: payload fixtures

`crates/nbe-protocol/tests/fixtures/command_payloads.json` (this PR)
gives every §16 command a valid and an invalid case, consumed by
`packages/control-plane/src/payload-fixtures.test.ts` (zod parse/refuse +
exact coverage vs `CommandPayloadSchemas`) and by
`command_payload_fixtures_cover_the_command_surface` in the Rust mirror
(exact coverage vs both `CommandPayloadSchemas` and `command::ALL`,
named object payloads). Rust has no per-command payload types for client
commands (the engine parses ad-hoc), so the Rust half pins coverage and
shape; typed payloads (`view.take`'s directive payload,
`take_payloads.json`) keep their existing typed fixture. When typed
payloads land, the fixture cases are already there to deserialize.
