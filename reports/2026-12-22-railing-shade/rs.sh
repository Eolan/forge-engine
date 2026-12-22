#!/usr/bin/env bash
# rs.sh TAG [ARGS]: #442's walk at frame 60 (research/thin-occluders.md §9), a PNG and a linear HDR, 800 x 450, no clouds.
# TOD=0.75 by default; FRAME=60; EXE for another binary.
export FORGE_CFG=none
S="$(cd "$(dirname "$0")" && pwd)"; tag=$1; shift; cd /c/private/forge-engine || exit 1
L="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; until mkdir "$L" 2>/dev/null; do sleep 5; done
f=${FRAME:-60}
FORGE_MONITOR=secondary timeout 900 ${EXE:-target/release/city-plan.exe} --village 600 --time-of-day ${TOD:-0.75} --fixed-step --view=77.2,1.7,-183.9,-123.2,0 --walk=1.17,0.77 --walk-start --frames $((f + 4)) --capture-frame $f --no-fauna --clouds 0 --width ${W:-1000} --height ${H:-563} --capture "$S/rs-$tag.png" --capture-linear "$S/rs-$tag.hdr" "$@" > "$S/rs-$tag.log" 2>&1; echo "$tag exit $?"
rmdir "$L"; sleep 8
