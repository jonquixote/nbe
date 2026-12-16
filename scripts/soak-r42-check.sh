#!/usr/bin/env bash
# The check of scripts/soak-r42.sh's classification, with the stub harness
# (scripts/soak-r42-stub.mjs) in place of the measure harness: no engine, no
# GPU, no ffprobe. Re-run it after any change to soak-r42.sh:
#
#   scripts/soak-r42-check.sh
#
# Each case runs soak-r42.sh once (with --stub, but for the cases that run it
# without) under a kill timer and checks its exit code,
# one line its output must hold, one it must not, and that no nbe-engine is
# left when it ends. It proves how the script classifies what a harness hands
# it: not the real harness, the engine or ffprobe (the rehearsal shows those).
#
# The load gate is opened (SOAK_ADMIT and SOAK_KEEP far above any load), so the
# check gives the same answer on a loaded machine or a CI runner: nothing here
# is timed. The admission case closes it instead (SOAK_ADMIT=0, so no load
# admits) with a short bound (SOAK_ADMIT_WAIT_S=15) in place of the soak's 30
# minutes. The hang case uses a 10 s show kill timer (SOAK_ALARM_S) in place of
# the soak's 40 minutes. The indexer cases hand the script a process list
# (SOAK_STUB_PS); the admission-after-a-finding case hands it the loads it reads
# (SOAK_STUB_LOADS): the first show admitted and kept, the second never admitted.
#
# macOS (the soak script reads vm.loadavg and the power log); needs node, cc
# and perl. It refuses to start while an nbe-engine runs, since the soak
# script's stray check would kill it.
#
# Exit: 0 every case as expected, 1 a case not as expected, 2 could not run.
set -uo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPT="$REPO/scripts/soak-r42.sh"
STUB="$REPO/scripts/soak-r42-stub.mjs"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/soak-r42-check.XXXXXX")"
engines() { pgrep -x nbe-engine | paste -sd, -; }

for t in node cc perl pgrep; do
  command -v "$t" >/dev/null || { echo "soak-r42-check: $t is missing" >&2; exit 2; }
done
[ -z "$(engines)" ] || { echo "soak-r42-check: an nbe-engine is running (pids $(engines)); the check would kill it" >&2; exit 2; }

# Fake ffprobes (2026-11-28): the pre-flight runs ffprobe on a test file, in
# stub runs too, so every case gets a working one by default (SOAK_FFPROBE).
# The check never depends on this machine's ffprobe.
mkprobe() { printf '#!/bin/sh\n%s\n' "$2" > "$WORK/$1"; chmod +x "$WORK/$1"; echo "$WORK/$1"; }
GOODPROBE="$(mkprobe probe-good.sh 'case "$1" in -version) echo "ffprobe version stub";; *) echo 0.100000;; esac')"
CRASHPROBE="$(mkprobe probe-crash.sh 'echo "dyld[1]: Library not loaded: /usr/local/opt/ggml/lib/libggml.0.dylib" >&2; exit 134')"
EMPTYPROBE="$(mkprobe probe-empty.sh 'exit 0')"

