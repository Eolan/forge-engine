import math, sys


def load(path):
    f = open(path, 'rb')
    assert f.readline().startswith(b'#?')
    while f.readline().strip():
        pass
    dims = f.readline().split()
    h, w = int(dims[1]), int(dims[3])
    data = f.read()
    rows, at = [], 0
    for _ in range(h):
        if data[at] == 2 and data[at + 1] == 2 and (data[at + 2] << 8 | data[at + 3]) == w:
            at += 4
            chans = []
            for _c in range(4):
                line = bytearray()
                while len(line) < w:
                    n = data[at]; at += 1
                    if n > 128:
                        line += bytes([data[at]]) * (n - 128); at += 1
                    else:
                        line += data[at:at + n]; at += n
                chans.append(line)
            row = [(chans[0][x], chans[1][x], chans[2][x], chans[3][x]) for x in range(w)]
        else:
            row = [tuple(data[at + 4 * x: at + 4 * x + 4]) for x in range(w)]
            at += 4 * w
        rows.append(row)
    return rows, w, h


# corners.py DIR TAG...: #447's corner patches of the village's hall and room (1000 x 563 frames, c447-VIEW-TAG.hdr in
# DIR, with c447-VIEW-noao and c447-VIEW-path beside them). Each patch is a corner's stretch (x, y, w, h) and a stretch
# in the middle of the same surface. Per patch and tag: the corner over the middle, over the same with r.ao 0 (what the
# occlusion takes of the corner), and its distance from the path's in stops (below 0: darker than the path).
PATCHES = {
    "hall": [
        ("the floor by the stair's wall", (392, 480, 30, 50), (493, 480, 30, 50)),
        ("the right wall over the floor", (655, 470, 20, 30), (780, 220, 50, 60)),
    ],
    "room": [
        ("the back wall over the floor", (200, 282, 80, 22), (460, 110, 120, 80)),
        ("the back wall under the ceiling", (540, 28, 100, 16), (460, 110, 120, 80)),
        ("the floor before the back wall", (310, 320, 80, 16), (400, 430, 120, 60)),
    ],
    "house": [
        ("the wall at its foot", (240, 325, 90, 25), (240, 215, 90, 60)),
        ("the paving at the wall's foot", (240, 365, 90, 14), (240, 440, 150, 40)),
        ("the wall under the string course", (300, 196, 50, 14), (300, 250, 50, 60)),
        ("the paving before the planter", (500, 376, 150, 10), (420, 450, 150, 40)),
    ],
}
import os
def lum(img, box):
    rows = img[0]; x, y, w, h = box; s = 0.0
    for j in range(y, y + h):
        r = rows[j]
        for i in range(x, x + w):
            m = r[i]
            if m[3]:
                k = math.ldexp(1.0, m[3] - 136)
                s += (0.2126 * m[0] + 0.7152 * m[1] + 0.0722 * m[2]) * k
    return s / (w * h)
d = sys.argv[1]; tags = sys.argv[2:]
means = {t: [] for t in tags}
print(f"{'':34s}" + "".join(f"{t:>16s}" for t in tags + ["path"]))
for view, patches in PATCHES.items():
    if not all(os.path.exists(f"{d}/c447-{view}-{t}.hdr") for t in tags + ["noao", "path"]):
        continue
    imgs = {t: load(f"{d}/c447-{view}-{t}.hdr") for t in set(tags + ["noao", "path"])}
    for name, corner, mid in patches:
        ratio = {t: lum(imgs[t], corner) / lum(imgs[t], mid) for t in imgs}
        took = {t: ratio[t] / ratio["noao"] for t in imgs}
        line = f"{view + ': ' + name:34s}"
        for t in tags:
            stops = math.log2(took[t] / took["path"])
            means[t].append(abs(stops))
            line += f"  {took[t]:.2f} ({stops:+.2f})"
        print(line + f"  {took['path']:.2f}")
print(f"{'mean distance from the path, stops':34s}" + "".join(f"{sum(v) / len(v):>16.2f}" for v in means.values()))
