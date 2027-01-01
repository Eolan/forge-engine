# score490.py DIR TAG...: the cloths seen from the living room, each tag over the frame with rays
# (#490): the long wall's two windows (its sheer, its blind) and the end wall's two (upper, lower)
# and the near one, at 15:00, noon and a low sun; the mean of |log2| of the ratios, in stops.
# A tag "pushed" reads the captures of the tree as pushed.
import sys, math
D = sys.argv[1]
src = open(D + "/boxlum.py").read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
def med(path, box):
    rows, w, h = cache.setdefault(path, load(path))
    x0, y0, x1, y1 = int(box[0] * w), int(box[1] * h), int(box[2] * w), int(box[3] * h)
    v = []
    for y in range(y0, y1):
        for x in range(x0, x1):
            r, g, b, e = rows[y][x]
            k = math.ldexp(1.0, e - 136) if e else 0.0
            v.append((0.2126 * r + 0.7152 * g + 0.0722 * b) * k)
    v.sort()
    return v[len(v) // 2]
cache = {}
V1 = {"sheer": (0.2, 0.36, 0.31, 0.56), "blind": (0.2, 0.1, 0.31, 0.3), "r sheer": (0.74, 0.36, 0.83, 0.56), "r blind": (0.74, 0.12, 0.83, 0.3)}
V2 = {"mid up": (0.37, 0.25, 0.395, 0.33), "mid low": (0.37, 0.40, 0.395, 0.52), "nar up": (0.583, 0.25, 0.597, 0.33), "nar low": (0.583, 0.40, 0.597, 0.52), "near": (0.03, 0.1, 0.10, 0.5)}
hours = ("0.75", "0.5", "0.95")
def name(tag, view, t):
    if tag == "pushed":
        return "h417-r487-room-%s.hdr" % t if view == "v1" else "h417-c490-v2-%s.hdr" % t
    return "h417-%s-%s-%s.hdr" % (tag, view, t)
print("%-9s" % "" + "".join("%-26s" % tag for tag in sys.argv[2:]))
totals = {tag: [] for tag in sys.argv[2:]}
for view, regions in (("v1", V1), ("v2", V2)):
    for label, box in regions.items():
        line = "%-9s" % label
        for tag in sys.argv[2:]:
            cells = []
            for t in hours:
                a = med(D + "/" + name(tag, view, t), box)
                b = med(D + "/h417-c490-%s-%s-rays.hdr" % (view, t), box)
                cells.append(a / b)
                totals[tag].append(abs(math.log2(a / b)))
            line += "%-26s" % " ".join("%.2f" % c for c in cells)
        print(line)
print("%-9s" % "stops" + "".join("%-26s" % ("%.3f (worst %.2f)" % (sum(v) / len(v), max(v))) for v in totals.values()))
