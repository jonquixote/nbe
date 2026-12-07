# Amendment 1 to the stall-abc rule (2026-12-07 10:25:38 PST), before any result is read

Operator's order, 2026-12-07. Amends results.md (sha256 24ce117870c331fe2fc990f6858f13823f7b22dc0064f92b2f0644de1e6b2109, pre-registered 10:20 PST).
Nothing from run 47889585253 has been read: no job log, no job conclusion, no watcher output.
The watcher (ci-wait.sh) prints only at the run's end and has not ended.

## A1. Failure count: job level replaces Fisher on runs
- The unit is the JOB (5 runs on one runner are not independent). Per arm, count the 8 jobs
  with any run whose worst cycle is >= 100 ms. Also report the run-level count (of 40);
  the run count is descriptive only and decides nothing.
- Struck: "fails(a) - fails(b) >= 4 AND one-sided Fisher p <= 0.05 (40 vs 40)". That clause was
  weaker than it read: 4 vs 0 of 40 gives one-sided Fisher p = 0.0578, so it needed 5 vs 0
  (p = 0.0274), and it treated correlated runs as independent.
- New: (a) is clearly worse on failures if the one-sided Fisher exact test on jobs (8 vs 8)
  gives p <= 0.05. Reference points: 4 vs 0 p = 0.0385 (qualifies); 3 vs 0 p = 0.100;
  5 vs 1 p = 0.0594; 6 vs 2 p = 0.0660 (none of those three qualify).

## A2. Worst-cycle distribution: max and p95, not the median
- Struck: "median worst(a) >= 2 x median worst(b)".
- Per arm over the valid runs: max, and p95 by nearest rank (the 38th of 40 sorted ascending;
  ceil(0.95 n) when n < 40).
- New: (a) is clearly worse on distribution if, for max or for p95, (a)'s value is >= 20 ms
  (absolute floor: below it no ratio counts) AND >= 2 x (b)'s value.
- (a) is CLEARLY WORSE than (b) if A1 OR A2 holds. Then: find the cause (bisect #309..#315 on CI).

## A3. Load: set 1 runs alone; a second set runs inside the full suite
- Set 1 (run 47889585253): after the build, the one test runs alone, 5 times in sequence
  (cargo test -p nbe-engine --test device_audio -- --exact ...). No parallel load.
- Set 2 (added now): same arms (a) 411812c, (b) a7ea141, (c) 940d277; 8 jobs per arm, shard-major;
  macos-15; CI's env (NBE_AUDIO_SINK=null, NBE_LOCK_TIMING=1) and CI's ffmpeg/ffprobe step.
  Each job builds, then runs CI's command, cargo test --workspace --no-fail-fast, 5 times:
  40 stall-test samples per arm under the suite's own parallel load. The worst cycle goes to a
  file named by STALL_WORST_FILE (identical instrumentation in every arm, after the measurement,
  before the assertion), because a passing test's stderr is captured. Workflow stall-abc-suite.yml,
  branch exp/stall-abc-suite, never merged.
- Set 2 is read by the same rule (A1, A2, A4), separately from set 1; sets are not pooled.
  A sample is missing if the suite never ran the stall test; a suite whose other tests fail still counts.

## A4. A no-difference result and the power
- If neither A1 nor A2 holds, the result is recorded as "no evidence of a difference at this
  power", not "runners".
- Power (job rule, (b) assumed clean, 5 runs per job): A1 detects with 80% probability only a
  per-run failure rate in (a) of about 16% (58% of jobs failing). One sighting so far (one
  failing rust run of several on #316/main) suggests a far lower rate, so set 1 and set 2 are
  each likely to return "no evidence at this power". For scale: seeing even one failure in 40
  runs with 80% probability needs a per-run rate of about 3.9%.
- (c) is read against (a) by the same amended rule. #317 and #318 stay held until this is read.
