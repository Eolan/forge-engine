"""#440's fifth trial hook: an explicit jitter sequence, FORGE_TRIAL_JITTER_SEQ="x,y;x,y;..."
in sixteenths of a pixel, cycled; without it the shipped Halton cycle."""
import sys
p = 'crates/forge-render/src/taa.rs'
s = open(p, encoding='utf-8').read()
old = """pub fn jitter(index: u64, phases: u32) -> Vec2 {
"""
new = """pub fn jitter(index: u64, phases: u32) -> Vec2 {
    // TRIAL #440: FORGE_TRIAL_JITTER_SEQ, an explicit cycle in sixteenths of a pixel.
    static SEQ: std::sync::OnceLock<Vec<Vec2>> = std::sync::OnceLock::new();
    let seq = SEQ.get_or_init(|| {
        std::env::var("FORGE_TRIAL_JITTER_SEQ")
            .unwrap_or_default()
            .split(';')
            .filter_map(|pair| {
                let mut it = pair.split(',').map(|t| t.trim().parse::<f32>());
                Some(Vec2::new(it.next()?.ok()?, it.next()?.ok()?) / 16.0)
            })
            .collect()
    });
    if !seq.is_empty() {
        return seq[(index % seq.len() as u64) as usize];
    }
"""
if s.count(old) != 1:
    print('NO MATCH'); sys.exit(1)
open(p, 'w', encoding='utf-8', newline='').write(s.replace(old, new))
print('written')
