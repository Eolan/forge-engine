#!/usr/bin/env bash
# #442: Blender's horizon scan against D-117's A and the path (research/thin-occluders.md §11).
# Apply blender-horizon-scan.patch to a worktree at C:/private/forge-blender, build city-plan, then:
#   bash blender-runs.sh OUT_DIR
# The bars: the walk at frames 40, 60, 80 for old GTAO, A, Blender, Blender with the thin mask, r.ao 0
# and the path. The corners: the hall and the room at frame 200 for A, Blender, Blender with the
# mask, r.ao 0 and the path. One demo run per take of the GPU lock, 8 s after each.
export FORGE_CFG=none
export FORGE_CACHE_DIR=C:/private/forge-blender/cache
export FORGE_STREAMLINE_DIR=C:/private/forge-engine/streamline-sdk/bin/x64
set -uo pipefail
out=$(cygpath -u "$1")
mkdir -p "$out"
lock=$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock
cd C:/private/forge-blender || exit 1
bin=target/release/city-plan.exe
village=(--village 600 --time-of-day 0.75 --fixed-step --no-fauna --clouds 0 --width 800 --height 450)
walk=(--view=77.2,1.7,-183.9,-123.2,0 --walk=1.17,0.77 --walk-start)
run() {
  local name=$1 frame=$2
  shift 2
  [ -f "$out/$name.hdr" ] && { echo "$name: kept"; return; }
  until mkdir "$lock" 2> /dev/null; do sleep 2; done
  echo "claude #442 blender ($name)" > "$lock/owner"
  local t0=$SECONDS
  FORGE_MONITOR=secondary timeout 1200 "$bin" "${village[@]}" --frames $((frame + 4)) --capture-frame "$frame" \
    --capture "$out/$name.png" --capture-linear "$out/$name.hdr" "$@" > "$out/$name.log" 2>&1
  local status=$?
  rm -f "$lock/owner"
  rmdir "$lock" 2> /dev/null
  echo "$name: exit $status, $((SECONDS - t0)) s"
  sleep 8
}
variants() {
  local tag=$1 frame=$2
  shift 2
  run "$tag-a-$frame" "$frame" "$@"
  run "$tag-blender-$frame" "$frame" "$@" --set r.ao.thin_materials=0 --set r.ao.bitmask=1
  run "$tag-blendermask-$frame" "$frame" "$@" --set r.ao.bitmask=1
  run "$tag-noao-$frame" "$frame" "$@" --set r.ao=0
  run "$tag-path-$frame" "$frame" "$@" --set r.gi.reference=4
}
for f in 40 60 80; do
  variants bars "$f" "${walk[@]}"
  run "bars-old-$f" "$f" "${walk[@]}" --set r.ao.thin_materials=0
done
variants hall 200 --view=73.9,1.6,-175.8,146.8,-5
variants room 200 --view=72.0,1.6,-173.6,56.0,-12
# The map check: A accepted as the before set, then Blender and Blender with the mask against it.
if [ "${MAP:-1}" = 1 ]; then
  echo "== map check: A (accepted)"
  bash tools/map-check.sh --accept 2>&1 | grep -E "exit|accepted" | tail -15
  echo "== map check: Blender"
  FORGE_MAP_ARGS="--set r.ao.thin_materials=0 --set r.ao.bitmask=1" bash tools/map-check.sh 2>&1 | sed -n '/against the accepted set/,$p'
  echo "== map check: Blender with the mask"
  FORGE_MAP_ARGS="--set r.ao.bitmask=1" bash tools/map-check.sh 2>&1 | sed -n '/against the accepted set/,$p'
fi
