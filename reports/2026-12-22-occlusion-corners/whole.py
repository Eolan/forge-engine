# whole.py DIR TAG...: per patch of corners.py's, each tag's light over the same patch with r.ao 0 (what the occlusion
# takes of it outright), the corner's and the middle's, and the path's over r.ao 0 (the probes' level against the path's).
import sys, runpy, math
sys_argv = sys.argv
d = sys.argv[1]; tags = sys.argv[2:]
src = open(__file__.replace("whole.py", "corners.py")).read().split("d = sys.argv[1]")[0]
exec(src)
for view, patches in PATCHES.items():
    if not all(os.path.exists(f"{d}/c447-{view}-{t}.hdr") for t in tags + ["noao", "path"]):
        continue
    imgs = {t: load(f"{d}/c447-{view}-{t}.hdr") for t in set(tags + ["noao", "path"])}
    for name, corner, mid in patches:
        line = f"{view + ': ' + name:34s}"
        for t in tags + ["path"]:
            line += f"  {t} corner {lum(imgs[t], corner) / lum(imgs['noao'], corner):.2f} middle {lum(imgs[t], mid) / lum(imgs['noao'], mid):.2f}"
        print(line)
