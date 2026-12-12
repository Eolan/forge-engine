#!/usr/bin/env bash
# Captures of the village, one a variant: OUT "VIEWS" NAME=ARGS...
#   shots.sh OUT "air above" ref="--tree-ladder 0" def=
# Each 240 frames at a fixed step and a fixed exposure, the capture at frame 200.
export FORGE_CFG=none FORGE_SOUND=0 FORGE_MONITOR=secondary
cd "$(dirname "$0")/../.." || exit 2
. reports/2026-12-12-twig-leaf-steps/lock.sh
out=$1; views=$2; shift 2
bin=${BIN:-target/release/city-plan.exe}
mkdir -p "$out"
for v in $views; do
  case $v in
    air) view="";;
    main) view="--view=-79.8,1.7,-272.0,-98.3,0";;
    green) view="--view=12.9,1.7,-226.0,176.1,-5";;
    edge) view="--view=-40,1.7,178,139.1,12";;
    canopy) view="--view=-55,1.7,200,-60,8";;
    above) view="--view=-40,60,178,139.1,-50";;
    *) view="--view=$v";;
  esac
  for m in "$@"; do
    name=${m%%=*}; args=${m#*=}
    [ -f "$out/$v-$name.png" ] && [ -z "${AGAIN:-}" ] && continue
    gpu_take "shots.sh (#379)"
    # shellcheck disable=SC2086
    timeout 1500 "$bin" --village 600 --time-of-day ${TIME:-0.75} --fixed-step --frames ${FRAMES:-240} \
      --capture "$out/$v-$name.png" --capture-frame ${FRAME:-200} --no-fauna \
      ${EXPOSURE---fixed-exposure --ev100 13.8} $view $args ${EXTRA:-} > "$out/$v-$name.log" 2>&1 || echo "$v $name failed"
    gpu_release
    gpu=$(sed 's/\x1b\[[0-9;]*m//g' "$out/$v-$name.log" | grep -oE 'gpu: [0-9.]+ ms' | head -1)
    echo "$v $name: $gpu"
  done
done
