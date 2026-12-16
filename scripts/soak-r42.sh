#!/usr/bin/env bash
# R42's closure soak: 600 show-minutes on merged main (docs/soak-protocol.md
# section 8; the user's rulings of 2026-11-08, 01:55 and 03:45). Prepared, not
# started: it runs only on the user's word, after the pre-flight checklist in
# section 8 is ticked by hand.
#
# Twenty AC-5-style shows of 30 minutes (SOAK_SHOWS, SOAK_MINUTES), one after
# another, each its own load-gated window: admitted when the 1-minute load is
# under 2.6, kept only if it ends under 3.0 (the standing rule). A void window
# runs that show again, once. A drop, a panic, a short or unmeasured output, or
# a show that leaves no result in a kept window (a crash or a hang) is a finding
# and is never rerun. A load that does not admit within SOAK_ADMIT_WAIT_S
# (30 minutes) voids the run, with the load's history. Each show runs in a
# process group of its own, stopped whole at its kill timer, and an nbe-engine
# left after a show stops the run before the next one.
#
# Exit codes, as scripts/soak.sh's:
#   0  PASS  every show kept, zero panics, zero drops, each output measured and as long as its span
#   1  FAIL  a finding: a show kept with a panic, a drop, a short or unmeasured output, or no result
#   2  VOID  a precondition did not hold, or too few shows were kept
#
# A stub run is asked for on the command line, `scripts/soak-r42.sh --stub`:
# then SOAK_HARNESS=<program> runs that program in place of the measure
# harness, with the same arguments (--out <dir> --minutes <n>), so each of the
# paths above can be tested with a stub (scripts/soak-r42-stub.mjs). The
# pre-flight is then skipped, but for the indexer check, and every line says
# STUB: a stub run is never a soak. Without --stub, SOAK_HARNESS in the
# environment voids the run before anything else, so a variable left from a
# check cannot turn a soak into a stub run (#97's review). Two more inputs
# exist for the check's cases and are read only with --stub: SOAK_STUB_PS, a
# file in `ps -Ao pcpu=,comm=` form that the indexer check reads in place of
# ps, and SOAK_STUB_LOADS, a comma list of 1-minute loads handed out one per
# reading, the last one repeated. SOAK_STUB_POWER names a file the power check
# reads in place of the power log's new lines, from show SOAK_STUB_POWER_FROM
# (default 1) on.
#
# Power (2026-11-23, after segment 1 of 11-22 ran sixteen hours of shows across
# a lid-closed sleep, each printed as a FINDING): the power log is read after
# every show. A Sleep or a line on battery stops the run there; the show it
# fell in is not read (a show that slept measured the sleep), and the run is a
# VOID unless an earlier show made a finding, which stands (a FAIL), as a
# finding does before an admission timeout.
#
# The tree (2026-12-16): a soak proves one commit. Unpinned, that is
# origin/main's head, and the run voids unless HEAD is it. SOAK_PIN=<commit>
# pins the run to that commit instead: it voids unless HEAD is exactly the pin,
# records origin/main beside it without requiring it, and names the pin in the
# log's first line, its tree line, its closing line and $OUT/tree.txt. (The
# operator's soak of 2026-12-15, pinned to a548590 with origin/main at 62e38b5,
# voided here: its launcher checked out the pin, and this script compared HEAD
# with origin/main.) `scripts/soak-r42.sh --tree-check` runs that guard alone,
# writes nothing and exits 0 or 2: a launcher calls it before its build, so a
# pin has one check, this one.
set -uo pipefail

STUB_RUN=0
TREE_CHECK=0
# --short (the operator's request of 2026-12-06, before the GPU soaks): a
# short soak, 3 shows by default (SOAK_SHOWS), every one of which must be
# kept; every line says SHORT SOAK, and it is never R42's closure soak (that
# is 600 show-minutes). Everything else is the soak's: admission, the keep
# rule, findings, power, strays, the sampler.
SHORT=0
for arg in "$@"; do
  case "$arg" in
    --stub) STUB_RUN=1 ;;
    --short) SHORT=1 ;;
    --tree-check) TREE_CHECK=1 ;;
    *) echo "usage: scripts/soak-r42.sh [--stub] [--short] [--tree-check]" >&2; exit 2 ;;
  esac
