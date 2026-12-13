#!/usr/bin/env bash
# D-119's measurement (#443): the occlusion as built against every sample from the depth chain's
# first level (B: `level0.patch` applied to shaders/gtao.slang, not committed).
#
#   bash reports/2026-12-13-depth-level/runs.sh OUT NAME     (NAME: A as built, B the trial)
#
# Three runs of city-plan, one per take of the GPU lock with a pause after each (the lock helper
# of #440), from this script's own tree (its shaders and its cache):
# 1. walk: D-117's railing, the walk's frame 60 at 15:00, 800 x 450, PNG and linear HDR (the ratio
#    is read with ../2026-12-13-thin-occluders/bars.py masked against OUT/noao, run once);
# 2. still: the village's start view, frames 200 to 208; the share of pixels changing by more than
#    2 levels between frame 200 and each of the 8 after it, as their mean (cycle.sh of #440): whole
#    image, a near crown, a row of trees 30 m off, the far line; and the run's `ao/*` zones;
# 3. turn: the forest view turning 2 px a frame, frames 100 to 106; the middle strip's share
#    changing by more than 2 levels between consecutive frames, best shift (turn.sh of #440), and
#    the strip's detail (the mean step of luma).
# DLSS (DLAA) through the main checkout's Streamline SDK, as the captures use it.
export FORGE_CFG=none FORGE_SOUND=0 FORGE_MONITOR=secondary
export FORGE_STREAMLINE_DIR=${FORGE_STREAMLINE_DIR:-C:/private/forge-engine/streamline-sdk/bin/x64}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
cd "$root" || exit 2
shimmer=reports/2026-12-12-shoots-shimmer
. "$shimmer/lock.sh"
out=$1; name=$2
mkdir -p "$out/$name"
bin=target/release/city-plan.exe
diff_share() { target/release/imgdiff.exe "$@" --no-flip 2>&1 | grep -oE '[0-9.]+ %' | head -1 | tr -d ' %'; }
run() {
  local tag=$1; shift
  gpu_take "runs.sh D-119 ($name $tag)"
  local t0=$SECONDS
  timeout 900 "$bin" "$@" > "$out/$name/$tag.log" 2>&1
  local status=$?
  nvidia-smi --query-gpu=clocks_event_reasons.active,power.draw,clocks.sm --format=csv,noheader > "$out/$name/$tag.smi" 2>&1
  gpu_release
  echo "$name $tag: exit $status, $((SECONDS - t0)) s"
}
zones() { sed 's/\x1b\[[0-9;]*m//g' "$out/$name/$1.log" | grep "forge_app: gpu:" | tail -1 |
  sed 's/.*gpu: \([0-9.]*\) ms.* frames: /gpu \1 ms; /' | tr ',' '\n' | grep -E "gpu |ao/" | sed 's/^ *//' | tr '\n' ';'; }

# 1. The railing.
walk=(--village 600 --time-of-day 0.75 --fixed-step --view=77.2,1.7,-183.9,-123.2,0 --walk=1.17,0.77
  --walk-start --frames 64 --capture-frame 60 --no-fauna --clouds 0 --width 800 --height 450)
[ -f "$out/noao.hdr" ] || { mkdir -p "$out/noao-run"; name_save=$name; name=noao-run
  run walk "${walk[@]}" --capture "$out/noao.png" --capture-linear "$out/noao.hdr" --set r.ao=0; name=$name_save; }
run walk "${walk[@]}" --capture "$out/$name-walk.png" --capture-linear "$out/$name-walk.hdr"
grep -h -E "DLSS|FSR" "$out/$name/walk.log" | head -2

# 2. Still.
rm -f "$out/$name"/f-*.png
run still --village 600 --time-of-day 0.75 --fixed-step --frames 210 --no-fauna \
  --capture "$out/$name/f.png" --capture-every 1
find "$out/$name" -name 'f-000*.png' -delete; find "$out/$name" -name 'f-001*.png' -delete
regions="1250,120,600,380 480,230,500,250 1000,480,500,80"
line="$name still:"
for region in whole $regions; do
  sum=0
  for k in 1 2 3 4 5 6 7 8; do
    b=$(printf "%05d" $((200 + k)))
    if [ "$region" = whole ]; then r=(); else r=(--region "$region"); fi
    v=$(diff_share "$out/$name/f-00200.png" "$out/$name/f-$b.png" "${r[@]}")
    sum=$(awk "BEGIN{print $sum + ${v:-0}}")
  done
  line="$line $(awk "BEGIN{printf \"%.2f\", $sum / 8}") %"
done
echo "$line (whole, near crown, trees at 30 m, far line)"
echo "$name still zones: $(zones still)"
mkdir -p "$out/$name/keep"; cp "$out/$name/f-00200.png" "$out/$name/keep/still-200.png"
find "$out/$name" -maxdepth 1 -name 'f-0020[1-9].png' -delete

# 3. Turning.
run turn --village 600 --time-of-day 0.75 --fixed-step --frames 107 --no-fauna --yaw-rate 7.93 \
  --capture "$out/$name/t.png" --capture-every 1 --view=142.23,15.20,24.54,172.5,2.4
find "$out/$name" -name 't-000*.png' -delete
strip=900,200,200,700
best() {
  local least=100 at=0
  for dx in 1 2 3 -1 -2 -3; do
    v=$(diff_share "$out/$name/t-$1.png" "$out/$name/t-$2.png" --shift "$dx,0" --region "$strip")
    if [ -n "$v" ] && awk "BEGIN{exit !($v < $least)}"; then least=$v; at=$dx; fi
  done
  echo "$least % (shift $at)"
}
echo "$name turn: $(best 00100 00101), $(best 00102 00103), $(best 00104 00105) | detail $(node "$shimmer/detail.js" "$strip" "$out/$name/t-00100.png")"
echo "$name turn zones: $(zones turn)"
cp "$out/$name/t-00100.png" "$out/$name/keep/turn-100.png"
rm -f "$out/$name"/t-*.png
