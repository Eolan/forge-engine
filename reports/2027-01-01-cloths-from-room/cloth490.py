# cloth490.py K: writes shaders/glass.slang from the pushed copy with #490's trial: a cloth seen from
# its room takes on its far face the daylight the heights leave its pane (its own light of #465)
# times K, in place of the open sky's whole.
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside a copy of the pushed shaders/glass.slang named glass.slang.pushed-487
k = float(sys.argv[1])
src = io.open(S + "/glass.slang.pushed-487", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
a = """        from_room = true;
        far_pi = max(sh_irradiance(f[0].sky_light, -l.normal), float3(0.0));
"""
if s.count(a) != 1:
    print("NOT FOUND", s.count(a)); sys.exit(1)
s = s.replace(a, a + """        if (f[0].pane_light != nullptr) // TRIAL #490
        {
            float4 left = f[0].pane_light[input.pane];
            if (left.a > 0.0)
                far_pi *= %.3f * max(left.rgb, float3(0.0));
        }
""" % k)
io.open("shaders/glass.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in: the pane's share times", k)
