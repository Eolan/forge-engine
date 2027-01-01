# reads491.py READS [dark]: writes shaders/heights.slang from the pushed copy with the walk's most
# cells a direction set to READS (48 as pushed), and with `dark` shaders/height_light.slang so that
# a walk that runs out counts as blocked by something black (#491's trial).
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-491
reads = int(sys.argv[1])
dark = len(sys.argv) > 2 and sys.argv[2] == "dark"
def patch(name, pairs):
    src = io.open(S + "/" + name + ".pushed-491", encoding="utf-8", newline="").read()
    crlf = "\r\n" in src
    s = src.replace("\r\n", "\n")
    for old, new in pairs:
        if s.count(old) != 1:
            print("NOT FOUND in", name, old[:50], s.count(old)); sys.exit(1)
        s = s.replace(old, new)
    io.open("shaders/" + name, "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
patch("heights.slang", [("static const uint WALK_READS = 48u;", "static const uint WALK_READS = %du; // TRIAL #491" % reads)])
pairs = []
if dark:
    pairs.append(("""    open_d = float3(0.0);
    light = float3(0.0);
    if (!hit.blocked && hit.through >= 1.0)
        return float3(0.0);
""", """    open_d = float3(0.0);
    light = float3(0.0);
    if (hit.cut && !hit.blocked) // TRIAL #491: a walk that ran out, as if it had met something black
    {
        open_d = sky_towards(g[0].sky, d);
        return -open_d;
    }
    if (!hit.blocked && hit.through >= 1.0)
        return float3(0.0);
"""))
patch("height_light.slang", pairs)
print("trial in: reads", reads, "dark" if dark else "")
