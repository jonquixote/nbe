# NBE Implementation Standards

The repeatable quality bar for every implementation prompt (02 onward). Prompt 01 is the reference implementation of this standard. `docs/prompt-01-definition-of-done.md` shows the standard applied and accepted.

Normative vocabulary: `View`, `Element`, `Sequence`, `Item` — never Program, Layer, Segment, Subsegment outside migration code and tests.

---

## 1. Schema-driven typed models

Any prompt that introduces or extends a typed representation of a JSON Schema MUST:

1. **Map completely** — every schema `properties` entry, `enum` value, and conditional (`if`/`then`) has a corresponding typed field, variant, or guard. No partial mirrors.
2. **Prove the mapping with a round-trip test using real fixtures**: deserialize fixture → typed model → serialize → re-validate against the schema. This test MUST fail if any field, variant, or optionality drifts. It is mandatory, not optional.
3. **Run an enum audit** when touching enums: compare each Rust/TS enum variant against the schema enum literal-by-literal, including capitalization and punctuation (`"HH:mm:ss"`, `"nv12Alpha"`, numeric enums like `frameRate: [30, 60]`). String-renamed variants are the historical bug class; check them first.
4. **Treat the schema as normative and immutable**: `schemas/*.json` changes are spec revisions, not prompt work. Alignment flows schema → code, never the reverse.

Reference pattern: `crates/nbe-core/src/manifest.rs` + `crates/nbe-core/tests/model.rs`.

## 2. Strict CI contracts

Any prompt that introduces a binary, fixture, or externally observable behaviour MUST add a CI gate that asserts **exact** outcomes:

1. Exit codes by value (e.g., `expected exit 2`, not "non-zero").
2. Key outputs: generated files, required strings in those files (e.g., `airReady` true, `migrationRequired` + `nbe-migrate` in the v0.2 rejection report).
3. Behavioural invariants where measurable (e.g., "recording is playable after SIGKILL", "OBS comparison table populated from measurement").

A gate that passes on any failure mode is not a gate. CI MUST fail loudly and name what it expected.

## 2a. Falsification (standing review step)

A green suite is evidence only if it could have been red. Every prompt's review
includes a **falsification pass**: for each behaviour the prompt claims to
deliver, delete or disable that behaviour in the production code and re-run the
suite. Record which tests failed.

The output is a table, and it belongs in the completion report:

| Behaviour removed | Tests that failed |
|---|---|
| … | … |

Rules:

1. **Every claimed behaviour needs at least one test that fails without it.** A
   behaviour whose removal breaks nothing is untested, whatever the suite's
   pass count says.
2. **Falsify the production path, not the test.** Removing an assertion proves
   nothing; removing the code the assertion is supposed to exercise proves
   everything.
3. **Restore and re-run.** The report states the suite is green again after the
   experiment, and the working tree is clean. **Commit the work before
   falsifying it** — the restore step is `git checkout`, which discards
   uncommitted changes, so falsifying an uncommitted fix deletes the fix; this
   trap has been sprung six times on this project. The rule covers the pass
   itself: **do not edit during a falsification pass.** The restore step is
   indiscriminate — it discards a fix written between two cases just as readily
   as it discards the mutation. Finish the pass, commit, then resume editing.
   That is the seventh instance. And **a falsification battery leaves stale
   binaries** — the last mutation compiled is the one still in `target/`, so
   rebuild from the restored tree before trusting any number you measure
   afterwards; the v0.4 close-out pass nearly filed a false HIGH regression off
   an artifact built under a mutation it had already reverted. And **know what
   your restore actually restores**: `git checkout <commit> -- <path>` *stages*
   what it writes, so a following `git checkout -- .` restores from the index
   and silently keeps the other commit's sources. `git reset --hard HEAD` is the
   restore. The 07-spine pass caught this only because `git status` said 7 where
   it expected 0 — the eighth variant of this trap, and the first that survives
   a restore that looks like it worked. The ninth is **a full disk**: `cargo
   build` truncated a release binary to 1,712 bytes and still exited through the
   pass's pipeline without a visible error, so the next probe failed with
   `exit 127` and read like a defect in the code under test. On a machine under
   disk pressure, check the artifact's size or hash after a build before
   trusting anything measured with it — same class as the stale binary, new
   cause, and this one leaves no dirty file to notice.
