# band491.py LOW HIGH: writes shaders/height_light.slang from the pushed copy so that an open
# direction between LOW and HIGH degrees over the horizon counts as blocked by something black
# (#491's trial: which part of the sky the excess comes from).
import io, sys, math
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-491
lo, hi = math.sin(math.radians(float(sys.argv[1]))), math.sin(math.radians(float(sys.argv[2])))
src = io.open(S + "/height_light.slang.pushed-491", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
old = """    open_d = float3(0.0);
    light = float3(0.0);
    if (!hit.blocked && hit.through >= 1.0)
        return float3(0.0);
"""
new = """    open_d = float3(0.0);
    light = float3(0.0);
    if (!hit.blocked && hit.through >= 1.0)
    {
        // TRIAL #491: an open direction in a band over the horizon, as if something black stood there.
        if (d.y >= %.6f && d.y < %.6f)
        {
            open_d = sky_towards(g[0].sky, d);
            return -open_d;
        }
        return float3(0.0);
    }
""" % (lo, hi)
if s.count(old) != 1:
    print("NOT FOUND", s.count(old)); sys.exit(1)
s = s.replace(old, new)
io.open("shaders/height_light.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in: open directions from", sys.argv[1], "to", sys.argv[2], "degrees closed")
