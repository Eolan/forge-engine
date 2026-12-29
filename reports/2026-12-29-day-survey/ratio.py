"""ratio.py TEST.hdr REF.hdr [OUT.png]: TEST's light over REF's in 16-pixel blocks (linear captures, --capture-linear).

Prints the frame's ratio of means, the blocks' median ratio with their 10th and 90th percentiles, the shares of
blocks under 0.71 and over 1.41 (half a stop), and the frame's red over blue in each. Blocks whose REF is the
brightest 1 % of the frame's (the sky's glare, a lamp) or under a thousandth of its median are left out.
OUT.png: the ratio as a picture, white equal, red TEST brighter, blue darker, full colour at one stop."""
import math, os, struct, sys, zlib
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "boxlum.py")).read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
B = 16
def blocks(path):
    rows, w, h = load(path)
    bw, bh = w // B, h // B
    lum = [[0.0] * bw for _ in range(bh)]
    rgb = [0.0, 0.0, 0.0]
    for y in range(bh * B):
        row = rows[y]; by = y // B
        for x in range(bw * B):
            r, g, b, e = row[x]
            k = math.ldexp(1.0, e - 136) if e else 0.0
            lum[by][x // B] += (0.2126 * r + 0.7152 * g + 0.0722 * b) * k
            rgb[0] += r * k; rgb[2] += b * k
    n = B * B
    return [[v / n for v in line] for line in lum], bw, bh, rgb[0] / max(rgb[2], 1e-9)
test, bw, bh, rb_t = blocks(sys.argv[1]); ref, _, _, rb_r = blocks(sys.argv[2])
flat = sorted(v for line in ref for v in line)
med = flat[len(flat) // 2]; top = flat[int(len(flat) * 0.99)]
ratios = []; grid = [[None] * bw for _ in range(bh)]
st = sr = 0.0
for y in range(bh):
    for x in range(bw):
        r = ref[y][x]
        if r >= top or r < med * 1e-3: continue
        q = test[y][x] / r; ratios.append(q); grid[y][x] = q; st += test[y][x]; sr += r
ratios.sort(); n = len(ratios)
name = os.path.basename(sys.argv[1]).replace(".hdr", "")
print(f"{name}: means {st / sr:.2f}; blocks median {ratios[n // 2]:.2f}, p10 {ratios[n // 10]:.2f}, p90 {ratios[n * 9 // 10]:.2f}; "
      f"under 0.71: {100 * sum(1 for q in ratios if q < 0.7071) / n:.0f} %, over 1.41: {100 * sum(1 for q in ratios if q > 1.4142) / n:.0f} %; "
      f"red/blue {rb_t:.2f} against {rb_r:.2f}; error {sum(abs(math.log2(max(q, 1e-6))) for q in ratios) / n:.3f} stops")
if len(sys.argv) > 3:
    w, h = bw * B, bh * B
    raw = bytearray()
    for y in range(h):
        raw.append(0)
        for x in range(w):
            q = grid[y // B][x // B]
            if q is None: raw += bytes((40, 40, 40)); continue
            s = max(-1.0, min(1.0, math.log2(max(q, 1e-6))))
            if s >= 0: c = (255, int(255 * (1 - s)), int(255 * (1 - s)))
            else: c = (int(255 * (1 + s)), int(255 * (1 + s)), 255)
            raw += bytes(c)
    def chunk(t, d): return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    open(sys.argv[3], "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(bytes(raw), 6)) + chunk(b"IEND", b""))
