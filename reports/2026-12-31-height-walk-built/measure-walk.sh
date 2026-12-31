#!/usr/bin/env bash
# measure-walk.sh: D-124's build measured on the village after #488, the clouds held (--sea-time 9.35) on every run
# that is compared with the path.
S="$(cd "$(dirname "$0")" && pwd)"; cd /c/private/forge-engine || exit 1
PY="python"
H="--sea-time 9.35"
# 1. The sixteen view-hours with the walk; two of them with it off, which must be the build before.
bash "$S/matrix2.sh" w2 $H
FRAMES=600 AT=560 bash "$S/h417b.sh" w0-house-0.75 77.2,1.7,-183.9,146.8,0 0.75 --set r.rays=0 $H --set r.gi.heights_walk=0 > /dev/null
FRAMES=600 AT=560 bash "$S/h417b.sh" w0-main-0.95 -79.8,1.7,-272.0,-98.3,0 0.95 --set r.rays=0 $H --set r.gi.heights_walk=0 > /dev/null
echo "matrix $(date +%H:%M)"
# 2. The pass's time at 1600 x 900, two runs each by turns.
for k in 1 2; do for pair in main:-79.8,1.7,-272.0,-98.3,0 g418:66.5,1.6,-164.6,146.8,0 house:77.2,1.7,-183.9,146.8,0; do n=${pair%%:*}; v=${pair#*:}
  bash "$S/day900.sh" cw-$n-on-$k $v --set r.rays=0 > /dev/null 2>&1; bash "$S/day900.sh" cw-$n-off-$k $v --set r.rays=0 --set r.gi.heights_walk=0 > /dev/null 2>&1
done; done
echo "cost $(date +%H:%M)"
# 3. The house front walked up to (placed exactly) and started at, the same frame.
FRAMES=780 AT=720 bash "$S/h417c.sh" hw-walk 108.458,1.7,-231.667,146.8,0 0.75 --set r.rays=0 --dolly 5 > /dev/null
FRAMES=780 AT=720 bash "$S/h417c.sh" hw-stand 75.557,1.7,-181.39,146.8,0 0.75 --set r.rays=0 > /dev/null
echo "front $(date +%H:%M)"
# 4. The sky's light alone at 15:00 (both reflectances 0): the walk, the steps, and the path with nothing sending light on.
Z="--set r.rays=0 --set r.gi.heights_reflectance=0 --set r.gi.heights_wall_reflectance=0 $H"
for pair in g418:66.5,1.6,-164.6,146.8,0 main:-79.8,1.7,-272.0,-98.3,0 house:77.2,1.7,-183.9,146.8,0; do n=${pair%%:*}; v=${pair#*:}
  FRAMES=600 AT=560 bash "$S/h417b.sh" sky-$n-walk $v 0.75 $Z > /dev/null
  FRAMES=600 AT=560 bash "$S/h417b.sh" sky-$n-steps $v 0.75 $Z --set r.gi.heights_walk=0 > /dev/null
done
cp shaders/meshlet.slang "$S/meshlet.slang.before-allblack"
"$PY" - <<'PYEOF' || exit 1
import io, sys
p = "shaders/meshlet.slang"
raw = io.open(p, encoding="utf-8", newline="").read(); crlf = "\r\n" in raw; s = raw.replace("\r\n", "\n")
old = """    hit.emissive *= f[0].ray_glow;
    return hit;
}
"""
new = """    hit.emissive *= f[0].ray_glow;
    // TRIAL ALL BLACK: nothing a ray meets sends light on: the sky's own light and the sun's alone
    hit.albedo = float3(0.0);
    return hit;
}
"""
if s.count(old) != 1: print("NOT FOUND", s.count(old)); sys.exit(1)
io.open(p, "w", encoding="utf-8", newline="").write((s.replace(old, new)).replace("\n", "\r\n") if crlf else s.replace(old, new)); print("all black in")
PYEOF
for pair in g418:66.5,1.6,-164.6,146.8,0 main:-79.8,1.7,-272.0,-98.3,0 house:77.2,1.7,-183.9,146.8,0; do n=${pair%%:*}; v=${pair#*:}
  bash "$S/h417b.sh" sky-$n-path $v 0.75 --set r.gi.reference=4 $H > /dev/null
done
cp "$S/meshlet.slang.before-allblack" shaders/meshlet.slang
git diff --quiet -- shaders/meshlet.slang && echo "meshlet.slang is back as pushed"
echo "sky $(date +%H:%M)"; echo done
