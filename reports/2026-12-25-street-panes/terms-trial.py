# trial465b.py WHAT: TRIAL. The glass pass draws one of its terms alone, opaque: "voile" the sheer's own light,
# "white" the light on the pane's cloths as a white surface would show it (sky_diffuse), "mirror" its reflection.
import io, sys
what = {"voile": "voile", "white": "sky_diffuse", "mirror": "mirror * sky"}[sys.argv[1]]
p = "shaders/glass.slang"
s = io.open(p, encoding="utf-8", newline="").read()
crlf = "\r\n" in s
if crlf: s = s.replace("\r\n", "\n")
old = "    return float4(min(colour, 32768.0), alpha);\n}\n"
new = "    return float4(min(%s, float3(32768.0)), 1.0); // TRIAL465\n}\n" % what
if s.count(old) != 1: print("no single match", s.count(old)); sys.exit(1)
io.open(p, "w", encoding="utf-8", newline="").write((s.replace(old, new)).replace("\n", "\r\n") if crlf else s.replace(old, new)); print("trial in:", what)
