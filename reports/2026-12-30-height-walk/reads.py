"""reads.py READS.hdr ONE.hdr ZERO.hdr [CUT.hdr]: the cells a direction's walk looks at, from captures of the frame
with the heights' share written as the mean reads over 64, as 1 and as 0 (and as the share of walks cut short)."""
import math, os, sys
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "boxlum.py")).read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
def lum(path):
    rows, w, h = load(path)
    out = []
    for y in range(h):
        row = rows[y]
        for x in range(w):
            r, g, b, e = row[x]
            k = math.ldexp(1.0, e - 136) if e else 0.0
            out.append((0.2126 * r + 0.7152 * g + 0.0722 * b) * k)
    return out
a = lum(sys.argv[1]); one = lum(sys.argv[2]); zero = lum(sys.argv[3])
use = [i for i in range(len(one)) if one[i] > 0 and (one[i] - zero[i]) > 0.3 * one[i]]
vals = sorted(64.0 * (a[i] - zero[i]) / (one[i] - zero[i]) for i in use)
n = len(vals)
walked = [v for v in vals if v > 0.5]
print("pixels read %d of %d, of which %.0f %% walk; the reads a direction over those: mean %.1f, median %.1f, p90 %.1f, p99 %.1f, most %.1f" % (
    n, len(one), 100.0 * len(walked) / max(n, 1), sum(walked) / len(walked), walked[len(walked) // 2], walked[int(len(walked) * 0.9)], walked[int(len(walked) * 0.99)], walked[-1]))
if len(sys.argv) > 4:
    c = lum(sys.argv[4])
    cut = [(c[i] - zero[i]) / (one[i] - zero[i]) for i in use]
    print("directions that ran out of reads: %.2f %% of all, %.1f %% at the worst pixel" % (100.0 * sum(cut) / len(cut), 100.0 * max(cut)))
