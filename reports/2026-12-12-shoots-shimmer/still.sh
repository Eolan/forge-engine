#!/usr/bin/env bash
# A still camera's frames 10 apart: still.sh OUT NAME [ARGS]   (BIN, VIEW as shots.sh's --view=)
# Captures every 10th frame of 240 as shipped (DLAA, the metered exposure) and prints the share
# of pixels that differ by more than 2 levels between frames 200 and 210, 210 and 220, 220 and
# 230, and the detail (the mean luma step) of frame 200 in the crops DETAIL (default: two crowns
# of the main street's view).
export FORGE_CFG=none FORGE_SOUND=0 FORGE_MONITOR=secondary
cd /c/private/forge-engine || exit 2
. "$(dirname "$0")/lock.sh"
out=$1; name=$2; shift 2
mkdir -p "$out/$name"; rm -f "$out/$name"/f-*.png
gpu_take "still.sh (#440)"
# shellcheck disable=SC2086
timeout 900 "${BIN:-target/release/city-plan.exe}" --village 600 --time-of-day 0.75 --fixed-step --frames 240 --no-fauna \
  --capture "$out/$name/f.png" --capture-every 10 ${VIEW:-} "$@" > "$out/$name/run.log" 2>&1 || echo "$name failed"
gpu_release
d() { target/release/imgdiff.exe "$out/$name/f-$1.png" "$out/$name/f-$2.png" --no-flip ${REGION:+--region $REGION} 2>&1 | grep -oE '[0-9.]+ %' | head -1; }
detail=""
for crop in ${DETAIL:-1250,120,600,380 480,230,500,250}; do detail="$detail | $(node "$(dirname "$0")/detail.js" $crop "$out/$name/f-00200.png")"; done
r() { target/release/imgdiff.exe "$out/$name/f-00200.png" "$out/$name/f-00210.png" --no-flip --region "$1" 2>&1 | grep -oE '[0-9.]+ %' | head -1; }
regions=""
for reg in ${REGIONS:-1250,120,600,380 480,230,500,250 1000,480,500,80}; do regions="$regions $(r $reg)"; done
echo "$name: $(d 00200 00210), $(d 00210 00220), $(d 00220 00230) | near mid far:$regions$detail"
rm -f "$out/$name"/f-000*.png "$out/$name"/f-001*.png
