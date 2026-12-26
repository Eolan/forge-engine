#!/usr/bin/env bash
# night.sh NAME VIEW [ARGS]: the village at 21:00 (--time-of-day 1.25), the lamps on, one exposure (EV100 1, the lit
# night's floor), frame 560 of 600, 800 x 450, with a linear capture.
S="$(cd "$(dirname "$0")" && pwd)"; n=$1; v=$2; shift 2; cd /c/private/forge-engine || exit 1
L="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; until mkdir "$L" 2>/dev/null; do sleep 5; done
FORGE_ASYNC=0 FORGE_CFG=none FORGE_MONITOR=secondary timeout 1500 target/release/city-plan.exe --village 600 --time-of-day ${TOD:-1.25} --no-fauna --fixed-step --fixed-exposure --ev100 ${EV:-1} --frames ${FRAMES:-600} --capture "$S/night-$n.png" --capture-frame ${AT:-560} --capture-linear "$S/night-$n.hdr" --width 800 --height 450 --view=$v "$@" > "$S/night-$n.log" 2>&1; e=$?
rmdir "$L"; sleep 8
[ $e -ne 0 ] && echo "$n exit $e"
exit 0
