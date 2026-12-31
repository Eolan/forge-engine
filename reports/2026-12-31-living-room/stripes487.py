# stripes487.py RULER.hdr FILE.hdr...: the value each 10 cm stripe of the window wall shows (#487's
# readout): the stripes' rows from the ruler (even stripes lit), then each file's median luminance
# on stripes 0 to 18, read on the wall between the windows and, under their sills, right of the chairs.
import sys, math
src = open(__file__.replace("stripes487.py", "boxlum.py")).read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
def lum(px):
    r, g, b, e = px
    k = math.ldexp(1.0, e - 136) if e else 0.0
    return (0.2126 * r + 0.7152 * g + 0.0722 * b) * k
def column(rows, w, x0, x1, y):
    v = sorted(lum(rows[y][x]) for x in range(int(x0 * w), int(x1 * w)))
    return v[len(v) // 2]
rows, w, h = load(sys.argv[1])
ys = range(int(0.15 * h), int(0.59 * h))
col = [column(rows, w, 0.45, 0.55, y) for y in ys]
top = max(col)
edges = [ys[i] for i in range(1, len(col)) if (col[i] > top / 2) != (col[i - 1] > top / 2)]
# The first edge is stripe 18's top (lit: even); each edge after it one stripe lower.
step = (edges[-1] - edges[0]) / (len(edges) - 1)
def rows_of(j):
    a = edges[0] + (18 - j) * step
    return int(a + 3), int(a + step - 2)
print(f"edges {len(edges)}, first row {edges[0]}, {step:.2f} rows a stripe")
for path in sys.argv[2:]:
    rows, w, h = load(path)
    out = []
    for j in range(19):
        y0, y1 = rows_of(j)
        x0, x1 = (0.45, 0.55) if y1 < 0.585 * h else (0.765, 0.795)
        v = sorted(column(rows, w, x0, x1, y) for y in range(y0, y1))
        out.append(v[len(v) // 2])
    name = path.replace("\\", "/").split("/")[-1].replace(".hdr", "").replace("h417-p487-", "")
    print(f"{name:14s}" + " ".join(f"{v:7.1f}" for v in out))
