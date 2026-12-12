#!/usr/bin/env bash
# reports/2026-12-12-crown-probes/leaf.sh with another binary, the lock taken a run at a time:
#   OUT=dir BIN=exe leafshots.sh TAG [ARGS]
export FORGE_CFG=none FORGE_SOUND=0 FORGE_MONITOR=secondary
cd "$(dirname "$0")/../.." || exit 2
. reports/2026-12-12-twig-leaf-steps/lock.sh
out="${OUT:-captures/leaf-light}"; mkdir -p "$out"
bin=${BIN:-target/release/city-plan.exe}
tag=$1; shift
for v in ${VIEWS:-A C D}; do
  case $v in
    A) view="-40,1.7,178,139.1,12";;
    C) view="-55,1.7,200,-60,8";;
    D) view="-44,1.7,186,200,25";;
  esac
  [ -f "$out/lf-$tag-$v.hdr" ] && continue
  gpu_take "leafshots.sh (#379)"
  # shellcheck disable=SC2086
  timeout 1500 "$bin" --village 600 --time-of-day ${TIME:-0.75} ${CLOUDS---clouds 0} \
    --fixed-step --frames ${FRAMES:-204} --capture-frame ${FRAME:-200} --no-fauna --width 800 --height 450 \
    --fixed-exposure --ev100 ${EV:-13} --no-local-exposure --set r.aa=off \
    --capture "$out/lf-$tag-$v.png" --capture-linear "$out/lf-$tag-$v.hdr" --view=$view "$@" \
    > "$out/lf-$tag-$v.log" 2>&1 || echo "$tag $v failed"
  gpu_release
  echo "$tag $v: $(sed 's/\x1b\[[0-9;]*m//g' "$out/lf-$tag-$v.log" | grep -oE 'gpu: [0-9.]+ ms' | head -1)"
done
