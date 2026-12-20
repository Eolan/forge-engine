# table.py: the crowns' scene light, shells over cards, before and after, per condition and box (crownhdr.py's method).
import subprocess, sys
S = sys.argv[1]; PY = sys.executable; new = sys.argv[2]
BOX = ["mid_right=1040,330,1270,460", "mid_left=0,355,120,460", "far_left=170,225,550,285"]
def light(hdr, base):
    out = subprocess.run([PY, S + "/crownhdr.py", S + "/" + hdr, S + "/" + base] + BOX, capture_output=True, text=True).stdout
    return {p[0]: [float(v) for v in p[1:4]] for p in (l.split() for l in out.splitlines()) if len(p) == 5}
rows = [(h, f"c2-cardsl-{h}.hdr", "c2-albedo-cards.png", f"c2-old-{h}.hdr", "c2-albedo-meshes.png", f"c2-{new}-{h}.hdr", f"c2-{new}-albedo.png") for h in ("09", "noon", "15", "18", "hz")]
rows.append(("noon, without rays", "c3-nr-cards.hdr", "c2-albedo-cards.png", "c3-nr-old.hdr", "c2-albedo-meshes.png", f"c3-nr-{new}.hdr", f"c2-{new}-albedo.png"))
rows.append(("noon, twig leaves", "c2-tw-cards.hdr", "c2-tw-albedo-cards.png", "c2-tw-old.hdr", "c2-twig-albedo-meshes.png", f"c2-tw-{new}.hdr", f"c2-tw-albedo-{new}.png"))
print(f"{'':20s} {'box':10s} before (R G B)     now (R G B)")
for name, ch, cb, oh, ob, nh, nb in rows:
    c, o, n = light(ch, cb), light(oh, ob), light(nh, nb)
    for box in ("mid_right", "mid_left", "far_left"):
        print(f"{name:20s} {box:10s} " + " ".join(f"{o[box][k] / c[box][k]:.2f}" for k in range(3)) + "     " + " ".join(f"{n[box][k] / c[box][k]:.2f}" for k in range(3)))
