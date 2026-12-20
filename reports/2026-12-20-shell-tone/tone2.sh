#!/usr/bin/env bash
# tone2.sh TAG R G B: set CROWN_SHELL_TONE, build the village, capture the shells (--impostors 0) at noon, 15:00 and
# 09:00 with their scene light, and print the crowns' mean scene light per box (crownhdr.py).
S="$(cd "$(dirname "$0")" && pwd)"; tag=$1; cd /c/private/forge-engine || exit 1
PY="${PY:-python}"
sed -i -E "s/^const CROWN_SHELL_TONE: \[f32; 3\] = \[[^]]*\];/const CROWN_SHELL_TONE: [f32; 3] = [$2, $3, $4];/" demos/city-plan/src/lib.rs
grep -n "^const CROWN_SHELL_TONE" demos/city-plan/src/lib.rs
cargo build --release -p city-plan 2>&1 | tail -1
BOX="mid_right=1040,330,1270,460 mid_left=0,355,120,460 far_left=170,225,550,285"
bash "$S/cap2.sh" $tag-albedo 0.5 --impostors 0 --set r.show.input=1 > /dev/null
for t in noon:0.5 15:0.75 09:0.25; do h=${t%%:*}; bash "$S/cap2.sh" $tag-$h ${t##*:} --impostors 0 --capture-linear "$S/c2-$tag-$h.hdr" > /dev/null
  echo "# $h $tag"; "$PY" "$S/crownhdr.py" "$S/c2-$tag-$h.hdr" "$S/c2-$tag-albedo.png" $BOX; done
