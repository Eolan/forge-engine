import re, sys, glob, statistics as st
# zones.py PATTERN ZONE...: over the logs matching PATTERN, the mean and spread of the GPU frame and of each named zone, ms.
logs = sorted(glob.glob(sys.argv[1]))
names = sys.argv[2:]
rows = {n: [] for n in names}; frame = []
for p in logs:
    for l in open(p, encoding="utf-8", errors="replace"):
        l = re.sub(r"\x1b\[[0-9;]*m", "", l)
        m = re.search(r"gpu: ([0-9.]+) ms per frame over", l)
        if not m: continue
        frame.append(float(m.group(1)))
        for n in names:
            z = re.search(re.escape(n) + r"(?: \[compute\])? ([0-9.]+)", l)
            if z: rows[n].append(float(z.group(1)))
def s(v): return f"{st.mean(v):.3f} ± {st.pstdev(v):.3f}" if v else "-"
print(f"{len(frame)} runs: gpu frame {s(frame)}; " + "; ".join(f"{n} {s(rows[n])}" for n in names))
