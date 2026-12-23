import re, sys
# firstdiff.py A.txt B.txt: the first hash line where two runs part, and which hashes of it differ; then how the
# sets of differing hashes go over the frames after.
def lines(p):
    out = []
    for l in open(p, encoding="utf-8", errors="replace"):
        kind = "image" if "image hashes" in l else "resolve"
        m = re.search(r"frame=(\d+)", l)
        hs = [int(v) for v in re.findall(r"\[(\d+), \d+\]", l)]
        out.append((kind, int(m.group(1)) if m else None, hs))
    return out
a, b = lines(sys.argv[1]), lines(sys.argv[2])
frame = None; shown = 0; seen = {}
for i, (x, y) in enumerate(zip(a, b)):
    if x[1] is not None: frame = x[1]
    d = [k for k, (u, v) in enumerate(zip(x[2], y[2])) if u != v]
    if d:
        key = (x[0], tuple(d))
        seen[key] = seen.get(key, 0) + 1
        if shown < 6:
            print(f"line {i}: {x[0]} hashes, frame {frame}: differ at {d} of {len(x[2])}"); shown += 1
print("sets of differing hashes over the run:")
for (kind, d), n in sorted(seen.items(), key=lambda kv: -kv[1])[:8]:
    print(f"  {kind} {list(d)}: {n} frames")
