#!/usr/bin/env bash
# split.sh TOTAL_TAG SKY_TAG: each view-hour's light over the path's, whole (the tier's frame over the path's) and the
# sky's alone (the tier with blocked directions black over the path with nothing sending light on): the blocks' median
# and the error in stops.
S="$(cd "$(dirname "$0")" && pwd)"; PY=${PY:-python}
tot=$1; sky=$2
one() { [ -f "$1" ] && [ -f "$2" ] || { printf "%-14s" "-"; return; }; "$PY" "$S/ratio.py" "$1" "$2" | grep -oE "median [0-9.]+|error [0-9.]+" | sed 's/median //; s/error /e/' | tr '\n' ' ' | awk '{printf "%-14s", $0}'; }
echo "hour view      | whole: $tot  | the sky alone: $sky"
for t in 0.75 0.5 0.95; do for v in g418 main house green garden junction; do
  if [ $t = 0.75 ] && [ $v != g418 ]; then ref="$S/h417-ds-$v-path.hdr"; else ref="$S/h417-hr-$v-$t-path.hdr"; fi
  [ -f "$ref" ] || continue
  printf "%-5s %-9s| " $t $v; one "$S/h417-$tot-$v-$t.hdr" "$ref"; printf "| "; one "$S/h417-$sky-$v-$t.hdr" "$S/h417-pb-$v-$t.hdr"; echo
done; done
