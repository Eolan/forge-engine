"""#440's shader trial, keyed on a leaf row's trial bits (21 to 25), which only a trial build sets:
every edit matches once, or nothing is written. Bits: 1 the sun's shadow over a leaf's 3 x 3
pixels; 2 the cut-out read at the pixel's unjittered centre; 4 halfway there; 8 by the card's size."""
import sys
p = 'shaders/meshlet.slang'
s = open(p, encoding='utf-8').read()
def edit(old, new):
    global s
    if s.count(old) != 1:
        print('NO MATCH or several:', old[:90].replace('\n', ' | '), s.count(old)); sys.exit(1)
    s = s.replace(old, new)
edit("""        float2 t = float2(dot(mat.uv_u, float3(uv, 1.0)), dot(mat.uv_v, float3(uv, 1.0)));
        // By the UV's change across the pixel the caller took where the quad was whole: this
""", """        // TRIAL #440 begin
        uint trial440 = (mat.flags >> 21) & 31u;
        if ((trial440 & 14u) != 0u)
        {
            float2 d = f[0].draw_jitter * float2(f[0].target_width, f[0].target_height);
            float share = (trial440 & 2u) != 0u ? 1.0 : 0.5;
            if ((trial440 & 8u) != 0u)
            {
                // By the card's size on screen: whole under 24 px a card, none over 96.
                float per_pixel = max(length(duv_dx), length(duv_dy));
                float card = 0.125 / max(per_pixel, 1e-6);
                share = 1.0 - smoothstep(24.0, 96.0, card);
            }
            uv += (duv_dx * d.x + duv_dy * d.y) * share;
        }
        // TRIAL #440 end
        float2 t = float2(dot(mat.uv_u, float3(uv, 1.0)), dot(mat.uv_v, float3(uv, 1.0)));
        // By the UV's change across the pixel the caller took where the quad was whole: this
""")
edit("""// The rays trace the static structure, then the movers' (#79), rebuilt every frame.
""", """// TRIAL #440 begin
float trial440_shadow(Frame* f, float3 n, uint2 pixel)
{
    if (dot(n, normalize(f[0].sun_dir)) <= 0.0)
        return 0.0;
    int2 last = int2(int(resolve_push.width), int(resolve_push.height)) - 1;
    float sum = 0.0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            float stored = g_sampled_images_r[NonUniformResourceIndex(resolve_push.sun_shadow)].Load(int3(clamp(int2(pixel) + int2(x, y), int2(0, 0), last), 0));
            sum += saturate(stored * stored);
        }
    return sum / 9.0;
}
// TRIAL #440 end

// The rays trace the static structure, then the movers' (#79), rebuilt every frame.
""")
edit("""        if (resolve_push.sun_shadow != 0xFFFFFFFFu)
            s.shadow = denoised_sun_shadow(f, shadow_n, pixel);
        else if ((f[0].flags & FLAG_SHADOW_REFERENCE) != 0)
""", """        if (resolve_push.sun_shadow != 0xFFFFFFFFu)
            s.shadow = (!grass && ((mat.flags >> 21) & 1u) != 0u) ? trial440_shadow(f, shadow_n, pixel) : denoised_sun_shadow(f, shadow_n, pixel); // TRIAL #440 line
        else if ((f[0].flags & FLAG_SHADOW_REFERENCE) != 0)
""")
open(p, 'w', encoding='utf-8', newline='').write(s)
print('written')
