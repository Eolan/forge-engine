"""boxlum.py FILE.hdr NAME=x0,y0,x1,y1 ...: the mean luminance (cd/m2) and colour of each box of a
Radiance HDR capture (--capture-linear)."""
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


rows, w, h = load(sys.argv[1])
out = [sys.argv[1].replace('\\', '/').split('/')[-1], '%dx%d' % (w, h)]
for spec in sys.argv[2:]:
    name, box = spec.split('=')
    x0, y0, x1, y1 = map(int, box.split(','))
    s = [0.0, 0.0, 0.0]
    for y in range(y0, y1):
        for x in range(x0, x1):
            r, g, b, e = rows[y][x]
            k = math.ldexp(1.0, e - 136) if e else 0.0
            s[0] += r * k; s[1] += g * k; s[2] += b * k
    n = (x1 - x0) * (y1 - y0)
    lum = (0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2]) / n
    out.append('%s %.3f' % (name, lum))
print('  '.join(out))
