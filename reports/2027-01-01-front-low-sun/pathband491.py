# pathband491.py LOW HIGH: writes shaders/meshlet.slang from the pushed copy: the path's hits black
# (the sky's light alone), and a ray that misses between LOW and HIGH degrees over the horizon
# brings nothing (#491's trial: what the path takes from a band of the sky).
import io, sys, math
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-491
lo, hi = math.sin(math.radians(float(sys.argv[1]))), math.sin(math.radians(float(sys.argv[2])))
src = io.open(S + "/meshlet.slang.pushed-491", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
a = "    hit.emissive *= f[0].ray_glow;\n    return hit;\n}\n"
b = "        else\n            sum += sky_light_along(sky, d);\n    }\n    return sum / float(NEAR_FIELD_REFERENCE_RAYS);\n"
if s.count(a) != 1 or s.count(b) != 1:
    print("NOT FOUND", s.count(a), s.count(b)); sys.exit(1)
s = s.replace(a, "    hit.emissive *= f[0].ray_glow;\n    hit.albedo = float3(0.0); // TRIAL #491\n    return hit;\n}\n")
s = s.replace(b, "        else if (!(d.y >= %.6f && d.y < %.6f)) // TRIAL #491\n            sum += sky_light_along(sky, d);\n    }\n    return sum / float(NEAR_FIELD_REFERENCE_RAYS);\n" % (lo, hi))
io.open("shaders/meshlet.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in: the path's hits black, its misses from", sys.argv[1], "to", sys.argv[2], "degrees bring nothing")
