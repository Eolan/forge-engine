# The GPU lock for one run at a time, sharing it fairly: taken for a single demo run, released,
# then a pause so that scripts polling every 5 s (the tools', other sessions') get their turn.
lock="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"
gpu_take() {
  until mkdir "$lock" 2>/dev/null; do sleep 2; done
  echo "${1:-#379}" > "$lock/owner"
}
gpu_release() {
  rm -f "$lock/owner"; rmdir "$lock" 2>/dev/null
  sleep "${FORGE_YIELD:-8}"
}
