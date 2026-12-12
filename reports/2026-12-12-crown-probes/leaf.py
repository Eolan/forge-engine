"""The leaves' light of each capture against a reference's (#381, D-114 step 2), view by view.

    python reports/2026-12-12-crown-probes/leaf.py REF TEST...     # leaf.sh's tags
    python reports/2026-12-12-crown-probes/leaf.py --maps VIEW REF TEST...

Reads leaf.sh's linear captures (Radiance .hdr, cd/m²) from OUT (captures/leaf-light by default).
A leaf: a pixel above the view's horizon whose colour is green in REF (its green 1.15 times its red
and its blue). For each TEST, one line: the leaves' light over REF's, then, over the 16-pixel
blocks at least half leaves, the median of the blocks' ratios, their 10th and 90th percentiles and
the shares of blocks under half and over double. `--maps` writes REF and each TEST tone-mapped
alike (lm-TAG-VIEW.png, REF's median at 0.18) and each TEST's light over REF's in 8-pixel blocks
(lm-TAG-over-REF-VIEW.png: white equal, red brighter, blue darker, full colour at one stop).
Plain Python: no Blender, no numpy (tools/gi-measure.py needs both)."""
import math
import os
import struct
import sys
import zlib

OUT = os.environ.get('OUT', 'captures/leaf-light')
# Each view's horizon, as a share of the frame's height from its top.
HORIZON = {'A': 0.666, 'C': 0.611, 'D': 0.888}


def load(tag, view):
    """A capture's linear RGB, rows top to bottom."""
    f = open(f'{OUT}/lf-{tag}-{view}.hdr', 'rb')
    assert f.readline().startswith(b'#?')
    while f.readline().strip():
        pass
    dims = f.readline().split()
    h, w = int(dims[1]), int(dims[3])
    data = f.read()
    out, at = [], 0
    for _ in range(h):
        if data[at] == 2 and data[at + 1] == 2 and (data[at + 2] << 8 | data[at + 3]) == w:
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
        else:
            chans = [data[at + c: at + 4 * w: 4] for c in range(4)]
            at += 4 * w
        row = []
        for x in range(w):
            e = chans[3][x]
            s = math.ldexp(1.0, e - 136) if e else 0.0
            row.append((chans[0][x] * s, chans[1][x] * s, chans[2][x] * s))
        out.append(row)
    return out, w, h


def lum(p):
    return 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]


def measure(ref_tag, tests):
    for view in os.environ.get('VIEWS', 'A C D').split():
        ref, w, h = load(ref_tag, view)
        top = int(HORIZON[view] * h)
        leaf = [[y < top and p[1] > 1.15 * p[0] and p[1] > 1.15 * p[2] for p in row] for y, row in enumerate(ref)]
        count = sum(map(sum, leaf))
        print(f'view {view}: {count} leaf pixels ({100.0 * count / (w * top):.0f} % of the frame above the horizon), reference {ref_tag}')
        for tag in tests:
            img, _, _ = load(tag, view)
            a = b = 0.0
            ratios = []
            for by in range(0, top - 15, 16):
                for bx in range(0, w - 15, 16):
                    sa = sb = 0.0
                    n = 0
                    for y in range(by, by + 16):
                        for x in range(bx, bx + 16):
                            if leaf[y][x]:
                                sa += lum(ref[y][x])
                                sb += lum(img[y][x])
                                n += 1
                    a += sa
                    b += sb
                    if n >= 128 and sa > 0.0:
                        ratios.append(sb / sa)
            ratios.sort()

            def q(f):
                return ratios[min(int(f * len(ratios)), len(ratios) - 1)]

            dark = sum(r < 0.5 for r in ratios) / max(len(ratios), 1)
            bright = sum(r > 2.0 for r in ratios) / max(len(ratios), 1)
            print(f'  {tag:14s} light x{b / a:.3f}  blocks {len(ratios)}: median x{q(0.5):.3f}, '
                  f'10th-90th x{q(0.1):.2f}-{q(0.9):.2f}, under half {100 * dark:.1f} %, over double {100 * bright:.1f} %')


def png(path, rows, w, h):
    raw = b''.join(b'\x00' + bytes(v for p in row for v in p) for row in rows)

    def chunk(kind, body):
        return struct.pack('>I', len(body)) + kind + body + struct.pack('>I', zlib.crc32(kind + body) & 0xFFFFFFFF)

    open(path, 'wb').write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0))
                           + chunk(b'IDAT', zlib.compress(raw, 6)) + chunk(b'IEND', b''))


def shown(v):
    v = v / (1.0 + v)
    v = 12.92 * v if v < 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055
    return max(0, min(255, int(v * 255 + 0.5)))


def maps(view, ref_tag, tests):
    ref, w, h = load(ref_tag, view)
    lums = sorted(lum(p) for row in ref for p in row)
    gain = 0.18 / max(lums[len(lums) // 2], 1e-9)
    png(f'{OUT}/lm-{ref_tag}-{view}.png', [[tuple(shown(c * gain) for c in p) for p in row] for row in ref], w, h)
    block = 8
    for tag in tests:
        img, _, _ = load(tag, view)
        png(f'{OUT}/lm-{tag}-{view}.png', [[tuple(shown(c * gain) for c in p) for p in row] for row in img], w, h)
        rows = [[(255, 255, 255)] * w for _ in range(h)]
        for by in range(0, h, block):
            for bx in range(0, w, block):
                a = b = 0.0
                for y in range(by, min(by + block, h)):
                    for x in range(bx, min(bx + block, w)):
                        a += lum(ref[y][x])
                        b += lum(img[y][x])
                stops = max(-1.0, min(1.0, math.log2(max(b, 1e-9) / max(a, 1e-9))))
                k = int(255 * (1 - abs(stops)))
                colour = (255, k, k) if stops > 0 else (k, k, 255)
                for y in range(by, min(by + block, h)):
                    for x in range(bx, min(bx + block, w)):
                        rows[y][x] = colour
        png(f'{OUT}/lm-{tag}-over-{ref_tag}-{view}.png', rows, w, h)


if sys.argv[1] == '--maps':
    maps(sys.argv[2], sys.argv[3], sys.argv[4:])
else:
    measure(sys.argv[1], sys.argv[2:])
