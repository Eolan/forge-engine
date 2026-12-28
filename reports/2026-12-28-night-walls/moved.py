# moved.py BEFORE.hdr NOW.hdr PATH.hdr [SHARE]: over the pixels where NOW parts from BEFORE by more than SHARE (0.03) of
# BEFORE, the luminance's median and mean in each, and how many of those pixels NOW brings nearer PATH. Apart for the
# pixels that got darker and those that got lighter.
import sys, math, os
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "boxlum.py")).read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
def lum(path):
    rows, w, h = load(path)
    out = []
    for row in rows:
        for (r, g, b, e) in row:
            k = math.ldexp(1.0, e - 136) if e else 0.0
            out.append((0.2126 * r + 0.7152 * g + 0.0722 * b) * k)
    return out, w, h
before, w, h = lum(sys.argv[1]); now, _, _ = lum(sys.argv[2]); path, _, _ = lum(sys.argv[3])
share = float(sys.argv[4]) if len(sys.argv) > 4 else 0.03
def med(v): v = sorted(v); return v[len(v) // 2] if v else 0.0
for name, pick in (("darker", lambda b, n: n < b * (1 - share)), ("lighter", lambda b, n: n > b * (1 + share))):
    idx = [i for i in range(len(before)) if before[i] > 0 and pick(before[i], now[i])]
    if not idx:
        print(f"  {name}: none"); continue
    B = [before[i] for i in idx]; N = [now[i] for i in idx]; P = [path[i] for i in idx]
    nearer = sum(1 for i in idx if abs(now[i] - path[i]) < abs(before[i] - path[i]))
    print(f"  {name}: {len(idx)} pixels of {w * h}; median before {med(B):.4g} now {med(N):.4g} path {med(P):.4g}; mean before {sum(B)/len(B):.4g} now {sum(N)/len(N):.4g} path {sum(P)/len(P):.4g}; nearer the path on {100 * nearer // len(idx)} %")
