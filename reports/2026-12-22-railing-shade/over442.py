# over442.py REF: from bars.py masked's lines on stdin (between the bars, beside the balcony, above the railing), each
# tag's "between over above" and "beside over above", each divided by the same for REF (r.ao 0): what the occlusion and
# the railing's shade take of each region's light, the wall above the railing the reference.
import sys, re
rows = [dict(re.findall(r"(\S+) ([0-9.]+)(?= |$)", line.split("px:")[1])) for line in sys.stdin if "px:" in line]
between, beside, above = rows
ref = sys.argv[1]
for t in between:
    f = lambda r: float(r[t]) / float(above[t]) / (float(r[ref]) / float(above[ref]))
    print(f"{t:10s} between {f(between):.2f}  beside {f(beside):.2f}")
