"""maxdev.py A.hdr B.hdr: the largest difference of two linear captures' luminance over 16-pixel blocks, as a share."""
import math, os, sys
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "boxlum.py")).read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
B = 16
def blocks(path):
    rows, w, h = load(path)
    bw, bh = w // B, h // B
    lum = [[0.0] * bw for _ in range(bh)]
    for y in range(bh * B):
        row = rows[y]; by = y // B
        for x in range(bw * B):
            r, g, b, e = row[x]
            k = math.ldexp(1.0, e - 136) if e else 0.0
            lum[by][x // B] += (0.2126 * r + 0.7152 * g + 0.0722 * b) * k
    return [v for line in lum for v in line]
a = blocks(sys.argv[1]); b = blocks(sys.argv[2])
devs = sorted(abs(x / y - 1.0) for x, y in zip(a, b) if x > 0 and y > 0)
print("blocks %d: the largest difference %.4f, the 99th percentile %.4f, the median %.5f" % (len(devs), devs[-1], devs[int(len(devs) * 0.99)], devs[len(devs) // 2]))
