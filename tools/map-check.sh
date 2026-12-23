#!/usr/bin/env bash
# The first map's check (D-062, #266): the village on its own plan at 600 m, one seed, ten
# fixed views and three walked paths (along a street, into a house, over a low garden wall),
# shot under the GPU lock, laid out on a contact sheet and each compared with the last accepted
# set by LDR-ꟻLIP (imgdiff). About
# two minutes: the check per commit for the map, where the tiers run at milestones on the owner's
# word; the gate (tools/verify.sh --tier gate) still runs on every push.
#
#   tools/map-check.sh            shoot, compare with captures/map/accepted, keep the run
#   tools/map-check.sh --accept   the same, then make this run the accepted set
#
# FORGE_MAP_ARGS: more arguments for every shot (`--probe-rooms` to see a change behind a switch).
#
# The views come from the demo's own log (`city-plan --village` names them for `--view`), so
# they follow the seed. Run from anywhere; the runs and their logs stay in captures/map/<time>/.
# The owner's settings file (forge.cfg, D-069) never changes a scripted run.
export FORGE_CFG=none
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
accept=0
[ "${1:-}" = "--accept" ] && accept=1
if [ -n "${FORGE_GPU_LOCK:-}" ]; then
  lock=$FORGE_GPU_LOCK
elif [ -n "${LOCALAPPDATA:-}" ] && command -v cygpath > /dev/null; then
  lock=$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock
else
  lock=${TMPDIR:-/tmp}/forge-gpu.lock
fi
stamp=$(date +%Y%m%d-%H%M%S)
out=$root/captures/map/$stamp
accepted=$root/captures/map/accepted
mkdir -p "$out"
size=600

echo "== building"
(cd "$root" && cargo build --release -q -p city-plan -p imgdiff -p contact-sheet) || exit 1

echo "== waiting for the GPU lock ($lock)"
until mkdir "$lock" 2> /dev/null; do sleep 5; done
echo "forge map-check.sh" > "$lock/owner"
trap 'rm -f "$lock/owner"; rmdir "$lock" 2> /dev/null' EXIT

shots=()
cd "$root" || exit 1
# A shot of `name` with the demo's arguments after it: `frames` (240) at a fixed step, the
# capture at `frame` (200).
shoot() {
  local name=$1
  shift
  FORGE_MONITOR=${FORGE_MONITOR:-secondary} timeout 300 target/release/city-plan.exe \
    --village "$size" --time-of-day 0.75 --fixed-step --frames "${frames:-240}" \
    --capture "$out/$name.png" --capture-frame "${frame:-200}" --no-fauna "$@" ${FORGE_MAP_ARGS:-} > "$out/$name.log" 2>&1
  local status=$?
  local gpu
  gpu=$(sed 's/\x1b\[[0-9;]*m//g' "$out/$name.log" | grep -oE 'gpu: [0-9.]+ ms' | head -1)
  echo "$name: exit $status, $gpu"
  shots+=("$out/$name.png")
}
# From the air first: its log names the other views.
shoot air
named() {
  sed 's/\x1b\[[0-9;]*m//g' "$out/air.log" | grep -oE "the village's $1: [^;]*" | head -1 | sed "s/the village's $1: //"
}
for name in house green main junction garden hall door room landing; do
  view=$(named "$name")
  if [ -z "$view" ]; then
    echo "$name: the demo's log names no such view"
    continue
  fi
  # shellcheck disable=SC2086
  shoot "$name" $view
done
walk=$(named walk)
if [ -n "$walk" ]; then
  # shellcheck disable=SC2086
  frames=300 frame=290 shoot walk $walk --walk-start
fi
# Into the first storeyed house: through its open street door into the hall.
enter=$(named "way in")
if [ -n "$enter" ]; then
  # shellcheck disable=SC2086
  frames=300 frame=290 shoot enter $enter --walk-start
fi
# Over the longest low garden wall on a street: walked into and vaulted (#316), shot at the top.
vault=$(named vault)
if [ -n "$vault" ]; then
  # shellcheck disable=SC2086
  frames=70 frame=54 shoot vault $vault --walk-start
fi
rm -f "$lock/owner"; rmdir "$lock" 2> /dev/null; trap - EXIT

target/release/contact-sheet "$out/sheet.png" "${shots[@]}" --columns 3 --width 600 > /dev/null
echo "== contact sheet: $out/sheet.png"

if [ -d "$accepted" ]; then
  echo "== against the accepted set"
  compared=0
  skipped=0
  worst=0
  for shot in "${shots[@]}"; do
    name=$(basename "$shot")
    if [ -f "$accepted/$name" ]; then
      result=$(target/release/imgdiff "$accepted/$name" "$shot" 2>&1)
      flip=$(echo "$result" | grep -oE 'mean [0-9.]+' | head -1)
      if echo "$result" | grep -q '^Error'; then
        echo "$name: NOT COMPARED: $(echo "$result" | grep '^Error' | head -1)"
        skipped=$((skipped + 1))
      else
        echo "$name: ${flip:-identical}"
        compared=$((compared + 1))
        worst=$(awk -v a="$worst" -v b="${flip#mean }" 'BEGIN { print (b + 0 > a + 0) ? b : a }')
      fi
    else
      echo "$name: new"
    fi
  done
  # The last line says how much was checked: a set of another size compares nothing, and
  # thirteen "NOT COMPARED" lines read as a check that ran (the laptop, December 2026).
  echo "== $compared of ${#shots[@]} views compared, the largest mean $worst"
  if [ "$skipped" -gt 0 ]; then
    echo "== $skipped NOT COMPARED: the accepted set is of another window size or missing a view. To check"
    echo "   again here, accept a run made at this size from a commit whose changes were each checked"
    echo "   (tools/map-check.sh --accept); the set it replaces is worth a copy first."
  fi
fi
if [ $accept -eq 1 ]; then
  rm -rf "$accepted"
  cp -r "$out" "$accepted"
  echo "== accepted: $accepted"
fi
