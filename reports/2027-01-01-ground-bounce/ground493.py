# ground493.py SUN [SKY]: writes shaders/height_light.slang from the pushed copy so that the ground
# and the roofs a blocked direction meets send back SUN of the sun's light, as a wall does by a
# figure of its own (#474), and of the sky's light on them the look's reflectance as before, or
# SKY times it (#493's trial).
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-493
sun = float(sys.argv[1])
sky = float(sys.argv[2]) if len(sys.argv) > 2 else 1.0
src = io.open(S + "/height_light.slang.pushed-493", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
old = """    float sun_share = abs(hit.n.y) > 0.5 ? reflectance : g[0].wall_sun;
    if (sun_share == reflectance)
        return bounce_colour(g) * (reflectance * (g[0].sun_color.rgb * (ndl * lit) + sh_irradiance(g[0].sky, hit.n)));
    return bounce_colour(g) * (sun_share * g[0].sun_color.rgb * (ndl * lit) + reflectance * sh_irradiance(g[0].sky, hit.n));
"""
new = """    float sun_share = abs(hit.n.y) > 0.5 ? %.4f : g[0].wall_sun; // TRIAL #493
    return bounce_colour(g) * (sun_share * g[0].sun_color.rgb * (ndl * lit) + %.4f * reflectance * sh_irradiance(g[0].sky, hit.n));
""" % (sun, sky)
if s.count(old) != 1:
    print("NOT FOUND", s.count(old)); sys.exit(1)
s = s.replace(old, new)
io.open("shaders/height_light.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in: the ground sends back", sun, "of the sun, and of the sky", sky, "times the look's")
