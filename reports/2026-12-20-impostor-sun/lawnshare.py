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
# lawnshare.py IMG name=x0,y0,x1,y1 ...: in each box of a base-colour capture, the share of pixels that read as lawn
# (red over 70 and green over 100) and the mean colour of the rest (the crowns).
rows, w, h, bpp = load(sys.argv[1])
for spec in sys.argv[2:]:
    name, box = spec.split("="); x0, y0, x1, y1 = [int(v) for v in box.split(",")]
    lawn = 0; n = 0; s = [0, 0, 0]
    for y in range(y0, y1):
        r = rows[y]
        for x in range(x0, x1):
            p = r[x*bpp:x*bpp+3]; n += 1
            if p[0] > 70 and p[1] > 100: lawn += 1
            else:
                for c in range(3): s[c] += p[c]
    k = max(n - lawn, 1)
    print(f"{name:10s} lawn {100.0 * lawn / n:5.1f} %   the crowns' mean [{s[0]/k:.1f}, {s[1]/k:.1f}, {s[2]/k:.1f}]")
