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
#   tools/map-check.sh --no-rays  the same views in the tier without rays (`--set r.rays=0`, what a
#                                 first launch picks on an 8 GB laptop, D-111), against a set of its
#                                 own, captures/map/accepted-no-rays; with --accept, that set (#461)
#   tools/map-check.sh --night    the same views at 21:00, the lamps on, against a set of their own
#                                 (captures/map/accepted-night, or accepted-no-rays-night with
#                                 --no-rays): three faults of the tier without rays showed by night
#                                 alone (#466, #468, #469; #470)
#
# Without rays a still view is shot at frame 560 of 600, not 200 of 240: the rooms' cubes settle
# over rounds 240 frames apart, and a room reads 10 to 40 % low before (D-108, 2026-12-24). About
# five minutes. The walked paths keep their frames: they show the tier as a scripted walk-in does.
#
# A view that parts from the accepted one by a hair (a mean under FORGE_MAP_AGAIN, 0.005) is shot
# a second time: on the laptop a run in a few parts by a level on scattered pixels under DLAA,
# and the first runs after a shader's change nearly always do (#437, #459). Equal the second
# time, it was the run and counts as equal. Parted twice by the same frame, it is the change;
# by two different frames, it was the run both times and the check is to be run again.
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
tier=
tier_args=()
still_frames=240
still_frame=200
# 15:00, or with --night 21:00 (`--time-of-day`: 0.5 is noon and 0.25 three hours).
hour=0.75
night=
for arg in "$@"; do
  case $arg in
    --accept) accept=1 ;;
    --night)
      hour=1.25
      night=-night
      ;;
    --no-rays)
      tier=-no-rays
      tier_args=(--set r.rays=0)
      still_frames=600
      still_frame=560
      ;;
    *)
      echo "usage: tools/map-check.sh [--no-rays] [--night] [--accept]" >&2
      exit 2
      ;;
  esac
done
tier=$tier$night
if [ -n "${FORGE_GPU_LOCK:-}" ]; then
  lock=$FORGE_GPU_LOCK
elif [ -n "${LOCALAPPDATA:-}" ] && command -v cygpath > /dev/null; then
  lock=$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock
else
  lock=${TMPDIR:-/tmp}/forge-gpu.lock
fi
stamp=$(date +%Y%m%d-%H%M%S)
out=$root/captures/map/$stamp$tier
accepted=$root/captures/map/accepted$tier
mkdir -p "$out"
size=600

echo "== building"
(cd "$root" && cargo build --release -q -p city-plan -p imgdiff -p contact-sheet) || exit 1

echo "== waiting for the GPU lock ($lock)"
until mkdir "$lock" 2> /dev/null; do sleep 5; done
echo "forge map-check.sh" > "$lock/owner"
trap 'rm -f "$lock/owner"; rmdir "$lock" 2> /dev/null' EXIT