4. **A test that passes with its behaviour deleted is a defect**, and is fixed
   or deleted in the same change — not carried as coverage.
5. **Evidence pastes are complete.** Pipes that truncate output (`head`,
   `tail`) or swallow exit status are forbidden in falsification and gate
   evidence. If length forces truncation, state the total count and what was
   cut. Truncation has produced a false claim three times here: a
   falsification piped through `head -1` that swallowed its exit status, a
   `head -1` that masked a smoke-path exit code, and a `head -4` that cut the
   fourth of four `tsc` errors and put "three errors" into a commit message
   permanently.
6. **A commit's message names what it carries.** `chore`, `fix`, `refactor`
   and formatting commits carry only what their label says; features, tests,
   and records never ride under a formatting label. And **the label is never
   evidence of content**: a review that samples commits reads every diff, so
   "skipped, it was labeled chore" is a finding about the review, not about the
   commit. Both halves come from one incident on this branch. `9872cd7`, titled
   `chore: rustfmt`, carried +552/-17 — the render harness, five golden-frame
   tests, the step-5 records, and a 131-line plan document. The review that
   followed sampled 9 of its 10 commits, trusted the tenth's label, and on that
   basis reported the render suite and the records as absent. The commit made
   the claim possible; the review made it.

7. **A test that claims a path it never enters is not a guard.** A test
   asserting behaviour on path X must reach X by dispatch or drive — through the
   handler, the command, the real entry point — not by writing X's *effects*
   into state and asserting on those. Setting up the post-conditions by hand and
   checking them proves the assertion runs; it proves nothing about the code
   that was supposed to produce them, and the test's name then makes a promise
   the suite cannot keep.

   The tell is a name that says one thing and a body that reaches another:
   `overlay_persists_across_take` and `animation_immune_to_take` both installed
   a transition straight into `state.transition` via a `set_mix` helper, so
   neither ever entered `DirectiveHandler::on_take`. Re-keying every in-flight
   overlay animation inside `on_take` left all thirteen tests in that file
   green. The same helper had already invalidated a falsification probe during
   the Prompt 07 step-5c pass, where a reviewer concluded `on_take` was dead
   code for the overlay case — a correct observation about the test, read as an
   observation about the engine.

   So the rule has a second half, for reviews: **a finding that names an
   un-entered path is a finding about the test, not about the code.** The
   behaviour may be perfectly correct — in both instances above it was — and the
   guard still has to be rebuilt before the claim can be trusted. Where a
   direct-install shortcut is genuinely right (a test about compositing against
   a transition that is already armed, say), name it for what it is: the helper
   is now `install_transition_directly`, and its doc comment says it is not the
   take path.

8. **A floor that is green about what it cannot see is not a floor.** A check
   whose subject is absent — skipped, unreachable, filtered away, or never
   sampled — reports on its own execution and nothing else. The fix is always
   the same and it is never "lower the bar": **make the check see the thing it
   claims to check**, and make it say out loud when it could not.

   Five instances, all on this project, all found by someone asking what a
   green actually covered:

   - **The Prompt 09 floors counted `passed`.** A capability-gated skip reports
     `ok`, so forcing the hardware encoder absent satisfied all ten floors while
     exercising nothing. Fixed by counting two numbers, not one: `ran`, and
     `exercised = ran - skipped`, with the skip markers grepped from the
     suite's own output (PR #18's fix round).
   - **Take-path guards that never dispatched.** Tests named for behaviour on
     the take path installed that path's *effects* into state directly and
     asserted on them; deleting the code under test left them green. Three
     instances across three suites. That is rule 7, and it is this rule's
     sibling — rule 7 is about a test that cannot reach its subject, this one
     about a gate that cannot see its subject.
   - **A wall-clock bound that measured the machine.** The audio-tap push
     latency assertion passed at load 2.58 and failed at load ~5 and ~30 on the
     same binary, so what it gated was the runner's mood. Rebound out of the
     default suite to the soak, where quiescence is a checked precondition and
     a violation is VOID rather than a failure (R9).
   - **A mirror fixture's `None` agreeing with itself.** The Rust→TypeScript
     field audit sampled two new optional fields as `None`; they were
     `skip_serializing_if`, so they serialized to nothing, so the key-set check
     never saw them, so the agreement held while TypeScript knew nothing about
     them. The suite read 16/16 and the `.strict()` schema would have rejected
     the first real tick carrying a value. Any optional field in an audit
     fixture must be sampled with a VALUE.
   - **A verification harness that filtered itself to zero.** PR #26's two-key
     pass built a multi-target `cargo test` invocation in a shell loop; the
     repeated `--test` flags did not survive, cargo read the trailing name as a
     *filter*, and all 23 suites reported `0 passed; N filtered out` with exit
     0. Green about nothing, in the pass whose job is catching exactly that.
     Caught only because the total was zero — a subtler filter would have
     passed. The rule binds the reviewer's own tools.

   The tell is a number that cannot move: if there is no input to the check that
   would turn it red, it is reporting on itself. **Before trusting a floor, ask
   what it reads when the thing it guards is absent** — and if the answer is
   "green", the floor is decoration. A check that cannot cover its subject on
   this machine is still worth having, but it must say which parts went
   unexercised on every run (§2b, and the gate split in
   `docs/soak-protocol.md`), so its green is never mistaken for coverage it does
   not have.

