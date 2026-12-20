"""boxrgb.py A.png B.png name=x0,y0,x1,y1 ...: the mean sRGB colour of each box in the two captures."""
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
def mean(img, box):
    rows, w, h, bpp = img; x0, y0, x1, y1 = box; s = [0, 0, 0]; n = 0
    for y in range(y0, y1):
        r = rows[y]
        for x in range(x0, x1):
            for c in range(3): s[c] += r[x*bpp+c]
            n += 1
    return [round(v / n, 1) for v in s]
a = load(sys.argv[1]); b = load(sys.argv[2])
for spec in sys.argv[3:]:
    name, box = spec.split("="); box = [int(v) for v in box.split(",")]
    ma, mb = mean(a, box), mean(b, box)
    print(f"{name:24s} a {ma}  b {mb}  b-a {[round(y - x, 1) for x, y in zip(ma, mb)]}")
