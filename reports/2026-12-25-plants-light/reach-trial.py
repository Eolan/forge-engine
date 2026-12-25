# trial462b.py REACH: TRIAL. As trial462 "share", and a plant's pixel reads the heights' light as the mean of the
# half-resolution texels within REACH of its own that stand within a tenth of its depth and a metre (a crown's leaves),
# in place of the one nearest in depth: its light is a crown's, not a leaf's.
import io, sys
reach = int(sys.argv[1])
p = "shaders/meshlet.slang"
s = io.open(p, encoding="utf-8", newline="").read()
crlf = "\r\n" in s
if crlf: s = s.replace("\r\n", "\n")
old0 = """float4 height_light_at(uint2 images, uint2 pixel, float z)
{"""
new0 = """float4 height_light_round462(uint2 images, uint2 pixel, float z) // TRIAL462
{
    Texture2D<float4> light = g_sampled_images[NonUniformResourceIndex(images.x)];
    Texture2D<float> depths = g_sampled_images_r[NonUniformResourceIndex(images.y)];
    int2 last = int2(resolve_push.width / 2u, resolve_push.height / 2u) - int2(1);
    int2 centre = clamp(int2(pixel >> 1u), int2(0), last);
    float4 sum = float4(0.0);
    float weight = 0.0;
    for (int y = -%d; y <= %d; y++)
    {
        for (int x = -%d; x <= %d; x++)
        {
            int2 at = clamp(centre + int2(x, y), int2(0), last);
            if (abs(depths.Load(int3(at, 0)) - z) <= 0.1 * z + 1.0)
            {
                sum += light.Load(int3(at, 0));
                weight += 1.0;
            }
        }
    }
    return weight > 0.0 ? sum / weight : float4(1.0);
}

""" % (reach, reach, reach, reach) + old0
old1 = """            bool gathered = (f[0].options & OPTION_HEIGHT_LIGHT) != 0u && g_in_heights;
            if (gathered)
            {
                irradiance = open_here * max(g_height_light.rgb, float3(0.0));
                if (reflects)
                    sky_share = float3(saturate(g_height_light.a));
            }
"""
new1 = old1 + """            if ((f[0].options & OPTION_HEIGHT_LIGHT) != 0u && !g_in_heights) // TRIAL462
            {
                irradiance = open_here * max(g_height_light.rgb, float3(0.0));
                if (reflects)
                    sky_share = float3(saturate(g_height_light.a));
            }
"""
old2 = """    if ((f[0].options & OPTION_HEIGHT_LIGHT) != 0u && f[0].height_light.x != 0xFFFFFFFFu && s.probes == nullptr && g_in_heights)
        g_height_light = height_light_at(f[0].height_light, pixel, mul(f[0].view_proj, float4(surface_relative, 1.0)).w);
"""
new2 = old2 + """    if ((f[0].options & OPTION_HEIGHT_LIGHT) != 0u && f[0].height_light.x != 0xFFFFFFFFu && s.probes == nullptr && !g_in_heights) // TRIAL462
        g_height_light = height_light_round462(f[0].height_light, pixel, mul(f[0].view_proj, float4(surface_relative, 1.0)).w);
"""
for old in (old0, old1, old2):
    if s.count(old) != 1: print("no single match:", old[:70], s.count(old)); sys.exit(1)
s = s.replace(old0, new0).replace(old1, new1).replace(old2, new2)
io.open(p, "w", encoding="utf-8", newline="").write(s.replace("\n", "\r\n") if crlf else s); print("trial in: reach", reach)
