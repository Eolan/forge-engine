# kind493.py WHAT: writes shaders/meshlet.slang from the pushed copy for #493's trials.
#   ground | walls | leaves   of what a path's ray meets, that kind alone sends light on (the ground
#                             and the roofs: a face looking more than 30 degrees up or down; the
#                             leaves: the foliage's rows; the walls: the rest)
#   albedo                    every surface shows what it sends back, 406 cd/m2 for all of it
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-493
what = sys.argv[1]
src = io.open(S + "/meshlet.slang.pushed-493", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
if what == "albedo":
    old = "        float3 ambient = (ao >= 0.0 ? irradiance * occlusion_bounce(ao, albedo) : irradiance) * g_decal_shade + g_screen_near;\n"
    new = "        if ((f[0].options & OPTION_CUBE_FACE) == 0u && probes == nullptr) // TRIAL #493\n            return albedo * 0.01;\n" + old
else:
    keep = {
        "leaves": "leafy",
        "ground": "!leafy && abs(hit.n.y) > 0.5",
        "walls": "!leafy && abs(hit.n.y) <= 0.5",
    }[what]
    old = "    hit.emissive *= f[0].ray_glow;\n    return hit;\n}\n"
    new = """    hit.emissive *= f[0].ray_glow;
    {
        // TRIAL #493: one kind of surface alone sends light on.
        bool leafy = (candidate_row(f, c.instance, c.primitive).flags & MATERIAL_FLAG_FOLIAGE) != 0;
        if (!(%s))
            hit.albedo = float3(0.0);
    }
    return hit;
}
""" % keep
if s.count(old) != 1:
    print("NOT FOUND", s.count(old)); sys.exit(1)
s = s.replace(old, new)
io.open("shaders/meshlet.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial in:", what)
