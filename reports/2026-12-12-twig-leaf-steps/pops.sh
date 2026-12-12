#!/usr/bin/env bash
# tools/pop-check.sh's walk-in with more arguments, kept apart: pops.sh OUT [ARGS...]
# The village's walk-in at noon, 8 m/s for 128 m, a capture every third frame, then pop-steps over
# the middle of the view as the check does. SIZE: the window's size; the laptop's opens at 125 %,
# so its 1280 x 720 is the check's 1600 x 900 (SIZE="" on a machine at 100 %).
export FORGE_CFG=none FORGE_SOUND=0 FORGE_MONITOR=secondary
cd "$(dirname "$0")/../.." || exit 2
. reports/2026-12-12-twig-leaf-steps/lock.sh
out=$1; shift
bin=${BIN:-target/release/city-plan.exe}
mkdir -p "$out"; rm -f "$out"/f-*.png
gpu_take "pops.sh (#379)"
# shellcheck disable=SC2086
timeout 1500 "$bin" --village 600 --time-of-day ${TIME:-0.5} --fixed-step --dolly ${DOLLY:-8} --frames ${FRAMES:-960} --no-fauna \
  ${SIZE---width 1280 --height 720} --capture "$out/f.png" --capture-every ${EVERY:-3} ${VIEW:-} "$@" > "$out/run.log" 2>&1 || echo "the walk-in failed"
gpu_release
target/release/pop-steps.exe "$out" --prefix f --region ${REGION:-192,0,1216,680} --from ${FROM:-66} --min 5 --top 10 > "$out/pops.txt" 2>&1
echo "$(basename "$out"): $(tail -1 "$out/pops.txt")"
