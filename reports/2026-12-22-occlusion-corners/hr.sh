#!/usr/bin/env bash
# hr.sh VIEW TAG [ARGS]: #447's corners: the village's hall, room (or another named view) at frame 200, 15:00, no clouds,
# 1000 x 563, a PNG and a linear HDR as c447-VIEW-TAG. TOD=0.75 by default; EXE for another binary.
export FORGE_CFG=none
S="$(cd "$(dirname "$0")" && pwd)"; view=$1; tag=$2; shift 2; cd /c/private/forge-engine || exit 1
case $view in
  hall) v="--view=73.9,1.6,-175.8,146.8,-5" ;;
  room) v="--view=72.0,1.6,-173.6,56.0,-12" ;;
  landing) v="--view=75.2,5.2,-175.7,146.8,-25" ;;
  door) v="--view=71.4,1.6,-172.2,-33.2,-3" ;;
  house) v="--view=77.2,1.7,-183.9,146.8,0" ;;
  garden) v="--view=222.7,1.7,-84.7,137.4,0" ;;
  *) v="--view=$view" ;;
esac
name=$(echo "$view" | tr -c 'a-z0-9\n' '_')
L="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; until mkdir "$L" 2>/dev/null; do sleep 5; done
FORGE_MONITOR=secondary timeout 1200 ${EXE:-target/release/city-plan.exe} --village 600 --time-of-day ${TOD:-0.75} --fixed-step --no-fauna --clouds 0 --width 1000 --height 563 $v --frames 204 --capture-frame 200 --capture "$S/c447-$name-$tag.png" --capture-linear "$S/c447-$name-$tag.hdr" "$@" > "$S/c447-$name-$tag.log" 2>&1; echo "$name-$tag exit $?"
rmdir "$L"; sleep 8
