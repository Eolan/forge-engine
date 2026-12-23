import re, sys
# twice.py RUN.txt...: per run, the logged frames where the rays traced twice in one frame hash differently
# (resolve hashes 7 and 8), and how many frames were compared.
for p in sys.argv[1:]:
    frame = None; odd = []; n = 0
    for l in open(p, encoding="utf-8", errors="replace"):
        m = re.search(r"frame=(\d+)", l)
        if "image hashes" in l and m: frame = int(m.group(1)); continue
        if "resolve hashes" not in l: continue
        hs = [int(v) for v in re.findall(r"\[(\d+), \d+\]", l)]
        if len(hs) < 16: continue
        n += 1
        if hs[7] != hs[8]: odd.append(frame)
    print(p.split("/")[-1], f"{n} frames compared; the two traces differ at {len(odd)}:", " ".join(map(str, odd[:40])))
