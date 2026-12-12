"""#440's third trial hook: the jitter's cycle length, read where the jitter is made."""
import sys
p = 'crates/forge-render/src/taa.rs'
s = open(p, encoding='utf-8').read()
old = """pub fn jitter(index: u64, phases: u32) -> Vec2 {
"""
new = """pub fn jitter(index: u64, phases: u32) -> Vec2 {
    // TRIAL #440: FORGE_TRIAL_JITTER_PHASES, the cycle's length.
    static TRIAL: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    let phases = TRIAL
        .get_or_init(|| {
            std::env::var("FORGE_TRIAL_JITTER_PHASES")
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
        })
        .unwrap_or(phases);
"""
if s.count(old) != 1:
    print('NO MATCH'); sys.exit(1)
open(p, 'w', encoding='utf-8', newline='').write(s.replace(old, new))
print('written')
