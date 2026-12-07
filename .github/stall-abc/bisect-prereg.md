# Stall bisect #309..#315 — pre-registration (written before any bisect run)

Trigger: set 1 (run 47889585253) read against amendment 1: (a) main 411812c vs (b) a7ea141
fires A2 on p95 (40501 us vs 14105 us; floor 20 ms met, ratio 2.87x). A1 did not fire (0/8 vs 0/8).
Order (user, 2026-12-07): "If rule 1 or 2 fires for (a) vs (b), stop and report; bisect #309..#315 on CI."

## Arms (one CI run, same macos-15 pool, shard-major order, 8 jobs x 5 runs each, set-1 method:
the one test alone, identical perl instrumentation)
- b = a7ea14141e9e63b2c4d4c6bde8dce587fcc3ac7b (before #309) — control
- 1 = 913c810 #309 (loudness + true peak on the tick)
- 2 = ba2da3a #310 (master compressor, gentle default)
- 3 = a94559e #311 (master auto-level + audio.loudness alert)
- 4 = cb7650b #314 (auto-level ships off; presets labeled)
- a = 411812c #315 (dynamics switch, presets, compressor controls, analyzer) — endpoint control

## Rule (fixed now)
"Fires" for arm X vs arm Y = amendment 1 unchanged: A1 one-sided Fisher on jobs (8 v 8) p <= 0.05,
OR A2 max or nearest-rank p95 (38th of 40) of X >= 20 ms AND >= 2x Y's.
1. Reproduction check: if a vs b does not fire in this run, the set-1 effect did not reproduce;
   no culprit is named; report "not reproduced in the bisect run" with all numbers.
2. If a vs b fires: culprit = the earliest arm in order 1,2,3,4,a that fires vs b AND every later
   arm also fires vs b (monotone). Report that PR as the culprit candidate.
3. If firing is not monotone (some later arm does not fire), no culprit is named; report the pattern.
4. Descriptive only (no verdict weight): each arm vs its predecessor, and medians.
Arms are never pooled with set 1 or set 2. A not-acquired job is rerun (no result, not a sample).
A culprit named here is a candidate for a cause, not a cause; a code-read follows, labelled.
