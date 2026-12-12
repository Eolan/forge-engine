"""#440's second shader trial, keyed on a leaf row's trial bits (21 to 25): fuller cut-outs.
Bits: 1 alpha x 1.5; 2 alpha x 2; 4 by the card's size on screen, x 1 at 60 px to x 2 at 15 px;
8 the same to x 3."""
import sys
p = 'shaders/meshlet.slang'
s = open(p, encoding='utf-8').read()
old = """        alpha *= g_sampled_images[NonUniformResourceIndex(mat.albedo_texture)].SampleGrad(g_samplers[NonUniformResourceIndex(mat.sampler)], t, tdx, tdy).a;
    }
    return alpha >= mat.alpha_cutoff;
"""
new = """        alpha *= g_sampled_images[NonUniformResourceIndex(mat.albedo_texture)].SampleGrad(g_samplers[NonUniformResourceIndex(mat.sampler)], t, tdx, tdy).a;
        // TRIAL #440 begin
        uint trial440 = (mat.flags >> 21) & 31u;
        if (trial440 != 0u)
        {
            float per_pixel = max(length(duv_dx), length(duv_dy));
            float card = 0.25 / max(per_pixel, 1e-6);
            float far = 1.0 - smoothstep(15.0, 60.0, card);
            alpha *= (trial440 & 1u) != 0u ? 1.5 : (trial440 & 2u) != 0u ? 2.0 : (trial440 & 4u) != 0u ? lerp(1.0, 2.0, far) : lerp(1.0, 3.0, far);
        }
        // TRIAL #440 end
    }
    return alpha >= mat.alpha_cutoff;
"""
if s.count(old) != 1:
    print('NO MATCH or several', s.count(old)); sys.exit(1)
open(p, 'w', encoding='utf-8', newline='').write(s.replace(old, new))
print('written')
