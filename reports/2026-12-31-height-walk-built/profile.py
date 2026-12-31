"""profile.py FILE.hdr Y X0 X1 STEP: the luminance along a row of the picture, means of STEP x 8 pixels, each over the row's median."""
import sys, math, os
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "boxlum.py")).read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
rows, w, h = load(sys.argv[1])
y, x0, x1, step = (int(v) for v in sys.argv[2:6])
vals = []
for x in range(x0, x1, step):
    s = 0.0; n = 0
    for yy in range(y - 4, y + 4):
        for xx in range(x, x + step):
            r, g, b, e = rows[yy][xx]
            k = math.ldexp(1.0, e - 136) if e else 0.0
            s += (0.2126 * r + 0.7152 * g + 0.0722 * b) * k; n += 1
    vals.append(s / n)
med = sorted(vals)[len(vals) // 2]
name = sys.argv[1].replace('\\', '/').split('/')[-1].replace('.hdr', '').replace('h417-', '')
print("%-22s median %7.1f  " % (name, med) + " ".join("%.2f" % (v / med) for v in vals))
