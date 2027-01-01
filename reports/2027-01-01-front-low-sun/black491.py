# black491.py: writes shaders/meshlet.slang from the pushed copy with nothing a path's ray meets
# sending light on: the sky's own light alone (#474's trial, for #491).
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-491
src = io.open(S + "/meshlet.slang.pushed-491", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
old = "    hit.emissive *= f[0].ray_glow;\n    return hit;\n}\n"
new = "    hit.emissive *= f[0].ray_glow;\n    hit.albedo = float3(0.0); // TRIAL #491: nothing a ray meets sends light on\n    return hit;\n}\n"
if s.count(old) != 1:
    print("NOT FOUND", s.count(old)); sys.exit(1)
s = s.replace(old, new)
io.open("shaders/meshlet.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in: the path's hits black")
