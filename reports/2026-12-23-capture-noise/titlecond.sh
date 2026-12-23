#!/usr/bin/env bash
# titlecond.sh TAG: one walk of 300 frames with the frame hashes (for each frame's time stamp); prints its stalls.
export FORGE_CFG=none FORGE_HASH_IMAGES=1
S="$(cd "$(dirname "$0")" && pwd)"; tag=$1; cd "$(git rev-parse --show-toplevel)" || exit 1
L="$(cygpath -u "$LOCALAPPDATA")/Temp/forge-gpu.lock"; until mkdir "$L" 2>/dev/null; do sleep 5; done
FORGE_MONITOR=secondary timeout 900 target/release/city-plan.exe --village 600 --time-of-day 0.75 --fixed-step --frames 300 --no-fauna --width 1280 --height 720 --view=77.2,1.7,-183.9,-123.2,0 --walk=1.17,0.77 --walk-start > "$S/tc-$tag.log" 2>&1
rmdir "$L"; sleep 8
python - "$S/tc-$tag.log" <<'PYEOF'
import re, sys
t = {}
for l in open(sys.argv[1], encoding="utf-8", errors="replace"):
    l = re.sub(r"\x1b\[[0-9;]*m", "", l)
    m = re.match(r"\d+-\d+-\d+T(\d+):(\d+):([0-9.]+)Z.*image hashes frame=(\d+)", l)
    if m: t[int(m.group(4))] = int(m.group(1)) * 3600 + int(m.group(2)) * 60 + float(m.group(3))
fr = sorted(t)
st = [(f, round((t[f] - t[f-1]) * 1e3)) for f in fr if f - 1 in t and t[f] - t[f-1] > 0.15]
print(sys.argv[1].split("/")[-1].replace(".log", ""), f"{len(st)} stalls over 150 ms, {sum(ms for _, ms in st)} ms in all; run {t[fr[-1]] - t[fr[0]]:.1f} s:", " ".join(f"{f}({ms})" for f, ms in st))
PYEOF
