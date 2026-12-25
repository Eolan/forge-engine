# air462.py DIR: far trees against the leaf cards without rays, box means of scene light (the shells' tone report's boxes).
import subprocess, sys, re
S = sys.argv[1]; PY = sys.executable
BOX = ["mid_right=0.8125,0.4583,0.9922,0.6389", "mid_left=0.0,0.4931,0.09375,0.6389", "far_left=0.1328,0.3125,0.4297,0.3958"]
def light(tag):
    out = subprocess.run([PY, S + "/frac.py", S + "/air462-" + tag + ".hdr"] + BOX, capture_output=True, text=True).stdout
    return {m.group(1): float(m.group(2)) for m in re.finditer(r"(\w+) ([0-9.]+)", out) if m.group(1) in ("mid_right", "mid_left", "far_left")}
print(f"{'':28s} mid_right  mid_left  far_left")
for t in ("0.5", "0.75"):
    for sw in ("off", "on"):
        c, fr = light(f"cards-{sw}-{t}"), light(f"frame-{sw}-{t}")
        print(f"{t:5s} plants {sw:3s} cards        " + "  ".join(f"{c[b]:8.0f}" for b in ("mid_right", "mid_left", "far_left")))
        print(f"{t:5s} plants {sw:3s} frame/cards  " + "  ".join(f"{fr[b] / c[b]:8.2f}" for b in ("mid_right", "mid_left", "far_left")))
for sw in ("off", "on"):
    c, sh = light(f"cards-{sw}-0.5"), light(f"shells-{sw}-0.5")
    print(f"0.5   plants {sw:3s} shells/cards " + "  ".join(f"{sh[b] / c[b]:8.2f}" for b in ("mid_right", "mid_left", "far_left")))
