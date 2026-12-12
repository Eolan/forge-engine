#!/usr/bin/env bash
# Usage: bash reports/2026-12-13-thin-occluders/bars-runs.sh OUT_DIR   (then bars.py OUT_DIR masked ...)
# #442's baseline on the laptop: the walk's frame 60 (the issue's view), as the tier draws it, with
# r.ao 0, and through the path (r.gi.reference 4), each with a PNG and a linear HDR (cd/m²).
# One demo run per take of the GPU lock, an 8 s pause after each (memory: gpu-lock-sharing).
export FORGE_CFG=none
set -uo pipefail
root=/c/private/forge-engine
out=$(cygpath -u "$1")
mkdir -p "$out"
lock=$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock
cd "$root" || exit 1
common=(--village 600 --time-of-day 0.75 --fixed-step --view=77.2,1.7,-183.9,-123.2,0 --walk=1.17,0.77 --walk-start
  --frames 64 --capture-frame 60 --no-fauna --clouds 0 --width 800 --height 450)
run() {
  local name=$1
  shift
  until mkdir "$lock" 2> /dev/null; do sleep 2; done
  echo "claude #442 baseline ($name)" > "$lock/owner"
  local t0=$SECONDS
  FORGE_MONITOR=secondary timeout 900 target/release/city-plan.exe "${common[@]}" \
    --capture "$out/$name.png" --capture-linear "$out/$name.hdr" "$@" > "$out/$name.log" 2>&1
  local status=$?
  rm -f "$lock/owner"
  rmdir "$lock" 2> /dev/null
  echo "$name: exit $status, $((SECONDS - t0)) s"
  sleep 8
}
run tier
run tier-noao --set r.ao=0
run path --set r.gi.reference=4
