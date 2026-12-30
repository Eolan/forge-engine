# rgb.py FILE.hdr [NAME=x0,y0,x1,y1 as fractions]...: each box's mean luminance and its red, green and blue over it.
import sys, math
src = open(__file__.replace("rgb.py", "boxlum.py")).read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
rows, w, h = load(sys.argv[1])
out = [sys.argv[1].replace('\\', '/').split('/')[-1].replace('.hdr', '').replace('h417-', '')]
for spec in ["frame=0,0,1,1"] + sys.argv[2:]:
    name, box = spec.split('=')
    a = [float(v) for v in box.split(',')]
    x0, y0, x1, y1 = int(a[0] * w), int(a[1] * h), int(a[2] * w), int(a[3] * h)
    s = [0.0, 0.0, 0.0]
    for y in range(y0, y1):
        row = rows[y]
        for x in range(x0, x1):
            r, g, b, e = row[x]
            if e:
                k = math.ldexp(1.0, e - 136)
                s[0] += r * k; s[1] += g * k; s[2] += b * k
    n = max((x1 - x0) * (y1 - y0), 1)
    r, g, b = [c / n for c in s]
    lum = 0.2126 * r + 0.7152 * g + 0.0722 * b
    out.append(f"{name} {lum:.1f} ({r / lum:.2f} {g / lum:.2f} {b / lum:.2f})")
print("  ".join(out))
