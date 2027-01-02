# lamps493.py ground|both: writes shaders/height_light.slang from the build's copy so that the
# street lamps' light off what a blocked direction met takes the figure the sun's takes there
# (D-126's trial by night): `ground`, on the ground and the roofs alone; `both`, on the walls too.
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside a copy of the shader named height_light.slang.build-493
what = sys.argv[1]
src = io.open(S + "/height_light.slang.build-493", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
old = "    return bounce_colour(g) * (sum * (g[0].lamp_units * g[0].sun_color.w));\n"
wall = "g[0].wall_sun" if what == "both" else "g[0].sun_color.w"
new = "    float share = abs(hit.n.y) > 0.5 ? g[0].ground_sun : %s; // TRIAL D-126\n    return bounce_colour(g) * (sum * (g[0].lamp_units * share));\n" % wall
if s.count(old) != 1:
    print("NOT FOUND", s.count(old)); sys.exit(1)
s = s.replace(old, new)
io.open("shaders/height_light.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in: the lamps' light off", what)
