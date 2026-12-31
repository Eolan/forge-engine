# trial487.py KIND: writes shaders/meshlet.slang from the pushed copy with a debug view (#487).
#   cube: what the room's cube shows along each pixel's ray from the camera
#   amb:  the ambient light on each surface (its irradiance over pi), no albedo
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside a copy of the pushed shaders/meshlet.slang named meshlet.slang.pushed-487
kind = sys.argv[1]
src = io.open(S + "/meshlet.slang.pushed-487", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
if kind == "cube":
    old = "#endif\n    float3 light = normalize(f[0].sun_dir);\n    ndl = dot(n, light);\n"
    new = """#endif
    // TRIAL #487: what the room's cube shows along this pixel's ray from the camera.
    if ((f[0].options & OPTION_CUBE_FACE) == 0u && probes == nullptr)
    {
        float4 shown = cube_light(f, f[0].camera_in_scene.xyz, -view, 0.0);
        if (shown.a > 0.0)
        {
            ndl = 1.0;
            return shown.rgb;
        }
    }
    float3 light = normalize(f[0].sun_dir);
    ndl = dot(n, light);
"""
elif kind == "amb":
    old = "        float3 ambient = (ao >= 0.0 ? irradiance * occlusion_bounce(ao, albedo) : irradiance) * g_decal_shade + g_screen_near;\n"
    new = """        // TRIAL #487: the ambient light alone, no albedo.
        if ((f[0].options & OPTION_CUBE_FACE) == 0u && probes == nullptr)
            return irradiance;
""" + old
else:
    sys.exit("kind?")
if s.count(old) != 1:
    print("NOT FOUND", s.count(old)); sys.exit(1)
s = s.replace(old, new)
io.open("shaders/meshlet.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("trial", kind, "in")
