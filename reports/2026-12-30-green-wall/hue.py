"""hue.py TEST.hdr REF.hdr: how far TEST's colour is from REF's, the amount left out, in 16-pixel blocks (linear
captures, --capture-linear).

A block's colour is its red, green and blue each over its luminance. Prints the blocks' median of TEST's over REF's
for each channel, the colour error (the mean over blocks of the largest |log2| of the three, in stops), and the share
of blocks with a channel more than 10 % off. Blocks whose REF is the brightest 1 % of the frame's (the sky's glare, a
lamp) or under a thousandth of its median are left out, as in ratio.py."""
import math, os, sys
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "boxlum.py")).read().split("rows, w, h = load(sys.argv[1])")[0]
exec(src)
B = 16
def blocks(path):
    rows, w, h = load(path)
    bw, bh = w // B, h // B
    acc = [[[0.0, 0.0, 0.0] for _ in range(bw)] for _ in range(bh)]
    for y in range(bh * B):
        row = rows[y]; line = acc[y // B]
        for x in range(bw * B):
            r, g, b, e = row[x]
            if e:
                k = math.ldexp(1.0, e - 136); c = line[x // B]
                c[0] += r * k; c[1] += g * k; c[2] += b * k
    return acc, bw, bh
def lum(c):
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
test, bw, bh = blocks(sys.argv[1]); ref, _, _ = blocks(sys.argv[2])
flat = sorted(lum(c) for line in ref for c in line)
med = flat[len(flat) // 2]; top = flat[int(len(flat) * 0.99)]
per = [[], [], []]; errs = []; off = 0
for y in range(bh):
    for x in range(bw):
        yr = lum(ref[y][x]); yt = lum(test[y][x])
        if yr >= top or yr <= med * 1e-3 or yt <= 0.0:
            continue
        worst = 0.0
        for k in range(3):
            a = test[y][x][k] / yt; b = ref[y][x][k] / yr
            if a <= 0.0 or b <= 0.0:
                continue
            q = a / b; per[k].append(q); worst = max(worst, abs(math.log2(q)))
        errs.append(worst); off += worst > math.log2(1.1)
name = sys.argv[1].replace('\\', '/').split('/')[-1].replace('.hdr', '')
m = [sorted(p)[len(p) // 2] for p in per]
print("%s: colour over the reference's, blocks' median: red %.2f green %.2f blue %.2f; colour error %.3f stops; blocks with a channel over 10 %% off: %d %%" % (name, m[0], m[1], m[2], sum(errs) / len(errs), round(100.0 * off / len(errs))))
