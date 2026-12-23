#!/usr/bin/env bash
# walkprobes.sh TAG N [ARGS]: the walk's first frames N times with the frame hashes and a hash per probe of the
# irradiance atlas (wp-TAG-K.bin); each run against the first: the first frame whose hashes part.
export FORGE_CFG=none FORGE_HASH_IMAGES=1 FORGE_HASH_RESOLVE=1
S="$(cd "$(dirname "$0")" && pwd)"; tag=$1; n=$2; shift 2; cd "$(git rev-parse --show-toplevel)" || exit 1
L="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; odd=0
for k in $(seq 1 $n); do
  rm -f "$S/wp-$tag-$k.bin"
  until mkdir "$L" 2>/dev/null; do sleep 5; done
  FORGE_HASH_PROBES="$(cygpath -w "$S/wp-$tag-$k.bin")" FORGE_MONITOR=secondary timeout 900 target/release/city-plan.exe --village 600 --time-of-day 0.75 --fixed-step --frames ${FRAMES:-130} --no-fauna --width 1280 --height 720 --view=77.2,1.7,-183.9,-123.2,0 --walk=1.17,0.77 --walk-start "$@" > "$S/wp-$tag-$k.log" 2>&1 || echo "$tag-$k failed"
  rmdir "$L"; sleep 8
  sed 's/\x1b\[[0-9;]*m//g' "$S/wp-$tag-$k.log" | grep -a "hashes" | cut -c29- | sed -n '/image hashes frame=/,$p' > "$S/wp-$tag-$k.txt"
  first=$(diff "$S/wp-$tag-1.txt" "$S/wp-$tag-$k.txt" | grep -m1 '^>' | grep -oE "frame=[0-9]+|resolve hashes" | head -1)
  [ -n "$first" ] && odd=$((odd+1))
  echo "$tag run $k: ${first:-as run 1} ($(stat -c %s "$S/wp-$tag-$k.bin" 2>/dev/null) bytes of probe hashes)"
done
echo "$tag: $odd of $n runs part from the first"
