"""#442: crops and region means of the walk's frame-60 captures (PNG sRGB levels and linear HDR).

    python bars.py DIR crop X Y W H SCALE OUT.png TAG...    # the same crop of each TAG.png, side by side
    python bars.py DIR mean TAG X Y W H [X Y W H ...]       # per region: mean sRGB level, mean linear Y
Plain Python (zlib), no numpy."""
import struct
import sys
import zlib


def read_png(path):
    data = open(path, 'rb').read()
    assert data[:8] == b'\x89PNG\r\n\x1a\n'
    at, idat, w = 8, b'', 0
    while at < len(data):
        n = struct.unpack('>I', data[at:at + 4])[0]
        kind = data[at + 4:at + 8]
        body = data[at + 8:at + 8 + n]
        if kind == b'IHDR':
            w, h, depth, ctype = struct.unpack('>IIBB', body[:10])
            assert depth == 8 and ctype in (2, 6)
            bpp = 3 if ctype == 2 else 4
        elif kind == b'IDAT':
            idat += body
        at += 12 + n
    raw = zlib.decompress(idat)
    stride = w * bpp
    rows, prev = [], bytearray(stride)
    for y in range(h):
        f = raw[y * (stride + 1)]
        line = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            b = prev[i]
            c = prev[i - bpp] if i >= bpp else 0
            if f == 1:
                line[i] = (line[i] + a) & 255
            elif f == 2:
                line[i] = (line[i] + b) & 255
            elif f == 3:
                line[i] = (line[i] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append([tuple(line[x * bpp:x * bpp + 3]) for x in range(w)])
        prev = line
    return rows, w, h


def read_hdr(path):
    f = open(path, 'rb')
    assert f.readline().startswith(b'#?')
    while f.readline().strip():
        pass
    dims = f.readline().split()
    h, w = int(dims[1]), int(dims[3])
    data = f.read()
    out, at = [], 0
    for _ in range(h):
        assert data[at] == 2 and data[at + 1] == 2
        at += 4
        chans = []
        for _c in range(4):
            line = bytearray()
            while len(line) < w:
                n = data[at]
                at += 1
                if n > 128:
                    line += bytes([data[at]]) * (n - 128)
                    at += 1
                else:
                    line += data[at:at + n]
                    at += n
            chans.append(line)
        row = []
        for x in range(w):
            e = chans[3][x]
            s = 2.0 ** (e - 136) if e else 0.0
            row.append((chans[0][x] * s, chans[1][x] * s, chans[2][x] * s))
        out.append(row)
    return out, w, h


def write_png(path, rows):
    h, w = len(rows), len(rows[0])
    raw = b''.join(b'\x00' + bytes(v for p in r for v in p) for r in rows)
    chunk = lambda k, b: struct.pack('>I', len(b)) + k + b + struct.pack('>I', zlib.crc32(k + b) & 0xffffffff)
    open(path, 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0))
                           + chunk(b'IDAT', zlib.compress(raw, 6)) + chunk(b'IEND', b''))


def main():
    d, cmd = sys.argv[1], sys.argv[2]
    if cmd == 'crop':
        x, y, cw, ch, scale = map(int, sys.argv[3:8])
        out, tags = sys.argv[8], sys.argv[9:]
        crops = []
        for t in tags:
            rows, _, _ = read_png(f'{d}/{t}.png')
            crops.append([[rows[y + j // scale][x + i // scale] for i in range(cw * scale)] for j in range(ch * scale)])
        gap = [(0, 0, 0)] * 6
        write_png(out, [sum((c[j] + gap for c in crops), []) for j in range(ch * scale)])
    elif cmd == 'masked':
        # masked REF FRAC TAGS... -- X Y W H ...: per region, the pixels whose linear Y in REF is over
        # FRAC of the region's 90th percentile there (the wall, not the bars); each TAG's mean on them.
        ref, frac = sys.argv[3], float(sys.argv[4])
        k = sys.argv.index('--')
        tags, v = sys.argv[5:k], list(map(int, sys.argv[k + 1:]))
        lum = lambda p: 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
        imgs = {t: read_hdr(f'{d}/{t}.hdr')[0] for t in set(tags + [ref])}
        for r in range(0, len(v), 4):
            x, y, cw, ch = v[r:r + 4]
            px = [(i, j) for j in range(y, y + ch) for i in range(x, x + cw)]
            ys = sorted(lum(imgs[ref][j][i]) for i, j in px)
            cut = frac * ys[int(0.9 * (len(ys) - 1))]
            keep = [(i, j) for i, j in px if lum(imgs[ref][j][i]) > cut]
            line = f'[{x},{y} {cw}x{ch}] {len(keep)}/{len(px)} px:'
            for t in tags:
                m = sum(lum(imgs[t][j][i]) for i, j in keep) / len(keep)
                line += f' {t} {m:.1f}'
            print(line)
    elif cmd == 'mean':
        tag = sys.argv[3]
        rows, _, _ = read_png(f'{d}/{tag}.png')
        lin, _, _ = read_hdr(f'{d}/{tag}.hdr')
        v = list(map(int, sys.argv[4:]))
        for k in range(0, len(v), 4):
            x, y, cw, ch = v[k:k + 4]
            n = cw * ch
            srgb = sum(sum(rows[j][i]) / 3 for j in range(y, y + ch) for i in range(x, x + cw)) / n
            lum = sum(0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
                      for j in range(y, y + ch) for p in lin[j][x:x + cw]) / n
            print(f'{tag} [{x},{y} {cw}x{ch}]: sRGB {srgb:.1f}, linear Y {lum:.1f} cd/m2')


main()
