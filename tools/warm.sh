#!/usr/bin/env bash
# Warms what a demo's start reads (#348): builds the demos, then starts each one for a few frames
# on each tier, so the next start, the owner's, is not the one that pays.
#
#   tools/warm.sh                    every demo
#   tools/warm.sh city-plan island   only those named
#   tools/warm.sh --no-build ...     the release builds as they stand
#
# After a change to a shader's compiled code or to the renderer, each demo's next start makes its
# pipelines again, in the compiler and in the driver (about 70 s for the village on the laptop,
# docs/PROFILE.md, "A start after a shader's change"), and bakes the far plants' impostors again
# (30 to 40 s); `cargo run` first builds the demo (the seven take about three minutes). Run this
# after such a change, before the report: it prints each start's load time, so it also says what
# a cold start cost.
#
# Each demo starts twice: as a scripted run draws it, and with FORGE_NO_RAY_QUERY=1, the entries
# of the tier without rays. A played run reads the owner's settings, which a scripted one never
# does (FORGE_CFG=none, D-069): a preset whose passes neither start draws still makes them at
# its first start. Under the GPU lock, a start at a time; the windows never take the focus. The
# logs stay in captures/warm/<time>/.
export FORGE_CFG=none
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
build=1
if [ "${1:-}" = "--no-build" ]; then
  build=0
  shift
fi
# Each start: the demo, then its arguments.
starts=(
  "city-plan --village 600"
  "city-plan"
  "city-blocks"
  "physics-lab"
  "asteroids"
  "island"
  "meshlets"
  "planet"
)
wanted=("$@")
chosen() {
  [ ${#wanted[@]} -eq 0 ] && return 0
  local w
  for w in "${wanted[@]}"; do
    [ "$w" = "$1" ] && return 0
  done
  return 1
}
if [ "$build" = 1 ]; then
  echo "== building the demos"
  (cd "$root" && cargo build --release --workspace -q) || exit 1
fi
if [ -n "${FORGE_GPU_LOCK:-}" ]; then
  lock=$FORGE_GPU_LOCK
elif [ -n "${LOCALAPPDATA:-}" ] && command -v cygpath > /dev/null; then
  lock=$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock
else
  lock=${TMPDIR:-/tmp}/forge-gpu.lock
fi
out=$root/captures/warm/$(date +%Y%m%d-%H%M%S)
mkdir -p "$out"
cd "$root" || exit 1
failed=0
began=$(date +%s)
for start in "${starts[@]}"; do
  read -r -a words <<< "$start"
  demo=${words[0]}
  chosen "$demo" || continue
  exe=target/release/$demo
  [ -x "$exe.exe" ] && exe=$exe.exe
  if [ ! -x "$exe" ]; then
    echo "$start: no release build (cargo build --release -p $demo)"
    failed=1
    continue
  fi
  for tier in rays "no rays"; do
    name=$(echo "$start $tier" | tr -c 'a-z0-9\n' '-')
    log=$out/$name.log
    until mkdir "$lock" 2> /dev/null; do sleep 5; done
    echo "forge warm.sh" > "$lock/owner"
    t0=$(date +%s.%N)
    if [ "$tier" = rays ]; then
      FORGE_MONITOR=${FORGE_MONITOR:-secondary} timeout 1200 "$exe" "${words[@]:1}" --frames 20 > "$log" 2>&1
    else
      FORGE_NO_RAY_QUERY=1 FORGE_MONITOR=${FORGE_MONITOR:-secondary} timeout 1200 "$exe" "${words[@]:1}" --frames 20 > "$log" 2>&1
    fi
    status=$?
    t1=$(date +%s.%N)
    rm -f "$lock/owner"
    rmdir "$lock" 2> /dev/null
    clean=$(sed 's/\x1b\[[0-9;]*m//g' "$log")
    loaded=$(echo "$clean" | grep -oE 'loaded .*total_ms=[0-9]+' | grep -oE '[0-9]+$' | tail -1)
    made=$(echo "$clean" | grep -c 'a shading pipeline made')
    baked=$(echo "$clean" | grep -oE 'impostors baked .* baked=[0-9]+' | grep -oE '[0-9]+$' | tail -1)
    line=$(awk -v a="$t0" -v b="$t1" -v l="${loaded:-}" 'BEGIN { if (l != "") printf "loaded in %.1f s, ", l / 1000; printf "the run %.1f s", b - a }')
    [ "$made" -gt 0 ] && line="$line, $made shading pipelines made"
    [ -n "${baked:-}" ] && [ "$baked" != 0 ] && line="$line, $baked impostors baked"
    if [ "$status" -ne 0 ]; then
      why=$(echo "$clean" | grep -m1 -E '^Error: |has overflowed its stack|panicked at' | cut -c1-160)
      line="FAILED (exit $status${why:+: $why}); $line; $log"
      failed=1
    fi
    echo "$start ($tier): $line"
    sleep 8
  done
done
echo "== warmed in $(( $(date +%s) - began )) s; the logs: $out"
exit $failed
