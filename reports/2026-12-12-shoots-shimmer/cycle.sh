#!/usr/bin/env bash
# A still camera over a whole jitter cycle: cycle.sh OUT NAME [ARGS]   (BIN, VIEW)
# Captures frames 200 to 208 of the village and prints the share of pixels that differ by more
# than 2 levels between frame 200 and each of the 8 after it, as their mean: over the whole
# image, then a near crown, a row of trees 30 m off and the far line (REGIONS), with the detail
# (the mean step of luma) and the mean luma of frame 200 in the first two. The pair 10 frames
# apart, which still.sh reads, sees one offset of the cycle only.
export FORGE_CFG=none FORGE_SOUND=0 FORGE_MONITOR=secondary
cd /c/private/forge-engine || exit 2
. "$(dirname "$0")/lock.sh"
out=$1; name=$2; shift 2
mkdir -p "$out/$name"; rm -f "$out/$name"/f-*.png
gpu_take "cycle.sh (#440)"
# shellcheck disable=SC2086
timeout 900 "${BIN:-target/release/city-plan.exe}" --village 600 --time-of-day 0.75 --fixed-step --frames 210 --no-fauna \
  --capture "$out/$name/f.png" --capture-every 1 ${VIEW:-} "$@" > "$out/$name/run.log" 2>&1 || echo "$name failed"
gpu_release
find "$out/$name" -name 'f-000*.png' -delete; find "$out/$name" -name 'f-001*.png' -delete
regions=${REGIONS:-1250,120,600,380 480,230,500,250 1000,480,500,80}
line="$name:"
for region in whole $regions; do
  sum=0
  for k in 1 2 3 4 5 6 7 8; do
    b=$(printf "%05d" $((200 + k)))
    if [ "$region" = whole ]; then r=""; else r="--region $region"; fi
    # shellcheck disable=SC2086
    v=$(target/release/imgdiff.exe "$out/$name/f-00200.png" "$out/$name/f-$b.png" --no-flip $r 2>&1 | grep -oE '[0-9.]+ %' | head -1 | tr -d ' %')
    sum=$(awk "BEGIN{print $sum + $v}")
  done
  line="$line $(awk "BEGIN{printf \"%.2f\", $sum / 8}") %"
done
detail=""
for crop in $(echo $regions | cut -d' ' -f1-2); do detail="$detail | $(node "$(dirname "$0")/detail.js" $crop "$out/$name/f-00200.png")"; done
echo "$line (whole, near, mid, far)$detail"
find "$out/$name" -name 'f-0020[1-9].png' -delete
