#!/usr/bin/env bash
# cap2.sh TAG TOD [ARGS]: the village (the committed shaders), a capture at frame 200 of 240, 1280x720.
S="$(cd "$(dirname "$0")" && pwd)"; tag=$1; tod=$2; shift 2; cd /c/private/forge-engine || exit 1
L="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; until mkdir "$L" 2>/dev/null; do sleep 5; done
FORGE_CFG=none FORGE_MONITOR=secondary timeout 1500 ${EXE:-target/release/city-plan.exe} --village 600 --time-of-day $tod --no-fauna --fixed-step --frames ${FRAMES:-240} --capture "$S/c2-$tag.png" --capture-frame ${FRAME:-200} --clouds 0 --width 1280 --height 720 "$@" > "$S/c2-$tag.log" 2>&1; echo "$tag exit $?"
rmdir "$L"; sleep 8
