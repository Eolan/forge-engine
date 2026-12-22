#!/usr/bin/env bash
# gull.sh TAG [ARGS]: the owner's gull view (#354) with the fauna, 160 frames at a fixed step, a capture every 20th.
export FORGE_CFG=none
S="$(cd "$(dirname "$0")" && pwd)"; tag=$1; shift; cd /c/private/forge-engine || exit 1
out="$S/gulls-$tag"; mkdir -p "$out"; rm -f "${out:?}"/f*.png
L="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; until mkdir "$L" 2>/dev/null; do sleep 5; done
FORGE_MONITOR=secondary timeout 900 ${EXE:-target/release/city-plan.exe} --village 600 --time-of-day 0.6 --fixed-step --frames ${FRAMES:-160} --view=${VIEW:--50.59,0.04,-12.05,119.3,-1.0} --clouds 0 --width 1280 --height 720 --capture "$out/f.png" --capture-every ${EVERY:-20} "$@" > "$out/run.log" 2>&1; echo "$tag exit $?"
rmdir "$L"; sleep 8
