# patches487.py VARIANT: a debug readout of the camera's room cube (#487), as stripes 10 cm high
# from 0.3 m over the room's floor: stripe j shows patch j's value. Written from the pushed copy.
#   ruler: 1 on even stripes, 0 on odd      kept: the light kept for the patch (0 unless it stands)
#   stands, kind, area: times a reference shown on stripes 17 and 18 (value 1)
#   gain: stripes 0-2 the gain, 3-5 the first bounce
import io, sys
S = __file__.replace("\\", "/").rsplit("/", 1)[0]  # beside copies of the pushed shaders named NAME.pushed-487
variant = sys.argv[1]
flat = None
if variant.startswith("flat:"):  # flat:J: every pixel of the camera's room shows what patch J keeps
    flat = int(variant.split(":")[1])
    variant = "kept"
src = io.open(S + "/meshlet.slang.pushed-487", encoding="utf-8", newline="").read()
crlf = "\r\n" in src
s = src.replace("\r\n", "\n")
value = {
    "ruler": "float3((j & 1) == 0 ? 0.01 : 0.0)",
    "kept": "kept_rgb",
    "stands": "float3(j >= 17 ? 0.01 : ((stands >> uint(j)) & 1u) != 0u ? 0.01 : 0.0)",
    "kind": "float3(j >= 17 ? 0.01 : 0.01 * what)",
    "area": "float3(j >= 17 ? 0.01 : 0.01 * area)",
    "gain": "float3(j >= 17 ? 0.01 : 0.01 * head)",
}[variant]
old = "#endif\n    float3 light = normalize(f[0].sun_dir);\n    ndl = dot(n, light);\n"
new = """#endif
    // TRIAL #487: the camera's room cube, read out in stripes.
    if ((f[0].options & OPTION_CUBE_FACE) == 0u && probes == nullptr && f[0].reflection_cubes != nullptr)
    {
        CubeSet* set = f[0].reflection_cubes;
        uint found[CUBE_PICKED];
        float weight[CUBE_PICKED];
        float cover;
        cube_pick_among(set, f[0].camera_in_scene.xyz, float3(0.0), false, true, found, weight, cover);
        for (uint pick = 0u; pick < CUBE_PICKED; pick++)
        {
            if (found[pick] >= set[0].count)
                continue;
            Cube c = set[0].cubes[found[pick]];
            if (c.tile.w == 0u)
                continue;
            float up_in_room = cube_turned(c, world).y - c.lo.y;
            int j = int(floor((up_in_room - 0.3) / 0.1));
            if (j < 0 || j > 18)
                break;
            Texture2D<float4> atlas = g_sampled_images[NonUniformResourceIndex(set[0].image)];
            uint2 kept_at = c.tile.xy * CUBE_DIFFUSE_SIDE;
            uint stands = uint(atlas.Load(int3(kept_at + uint2(CUBE_KEPT_STANDS % CUBE_DIFFUSE_SIDE, CUBE_KEPT_STANDS / CUBE_DIFFUSE_SIDE), CUBE_DIFFUSE_LEVEL)).a + 0.5)
                | (uint(atlas.Load(int3(kept_at + uint2((CUBE_KEPT_STANDS + 1u) % CUBE_DIFFUSE_SIDE, (CUBE_KEPT_STANDS + 1u) / CUBE_DIFFUSE_SIDE), CUBE_DIFFUSE_LEVEL)).a + 0.5) << 8u);
            float3 kept_rgb = float3(0.0);
            float what = 0.0;
            float area = 0.0;
            float head = 0.0;
            if (j < 16)
            {
                for (uint channel = 0u; channel < 3u; channel++)
                {
                    uint kept = CUBE_KEPT_PORTAL + 3u * uint(j) + channel;
                    kept_rgb[channel] = atlas.Load(int3(kept_at + uint2(kept % CUBE_DIFFUSE_SIDE, kept / CUBE_DIFFUSE_SIDE), CUBE_DIFFUSE_LEVEL)).a;
                }
                uint at = (found[pick] * CUBE_PATCHES + uint(j)) * 4u;
                what = set[0].patches[at].w;
                area = 4.0 * set[0].patches[at + 1u].w * set[0].patches[at + 2u].w;
                if (j < 6)
                    head = atlas.Load(int3(kept_at + uint2(uint(j) % CUBE_DIFFUSE_SIDE, uint(j) / CUBE_DIFFUSE_SIDE), CUBE_DIFFUSE_LEVEL)).a;
            }
            ndl = 1.0;
            return VALUE;
        }
    }
    float3 light = normalize(f[0].sun_dir);
    ndl = dot(n, light);
""".replace("VALUE", value)
if flat is not None:
    new = new.replace("int j = int(floor((up_in_room - 0.3) / 0.1));", "int j = %d;" % flat)
if s.count(old) != 1:
    print("NOT FOUND", s.count(old)); sys.exit(1)
s = s.replace(old, new)
io.open("shaders/meshlet.slang", "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s)
print("readout", variant, "in")