shots=()
# Each shot's arguments and frames, for a second run of it.
declare -A shot_args shot_frames shot_frame
cd "$root" || exit 1
# The demo's run for `name` into the file `to` (.png, its log beside it), `frames` and `frame` as
# `shoot`'s, the demo's arguments after them.
run_shot() {
  local to=$1 frames=$2 frame=$3
  shift 3
  FORGE_MONITOR=${FORGE_MONITOR:-secondary} timeout 300 target/release/city-plan.exe \
    --village "$size" --time-of-day "$hour" --fixed-step --frames "$frames" \
    --capture "$to.png" --capture-frame "$frame" --no-fauna "$@" "${tier_args[@]}" ${FORGE_MAP_ARGS:-} > "$to.log" 2>&1
}
# A shot of `name` with the demo's arguments after it: `frames` (240, or 600 without rays) at a
# fixed step, the capture at `frame` (200, or 560).
shoot() {
  local name=$1
  shift
  shot_args[$name]="$*"
  shot_frames[$name]=${frames:-$still_frames}
  shot_frame[$name]=${frame:-$still_frame}
  # shellcheck disable=SC2086
  run_shot "$out/$name" "${frames:-$still_frames}" "${frame:-$still_frame}" "$@"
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
  noise=0
  unsettled=0
  for shot in "${shots[@]}"; do
    name=$(basename "$shot")
    if [ -f "$accepted/$name" ]; then
      result=$(target/release/imgdiff "$accepted/$name" "$shot" 2>&1)
      flip=$(echo "$result" | grep -oE 'mean [0-9.]+' | head -1)
      if echo "$result" | grep -q '^Error'; then
        echo "$name: NOT COMPARED: $(echo "$result" | grep '^Error' | head -1)"
        skipped=$((skipped + 1))
      else
        mean=${flip#mean }
        view=${name%.png}
        # Parted by a hair: once more. Equal then, it was the run (#437); the first shot is kept
        # as NAME.odd.png and the second takes its place.
        if awk -v m="${mean:-0}" -v t="${FORGE_MAP_AGAIN:-0.005}" 'BEGIN { exit !(m + 0 > 0 && m + 0 < t + 0) }'; then
          until mkdir "$lock" 2> /dev/null; do sleep 5; done
          echo "forge map-check.sh" > "$lock/owner"
          trap 'rm -f "$lock/owner"; rmdir "$lock" 2> /dev/null' EXIT
          # shellcheck disable=SC2086
          run_shot "$out/$view.again" "${shot_frames[$view]}" "${shot_frame[$view]}" ${shot_args[$view]}
          rm -f "$lock/owner"; rmdir "$lock" 2> /dev/null; trap - EXIT
          # Another session waiting for the GPU gets its turn between two of these.
          sleep 8
          second=$(target/release/imgdiff "$accepted/$name" "$out/$view.again.png" 2>&1 | grep -oE 'mean [0-9.]+' | head -1)
          second=${second#mean }
          if awk -v m="${second:-1}" 'BEGIN { exit !(m + 0 == 0) }'; then
            mv "$shot" "$out/$view.odd.png"
            mv "$out/$view.again.png" "$shot"
            echo "$name: mean $mean, then ${second} on a second run: the run, not a change (#437)"
            noise=$((noise + 1))
            mean=0
            flip="mean $second"
          else
            # Parted twice. A change gives the same frame both times; the run's noise does not.
            same=$(target/release/imgdiff "$shot" "$out/$view.again.png" 2>&1 | grep -oE 'mean [0-9.]+' | head -1)
            same=${same#mean }
            if awk -v m="${same:-1}" 'BEGIN { exit !(m + 0 == 0) }'; then
              echo "$name: mean $mean, and the same frame on a second run: the change"
            else
              echo "$name: mean $mean, then ${second:-not compared} on a second run, the two runs apart by ${same:-?}: the run twice (#437), not settled: run the check again"
              unsettled=$((unsettled + 1))
            fi
          fi
        else
          echo "$name: ${flip:-identical}"
        fi
        compared=$((compared + 1))
        worst=$(awk -v a="$worst" -v b="${mean:-0}" 'BEGIN { print (b + 0 > a + 0) ? b : a }')
      fi
    else
      echo "$name: new"
    fi
  done
  # The last line says how much was checked: a set of another size compares nothing, and
  # thirteen "NOT COMPARED" lines read as a check that ran (the laptop, December 2026).
  echo "== $compared of ${#shots[@]} views compared, the largest mean $worst"
  if [ "$noise" -gt 0 ]; then
    echo "== $noise parted on the first run and were equal on a second: the laptop's run-to-run noise (#437)"
  fi
  if [ "$unsettled" -gt 0 ]; then
    echo "== $unsettled parted twice by two different frames: noise both times, most likely right after a"
    echo "   shader's change. Run the check again before reading it."
  fi
  if [ "$skipped" -gt 0 ]; then
    echo "== $skipped NOT COMPARED: the accepted set is of another window size or missing a view. To check"
    echo "   again here, accept a run made at this size from a commit whose changes were each checked"
    echo "   (tools/map-check.sh --accept); the set it replaces is worth a copy first."
  fi
fi
if [ $accept -eq 1 ]; then
  rm -rf "$accepted"
  cp -r "$out" "$accepted"
  rm -f "$accepted"/*.odd.png "$accepted"/*.again.png "$accepted"/*.again.log
  echo "== accepted: $accepted"
fi
