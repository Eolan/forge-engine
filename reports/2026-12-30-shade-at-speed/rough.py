"""rough.py FILE.hdr NAME=x0,y0,x1,y1...: how rough a region of a linear capture is: the mean, over its pixels, of the
difference between a pixel's luminance and the mean of its four neighbours', as a share of the region's mean."""
import math, os, sys
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "boxlum.py")).read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
rows, w, h = load(sys.argv[1])
def lum(x, y):
    r, g, b, e = rows[y][x]
    k = math.ldexp(1.0, e - 136) if e else 0.0
    return (0.2126 * r + 0.7152 * g + 0.0722 * b) * k
out = [os.path.basename(sys.argv[1]).replace(".hdr", "")]
for spec in sys.argv[2:]:
    name, box = spec.split("=")
    x0, y0, x1, y1 = [float(v) for v in box.split(",")]
    xa, xb, ya, yb = int(x0 * w) + 1, int(x1 * w) - 1, int(y0 * h) + 1, int(y1 * h) - 1
    total = 0.0; rough = 0.0; n = 0
    for y in range(ya, yb):
        for x in range(xa, xb):
            c = lum(x, y)
            total += c; n += 1
            rough += abs(c - 0.25 * (lum(x - 1, y) + lum(x + 1, y) + lum(x, y - 1) + lum(x, y + 1)))
    out.append("%s mean %.0f rough %.2f %%" % (name, total / n, 100.0 * rough / total))
print("  ".join(out))
