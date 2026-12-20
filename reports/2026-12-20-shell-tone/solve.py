# solve.py CARDS.txt A.txt ra,ga,ba B.txt rb,gb,bb: from the crowns' scene light at two shell tones, the tone at which
# each box and hour would match the cards (the light a straight line in the tone, per channel), and the ratios now.
import sys
def read(path):
    out = {}; hour = None
    for line in open(path):
        p = line.split()
        if line.startswith("#"): hour = p[1]
        elif len(p) == 5 and p[0] in ("mid_right", "mid_left", "far_left"): out[(hour, p[0])] = [float(v) for v in p[1:4]]
    return out
cards = read(sys.argv[1]); a = read(sys.argv[2]); ta = [float(v) for v in sys.argv[3].split(",")]
b = read(sys.argv[4]); tb = [float(v) for v in sys.argv[5].split(",")]
want = {"mid": [[], [], []], "far": [[], [], []]}
for key in sorted(cards):
    row = []; 
    for c in range(3):
        slope = (a[key][c] - b[key][c]) / (ta[c] - tb[c]); rest = a[key][c] - slope * ta[c]
        tone = (cards[key][c] - rest) / slope
        want["mid" if key[1].startswith("mid") else "far"][c].append(tone)
        row.append(f"{tone:.3f} (floor {rest / cards[key][c]:.2f})")
    print(f"{key[0]:5s} {key[1]:10s} a/cards " + " ".join(f"{a[key][c] / cards[key][c]:.2f}" for c in range(3)) + "   b/cards " + " ".join(f"{b[key][c] / cards[key][c]:.2f}" for c in range(3)) + "   tone to match: " + ", ".join(row))
for band in [k for k in ("mid", "far") if want[k][0]]:
    print(band, "mean tone to match:", ", ".join(f"{sum(v) / len(v):.3f}" for v in want[band]), "  range:", ", ".join(f"{min(v):.3f}-{max(v):.3f}" for v in want[band]))
