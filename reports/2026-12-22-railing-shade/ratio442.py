# ratio442.py: from bars.py masked's lines on stdin (between, beside, above), each tag's ratio between/beside over the
# reference tag's (r.ao 0), as research/thin-occluders.md §1 reads it.
import sys, re
rows = [dict(re.findall(r"(\S+) ([0-9.]+)(?= |$)", line.split("px:")[1])) for line in sys.stdin if "px:" in line]
between, beside = rows[0], rows[1]
ref = sys.argv[1]
base = float(between[ref]) / float(beside[ref])
print("  ".join(f"{t} {float(between[t]) / float(beside[t]) / base:.2f}" for t in between))
