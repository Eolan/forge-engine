#!/usr/bin/env bash
# Timing runs of the village, one round: OUT N "VIEWS" MODE=ARGS...   (logs OUT/VIEW-MODE-N.log)
#   measure.sh OUT 1 "air main" lumps= twig=--twig-leaves
# Each run 240 frames at a fixed step, a capture at frame 200.
export FORGE_CFG=none FORGE_SOUND=0 FORGE_MONITOR=secondary
cd "$(dirname "$0")/../.." || exit 2
. reports/2026-12-12-twig-leaf-steps/lock.sh
out=$1; n=$2; views=$3; shift 3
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
    log="$out/$v-$name-$n.log"
    [ -f "$out/$v-$name-$n.png" ] && continue
    gpu_take "measure.sh (#379)"
    # shellcheck disable=SC2086
    timeout 900 "$bin" --village 600 --time-of-day ${TIME:-0.75} --fixed-step --frames ${FRAMES:-240} \
      --capture "$out/$v-$name-$n.png" --capture-frame ${FRAME:-200} --no-fauna $view $args ${EXTRA:-} > "$log" 2>&1 || echo "$v $name $n failed"
    gpu_release
    gpu=$(sed 's/\x1b\[[0-9;]*m//g' "$log" | grep -oE 'gpu: [0-9.]+ ms' | head -1)
    echo "$v $name $n: $gpu"
  done
done
