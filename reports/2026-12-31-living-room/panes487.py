# panes487.py VARIANT: writes shaders/glass.slang from the pushed copy so that a pane seen from its
# room shows the daylight on its outer face, E over pi (#487's trial): `pane`, what the heights
# leave it (the pane's own light, #465); `open`, the open sky's whole.
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-487
variant = sys.argv[1]
src = io.open(S + "/glass.slang.pushed-487", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
a = """        from_room = true;
        far_pi = max(sh_irradiance(f[0].sky_light, -l.normal), float3(0.0));
"""
b = "    return float4(min(colour, 32768.0), alpha);\n}"
c = "    float3 far_pi = float3(0.0);\n"
if s.count(a) != 1 or s.count(b) != 1 or s.count(c) != 1:
    print("NOT FOUND", s.count(a), s.count(b), s.count(c)); sys.exit(1)
shown = "far_pi" if variant == "open" else "(left.a > 0.0 ? far_pi * max(left.rgb, float3(0.0)) : float3(0.0))"
s = s.replace(c, c + "    float3 trial_e = float3(-1.0); // TRIAL #487\n")
s = s.replace(a, a + """        if (f[0].pane_light != nullptr)
        {
            float4 left = f[0].pane_light[input.pane];
            trial_e = %s * (f[0].sky_scale / PI);
        }
        else
            trial_e = float3(0.0);
""" % shown)
s = s.replace(b, "    if (trial_e.x >= 0.0)\n        return float4(trial_e, 1.0);\n" + b)
io.open("shaders/glass.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in: panes show", variant)
