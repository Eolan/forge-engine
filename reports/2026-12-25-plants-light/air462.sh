#!/usr/bin/env bash
# air462.sh NAME TOD [ARGS]: the village's start view from the air without rays, 1280 x 720 as the shells' tone was
# judged (reports/2026-12-20-shell-tone), no clouds, linear light at one exposure, frame 560 of 600.
S="$(cd "$(dirname "$0")" && pwd)"; n=$1; t=$2; shift 2; cd /c/private/forge-engine || exit 1
L="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; until mkdir "$L" 2>/dev/null; do sleep 5; done
FORGE_ASYNC=0 FORGE_CFG=none FORGE_MONITOR=secondary timeout 1500 target/release/city-plan.exe --village 600 --time-of-day $t --no-fauna --fixed-step --fixed-exposure --ev100 11 --clouds 0 --frames 600 --capture "$S/air462-$n.png" --capture-frame 560 --capture-linear "$S/air462-$n.hdr" --width 1280 --height 720 --set r.rays=0 "$@" > "$S/air462-$n.log" 2>&1; e=$?
rmdir "$L"; sleep 8
[ $e -ne 0 ] && echo "$n exit $e"
exit 0
