# hit493.py sun|sky: writes shaders/height_light.slang from the pushed copy so that what a blocked
# direction met sends back its sun alone, or the sky's light on it alone (#493's trial).
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-493
what = sys.argv[1]
src = io.open(S + "/height_light.slang.pushed-493", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
old = """    if (sun_share == reflectance)
        return bounce_colour(g) * (reflectance * (g[0].sun_color.rgb * (ndl * lit) + sh_irradiance(g[0].sky, hit.n)));
    return bounce_colour(g) * (sun_share * g[0].sun_color.rgb * (ndl * lit) + reflectance * sh_irradiance(g[0].sky, hit.n));
"""
if what == "sun":
    new = "    return bounce_colour(g) * (sun_share * g[0].sun_color.rgb * (ndl * lit)); // TRIAL #493: the sun alone\n"
else:
    new = "    return bounce_colour(g) * (reflectance * sh_irradiance(g[0].sky, hit.n)); // TRIAL #493: the sky alone\n"
if s.count(old) != 1:
    print("NOT FOUND", s.count(old)); sys.exit(1)
s = s.replace(old, new)
io.open("shaders/height_light.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in: what a direction met sends back, the", what, "alone")
