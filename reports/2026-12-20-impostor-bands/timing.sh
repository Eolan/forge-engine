#!/usr/bin/env bash
# D-120's step 1 (#449): where `impostors/draw` spends its time, by two trial switches in
# `shaders/impostor_draw.slang` (timing.patch, applied by hand and reverted after):
#   TRIAL_BANDS 0: as built;
#   TRIAL_BANDS 2: every fragment does an empty pixel's work (the crossing's noise, the point on
#                  the plane, the three frames' places and reads), then is discarded;
#   TRIAL_BANDS 1: every fragment discarded before any work.
# Usage: timing.sh BIN MODE TAG [ARGS]   (BIN: a release build of city-plan)
# Prints the frame's GPU time and the pass's, the mean over 400 frames at a fixed step.
bin=$1; m=$2; tag=$3; shift 3
root="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$root" || exit 1
out="${OUT:-$root/target/impostor-bands}"; mkdir -p "$out"
sed -i "s/^static const uint TRIAL_BANDS = [0-9]*u; \/\/ TRIAL-449/static const uint TRIAL_BANDS = ${m}u; \/\/ TRIAL-449/" shaders/impostor_draw.slang
lock="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; until mkdir "$lock" 2>/dev/null; do sleep 5; done
FORGE_CFG=none FORGE_MONITOR=secondary timeout 1500 "$bin" --village 600 --time-of-day 0.75 --no-fauna --fixed-step --frames 400 --clouds 0 --width 1280 --height 720 "$@" > "$out/$tag-$m.log" 2>&1; st=$?
rmdir "$lock"; sleep 8
sed -i "s/^static const uint TRIAL_BANDS = [0-9]*u; \/\/ TRIAL-449/static const uint TRIAL_BANDS = 0u; \/\/ TRIAL-449/" shaders/impostor_draw.slang
line=$(sed 's/\x1b\[[0-9;]*m//g' "$out/$tag-$m.log" | grep -a "gpu: " | tail -1)
echo "$tag mode $m exit $st: frame $(echo "$line" | grep -oE "gpu: [0-9.]+ ms" | grep -oE "[0-9.]+"), impostors/draw $(echo "$line" | grep -oE "impostors/draw [0-9.]+" | grep -oE "[0-9.]+$")"
