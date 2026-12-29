"""table.py DIR: the sixteen view-hours' error (stops, the mean of |log2 ratio| over 16-pixel blocks) and the blocks' median
for each model, against the path, with sums by hour."""
import os, re, subprocess, sys
S = sys.argv[1]
PY = sys.executable
def score(test, ref):
    if not (os.path.exists(test) and os.path.exists(ref)):
        return None
    out = subprocess.run([PY, os.path.join(S, "ratio.py"), test, ref], capture_output=True, text=True).stdout
    m = re.search(r"median ([0-9.]+).*under 0.71: ([0-9]+) %, over 1.41: ([0-9]+) %.*error ([0-9.]+)", out)
    return (float(m.group(1)), int(m.group(2)), int(m.group(3)), float(m.group(4))) if m else None
models = [("24 steps", "b3"), ("48 steps", "c48m"), ("192 steps", "c192m"), ("192, 0.4", "c192r4"), ("192, 0.5", "c192r5")]
views = ["g418", "main", "house", "green", "garden", "junction"]
sums = {m: {} for m, _ in models}
print("%-6s %-9s" % ("hour", "view") + "".join("| %-22s" % m for m, _ in models))
for t in ["0.75", "0.5", "0.95"]:
    for v in views:
        if t == "0.75" and v != "g418":
            ref = f"{S}/h417-ds-{v}-path.hdr"; pushed = f"{S}/h417-ds-{v}-nr.hdr"
        else:
            ref = f"{S}/h417-hr-{v}-{t}-path.hdr"; pushed = f"{S}/h417-hr-{v}-{t}-pushed.hdr"
        if not os.path.exists(ref):
            continue
        row = "%-6s %-9s" % (t, v)
        for m, tag in models:
            sc = score(pushed if tag is None else f"{S}/h417-{tag}-{v}-{t}.hdr", ref)
            if sc is None:
                row += "| %-22s" % "-"; continue
            row += "| %.2f <%-2d >%-2d e%.3f  " % sc
            sums[m][t] = sums[m].get(t, 0.0) + sc[3]
        print(row)
print("sums of the errors by hour and in all:")
for m, _ in models:
    print("  %-9s" % m, "  ".join("%s %.3f" % (t, sums[m].get(t, 0.0)) for t in ["0.75", "0.5", "0.95"]), "  all %.3f" % sum(sums[m].values()))
