#!/usr/bin/env bash
# pathrefs.sh: the path's references for the sixteen view-hours with the clouds held where the tier's frame 560 has
# them (--sea-time 9.35: the clouds drift with that clock, 561 steps of 1/60 s), frame 200 of 240, EV 11 as the
# tier's sets. Writes h417-hv-VIEW-HOUR-path.hdr (the village after #488).
S="$(cd "$(dirname "$0")" && pwd)"; cd /c/private/forge-engine || exit 1
views="g418:66.5,1.6,-164.6,146.8,0 main:-79.8,1.7,-272.0,-98.3,0 house:77.2,1.7,-183.9,146.8,0 green:12.9,1.7,-226.0,176.1,-5 garden:222.7,1.7,-84.7,137.4,0 junction:21.6,12,-36.5,-0.0,-30"
for t in 0.75 0.5 0.95; do
  for pair in $views; do n=${pair%%:*}; v=${pair#*:}
    [ $t != 0.75 ] && [ $n = junction ] && continue
    bash "$S/h417b.sh" hv-$n-$t-path $v $t --set r.gi.reference=4 --sea-time 9.35 > /dev/null
    echo "$n $t $(date +%H:%M)"
  done
done
echo "pathrefs done $(date +%H:%M)"
