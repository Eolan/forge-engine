"""lumtable.py DIR TAG...: the sixteen view-hours' error in amount against the path for each set of captures (ratio.py:
the blocks' median, the mean of |log2 ratio| over 16-pixel blocks in stops), and sums by hour. A TAG names
h417-TAG-VIEW-HOUR.hdr."""
import os, re, subprocess, sys
S = sys.argv[1]; PY = sys.executable; tags = sys.argv[2:]
views = ["g418", "main", "house", "green", "garden", "junction"]
sums = {t: {} for t in tags}
print("%-6s %-9s" % ("hour", "view") + "".join("| %-13s" % t for t in tags))
for h in ["0.75", "0.5", "0.95"]:
    for v in views:
        ref = f"{S}/h417-ds-{v}-path.hdr" if (h == "0.75" and v != "g418") else f"{S}/h417-hr-{v}-{h}-path.hdr"
        if os.environ.get("REFS") == "held":
            # The path with the clouds held where the tier's frame 560 has them (--sea-time 9.35).
            ref = f"{S}/h417-hs-{v}-{h}-path.hdr"
        if not os.path.exists(ref):
            continue
        row = "%-6s %-9s" % (h, v)
        for t in tags:
            test = f"{S}/h417-{t}-{v}-{h}.hdr"
            if t == "before":
                # Before D-123: the day survey's and the hours' captures.
                test = f"{S}/h417-ds-{v}-nr.hdr" if (h == "0.75" and v != "g418") else f"{S}/h417-hr-{v}-{h}-pushed.hdr"
            if not os.path.exists(test):
                row += "| %-13s" % "-"; continue
            out = subprocess.run([PY, os.path.join(S, "ratio.py"), test, ref], capture_output=True, text=True).stdout
            m = re.search(r"median ([0-9.]+).*error ([0-9.]+)", out)
            row += "| %.2f e%.3f  " % (float(m.group(1)), float(m.group(2)))
            sums[t][h] = sums[t].get(h, 0.0) + float(m.group(2))
        print(row)
print("sums of the errors by hour and in all:")
for t in tags:
    print("  %-9s" % t, "  ".join("%s %.3f" % (h, sums[t].get(h, 0.0)) for h in ["0.75", "0.5", "0.95"]), "  all %.3f" % sum(sums[t].values()))