done

if [ "$SHORT" = 1 ]; then SHOWS="${SOAK_SHOWS:-3}"; else SHOWS="${SOAK_SHOWS:-20}"; fi
MINUTES="${SOAK_MINUTES:-30}"
# What each show's take records (SPEC §9.3.1): program, or the clean feed.
RECORD_SOURCE="${SOAK_RECORD_SOURCE:-program}"
case "$RECORD_SOURCE" in program|clean) ;; *) echo "VOID: SOAK_RECORD_SOURCE is program or clean, not $RECORD_SOURCE" >&2; exit 2 ;; esac
ADMIT="${SOAK_ADMIT:-2.6}"
KEEP="${SOAK_KEEP:-3.0}"
ADMIT_WAIT_S="${SOAK_ADMIT_WAIT_S:-1800}" # the admission wait's bound; then VOID, with the load's history
ALARM_S="${SOAK_ALARM_S:-$(( (MINUTES + 10) * 60 ))}" # a show's kill timer
MIN_FREE_GIB="${SOAK_MIN_FREE_GIB:-15}"   # the user's "keep >= 15"; section 2's floor is 8
SHORT_MS="${SOAK_SHORT_MS:-1000}"          # an output this much shorter than its span is a finding
HARNESS="${SOAK_HARNESS:-}"
if [ "$STUB_RUN" = 1 ]; then
  [ -n "$HARNESS" ] || { echo "VOID: --stub needs SOAK_HARNESS=<program>" >&2; exit 2; }
  HARNESS="$(cd "$(dirname "$HARNESS")" && pwd)/$(basename "$HARNESS")"; STUB="STUB "
else
  STUB=""
