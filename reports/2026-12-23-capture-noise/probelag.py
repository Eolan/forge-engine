import sys, array
# probelag.py USUAL.bin ODD.bin FRAME: for the probes that part at FRAME, does the odd run's map equal its own of the
# frame before (an update skipped), or the usual run's of a neighbouring frame (a lag)? And where they stand.
per, row = 45792, 288
u = array.array("I"); u.frombytes(open(sys.argv[1], "rb").read())
o = array.array("I"); o.frombytes(open(sys.argv[2], "rb").read())
f = int(sys.argv[3])
at = lambda a, fr, i: a[fr * per + i]
d = [i for i in range(per) if at(u, f, i) != at(o, f, i)]
same_prev_odd = sum(at(o, f, i) == at(o, f - 1, i) for i in d)
same_prev_usual = sum(at(u, f, i) == at(u, f - 1, i) for i in d)
odd_is_usual_prev = sum(at(o, f, i) == at(u, f - 1, i) for i in d)
odd_is_usual_next = sum(at(o, f, i) == at(u, f + 1, i) for i in d)
print(f"frame {f}: {len(d)} probes part; the odd run's map equals its own of frame {f-1}: {same_prev_odd}; the usual run's equals its own of {f-1}: {same_prev_usual}; the odd's equals the usual's of {f-1}: {odd_is_usual_prev}, of {f+1}: {odd_is_usual_next}")
# how many probes change at all from f-1 to f in each run (active probes), and the differing ones' places
print("probes whose map changed from the frame before: usual", sum(at(u, f, i) != at(u, f - 1, i) for i in range(per)), "odd", sum(at(o, f, i) != at(o, f - 1, i) for i in range(per)))
ys = {}
for i in d:
    r, c = divmod(i, row)
    if r < 144:
        key = (r // 24, c // 24)
        ys[key] = ys.get(key, 0) + 1
print("by (cascade, y):", dict(sorted(ys.items())))
print("rooms' pool slots:", [i - 144 * row for i in d if i >= 144 * row])
