import zlib, struct
import math, sys


def load_hdr(path):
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
import zlib, struct, sys
def load(path):
    d = open(path, 'rb').read(); pos = 8; idat = b''; w = h = bpp = 0
    while pos < len(d):
        n, t = struct.unpack('>I4s', d[pos:pos+8]); body = d[pos+8:pos+8+n]; pos += 12 + n
        if t == b'IHDR':
            w, h, depth, ctype = struct.unpack('>IIBB', body[:10]); bpp = {2: 3, 6: 4}[ctype]
        elif t == b'IDAT': idat += body
    raw = zlib.decompress(idat); stride = w * bpp; rows = []; prev = bytearray(stride); p = 0
    for y in range(h):
        f = raw[p]; line = bytearray(raw[p+1:p+1+stride]); p += 1 + stride
        for i in range(stride):
            a = line[i-bpp] if i >= bpp else 0; b = prev[i]; c = prev[i-bpp] if i >= bpp else 0
            if f == 1: line[i] = (line[i] + a) & 255
            elif f == 2: line[i] = (line[i] + b) & 255
            elif f == 3: line[i] = (line[i] + (a + b) // 2) & 255
            elif f == 4:
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(line); prev = line
    return rows, w, h, bpp
# crownhdr.py SCENE.hdr BASE.png name=x0,y0,x1,y1 ...: the mean scene light (--capture-linear) of the crowns' pixels in
# each box. The crowns' pixels are those BASE (the same view in base colour, r.show.input 1) shows green over 1.2 times
# its red and its blue and not as lawn (red over 70 and green over 100).
hdr, w, h = load_hdr(sys.argv[1]); base = load(sys.argv[2])
assert (w, h) == (base[1], base[2]), "sizes differ"
for spec in sys.argv[3:]:
    name, box = spec.split("="); x0, y0, x1, y1 = [int(v) for v in box.split(",")]
    s = [0.0, 0.0, 0.0]; n = 0; bb = base[3]
    for y in range(y0, y1):
        r = hdr[y]; b = base[0][y]
        for x in range(x0, x1):
            br, bg, bbl = b[x*bb], b[x*bb+1], b[x*bb+2]
            if (br > 70 and bg > 100) or bg <= 1.2 * br or bg <= 1.2 * bbl: continue
            m = r[x]
            if m[3]:
                k = math.ldexp(1.0, m[3] - 136)
                for c in range(3): s[c] += m[c] * k
            n += 1
    print(name, " ".join(f"{v / max(n, 1):.4f}" for v in s), n)
