#!/usr/bin/env bash
# A still camera over a whole jitter cycle: cycle.sh OUT NAME [ARGS]   (BIN, VIEW)
# Captures frames 200 to 216 and prints the share of pixels that differ by more than 2 levels
# between frame 200 and each of the 8 frames after it (whole image, then a near crown), with
# their means: the pair 10 frames apart sees one offset of the cycle only.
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
all=""; near=""; sa=0; sn=0
for k in 1 2 3 4 5 6 7 8; do
  b=$(printf "%05d" $((200 + k)))
  a=$(target/release/imgdiff.exe "$out/$name/f-00200.png" "$out/$name/f-$b.png" --no-flip 2>&1 | grep -oE '[0-9.]+ %' | head -1 | tr -d ' %')
  n=$(target/release/imgdiff.exe "$out/$name/f-00200.png" "$out/$name/f-$b.png" --no-flip --region "${NEAR:-1250,120,600,380}" 2>&1 | grep -oE '[0-9.]+ %' | head -1 | tr -d ' %')
  all="$all $a"; near="$near $n"; sa=$(awk "BEGIN{print $sa + $a}"); sn=$(awk "BEGIN{print $sn + $n}")
done
echo "$name: whole mean $(awk "BEGIN{printf \"%.2f\", $sa / 8}") % ($all ) | near crown mean $(awk "BEGIN{printf \"%.2f\", $sn / 8}") % ($near )"
find "$out/$name" -name 'f-0020[1-9].png' -delete
