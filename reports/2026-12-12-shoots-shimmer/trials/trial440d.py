"""#440's fourth trial hook: the jitter handed to DLSS, its signs or its scale
(FORGE_TRIAL_DLSS_JITTER = "sx,sy", the factors on x and y; "1,1" is the shipped)."""
import sys
p = 'crates/forge-render/src/upscale.rs'
s = open(p, encoding='utf-8').read()
old = """                jitter: frame.jitter.to_array(),
"""
new = """                // TRIAL #440
                jitter: {
                    static TRIAL: std::sync::OnceLock<[f32; 2]> = std::sync::OnceLock::new();
                    let k = TRIAL.get_or_init(|| {
                        let v = std::env::var("FORGE_TRIAL_DLSS_JITTER").unwrap_or_default();
                        let mut it = v.split(',').map(|t| t.trim().parse::<f32>().unwrap_or(1.0));
                        [it.next().unwrap_or(1.0), it.next().unwrap_or(1.0)]
                    });
                    [frame.jitter.x * k[0], frame.jitter.y * k[1]]
                },
"""
if s.count(old) != 1:
    print('NO MATCH or several', s.count(old)); sys.exit(1)
open(p, 'w', encoding='utf-8', newline='').write(s.replace(old, new))
print('written')
