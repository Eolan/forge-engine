# mask491.py: writes shaders/height_light.slang and shaders/meshlet.slang from the pushed copies so
# that each pixel shows what the heights hold along its own ray from the camera: 406 cd/m2 where
# the march stays open, 0 where it is blocked, between for a crown (#491's trial).
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-491
def patch(name, copy, pairs):
    src = io.open(S + "/" + copy, encoding="utf-8", newline="").read()
    crlf = "\r\n" in src
    s = src.replace("\r\n", "\n")
    for old, new in pairs:
        if s.count(old) != 1:
            print("NOT FOUND in", name, old[:50], s.count(old)); sys.exit(1)
        s = s.replace(old, new)
    return "shaders/" + name, s.replace("\n", "\r\n") if crlf else s
out = [
patch("height_light.slang", "height_light.slang.pushed-491", [
("""    float3 p = position_at(g, uv, z);
    // The normal from the depth, across the nearer neighbour each way.
""", """    float3 p = position_at(g, uv, z);
    {
        // TRIAL #491: what the heights hold along this pixel's ray from the camera.
        HeightHit seen = height_march(g[0].heights, g[0].offset.xyz, normalize(p), g[0].sun_dir.w, g[0].steps, 0.5);
        float m = seen.blocked ? 0.0 : seen.through;
        result[id.xy] = float4(m, m, m, 1.0);
        return;
    }
    // The normal from the depth, across the nearer neighbour each way.
"""),
]),
patch("meshlet.slang", "meshlet.slang.pushed-491", [
("""                irradiance = open_here * max(g_height_light.rgb, float3(0.0));
""", """                if ((f[0].options & OPTION_CUBE_FACE) == 0u) // TRIAL #491
                    return float3(0.01 * saturate(g_height_light.r));
                irradiance = open_here * max(g_height_light.rgb, float3(0.0));
"""),
]),
]
for path, text in out:
    io.open(path, "w", encoding="utf-8", newline="").write(text)
print("trial in: the heights along each pixel's ray")
