import re, sys, glob
# ways.py PATTERN: over the runs' hash files, per logged frame, how many distinct values the probes' rays hash (resolve 7)
# and the colour before the anti-aliasing (image 14) take, and which runs hold the less common one. Only the frames
# where a run first leaves the common value are printed: "two fixed ways" shows as the same odd value in several runs.
runs = {}
for p in sorted(glob.glob(sys.argv[1])):
    frame = None; rays = {}; colour = {}
    for l in open(p, encoding="utf-8", errors="replace"):
        m = re.search(r"frame=(\d+)", l)
        hs = [int(v) for v in re.findall(r"\[(\d+), \d+\]", l)]
        if "image hashes" in l and m:
            frame = int(m.group(1)); colour[frame] = hs[14] if len(hs) > 14 else None
        elif "resolve hashes" in l and frame is not None and len(hs) > 7:
            rays[frame] = hs[7]
    runs[p.split("/")[-1].split("\\")[-1].replace(".txt", "")] = (rays, colour)
from collections import Counter
for which, name in ((0, "the probes' rays"), (1, "the colour before the anti-aliasing")):
    frames = sorted(set(f for r in runs.values() for f in r[which]))
    left = set()
    for f in frames:
        vals = {k: r[which].get(f) for k, r in runs.items() if r[which].get(f) is not None}
        c = Counter(vals.values())
        if len(c) < 2: continue
        common = c.most_common(1)[0][0]
        new = [k for k, v in vals.items() if v != common and k not in left]
        if new:
            groups = Counter(vals[k] for k in new)
            print(f"{name}, frame {f}: {len(new)} runs leave the common value ({', '.join(new)}); their values: {len(groups)} distinct")
            left.update(new)
        # a run that left earlier and is back on the common value
        back = [k for k in left if vals.get(k) == common]
        if back and which == 0 and f < 200:
            print(f"   frame {f}: back on the common value: {', '.join(sorted(back))}")
            left.difference_update(back)
