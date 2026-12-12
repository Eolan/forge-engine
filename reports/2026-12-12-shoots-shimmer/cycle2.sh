#!/usr/bin/env bash
# A still camera over a jitter cycle, any demo: cycle2.sh OUT NAME BIN [ARGS]
# Captures frames 200 to 208 and prints the share of pixels that differ by more than 2 levels
# between frame 200 and each of the 8 after it, and their mean.
export FORGE_CFG=none FORGE_SOUND=0 FORGE_MONITOR=secondary
cd /c/private/forge-engine || exit 2
. "$(dirname "$0")/lock.sh"
out=$1; name=$2; bin=$3; shift 3
mkdir -p "$out/$name"; rm -f "$out/$name"/f-*.png
gpu_take "cycle2.sh (#440)"
timeout 900 "$bin" --fixed-step --frames 210 --capture "$out/$name/f.png" --capture-every 1 "$@" > "$out/$name/run.log" 2>&1 || echo "$name failed"
gpu_release
find "$out/$name" -name 'f-000*.png' -delete; find "$out/$name" -name 'f-001*.png' -delete
all=""; sa=0
for k in 1 2 3 4 5 6 7 8; do
  b=$(printf "%05d" $((200 + k)))
  a=$(target/release/imgdiff.exe "$out/$name/f-00200.png" "$out/$name/f-$b.png" --no-flip 2>&1 | grep -oE '[0-9.]+ %' | head -1 | tr -d ' %')
  all="$all $a"; sa=$(awk "BEGIN{print $sa + $a}")
done
echo "$name: mean $(awk "BEGIN{printf \"%.3f\", $sa / 8}") % ($all )"
find "$out/$name" -name 'f-0020[1-9].png' -delete
