"""Take #440's shader trial out of shaders/meshlet.slang by its markers."""
import re, sys
p = 'shaders/meshlet.slang'
s = open(p, encoding='utf-8').read()
n_blocks = s.count('// TRIAL #440 begin')
s = re.sub(r'[ \t]*// TRIAL #440 begin\n.*?// TRIAL #440 end\n(\n(?=// The rays trace))?', '', s, flags=re.S)
line = "            s.shadow = (!grass && ((mat.flags >> 21) & 1u) != 0u) ? trial440_shadow(f, shadow_n, pixel) : denoised_sun_shadow(f, shadow_n, pixel); // TRIAL #440 line\n"
if line in s:
    s = s.replace(line, "            s.shadow = denoised_sun_shadow(f, shadow_n, pixel);\n")
if 'TRIAL #440' in s:
    print('markers left'); sys.exit(1)
open(p, 'w', encoding='utf-8', newline='').write(s)
print('removed', n_blocks, 'blocks')
