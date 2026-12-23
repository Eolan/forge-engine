import sys, array
# probediff.py A.bin B.bin [ROW]: per-probe hashes of the irradiance atlas, frame after frame (ROW probes a row of the
# atlas, 288 here; 24 rows a cascade, six cascades, then the room grids' rows). The first frames where two runs part
# and which probes: their cascade (or the rooms' pool), row and column.
row = int(sys.argv[3]) if len(sys.argv) > 3 else 288
per = 45792
a = array.array("I"); a.frombytes(open(sys.argv[1], "rb").read())
b = array.array("I"); b.frombytes(open(sys.argv[2], "rb").read())
frames = min(len(a), len(b)) // per
shown = 0
for f in range(frames):
    x, y = a[f * per:(f + 1) * per], b[f * per:(f + 1) * per]
    if x == y: continue
    d = [i for i in range(per) if x[i] != y[i]]
    where = {}
    for i in d:
        r, c = divmod(i, row)
        key = f"cascade {r // 24}" if r < 144 else "rooms"
        where[key] = where.get(key, 0) + 1
    print(f"file frame {f}: {len(d)} probes part: {where}")
    if shown == 0:
        for i in d[:24]:
            r, c = divmod(i, row)
            print(f"   probe {i}: " + (f"cascade {r // 24} z {r % 24} y {c // 24} x {c % 24}" if r < 144 else f"rooms' pool slot {i - 144 * row}"))
    shown += 1
    if shown >= 12: break
if shown == 0: print(f"equal over {frames} frames")
