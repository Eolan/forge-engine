#!/usr/bin/env bash
# A still camera's frames 10 apart: still.sh OUT NAME [ARGS]   (BIN, VIEW as shots.sh's --view=)
# Captures every 10th frame of 240 as shipped (DLAA, the metered exposure) and prints the share
# of pixels that differ by more than 2 levels between frames 200 and 210, and 210 and 220.
export FORGE_CFG=none FORGE_SOUND=0 FORGE_MONITOR=secondary
cd "$(dirname "$0")/../.." || exit 2
. reports/2026-12-12-twig-leaf-steps/lock.sh
out=$1; name=$2; shift 2
mkdir -p "$out/$name"; rm -f "$out/$name"/f-*.png
gpu_take "still.sh (#379)"
# shellcheck disable=SC2086
timeout 900 "${BIN:-target/release/city-plan.exe}" --village 600 --time-of-day 0.75 --fixed-step --frames 240 --no-fauna \
  --capture "$out/$name/f.png" --capture-every 10 ${VIEW:-} "$@" > "$out/$name/run.log" 2>&1 || echo "$name failed"
gpu_release
d() { target/release/imgdiff.exe "$out/$name/f-$1.png" "$out/$name/f-$2.png" --no-flip 2>&1 | grep -oE '[0-9.]+ %' | head -1; }
echo "$name: frames 200-210 $(d 00200 00210), 210-220 $(d 00210 00220), 220-230 $(d 00220 00230)"
rm -f "$out/$name"/f-000*.png "$out/$name"/f-001*.png
