#!/usr/bin/env bash
# The shell's client against a real control plane: starts packages/control-plane
# on a spare port with fresh tokens, runs the live tests, and stops it. Every
# step has a kill timer.
#
# With NBE_ENGINE_BIN set (and NBE_PREFLIGHT_BIN, or a built target/), it also
# starts the engine as the control plane's render node and stages a package
# (the dress fixture plus a lower-third and a breaking template, a record
# directory and a stream URL), and AC16LiveTests drives AC-16's ten actions
# through the shell's own commands; OperateLiveTests runs the operator's show
# (shows/live_show) through the operating board's commands. Without it, only
# LiveControlPlaneTests run.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$here/../.." && pwd)"
cp_dir="$repo/packages/control-plane"
port="${NBE_SHELL_E2E_PORT:-18462}"
work="$(mktemp -d)"
op="op-$(uuidgen)"
admin="admin-$(uuidgen)"
render="render-$(uuidgen)"
monitor="monitor-$(uuidgen)"
export NBE_TOKENS="{\"$op\":\"operator\",\"$admin\":\"admin\",\"$render\":\"render\",\"$monitor\":\"monitor\"}"
# The journal is refused under the OS temp directory (review4 step 4); this
# throwaway control plane keeps it in its mktemp directory on purpose.
export NBE_AUDIT_LOG="$work/audit.jsonl" NBE_STATE_DIR="$work/state" NBE_ALLOW_TEMP_STATE=1 NBE_PORT="$port"
(cd "$cp_dir" && exec perl -e 'alarm 900; exec @ARGV' npx tsx src/index.ts) > "$work/cp.log" 2>&1 &
cp_pid=$!
engine_pid=""
rtmp_pid=""
trap 'kill "$cp_pid" 2>/dev/null || true; [ -n "$engine_pid" ] && kill "$engine_pid" 2>/dev/null || true; [ -n "$rtmp_pid" ] && kill "$rtmp_pid" 2>/dev/null || true' EXIT
for _ in $(seq 1 100); do
  grep -q "listening on" "$work/cp.log" && break
  kill -0 "$cp_pid" 2>/dev/null || { cat "$work/cp.log"; exit 1; }
  sleep 0.1
done
grep -q "listening on" "$work/cp.log" || { echo "the control plane did not come up"; cat "$work/cp.log"; exit 1; }
export NBE_SHELL_E2E_URL="ws://127.0.0.1:$port/nbe/v0.3"
export NBE_SHELL_E2E_OPERATOR_TOKEN="$op" NBE_SHELL_E2E_ADMIN_TOKEN="$admin" NBE_SHELL_E2E_MONITOR_TOKEN="$monitor"

filter="LiveControlPlaneTests"
if [ -n "${NBE_ENGINE_BIN:-}" ]; then
  pkg="$work/ac16_show"
  mkdir -p "$pkg/media" "$work/record-out"
  cp -R "$repo/tests/fixtures/dress_show/." "$pkg/"
  cp "$repo/tests/fixtures/overlay_show/media/Amiri-Regular.ttf" "$pkg/media/"
  # The stream's target: an RTMP receiver on loopback that answers the
  # engine's publisher. Since #267 the shell is shown LIVE only once the
  # engine reports its publisher live, so AC-16's stream action needs a real
  # listener (before, rtmp://127.0.0.1:1935 had none and "live" was the
  # control plane's word alone).
  (cd "$cp_dir" && exec perl -e 'alarm 900; exec @ARGV' npx tsx src/rtmp-receiver.run.ts "$work/stream.flv") > "$work/rtmp.log" 2>&1 &
  rtmp_pid=$!
  for _ in $(seq 1 100); do
    grep -q "rtmp receiver listening on" "$work/rtmp.log" && break
    kill -0 "$rtmp_pid" 2>/dev/null || { cat "$work/rtmp.log"; exit 1; }
    sleep 0.1
  done
  rtmp_port=$(sed -n 's/^rtmp receiver listening on 127\.0\.0\.1:\([0-9]*\)$/\1/p' "$work/rtmp.log")
  [ -n "$rtmp_port" ] || { echo "the RTMP receiver did not come up"; cat "$work/rtmp.log"; exit 1; }
  python3 - "$pkg/manifest.json" "$work/record-out" "$rtmp_port" <<'PY'
import json, sys
path, record, rtmp_port = sys.argv[1], sys.argv[2], sys.argv[3]
m = json.load(open(path))
m["assets"].append({"id": "amiri", "kind": "font", "source": "media/Amiri-Regular.ttf"})
m.setdefault("templates", []).extend([
    {"id": "tpl_lt", "kind": "lowerThirdHeadline", "fontAssetIds": ["amiri"],
     "fields": [{"name": "headline", "label": "Headline"}, {"name": "subhead", "label": "Subhead"}]},
    {"id": "tpl_banner", "kind": "breakingBanner", "fontAssetIds": ["amiri"],
     "fields": [{"name": "headline", "label": "Headline"}]},
])
m["show"]["outputs"] = {"record": {"directory": record},
                        "stream": {"protocol": "rtmp", "url": f"rtmp://127.0.0.1:{rtmp_port}/live/program"}}
json.dump(m, open(path, "w"))
PY
  # The operator's own show (OperateLiveTests), copied so its recordings
  # directory is this run's.
  cp -R "$repo/shows/live_show" "$work/live_show"
  rm -rf "$work/live_show/recordings"
  # The live show's camera is synthetic here: no device, no permission.
  NBE_CAMERAS="${NBE_CAMERAS:-main=synthetic}" \
  NBE_CP_URL="$NBE_SHELL_E2E_URL" NBE_RENDER_TOKEN="$render" NBE_AUDIO_SINK="${NBE_AUDIO_SINK:-null}" \
    perl -e 'alarm 900; exec @ARGV' "$NBE_ENGINE_BIN" > "$work/engine.log" 2>&1 &
  engine_pid=$!
  sleep 3
  kill -0 "$engine_pid" 2>/dev/null || { cat "$work/engine.log"; exit 1; }
  export NBE_SHELL_E2E_PACKAGE="$pkg" NBE_SHELL_E2E_LIVE_SHOW="$work/live_show"
  filter="LiveControlPlaneTests|AC16LiveTests|OperateLiveTests"
fi
cd "$here" && perl -e 'alarm 900; exec @ARGV' swift test --filter "$filter" && rc=0 || rc=$?
if [ -n "$rtmp_pid" ]; then kill "$rtmp_pid" 2>/dev/null || true; sleep 0.5; tail -1 "$work/rtmp.log"; fi
exit "$rc"