9. **No CI bound within about 10× of its largest reading, unless it lives
   in the normative lane** (the user's brief of 2026-11-07, §5). An upper
   bound on a measured wall-clock quantity that reddens a test on every
   machine starts measuring the runner once its readings come within reach
   of it: R9's audio-tap push, R39's cadence guards, R51's stream share (5 ms,
   read at 4.88 ms and then 10.77 ms on `macos-15` runners). A new or changed
   every-machine bound sits at about ten times its largest reading on record
   or more. A bound that cannot is asserted on the normative machine only,
   with the structure it stands for asserted on every machine and one
   `SKIP normative:` line on a runner (R51's pattern: #86 for
   `transport_death`, #90 for `live_loop`). A hang guard (R36's and R51's
   30 s `HANG`) measures nothing and is not such a bound. A bound that prints
   its reading only when it fails has no recorded headroom; it is listed, not
   trusted.

   **The watch list** (every-machine wall-clock bounds near their readings;
   revisited on any breach; the user's rulings of 2026-11-06 and
   2026-11-07):
   - `live_loop`'s stream share, 5 ms on every machine: highest 0.53 ms until
     main's `9253d8a` read 1.77 ms (`42363193570`), inside 3×; moved to the
     normative lane by #90 (the user's ruling of 2026-11-07, item 3).
   - The dress's rise deadline (`RISE_BACKSTOP_MS`, 10,000 ms, every
     machine): highest 5,025 ms before #81; since #81 at most 2,032 ms
     (step 4, `b71b3c9`) and 2,005 ms (step 6, `55aaefe`), limit over highest
     about 4.9. Inside this rule's 10×; it predates the rule, and moving it is
     the user's ruling.
   - The dress's step 11 file duration against the wall take (about 107 ms):
     R53. Moved to the normative lane after its further breach (#356's dress
     run `49753569737`, 108 ms against 107.3; the operator's ruling, read
     2026-12-17). A runner asserts the structure and prints the reading on a
     `STEP 11 DURATION:` line, so its headroom is now recorded.
   - The end-to-ends' poll deadlines (the user's brief of 2026-11-08, §7):
     `REPORT_MS` 20 s in `package-reconcile` (its `reconnect()` among them)
     and `resync-end`, 10 s in `recall` and `take-duration`, 5 s in
     `slate-release`; `resync-request`'s `APPLY_MS` 10 s; the 30 s
     registration waits. CI's first draws have reached 5,436.7 ms (R32's
     third sighting), inside 4× of the 20 s; whether any shorter wait spans
     a first draw is not read.
   - **The bounds that print only when they fail** (every poll deadline
     above among them; the step 11 file duration printed its failures only
     until R53's move) have no recorded
     headroom: each is listed here, not trusted, until it prints its reading
     when it passes.

This step exists because it has caught real absence twice: a control-plane
bridge that delivered no directives, and a compositor where deleting the whole
render path left 7 of 8 tests passing.

## 2b. Test counts come from CI

Test totals reported in a completion message MUST be the summary lines the test
runners printed, not a hand-tallied figure. The `rust` and `control-plane` CI
jobs echo their summaries in a collapsed group for exactly this purpose; quote
those lines. Arithmetic across suites has been wrong often enough that it is no
longer an acceptable source.

**A job's conclusion is not its tests.** Bookends, gates and two-key passes
read a CI run per test: the runner's own `# tests`, `# pass` and `# fail`
lines, and every `not ok`. They never read a job's conclusion. A job can
conclude success over failing tests, through `continue-on-error` or through a
tolerance band inside a step. **A green job over failing tests is a red run**,
and it is recorded as one.

The counterexample: two merge bookends recorded the dress rehearsal as "all
green" from its job conclusion while 1 and 2 of its 16 tests had failed
(`docs/prompt-map-07-13.md`, Finding R12).

*Provenance, as v0.4.2 row 2 set the precedent: this rule is the user's word of
2026-10-03, and it arrived inside PR #35's ride-along rather than on its own.*

**After every merge, main's push run at that merge commit is read, per
test, before the next step** (the user's ruling of 2026-11-08, 03:00). Every
job, job-exact: the floors, the fixtures, the dress's counts and its
backstop row. Diffing the merged message is not a reading of the run. A red
there gets its row before the next step starts. The rule came from a miss:
main's push run at `dc3f4cb` (#91's merge, `42448857646`) went red on the
control-plane, R32's fifth sighting, and sat unread for about five hours,
because only #91's message had been diffed. The sweep that followed read
every main push run since `67592e7` (`docs/prompt-map-07-13.md`, the
records of 2026-11-07 to 2026-11-08).

**Reading a rerun's attempts** (the user's ruling of 2026-10-20, from PR
#59's second-key pass; the third trap added at #59's bookend). Three traps:

- **`gh run view <run> --log --job <id>` serves the run's latest attempt**,
  whichever attempt the job id belongs to: attempt 1's job id returned
  attempt 2's log, identical by md5.
- **`gh api …/actions/jobs/<id>/logs` refuses without
  `--allow-escape-sequences`.** It prints a one-line refusal, not the log.
- **`gh run rerun --failed` executes only the failed jobs.** The passed jobs
  appear in the new attempt as carried copies: new job ids, the original
  `started_at` and logs. Read a job's `started_at` before counting it as a
  run.

A specific attempt's log comes from `gh api --allow-escape-sequences
repos/<owner>/<repo>/actions/jobs/<job-id>/logs` (job-exact) or `gh run view
<run> --attempt <n> --log` (attempt-exact, the whole run). Every reading of a
rerun names its retrieval route. A rerun also replaces the run's same-named
artifact, so an earlier attempt's artifact figures are retrievable only if
they were read before the rerun.

**A rerun reading names which jobs actually executed** (the user's ruling of
2026-10-20, item 4; recorded at PR #60's bookend). A carried copy has a fresh
job id and the original `started_at` and log; it is not a run.

**How floors are counted** (the two-key pass on PR #64, ruled 2026-10-21).
- In the rust job, a **floor line** is a gate line of the form
  `<suite>: ran=N skipped=… exercised=… (floors …)`.
- The `<suite> tests that ran: N` lines are **count gates**. They are read
  beside the floor lines and named separately.
- The workspace `TOTAL` line is a summary, not a gate.
- A floor or a count gate **moves when its threshold in `ci.yml` changes**,
  not when a count changes.
- **A pattern counted in a log excludes the floor script's own echo of it**
  (the user's ruling of 2026-10-26, on #71's bookend). The
  `prompt11_watchdog` floor prints its script, whose `grep -vc '^SKIP
  normative:'` carries the pattern, so a plain count of `SKIP normative:`
  read 9 where the tests printed 8. Count the tests' lines, never the
  script's. A count gate is unaffected: it counts tests, not these lines.
- **A reading reports the kept summary's printed figure** (the user's
  rulings of 2026-10-26, on #74's two-key pass and its bookend: the 1 ms in
  a median is convention). The R32 reproducer prints the upper of the two
  middle values as its median (3870 over 50 runs); a figure the reading
  re-derives (3869, the middle pair's mean rounded half up) is noted as
  re-derived.

## 2c. Records and mandated text

Text mandated verbatim by a prompt stays verbatim until the mandating authority
ratifies a change. A later commit may merge or reword it only with disclosure in
its report; absent disclosure and ratification, absence of the mandated text is
a finding.

Merging two records sections is often the right call — sections that disagree
with each other are worse than sections that repeat each other. The rule does
not forbid the merge; it forbids the merge going unrecorded. State it in the
report, and leave the merged section carrying every half of the substance the
original mandate covered.

**Post-merge records ride the next PR** (the user's word of 2026-10-12). Some
records can only be written after a merge, such as a queue line struck FIXED
by the merge SHA, or a finding's closure line. They land in the next pull
request to main, never as a direct push: main takes pull-request merges only.
The first instance is `b806d06` in PR #41, which struck PR #40's queue line
FIXED by `b961cc5`.

## 3. Prompt structure

Every implementation prompt uses this skeleton:

1. **Status & assumptions** — what is already true, with references.
2. **Goals** — what this prompt delivers.
3. **Constraints** — what MUST NOT change, explicitly.
4. **Work items** — numbered steps.
5. **Tests & CI expectations** — required new tests, required CI changes.
6. **Reporting obligations** — what the "done" message must contain.

Every prompt MUST also state, in its constraints:

- **Forbidden changes** (e.g., no schema edits, no changes to existing exit codes, no scope growth).
- **New tests required** and **CI changes required**.

## 4. Hygiene vs behaviour

- **Hygiene**: caching, logging, error-type tightening, path cleanup, dependency trimming. Hygiene-only prompts MUST NOT alter runtime behaviour.
- **Proof of hygiene**: all prior tests remain unchanged and green. If a hygiene change requires modifying an existing test, it is a behaviour change — reclassify it and say so.
- **Behaviour**: anything observable by a caller, a test, a CI gate, or an operator. Behaviour changes require their own prompt and acceptance criteria.
- **Verify a build artifact before a later step consumes it.** Any build step
  whose output a later step uses MUST verify that output first — a size sanity
  floor, a recorded hash, or a smoke execution. Rationale: under disk pressure
  `cargo build` has produced a truncated 1,712-byte "release binary" **with a
  clean exit code**; the consumer then failed `exit 127` and the failure read as
  a defect in the code under test rather than in the build. Verify the artifact
  at build time, not at probe time — a probe that fails for a build reason costs
   a whole debugging session pointed at the wrong file.

 - **Target hygiene is the agent's duty on this machine.** Incremental build
   state is pruned after any falsification battery (`./scripts/clean-stale.sh`),
   and a build that leaves `target/` above **40 GB** is reported, not tolerated
   (the 32 GB reading at ~600 MB free on 2026-09-14 is the counterexample; the
   ceiling leaves headroom for 09's media and rehearsal artifacts).

   **Ratified 2026-09-17, with its birth recorded (§2c).** This rule did not
   arrive the way the others did. Every other rule in this document landed as
   its own separately-authorized change; this one appeared inside PR #18, a
   feature PR, as the output of an authorized disk-triage interrupt — the build
   cache had filled the disk mid-session and 09's media and rehearsal artifacts
   needed the headroom. The two-key pass over that PR flagged it as a normative
   rule arriving as a side effect, and the user's nod is now explicit rather
   than inferred from the merge. Also recorded in SPEC v0.4.2's changelog, so a
   reader who finds the rule from either direction finds how it got here.

## 4a. Blocked work items

When a prompt contains independent work items and one is blocked by a false assumption in
the prompt, complete the independent items, stop the blocked item at the decision point,
and report both. Halt the entire prompt only when the items share files or code paths, or
when the block undermines the prompt's premise. A blocked item is reported with: the false
assumption, the measurement that disproved it, the candidate resolutions, and why each is
a decision above the agent's authority.

## 5. Definition of done (all prompts)

Inherited from SPEC Section 23, extended:

```text
schema-valid
state-safe
telemetry-visible
acceptance-tested
mix-minus-safe
click-free
loop-budget-accounted
sandbox-verified
degradation-ordered
model-round-trip-pinned      (Prompt 01c)
ci-gated-exactly             (Prompt 01c)
```
