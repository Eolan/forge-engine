#!/usr/bin/env bash
# cap3.sh TAG TOD [ARGS]: the village without ray queries (the tier without rays), a capture at frame 200 of 240.
S="$(cd "$(dirname "$0")" && pwd)"; tag=$1; tod=$2; shift 2; cd /c/private/forge-engine || exit 1
L="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; until mkdir "$L" 2>/dev/null; do sleep 5; done
FORGE_NO_RAY_QUERY=1 FORGE_CFG=none FORGE_MONITOR=secondary timeout 1500 ${EXE:-target/release/city-plan.exe} --village 600 --time-of-day $tod --no-fauna --fixed-step --frames 240 --capture "$S/c3-$tag.png" --capture-frame 200 --clouds 0 --width 1280 --height 720 "$@" > "$S/c3-$tag.log" 2>&1; echo "$tag exit $?"
rmdir "$L"; sleep 8
