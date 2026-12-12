// How much the balcony's railing truly shades the wall behind it: cosine-weighted rays from a wall
// point between the bars, a hit at distance r occluding by GTAO's falloff weight (1 to 0.84 m,
// fading to 0 at 2.19 m: r.ao.radius 1.5 × 1.457), against the kit's balcony module
// (forge-geom modules.rs: `balcony`, `rails`, `railing_bars`, an opening 1.2 m wide).
// Prints the visibility with the slab and the railing, with the slab alone, and their ratio,
// which is the ratio of the sRGB levels where the occlusion (after XeGTAO's power 2.2) is the
// light: level ∝ (v^2.2)^(1/2.2) = v.
const EFFECT = 1.5 * 1.457, FALLOFF = 0.615;
const weight = r => Math.min(1, Math.max(0, (EFFECT - r) / (FALLOFF * EFFECT)));

const boxes = []; // [x0, y0, z0, x1, y1, z1, tag]
const w = 1.2, leaf = w * 0.5, x0 = -leaf - 0.1, x1 = w + leaf + 0.1, deep = Math.max(leaf + 0.2, 0.8);
boxes.push([x0, -0.14, 0, x1, 0, deep, 'slab']);
const rx0 = x0 + 0.03, rx1 = x1 - 0.03, rz = deep - 0.04;
function railing(a, b, height) {
  const alongX = Math.abs(b[0] - a[0]) >= Math.abs(b[2] - a[2]);
  const lo = [Math.min(a[0], b[0]), 0, Math.min(a[2], b[2])], hi = [Math.max(a[0], b[0]), 0, Math.max(a[2], b[2])];
  const r = 0.02;
  for (const [y0, y1] of [[height - 0.04, height], [0.08, 0.11]]) {
    if (alongX) boxes.push([lo[0], y0, lo[2] - r, hi[0], y1, hi[2] + r, 'rail']);
    else boxes.push([lo[0] - r, y0, lo[2], hi[0] + r, y1, hi[2], 'rail']);
  }
  const length = alongX ? hi[0] - lo[0] : hi[2] - lo[2];
  const bars = Math.max(Math.floor(length / 0.12), 2), step = length / bars, s = 0.015;
  for (let k = 1; k < bars; k++) {
    const c = alongX ? [lo[0] + k * step, lo[2]] : [lo[0], lo[2] + k * step];
    boxes.push([c[0] - s, 0.11, c[1] - s, c[0] + s, height - 0.04, c[1] + s, 'bar']);
  }
}
railing([rx0, 0, rz], [rx1, 0, rz], 1.0);
railing([rx0, 0, 0.02], [rx0, 0, rz], 1.0);
railing([rx1, 0, 0.02], [rx1, 0, rz], 1.0);

function hit(p, d, keep) {
  let best = Infinity;
  for (const b of boxes) {
    if (!keep(b[6])) continue;
    let t0 = 1e-5, t1 = Infinity;
    for (let i = 0; i < 3; i++) {
      if (Math.abs(d[i]) < 1e-12) { if (p[i] < b[i] || p[i] > b[i + 3]) { t0 = Infinity; break; } continue; }
      let a = (b[i] - p[i]) / d[i], c = (b[i + 3] - p[i]) / d[i];
      if (a > c) [a, c] = [c, a];
      t0 = Math.max(t0, a); t1 = Math.min(t1, c);
    }
    if (t0 <= t1 && t0 < best) best = t0;
  }
  return best;
}

function visibility(p, keep, n = 200000) {
  // the wall's normal is +z; cosine-weighted directions by a stratified grid
  let s = 0;
  const side = Math.round(Math.sqrt(n));
  for (let i = 0; i < side; i++) for (let j = 0; j < side; j++) {
    const u = (i + 0.5) / side, v = (j + 0.5) / side;
    const r = Math.sqrt(u), phi = 2 * Math.PI * v;
    const d = [r * Math.cos(phi), r * Math.sin(phi), Math.sqrt(1 - u)];
    const t = hit(p, d, keep);
    s += 1 - (t < Infinity ? weight(t) : 0);
  }
  return s / (side * side);
}

for (const [label, p] of [
  ['beside the window, 0.5 m over the slab', [-0.35, 0.5, 1e-3]],
  ['beside the window, 0.8 m over the slab', [-0.35, 0.8, 1e-3]],
  ['in the middle, 0.5 m over the slab', [0.6, 0.5, 1e-3]],
]) {
  const all = visibility(p, () => true);
  const slab = visibility(p, t => t === 'slab');
  const bars = visibility(p, t => t !== 'rail');
  console.log(`${label}: slab and railing ${all.toFixed(3)}, slab alone ${slab.toFixed(3)}, ` +
    `railing's share (level ratio) ${(all / slab).toFixed(3)}, bars without rails ${(bars / slab).toFixed(3)}`);
}