fi
[ "$SHORT" = 1 ] && STUB="${STUB}SHORT SOAK: "
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# Spotlight skips a folder whose name ends in .noindex, so nothing the soak
# writes is indexed while it runs (the user's "Spotlight excluded").
OUT="${SOAK_OUT:-$REPO/target/soak-r42.noindex/$(date -u +%Y%m%dT%H%M%SZ)}"
# A relative SOAK_OUT is taken from where the soak was started. Each show runs
# from packages/control-plane, so a relative path there named another folder,
# and every show read "no result in a kept window" (2026-12-06).
case "$OUT" in /*) ;; *) OUT="$PWD/$OUT" ;; esac
BIN="$REPO/target/release/nbe-engine"
PREFLIGHT_BIN="$REPO/target/release/nbe-preflight"
cd "$REPO" || { echo "VOID: cannot cd to $REPO" >&2; exit 2; }
# --tree-check writes nothing: no artifacts folder, no log.
if [ "$TREE_CHECK" = 1 ]; then LOG=/dev/null; else mkdir -p "$OUT"; LOG="$OUT/soak.log"; fi
void() { echo "${STUB}VOID: $*" | tee -a "$LOG" >&2; exit 2; }
say()  { echo "${STUB}$*" | tee -a "$LOG"; }
load1() {
  if [ "$STUB_RUN" = 1 ] && [ -n "${SOAK_STUB_LOADS:-}" ]; then
    local n; n="$(cat "$OUT/.stub-loads-read" 2>/dev/null || echo 0)"; echo $((n + 1)) > "$OUT/.stub-loads-read"
    printf '%s\n' "$SOAK_STUB_LOADS" | tr ',' '\n' | awk -v n="$n" 'NR == n + 1 {print; found = 1} {last = $0} END {if (!found) print last}'
  else
    sysctl -n vm.loadavg | awk '{print $2}'
  fi
}
# The indexers and the knowledge daemons (section 2, item 2; section 8), their
# CPU summed against 5%. The four knowledge daemons are the user's ruling of
# 2026-11-10, 18:20: knowledgeconstructiond held 94 to 99% CPU for 9 h 41 min
# before the rehearsal, outside the indexers' list.
QUIET_NAMES='mds_stores|mdworker|mediaanalysisd|photoanalysisd|knowledgeconstructiond|intelligenceplatformd|siriknowledged|knowledge-agent'
procs() { if [ "$STUB_RUN" = 1 ]; then cat "${SOAK_STUB_PS:-/dev/null}"; else ps -Ao pcpu=,comm=; fi; }
quiet_check() {
  local idx busy
  idx="$(procs | awk -v re="$QUIET_NAMES" '$0 ~ re {s += $1} END {print s + 0}')"
  busy="$(procs | awk -v re="$QUIET_NAMES" '$0 ~ re && $1 > 0 {n = $2; sub(/.*\//, "", n); printf "%s%s %s%%", sep, n, $1; sep = ", "}')"
  say "indexers' CPU: ${idx}%${busy:+ ($busy)}"
  awk -v s="$idx" 'BEGIN {exit !(s < 5)}' || void "an indexer is working (${idx}% CPU${busy:+: $busy}): wait"
}
engines() { pgrep -x nbe-engine | paste -sd, -; }

# The tree (section 8): main, clean, and at the commit this run proves:
# origin/main's head, or exactly SOAK_PIN's commit when one is given (see the
# top). Sets TREE, the line that names what the run proved, and ORIGIN_MAIN.
HEAD="$(git rev-parse HEAD)"
PIN_GIVEN="${SOAK_PIN:-}"; PIN=""; ORIGIN_MAIN=""; TREE=""
tree_guard() {
  [ "$(git rev-parse --abbrev-ref HEAD)" = "main" ] || void "not on main"
  [ -z "$(git status --porcelain --untracked-files=no)" ] || void "the tree has changes"
  if [ -z "$PIN_GIVEN" ]; then
    git fetch -q origin main && [ "$HEAD" = "$(git rev-parse origin/main)" ] || void "HEAD is not origin/main"
    ORIGIN_MAIN="$HEAD"; TREE="main, clean, HEAD $HEAD = origin/main (unpinned)"
    return 0
  fi
  PIN="$(git rev-parse -q --verify "$PIN_GIVEN^{commit}")" || void "SOAK_PIN=$PIN_GIVEN names no commit here"
  [ "$HEAD" = "$PIN" ] || void "HEAD $HEAD is not the pin $PIN (SOAK_PIN=$PIN_GIVEN)"
  local fetched="fetched now" on="NOT in origin/main's history"
  git fetch -q origin main 2>/dev/null || fetched="the fetch failed: as last fetched"
  ORIGIN_MAIN="$(git rev-parse -q --verify origin/main || echo none)"
  git merge-base --is-ancestor "$PIN" origin/main 2>/dev/null && on="in origin/main's history"
  TREE="main, clean, HEAD $HEAD = the pin (SOAK_PIN=$PIN_GIVEN), $on; origin/main $ORIGIN_MAIN ($fetched), not required"
}
if [ "$TREE_CHECK" = 1 ]; then tree_guard; say "tree: $TREE"; exit 0; fi

pinned="${PIN_GIVEN:+pinned to SOAK_PIN=$PIN_GIVEN}"
say "=== R42 soak $(date -u +%Y-%m-%dT%H:%M:%SZ): $SHOWS shows x $MINUTES min; record source $RECORD_SOURCE; head $HEAD; ${pinned:-unpinned (HEAD must be origin/main)}"
say "=== artifacts: $OUT"

# --- Pre-flight (section 8's checklist; each failure is a VOID) ---------------
# ffprobe measures every output's duration, so it must RUN, not merely exist.
# The 2026-11-28 soak (a9d342d) ended FAIL with 20 findings, every one
# "ffprobe read none": Homebrew had re-linked ffprobe to a build that died at
# load on a missing dylib, and this check only looked for the file.
# SOAK_FFPROBE pins it by absolute path; else the one on PATH, else Homebrew's
# two prefixes. It is probed on a 0.1 s test file, in stub runs too, and its
# path and version are printed. The measure harness uses the same binary.
ffprobe_check() {
  local fp="${SOAK_FFPROBE:-}" probe d v
  if [ -n "$fp" ]; then
    case "$fp" in /*) ;; *) void "SOAK_FFPROBE must be an absolute path, not $fp" ;; esac
  else
    fp="$(command -v ffprobe || true)"
    [ -n "$fp" ] || for c in /opt/homebrew/bin/ffprobe /usr/local/bin/ffprobe; do [ -x "$c" ] && { fp=$c; break; }; done
  fi
  [ -n "$fp" ] && [ -x "$fp" ] || void "no runnable ffprobe${fp:+ at $fp}"
  probe="$OUT/ffprobe-check.wav"
  node -e 'const n=800,b=Buffer.alloc(44+n*2);b.write("RIFF",0);b.writeUInt32LE(36+n*2,4);b.write("WAVEfmt ",8);
b.writeUInt32LE(16,16);b.writeUInt16LE(1,20);b.writeUInt16LE(1,22);b.writeUInt32LE(8000,24);b.writeUInt32LE(16000,28);
b.writeUInt16LE(2,32);b.writeUInt16LE(16,34);b.write("data",36);b.writeUInt32LE(n*2,40);require("fs").writeFileSync(process.argv[1],b)' "$probe" \
    || void "could not write the ffprobe test file"
  d="$("$fp" -v error -show_entries format=duration -of default=noprint_wrappers=1:nokey=1 "$probe" 2>"$OUT/ffprobe-check.err")" \
    || void "ffprobe at $fp does not run (exit $?): $(head -c 300 "$OUT/ffprobe-check.err" | tr '\n' ' ')"
  awk -v d="$d" 'BEGIN {exit !(d + 0 > 0)}' || void "ffprobe at $fp read no duration from a 0.1 s test file (got \"$d\")"
  v="$("$fp" -version 2>/dev/null | head -1)"
  say "ffprobe: $fp (${v:-version unknown}); reads the 0.1 s test file as $d s"
  export SOAK_FFPROBE="$fp"
}
ffprobe_check
# A stub harness only with --stub: never a soak that runs a stub by accident.
[ "$STUB_RUN" = 1 ] || [ -z "$HARNESS" ] || void "SOAK_HARNESS is set ($HARNESS) without --stub: unset it for a soak"
# No engine is running: a show's engine must be the only one.
[ -z "$(engines)" ] || void "an nbe-engine is already running (pids $(engines))"
if [ "$STUB_RUN" = 1 ]; then
  say "pre-flight skipped: SOAK_HARNESS=$HARNESS (a stub run, never a soak); the indexer check reads SOAK_STUB_PS"
  quiet_check
else
# The tree: main, clean, at the commit this run proves (tree_guard, above).
tree_guard
say "tree: $TREE"
printf 'head\t%s\npin\t%s\nsoak_pin\t%s\norigin_main\t%s\n' "$HEAD" "${PIN:--}" "${PIN_GIVEN:--}" "$ORIGIN_MAIN" > "$OUT/tree.txt"
# The normative machine (section 2, item 1).
case "$(sysctl -n machdep.cpu.brand_string)" in *"i7-9750H"*) : ;; *) void "not the normative machine" ;; esac
# A release build of main at this commit, newer than every source file.
for b in "$BIN" "$PREFLIGHT_BIN"; do
  [ -x "$b" ] || void "missing release binary $b (cargo build --release -p nbe-engine -p nbe-preflight)"
  [ "$(stat -f %z "$b")" -gt 1000000 ] || void "$b looks truncated"
done
newer="$(find crates vendor Cargo.lock -newer "$BIN" -type f \( -name '*.rs' -o -name Cargo.toml -o -name Cargo.lock \) 2>/dev/null | head -1)"
[ -z "$newer" ] || void "the release engine is older than $newer: rebuild at $HEAD"
# Disk (section 2, item 3, held to the user's 15 GiB).
free_gib="$(df -g "$REPO" | awk 'NR==2 {print $4}')"
say "disk free: ${free_gib} GiB (keep >= $MIN_FREE_GIB)"
[ "$free_gib" -ge "$MIN_FREE_GIB" ] || void "only ${free_gib} GiB free"
# Quiet: no build or test of this repo, and no indexer at work (section 2, item 2).
pgrep -x cargo >/dev/null && void "cargo is running"
pgrep -x rustc >/dev/null && void "rustc is running"
quiet_check
say "spotlight: $(mdutil -s / 2>&1 | tr '\n' ' ')"
# Power (section 2, item 6): on AC; the adapter and Low Power Mode recorded.
pmset -g batt | grep -q "AC Power" || void "not on AC power"
say "adapter: $(ioreg -rn AppleSmartBattery | awk -F'= ' '/"AdapterDetails"/ {print $2}' | grep -o '"Watts"=[0-9]*')"
say "low power mode: $(pmset -g | awk '/lowpowermode/ {print $2}')"
# The lid: with no external display, closing it sleeps the machine (on AC as
# well; caffeinate cannot hold that off), and a sleep stops the run.
case "$(ioreg -r -k AppleClamshellCausesSleep -d 4 | awk -F'= ' '/"AppleClamshellCausesSleep"/ {print $2; exit}')" in
  Yes) say "lid: closing it sleeps this machine and stops the run (keep it open)" ;;
  *) say "lid: closing it does not sleep this machine" ;;
esac
say "binaries: nbe-engine $(shasum -a 256 "$BIN" | cut -c1-16), nbe-preflight $(shasum -a 256 "$PREFLIGHT_BIN" | cut -c1-16)"
fi

# --- The shows ----------------------------------------------------------------
TABLE="$OUT/table.tsv"
printf 'show\tverdict\tadmitted\tended\tminutes\tdropped\tpanics\trecord_s\trecord_wall_s\tstream_s\tstream_wall_s\n' > "$TABLE"
kept=0; findings=0; stray=0; NOT_ADMITTED=""
# A show's engine must not outlive it: the harness runs as the leader of a
# process group of its own, so the engine it spawns is in that group; at the
# kill timer the whole group is stopped (TERM, then KILL 5 s later) and the
# exit is 142, as perl's alarm. Whatever is left in the group when the harness
# exits is stopped the same way.
run_group() { # seconds program [args...]
  perl -MPOSIX=setpgid -e '
    my $t = shift; my $pid = fork; die "fork: $!" unless defined $pid;
    if ($pid == 0) { setpgid(0, 0); exec @ARGV or die "exec $ARGV[0]: $!" }
    setpgid($pid, $pid);
    my $timed_out = 0;
    $SIG{ALRM} = sub { $timed_out = 1; kill "TERM", -$pid; sleep 5; kill "KILL", -$pid };
    alarm $t; waitpid($pid, 0); my $s = $?; alarm 0;
    if (kill 0, -$pid) { kill "TERM", -$pid; sleep 3; kill "KILL", -$pid }
    exit 142 if $timed_out;
    exit($s & 127 ? 128 + ($s & 127) : $s >> 8);' "$@"
}
run_show() { # tag
  local tag=$1 o="$OUT/$1"
  mkdir -p "$o"
  # Admission, bounded: a load that does not come under ADMIT within
  # ADMIT_WAIT_S ends the run, with the history of the load it waited on: a
  # VOID, or a FAIL if an earlier show made a finding (#97's review).
  local a waited=0 hist="$o/admission-load.txt"
  while :; do
    a="$(load1)"; echo "$(date +%H:%M:%S) $a" >> "$hist"
    awk -v l="$a" -v c="$ADMIT" 'BEGIN {exit !(l < c)}' && break
    if [ "$waited" -ge "$ADMIT_WAIT_S" ]; then
      say "$tag: the load did not come under $ADMIT within ${ADMIT_WAIT_S} s; its history (time, 1-minute load):"
      tee -a "$LOG" < "$hist"
      ps -Ao pcpu,comm -r | sed -n 2,7p | tee -a "$LOG"
      NOT_ADMITTED="$tag was not admitted within ${ADMIT_WAIT_S} s"
      return 4
    fi
    sleep 15; waited=$((waited + 15))
  done
  local s; s="$(date +%H:%M:%S)"
  local s_ms; s_ms="$(($(date +%s) * 1000))"
  if [ "$STUB_RUN" = 1 ]; then
    run_group "$ALARM_S" "$HARNESS" --out "$o" --minutes "$MINUTES" > "$o/run.out" 2>&1
  else
    (cd packages/control-plane && export NBE_ENGINE_BIN="$BIN" NBE_PREFLIGHT_BIN="$PREFLIGHT_BIN" &&
      run_group "$ALARM_S" node --import tsx src/r42-soak.measure.ts --out "$o" --minutes "$MINUTES" --record-source "$RECORD_SOURCE" > "$o/run.out" 2>&1)
  fi
  local rc=$? e; e="$(load1)"
  sysmon_show "$tag" "$s_ms" "$(($(date +%s) * 1000))"
  local v=KEPT; awk -v a="$a" -v e="$e" -v c="$ADMIT" -v k="$KEEP" 'BEGIN {exit !(a < c && e < k)}' || v=VOID
  if [ ! -f "$o/result.json" ]; then
    printf '%s\t%s\t%s\t%s\tno result (rc %s)\n' "$tag" "$v" "$a" "$e" "$rc" >> "$TABLE"
    say "$tag $s-$(date +%H:%M:%S) admitted $a ended $e rc=$rc NO RESULT ($v)"
    [ "$v" = KEPT ] && return 3; return 2
  fi
  local row; row="$(node -e '
    const r = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
    const f = (x) => (x === null || x === undefined ? "-" : x);
    console.log([r.minutes.toFixed(1), f(r.droppedFramesTotal), r.panics,
      f(r.record?.video?.seconds), f(r.record?.wallSeconds), f(r.stream?.video?.seconds), f(r.stream?.wallSeconds)].join("\t"));' "$o/result.json")"
  printf '%s\t%s\t%s\t%s\t%s\n' "$tag" "$v" "$a" "$e" "$row" >> "$TABLE"
  say "$tag $s-$(date +%H:%M:%S) admitted $a ended $e rc=$rc $v: $row"
  [ "$v" = VOID ] && { ps -Ao pcpu,comm -r | sed -n 2,7p | tee -a "$LOG"; return 2; }
  # A finding: a panic, a drop, an output shorter than its span by SHORT_MS or
  # more, or an output ffprobe could not measure (no duration for the
  # recording's video or audio, or the stream's video, or no wall span).
  local why; why="$(node -e '
    const r = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")); const short = Number(process.argv[2]) / 1000;
    const why = [];
    if (r.panics !== 0) why.push(`panics ${r.panics}`);
    if (r.droppedFramesTotal !== 0) why.push(`droppedFramesTotal ${r.droppedFramesTotal}`);
    const num = (x) => typeof x === "number" && Number.isFinite(x);
    for (const [name, o, tracks] of [["record", r.record, ["video", "audio"]], ["stream", r.stream, ["video"]]]) {
      if (!o) { why.push(`no ${name} output`); continue; }
      for (const t of tracks) if (!num(o[t]?.seconds)) why.push(`${name} ${t}: no duration (ffprobe read none)`);
      if (!num(o.wallSeconds)) why.push(`${name}: no wall span`);
      else if (num(o.video?.seconds) && o.wallSeconds - o.video.seconds >= short) why.push(`${name} video ${o.video.seconds} s against a ${o.wallSeconds} s span`);
    }
    console.log(why.join("; "));
    process.exit(why.length ? 1 : 0);' "$o/result.json" "$SHORT_MS" 2>>"$LOG")" || { say "$tag: $why"; return 1; }
  return 0
}
# Before the next show: no nbe-engine left. One left stops the run here.
strays() { # tag
  local p; p="$(engines)"
  [ -z "$p" ] && return 0
  say "$1: an nbe-engine outlived its show (pids $p); the run stops here"
  ps -o pid=,pgid=,etime=,command= -p "$p" | tee -a "$LOG"
  kill -KILL ${p//,/ } 2>/dev/null
  stray=1
}
PM_START="$(pmset -g log | wc -l | tr -d ' ')"
# The power log's lines since the first show: a Sleep, or a line on battery.
power_events() { # show number
  if [ "$STUB_RUN" = 1 ]; then
    [ -n "${SOAK_STUB_POWER:-}" ] && [ "$1" -ge "${SOAK_STUB_POWER_FROM:-1}" ] && cat "$SOAK_STUB_POWER"
    return 0
  fi
  pmset -g log | tail -n +"$((PM_START + 1))" | awk '$4 == "Sleep" || tolower($0) ~ /using batt/'
}
caffeinate -i -s -w $$ &
# The machine's GPU, thermal and power state, once a second for the whole run
# (the operator's request of 2026-12-06): $OUT/sysmon.jsonl, and a summary per
# show in the log. Read-only (tools/sysmon/sysmon.c); not in a stub run.
say "GPU setting: NBE_GPU=${NBE_GPU:-unset, the engine default: discrete}"
SYSMON_PID=""
# NBE_SYSMON=0 runs with no sampler process at all, as the dress does (the
# operator's A/B of 2026-12-06: do the integrated drops need our SMC reads?).
if [ "${NBE_SYSMON:-}" = 0 ]; then
  say "sysmon: off (NBE_SYSMON=0); no sampler process in this run"
elif [ "$STUB_RUN" != 1 ]; then
  SYSMON_BIN="$REPO/target/nbe-sysmon"
  if [ ! -x "$SYSMON_BIN" ] || [ "$REPO/tools/sysmon/sysmon.c" -nt "$SYSMON_BIN" ]; then
    clang -O2 -framework IOKit -framework CoreFoundation "$REPO/tools/sysmon/sysmon.c" -o "$SYSMON_BIN" 2>>"$LOG" || say "sysmon: clang failed; no sysmon in this run"
  fi
  if [ -x "$SYSMON_BIN" ]; then
    "$SYSMON_BIN" --interval-ms 1000 --out "$OUT/sysmon.jsonl" &
    SYSMON_PID=$!
    trap '[ -n "$SYSMON_PID" ] && kill "$SYSMON_PID" 2>/dev/null' EXIT
    say "sysmon: sampling once a second into $OUT/sysmon.jsonl (pid $SYSMON_PID)"
  fi
fi
sysmon_show() { # tag startMs endMs
  [ -n "$SYSMON_PID" ] || return 0
  say "$1 sysmon: $(cd packages/control-plane && node --import tsx src/sysmon.ts summarize "$OUT/sysmon.jsonl" "$2" "$3" 2>&1)"
}
POWER=""
for i in $(seq 1 "$SHOWS"); do
  run_show "show-$i"; r=$?; strays "show-$i"
  if [ "$r" = 2 ] && [ "$stray" = 0 ] && [ -z "$(power_events "$i")" ]; then run_show "show-$i-again"; r=$?; strays "show-$i-again"; fi
  # A sleep or a line on battery in this show's window: it measured the
  # sleep, not the engine. Its result is not read and the run stops here.
  if [ -n "$(power_events "$i")" ]; then
    POWER="show $i"
    say "show $i: a sleep or battery event in the window: the run stops here, and show $i is not read"
    power_events "$i" | head -5 | tee -a "$LOG"
    break
  fi
  case "$r" in
    0) kept=$((kept + 1)) ;;
    1) kept=$((kept + 1)); findings=$((findings + 1)); say "FINDING at show $i: never rerun" ;;
    3) findings=$((findings + 1)); say "FINDING at show $i: no result in a kept window (a crash or a hang), never rerun" ;;
    4) say "$NOT_ADMITTED: the run stops here" ;;
    *) say "show $i void twice" ;;
  esac
  [ "$stray" = 1 ] && break
  [ -n "$NOT_ADMITTED" ] && break
done
power_events "$SHOWS" > "$OUT/power-events.txt" || true
say "power events in the window: $(wc -l < "$OUT/power-events.txt" | tr -d ' ') (any Sleep or Using Batt stops the run; a finding before it stands)"
say "=== kept $kept of $SHOWS shows, $((kept * MINUTES)) show-minutes; findings $findings${TREE:+; tree: $TREE}"
# A finding made before a sleep stands: the shows before it were measured.
[ "$findings" -gt 0 ] && { say "FAIL"; exit 1; }
[ -s "$OUT/power-events.txt" ] && void "a sleep or battery event in the window${POWER:+ (in $POWER)}"
[ -n "$NOT_ADMITTED" ] && void "$NOT_ADMITTED"
[ "$stray" = 1 ] && void "an nbe-engine outlived a show"
if [ "$SHORT" = 1 ]; then
  [ "$kept" -eq "$SHOWS" ] || void "only $kept of $SHOWS shows kept (a short soak keeps every show)"
  say "PASS ($SHOWS shows x $MINUTES min; a short soak, not R42's closure soak)"; exit 0
fi
[ $((kept * MINUTES)) -ge 600 ] || void "only $((kept * MINUTES)) show-minutes kept"
say "PASS"; exit 0
