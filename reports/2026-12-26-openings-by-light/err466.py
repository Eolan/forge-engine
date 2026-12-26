# err466.py: per view and hour, the regions' mean |ln(tier / path)| with the switch off and on, and the frame's means.
import subprocess, sys, re, math
S = sys.argv[1]; PY = sys.executable
REG = {"hall": "leftwall=0.27,0.2,0.38,0.7 rightwall=0.66,0.3,0.95,0.8 floor_near=0.42,0.86,0.6,0.98 floor_far=0.47,0.56,0.55,0.66 ceiling=0.45,0.02,0.58,0.15",
       "door": "leftwall=0.02,0.2,0.2,0.8 rightwall=0.62,0.45,0.85,0.9 floor=0.3,0.82,0.5,0.95 ceiling=0.3,0.05,0.5,0.2",
       "room": "wall=0.4,0.15,0.6,0.4 floor=0.3,0.8,0.6,0.95 leftjamb=0.02,0.3,0.1,0.8",
       "landing": "leftwall=0.05,0.2,0.4,0.6 stairs=0.45,0.75,0.6,0.95 rightwall=0.7,0.3,0.85,0.5"}
def read(path, view):
    out = subprocess.run([PY, S + "/lum3.py", path] + REG[view].split(), capture_output=True, text=True).stdout
    return {m.group(1): float(m.group(2)) for m in re.finditer(r"(\w+) ([0-9.]+)", out)}
rows = [("hall", t, "h417-d6-hall-%s-" + t + ".hdr") for t in ("0.5", "0.75", "0.95")] + [("door", t, "h417-d6-door-%s-" + t + ".hdr") for t in ("0.5", "0.75", "0.95")] + [("room", "0.75", "h417-d6-room-%s-0.75.hdr"), ("landing", "0.75", "h417-d6-landing-%s-0.75.hdr")]
rows += [("hall", "night", None), ("door", "night", None)]
tot = [0.0, 0.0, 0]
for view, t, pat in rows:
    if pat is None:
        off, on, path = (read(f"{S}/night-{view}-{n}.hdr", view) for n in ("norays", "f466", "path"))
    else:
        off, on, path = (read(S + "/" + pat % n, view) for n in ("off", "on", "path"))
    keys = [k for k in off if k != "frame"]
    eo = sum(abs(math.log(off[k] / path[k])) for k in keys) / len(keys)
    en = sum(abs(math.log(on[k] / path[k])) for k in keys) / len(keys)
    if view != "landing":
        tot[0] += eo; tot[1] += en; tot[2] += 1
    print(f"{view:8s} {t:6s} regions' mean error: off x{math.exp(eo):.2f}  on x{math.exp(en):.2f}   frame: off {off['frame']:.1f}  on {on['frame']:.1f}  path {path['frame']:.1f}  ({off['frame'] / path['frame']:.2f} -> {on['frame'] / path['frame']:.2f})")
print(f"all but the landing: off x{math.exp(tot[0] / tot[2]):.3f}  on x{math.exp(tot[1] / tot[2]):.3f}")
