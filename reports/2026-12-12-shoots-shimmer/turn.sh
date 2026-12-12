#!/usr/bin/env bash
# The shimmer while turning: turn.sh OUT NAME [ARGS]   (BIN; VIEW, default the forest's)
# Turns at 7.93 degrees a second (2 px a frame in the image's middle at 2000 px wide and 60
# degrees), captures frames 100 to 106, and prints, for three pairs of consecutive frames, the
# share of the middle strip's pixels (200 px wide) that differ by more than 2 levels once the
# earlier frame is shifted by the turn (the best of the shifts 1 to 3 px), and the strip's detail.
export FORGE_CFG=none FORGE_SOUND=0 FORGE_MONITOR=secondary
cd /c/private/forge-engine || exit 2
. "$(dirname "$0")/lock.sh"
out=$1; name=$2; shift 2
mkdir -p "$out/$name"; rm -f "$out/$name"/f-*.png
gpu_take "turn.sh (#440)"
# shellcheck disable=SC2086
timeout 900 "${BIN:-target/release/city-plan.exe}" --village 600 --time-of-day 0.75 --fixed-step --frames 107 --no-fauna \
  --yaw-rate 7.93 --capture "$out/$name/f.png" --capture-every 1 ${VIEW:---view=142.23,15.20,24.54,172.5,2.4} "$@" > "$out/$name/run.log" 2>&1 || echo "$name failed"
gpu_release
find "$out/$name" -name 'f-000*.png' -delete
strip=${STRIP:-900,200,200,700}
best() { # the least share over the shifts
  local least=100 at=0
  for dx in 1 2 3 -1 -2 -3; do
    v=$(target/release/imgdiff.exe "$out/$name/f-$1.png" "$out/$name/f-$2.png" --no-flip --shift "$dx,0" --region "$strip" 2>&1 | grep -oE '[0-9.]+ %' | head -1 | tr -d ' %')
    if [ -n "$v" ] && awk "BEGIN{exit !($v < $least)}"; then least=$v; at=$dx; fi
  done
  echo "$least % (shift $at)"
}
echo "$name: $(best 00100 00101), $(best 00102 00103), $(best 00104 00105) | $(node "$(dirname "$0")/detail.js" "$strip" "$out/$name/f-00100.png")"
