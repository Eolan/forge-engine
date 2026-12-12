#!/usr/bin/env bash
# The leaves' light under the village's wood (#381, D-114 step 2): three views in linear light at
# one exposure, without clouds or anti-aliasing, at frame 200.
#
#   reports/2026-12-12-crown-probes/leaf.sh TAG [ARGS]
#
# Writes OUT/lf-TAG-VIEW.hdr (cd/m², `--capture-linear`), .png and .log, OUT captures/leaf-light by
# default. `leaf.py REF TEST...` then reads each TEST's leaves against REF's. The reference is the
# path: `leaf.sh path --set r.gi.reference=4`. VIEWS picks the views (A: the wood's edge from its
# clearing; C and D: under its canopy), CLOUDS=" " keeps the scene's clouds.
export FORGE_CFG=none FORGE_SOUND=0
cd "$(dirname "$0")/../.."
out="${OUT:-captures/leaf-light}"; mkdir -p "$out"
lock="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"
tag=$1; shift
until mkdir "$lock" 2>/dev/null; do sleep 5; done
trap 'rmdir "$lock" 2>/dev/null' EXIT
for v in ${VIEWS:-A C D}; do
  case $v in
    A) view="-40,1.7,178,139.1,12";;
    C) view="-55,1.7,200,-60,8";;
    D) view="-44,1.7,186,200,25";;
  esac
  timeout 1500 target/release/city-plan.exe --village 600 --time-of-day ${TIME:-0.75} ${CLOUDS---clouds 0} \
    --fixed-step --frames ${FRAMES:-204} --capture-frame ${FRAME:-200} --no-fauna --width 800 --height 450 \
    --fixed-exposure --ev100 ${EV:-13} --no-local-exposure --set r.aa=off \
    --capture "$out/lf-$tag-$v.png" --capture-linear "$out/lf-$tag-$v.hdr" --view=$view "$@" \
    > "$out/lf-$tag-$v.log" 2>&1 || echo "$tag $v failed"
done
