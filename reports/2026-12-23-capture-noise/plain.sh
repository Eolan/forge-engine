#!/usr/bin/env bash
# plain.sh TAG [ARGS]: one walk of 300 frames, no hashes, no title; its frame times and the probes' zones.
export FORGE_CFG=none FORGE_NO_TITLE=1
S="$(cd "$(dirname "$0")" && pwd)"; tag=$1; shift; cd "$(git rev-parse --show-toplevel)" || exit 1
L="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; until mkdir "$L" 2>/dev/null; do sleep 5; done
FORGE_MONITOR=secondary timeout 900 target/release/city-plan.exe --village 600 --time-of-day 0.75 --fixed-step --frames 300 --no-fauna --width 1280 --height 720 "$@" > "$S/pl-$tag.log" 2>&1
rmdir "$L"; sleep 8
printf "%-12s %s | %s\n" "$tag" "$(sed 's/\x1b\[[0-9;]*m//g' "$S/pl-$tag.log" | grep -a "frame times (ms)" | grep -oE 'p50="[0-9.]+" p99="[0-9.]+"')" "$(sed 's/\x1b\[[0-9;]*m//g' "$S/pl-$tag.log" | grep -a " gpu: " | grep -oE "gpu: [0-9.]+ ms|gi/probe rays( \[compute\])? [0-9.]+|gi/probe blend( \[compute\])? [0-9.]+|shading/standard [0-9.]+|ao/gtao [0-9.]+" | tr '\n' ' ')"
