"""#440's second trial hooks, on top of trial440.py's: every edit matches once, or nothing is written."""
import sys
files = {}
def edit(path, old, new):
    s = files.setdefault(path, open(path, encoding='utf-8').read())
    if s.count(old) != 1:
        print('NO MATCH or several in', path, ':', old[:80].replace('\n', ' | '), s.count(old)); sys.exit(1)
    files[path] = s.replace(old, new)
F = 'crates/forge-geom/src/flora.rs'
T = 'crates/forge-render/src/taa.rs'
edit(F, """                let bent = ((p - middle).normalize_or(normal) * 2.0 + normal).normalize_or(normal);
""", """                // TRIAL #440: "bent" in FORGE_TRIAL_MESH gives the crown's normal alone.
                let own = if std::env::var("FORGE_TRIAL_MESH").is_ok_and(|t| t.contains("bent")) {
                    0.0
                } else {
                    1.0
                };
                let bent =
                    ((p - middle).normalize_or(normal) * 2.0 + normal * own).normalize_or(normal);
""")
edit(T, """    let scale = output.height.max(1) as f32 / render.height.max(1) as f32;
    ((JITTER_PHASES as f32 * scale * scale).round() as u32).max(JITTER_PHASES)
""", """    let scale = output.height.max(1) as f32 / render.height.max(1) as f32;
    // TRIAL #440: FORGE_TRIAL_JITTER_PHASES, the phases at native size.
    let phases = std::env::var("FORGE_TRIAL_JITTER_PHASES")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(JITTER_PHASES);
    ((phases as f32 * scale * scale).round() as u32).max(phases)
""")
for path, s in files.items():
    open(path, 'w', encoding='utf-8', newline='').write(s)
print('written', list(files))
