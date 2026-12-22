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
# rowlum.py Y0 Y1 X0 X1 IMG...: each image's luminance (0-255) along the rows Y0..Y1, columns X0..X1.
y0, y1, x0, x1 = [int(v) for v in sys.argv[1:5]]
for path in sys.argv[5:]:
    rows, w, h, bpp = load(path)
    print(path.replace("\\", "/").split("/")[-2])
    for y in range(y0, y1 + 1):
        r = rows[y]
        print(f"  {y}: " + " ".join(f"{int(0.2126 * r[x*bpp] + 0.7152 * r[x*bpp+1] + 0.0722 * r[x*bpp+2]):3d}" for x in range(x0, x1 + 1)))
