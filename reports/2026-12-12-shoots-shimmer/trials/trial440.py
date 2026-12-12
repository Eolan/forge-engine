"""#440's trial hooks, not for a commit: every edit matches once, or nothing is written."""
import sys
files = {}
def edit(path, old, new):
    s = files.setdefault(path, open(path, encoding='utf-8').read())
    if s.count(old) != 1:
        print('NO MATCH or several in', path, ':', old[:80].replace('\n', ' | '), s.count(old)); sys.exit(1)
    files[path] = s.replace(old, new)
F = 'crates/forge-geom/src/flora.rs'
L = 'demos/city-plan/src/lib.rs'
M = 'crates/forge-render/src/material.rs'
edit(F, """    if s.habit == Habit::Shrub {
        twigs(&mut mesh, g, None, SHRUB_TWIG);
    } else {
        wood(&mut mesh, g, SHOOT_WOOD);
        twigs(&mut mesh, g, Some(SHOOT_WOOD), 0.0);
    }
    shoots(&mut mesh, g, s);
""", """    // TRIAL #440: FORGE_TRIAL_MESH holds "notwigs" for no twig under the wood.
    let trial = std::env::var("FORGE_TRIAL_MESH").unwrap_or_default();
    if s.habit == Habit::Shrub {
        if !trial.contains("notwigs") {
            twigs(&mut mesh, g, None, SHRUB_TWIG);
        }
    } else {
        wood(&mut mesh, g, SHOOT_WOOD);
        if !trial.contains("notwigs") {
            twigs(&mut mesh, g, Some(SHOOT_WOOD), 0.0);
        }
    }
    shoots(&mut mesh, g, s);
""")
edit(F, """            let fold = SHOOT_FOLD * (0.4 + 1.2 * random(j, 10));
""", """            // TRIAL #440: "flat" in FORGE_TRIAL_MESH unfolds the cards.
            let fold = if std::env::var("FORGE_TRIAL_MESH").is_ok_and(|t| t.contains("flat")) {
                0.0
            } else {
                SHOOT_FOLD * (0.4 + 1.2 * random(j, 10))
            };
""")
edit(L, """                                format!("plant-{}-{k}-shoots", s.id)
""", """                                // TRIAL #440: a trial mesh kept apart in the cache.
                                match std::env::var("FORGE_TRIAL_MESH") {
                                    Ok(t) if !t.is_empty() => {
                                        format!("plant-{}-{k}-shoots-trial440-{t}", s.id)
                                    }
                                    _ => format!("plant-{}-{k}-shoots", s.id),
                                }
""")
edit(L, """                                normal_texture: leaf_normals,
                                normal_strength: LEAF_NORMAL_STRENGTH,
                                uv: Some(UvMapping {
                                    alpha_cutoff: Some(0.5),
""", """                                normal_texture: leaf_normals,
                                // TRIAL #440
                                normal_strength: std::env::var("FORGE_TRIAL_LEAF_NORMALS")
                                    .ok()
                                    .and_then(|v| v.parse().ok())
                                    .unwrap_or(LEAF_NORMAL_STRENGTH),
                                uv: Some(UvMapping {
                                    alpha_cutoff: Some(0.5),
""")
edit(M, """                    | if r.foliage && uv.alpha_cutoff.is_some() {
                        MATERIAL_FOLIAGE | MATERIAL_DOUBLE_SIDED
                    } else {
                        0
                    }
""", """                    | if r.foliage && uv.alpha_cutoff.is_some() {
                        // TRIAL #440: FORGE_TRIAL_LEAF_BITS (0 to 31) in the row's bits 21 to 25.
                        MATERIAL_FOLIAGE
                            | MATERIAL_DOUBLE_SIDED
                            | std::env::var("FORGE_TRIAL_LEAF_BITS")
                                .ok()
                                .and_then(|v| v.parse::<u32>().ok())
                                .map_or(0, |b| (b & 31) << 21)
                    } else {
                        0
                    }
""")
for path, s in files.items():
    open(path, 'w', encoding='utf-8', newline='').write(s)
print('written', list(files))
