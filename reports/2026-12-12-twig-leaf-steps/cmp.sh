#!/usr/bin/env bash
# imgdiff of OUT/VIEW-A.png against each OUT/VIEW-B.png: cmp.sh OUT "VIEWS" A B...
# One line each: pixels differing (%), mean error (levels), FLIP mean, the mean log2 luminance's change.
cd "$(dirname "$0")/../.." || exit 2
out=$1; views=$2; a=$3; shift 3
for v in $views; do
  for b in "$@"; do
    [ -f "$out/$v-$b.png" ] || { echo "$v $b: missing"; continue; }
    r=$(target/release/imgdiff.exe "$out/$v-$a.png" "$out/$v-$b.png" --mean-log ${REGION:+--region $REGION} 2>&1)
    pct=$(echo "$r" | grep -oE '[0-9.]+ %' | head -1)
    err=$(echo "$r" | grep -oE 'mean error [0-9.]+' | head -1)
    flip=$(echo "$r" | grep -oE 'FLIP[^:]*: mean [0-9.]+' | grep -oE '[0-9.]+$' | head -1)
    ml=$(echo "$r" | grep -iE 'mean log' | head -1 | cut -c1-120)
    echo "$v $b vs $a: differ $pct, $err, FLIP $flip | $ml"
  done
done