ok=0; bad=0
# case name | stub case | extra environment | expected exit | a line the output must hold | a line it must not ("" for none)
# | the script's arguments (--stub when left out)
check() {
  local name=$1 kase=$2 extra=$3 want=$4 must=$5 mustnt=$6 args=${7---stub} out="$WORK/$1"
  local log="$out.log" rc
  # shellcheck disable=SC2086 # $extra is a list of NAME=value words; $args is empty or --stub
  # Run from $WORK, so a case's relative SOAK_OUT lands there.
  (cd "$WORK" && env SOAK_FFPROBE="$GOODPROBE" SOAK_HARNESS="$STUB" SOAK_STUB_CASE="$kase" SOAK_OUT="$out" SOAK_ADMIT=1000 SOAK_KEEP=1000 $extra \
    perl -e 'alarm 180; exec @ARGV' bash "$SCRIPT" $args) > "$log" 2>&1
  rc=$?
  judge "$name" "$rc" "$want" "$must" "$mustnt" "$log"
}
# name | exit | expected exit | a line the file must hold | a line it must not ("" for none) | the file (a case's output)
judge() {
  local name=$1 rc=$2 want=$3 must=$4 mustnt=$5 log=$6 left why=""
  left="$(engines)"
  # shellcheck disable=SC2086 # one word per pid
  [ -z "$left" ] || kill -KILL ${left//,/ } 2>/dev/null
  [ "$rc" = "$want" ] || why="exit $rc, expected $want"
  grep -qF -- "$must" "$log" || why="${why:+$why; }no line \"$must\""
  [ -z "$mustnt" ] || ! grep -qF -- "$mustnt" "$log" || why="${why:+$why; }a line \"$mustnt\""
  [ -z "$left" ] || why="${why:+$why; }an nbe-engine left (pids $left)"
  if [ -z "$why" ]; then
    ok=$((ok + 1)); echo "ok   $name: exit $rc, \"$must\""
  else
    bad=$((bad + 1)); echo "FAIL $name: $why (output: $log)"
    tail -n 5 "$log" | sed 's/^/       /'
  fi
}

check pass     pass     "SOAK_SHOWS=20"                    0 "STUB PASS"                                           "FINDING"
# The ffprobe pre-flight (2026-11-28): it must run and read a duration, or the
# soak voids before any show; a working one is printed with its version.
check ffprobe-ok      pass "SOAK_SHOWS=20"                           0 "STUB ffprobe: $GOODPROBE (ffprobe version stub); reads the 0.1 s test file as 0.100000 s" "VOID"
check ffprobe-crash   pass "SOAK_SHOWS=1 SOAK_FFPROBE=$CRASHPROBE"   2 "STUB VOID: ffprobe at $CRASHPROBE does not run (exit 134)" "show-1"
check ffprobe-empty   pass "SOAK_SHOWS=1 SOAK_FFPROBE=$EMPTYPROBE"   2 "STUB VOID: ffprobe at $EMPTYPROBE read no duration" "show-1"
check ffprobe-missing pass "SOAK_SHOWS=1 SOAK_FFPROBE=$WORK/none"    2 "STUB VOID: no runnable ffprobe at $WORK/none" "show-1"
check ffprobe-relative pass "SOAK_SHOWS=1 SOAK_FFPROBE=ffprobe"      2 "STUB VOID: SOAK_FFPROBE must be an absolute path" "show-1"
# A relative SOAK_OUT (2026-12-06) is taken from where the soak started.
check out-relative    pass "SOAK_SHOWS=1 SOAK_OUT=rel-out"           0 "STUB SHORT SOAK: === artifacts: $(cd "$WORK" && pwd)/rel-out" "FINDING" "--stub --short"
check short    short    "SOAK_SHOWS=1"                     1 "record video 1798 s against a 1800 s span"          ""
check null     null     "SOAK_SHOWS=20"                    1 "stream video: no duration (ffprobe read none)"      ""
check crash    crash    "SOAK_SHOWS=2"                     1 "FINDING at show 1: no result in a kept window"      "void twice"
check noresult noresult "SOAK_SHOWS=2"                     1 "FINDING at show 1: no result in a kept window"      "void twice"
check hang     hang     "SOAK_SHOWS=1 SOAK_ALARM_S=10"     1 "rc=142 NO RESULT (KEPT)"                            "outlived"
check escape   escape   "SOAK_SHOWS=20"                    2 "STUB VOID: an nbe-engine outlived a show"           ""
check admit    pass     "SOAK_SHOWS=1 SOAK_ADMIT=0 SOAK_ADMIT_WAIT_S=15" 2 "STUB VOID: show-1 was not admitted within 15 s" "STUB PASS"
# #97's review: an admission timeout after a finding is a FAIL, not a VOID.
check admit-after-finding short "SOAK_SHOWS=2 SOAK_ADMIT_WAIT_S=15 SOAK_STUB_LOADS=0,0,5000" 1 "STUB FAIL" "STUB VOID"
# Power (2026-11-23): a sleep or battery event stops the run at the show it
# falls in, which is not read: a show that slept is a VOID, never a FINDING
# (11-22's segment printed six). A finding made before the event stands.
printf '%s\n' "2026-11-22 04:36:50 -0800 Sleep               	Entering Sleep state due to 'Clamshell Sleep':TCPKeepAlive=active Using Batt (Charge:91%) 1 secs" > "$WORK/power-sleep"
check power-first short "SOAK_SHOWS=3 SOAK_STUB_POWER=$WORK/power-sleep" 2 "STUB VOID: a sleep or battery event in the window (in show 1)" "FINDING"
check power-after-finding short "SOAK_SHOWS=3 SOAK_STUB_POWER=$WORK/power-sleep SOAK_STUB_POWER_FROM=2" 1 "FINDING at show 1: never rerun" "show-3"
# #97's review: SOAK_HARNESS without --stub voids before anything runs.
check harness-env pass  "SOAK_SHOWS=1"                     2 "VOID: SOAK_HARNESS is set" "STUB" ""
# The indexer check (the user's ruling of 2026-11-10, 18:20): each knowledge
# daemon, and one indexer, at 6% voids; all eight at 0.5% (4% summed) beside a
# busy process of another name passes, and the sum names each.
ps_line() { printf '%5s /System/Library/PrivateFrameworks/Stub.framework/%s\n' "$2" "$1"; }
for n in knowledgeconstructiond intelligenceplatformd siriknowledged knowledge-agent mds_stores; do
  ps_line "$n" 6.0 > "$WORK/ps-$n"
  check "idx-$n" pass "SOAK_SHOWS=1 SOAK_STUB_PS=$WORK/ps-$n" 2 "STUB VOID: an indexer is working (6% CPU: $n 6.0%)" "STUB PASS"
done
{ for n in mds_stores mdworker mediaanalysisd photoanalysisd knowledgeconstructiond intelligenceplatformd siriknowledged knowledge-agent; do
    ps_line "$n" 0.5; done; ps_line yes 90.0; } > "$WORK/ps-quiet"
check idx-under-sum pass "SOAK_SHOWS=20 SOAK_STUB_PS=$WORK/ps-quiet" 0 "indexers' CPU: 4% (mds_stores 0.5%, mdworker 0.5%, mediaanalysisd 0.5%, photoanalysisd 0.5%, knowledgeconstructiond 0.5%, intelligenceplatformd 0.5%, siriknowledged 0.5%, knowledge-agent 0.5%)" "VOID"

# --short (2026-12-06): 3 shows by default, every line labeled, every show
# kept or the run voids; never the closure soak's 600-minute rule.
check short-mode-pass pass "" 0 "STUB SHORT SOAK: PASS (3 shows x 30 min; a short soak, not R42's closure soak)" "show-4" "--stub --short"
check short-mode-not-all-kept pass "SOAK_STUB_LOADS=0,0,0,5000,0,5000,0,0" 2 "STUB SHORT SOAK: VOID: only 2 of 3 shows kept (a short soak keeps every show)" "PASS" "--stub --short"
check short-mode-finding short "" 1 "STUB SHORT SOAK: FAIL" "PASS" "--short --stub"
check sysmon-off pass "SOAK_SHOWS=1 NBE_SYSMON=0" 0 "STUB SHORT SOAK: sysmon: off (NBE_SYSMON=0); no sampler process in this run" "FINDING" "--stub --short"
check bad-arg pass "" 2 "usage: scripts/soak-r42.sh [--stub] [--short] [--tree-check]" "STUB" "--long"

# The tree guard (2026-12-16): the operator's soak of 2026-12-15, pinned to
# a548590 with origin/main at 62e38b5, voided at "HEAD is not origin/main".
# SOAK_PIN pins a run to one commit: it voids unless HEAD is that commit, and
# an unpinned run still voids unless HEAD is origin/main. These cases run the
# script against a throwaway origin (c1, then c2, its main) and a clone of it
# with the script copied in untracked (the guard ignores untracked files):
# --tree-check, the guard alone, and the full pre-flight without --stub, which
# stops at the guard or, past it, at the next check (no release binary in the
# clone, or not the normative machine), so no show runs.
T="$WORK/tree"; mkdir -p "$T"
G() { git -c user.name=soak-check -c user.email=soak-check@localhost -c commit.gpgsign=false "$@"; }
{ git init -q "$T/seed" && git -C "$T/seed" symbolic-ref HEAD refs/heads/main &&
  echo 1 > "$T/seed/f" && git -C "$T/seed" add f && G -C "$T/seed" commit -qm c1 &&
  echo 2 > "$T/seed/f" && G -C "$T/seed" commit -qam c2 &&
  git clone -q --bare "$T/seed" "$T/origin.git" && git clone -q "$T/origin.git" "$T/repo" &&
  echo 3 > "$T/repo/f" && G -C "$T/repo" commit -qam "c3, not pushed" &&
  mkdir -p "$T/repo/scripts" && cp "$SCRIPT" "$T/repo/scripts/soak-r42.sh"; } > "$WORK/tree-setup.log" 2>&1 \
  || { echo "soak-r42-check: could not make the tree cases' repo (see $WORK/tree-setup.log)" >&2; exit 2; }
C1="$(git -C "$T/repo" rev-parse HEAD~2)"; C2="$(git -C "$T/repo" rev-parse HEAD~1)"; C3="$(git -C "$T/repo" rev-parse HEAD)"
at() { git -C "$T/repo" checkout -q main && git -C "$T/repo" reset -q --hard "$1"; }
# name | SOAK_PIN ("" for unset) | the script's arguments | expected exit | a line the output must hold | a line it must not ("" for none)
tcase() {
  local name=$1 pin=$2 args=$3 want=$4 must=$5 mustnt=$6 log="$WORK/$1.log"
  # shellcheck disable=SC2086 # $args is empty or one flag
  (cd "$WORK" && env -u SOAK_HARNESS -u SOAK_PIN ${pin:+"SOAK_PIN=$pin"} SOAK_FFPROBE="$GOODPROBE" SOAK_OUT="$WORK/$name" \
    perl -e 'alarm 60; exec @ARGV' bash "$T/repo/scripts/soak-r42.sh" $args) > "$log" 2>&1
  judge "$name" "$?" "$want" "$must" "$mustnt" "$log"
}
at "$C1"
tcase tree-pinned "${C1:0:7}" --tree-check 0 "tree: main, clean, HEAD $C1 = the pin (SOAK_PIN=${C1:0:7}), in origin/main's history; origin/main $C2 (fetched now), not required" "VOID"
if [ -e "$WORK/tree-pinned" ]; then bad=$((bad + 1)); echo "FAIL tree-check-writes-nothing: $WORK/tree-pinned exists"
else ok=$((ok + 1)); echo "ok   tree-check-writes-nothing: no artifacts folder"; fi
tcase tree-pinned-wrong-head "${C2:0:7}" --tree-check 2 "VOID: HEAD $C1 is not the pin $C2 (SOAK_PIN=${C2:0:7})" "tree:"
tcase tree-pin-unknown no-such-ref --tree-check 2 "VOID: SOAK_PIN=no-such-ref names no commit here" "tree:"
tcase tree-unpinned-behind "" --tree-check 2 "VOID: HEAD is not origin/main" "tree:"
tcase full-pinned "${C1:0:7}" "" 2 "tree: main, clean, HEAD $C1 = the pin (SOAK_PIN=${C1:0:7})" "HEAD is not"
judge full-pinned-header 0 0 "head $C1; pinned to SOAK_PIN=${C1:0:7}" "" "$WORK/full-pinned.log"
judge full-pinned-tree.txt 0 0 "$(printf 'pin\t%s' "$C1")" "" "$WORK/full-pinned/tree.txt"
tcase full-pinned-wrong-head "${C2:0:7}" "" 2 "VOID: HEAD $C1 is not the pin $C2" "tree:"
tcase full-unpinned-behind "" "" 2 "VOID: HEAD is not origin/main" "tree:"
at "$C2"
tcase tree-unpinned "" --tree-check 0 "tree: main, clean, HEAD $C2 = origin/main (unpinned)" "VOID"
tcase full-unpinned "" "" 2 "tree: main, clean, HEAD $C2 = origin/main (unpinned)" "HEAD is not"
judge full-unpinned-header 0 0 "head $C2; unpinned (HEAD must be origin/main)" "" "$WORK/full-unpinned.log"
at "$C1"; echo changed > "$T/repo/f"
tcase tree-pinned-dirty "${C1:0:7}" --tree-check 2 "VOID: the tree has changes" "tree:"
at "$C1"; git -C "$T/repo" checkout -q --detach
tcase tree-pinned-detached "${C1:0:7}" --tree-check 2 "VOID: not on main" "tree:"
at "$C3"
tcase tree-pinned-unpushed "${C3:0:7}" --tree-check 0 "= the pin (SOAK_PIN=${C3:0:7}), NOT in origin/main's history" "VOID"

echo "soak-r42-check: $ok of $((ok + bad)) as expected"
if [ "$bad" = 0 ]; then rm -rf "$WORK"; exit 0; fi
echo "soak-r42-check: outputs kept in $WORK"
exit 1
