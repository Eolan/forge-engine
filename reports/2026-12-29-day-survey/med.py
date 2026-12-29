# med.py FILE.hdr NAME=x0,y0,x1,y1...: each box's median luminance (robust to a path tracer's bright speckles) and its mean.
import sys, math
src = open(__file__.replace("med.py", "boxlum.py")).read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
rows, w, h = load(sys.argv[1])
out = [sys.argv[1].replace('\\', '/').split('/')[-1].replace('.hdr', '')]
for spec in sys.argv[2:]:
    name, box = spec.split('=')
    a = [float(v) for v in box.split(',')]
    x0, y0, x1, y1 = int(a[0] * w), int(a[1] * h), int(a[2] * w), int(a[3] * h)
    lums = []
    for y in range(y0, y1):
        row = rows[y]
        for x in range(x0, x1):
            r, g, b, e = row[x]
            k = math.ldexp(1.0, e - 136) if e else 0.0
            lums.append((0.2126 * r + 0.7152 * g + 0.0722 * b) * k)
    lums.sort()
    out.append(f"{name} median {lums[len(lums) // 2]:.4f} mean {sum(lums) / len(lums):.4f}")
print("  ".join(out))
