// A 2-D model of one GTAO slice (the slice along screen x through the pixel), after
// shaders/gtao.slang: XeGTAO's horizons with its falloff, the s² step distribution, whole-pixel
// offsets; against a visibility bitmask (32 sectors, cosine-weighted like GTAO's integral), with a
// thickness per sample (constant, or from the sample's surface: the bars thin, walls solid);
// GTAO's own horizon decay (Jimenez 2016's thickness heuristic); XeGTAO's thin occluder
// compensation; and a reference by rays in the slice against the true geometry.
//
// Camera frame: x lateral, z the view-axis distance. A screen coordinate u = x / z. Scenes are
// segments in the camera frame (a wall's front face, a bar's four faces). Every number printed is
// the slice's visibility after XeGTAO's final power 2.2, averaged over 64 values of the step noise
// (what the denoise and the anti-aliasing average), 1 for nothing in the way.
//
//   node slice-model.js     (research/thin-occluders.md, #442)

const PI = Math.PI, HALF = PI / 2;
const RADIUS = 1.5, MULT = 1.457, EFFECT = RADIUS * MULT, FALLOFF_RANGE = 0.615;
const PIXEL_U = 2 * Math.tan((90 * PI / 180) / 2) / 1920; // 90° across 1920 pixels
const PIXEL_TOO_CLOSE = 1.3, POWER = 2.2, SECTORS = 32;

// ---- geometry ----------------------------------------------------------------------------
// Segments {a: [x, z], b: [x, z], thin} in the camera frame.
function hitSeg(p, d, sg) { // ray p + t d against segment: t or Infinity
  const e = [sg.b[0] - sg.a[0], sg.b[1] - sg.a[1]];
  const den = d[0] * e[1] - d[1] * e[0];
  if (Math.abs(den) < 1e-12) return Infinity;
  const w = [sg.a[0] - p[0], sg.a[1] - p[1]];
  const t = (w[0] * e[1] - w[1] * e[0]) / den;
  const s = (w[0] * d[1] - w[1] * d[0]) / den;
  return (t > 1e-6 && s >= 0 && s <= 1) ? t : Infinity;
}
function castFrom(segs, p, d) { let best = Infinity; for (const sg of segs) best = Math.min(best, hitSeg(p, d, sg)); return best; }
function cast(segs, u) { // the eye ray through screen u: {z, seg} of the nearest hit
  let best = null;
  for (const sg of segs) { const t = hitSeg([0, 0], [u, 1], sg); if (t < Infinity && (!best || t < best.z)) best = { z: t, seg: sg }; }
  return best;
}
const sub = (a, b) => [a[0] - b[0], a[1] - b[1]];
const add = (a, b) => [a[0] + b[0], a[1] + b[1]];
const mul = (a, s) => [a[0] * s, a[1] * s];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1];
const len = a => Math.hypot(a[0], a[1]);
const norm = a => mul(a, 1 / len(a));

// The slice integrand GTAO integrates: cos(θ − n)⁺ |sin θ|, θ from the view vector, signed
// towards +x. Integrated numerically over [a, b].
function integrand(theta, n) { return Math.max(Math.cos(theta - n), 0) * Math.abs(Math.sin(theta)); }
function integrate(a, b, n, k = 64) {
  if (b <= a) return 0;
  let s = 0, h = (b - a) / k;
  for (let i = 0; i < k; i++) s += integrand(a + (i + 0.5) * h, n);
  return s * h;
}
// Signed angle of direction d from the view vector v, positive towards +x.
function signedAngle(d, v) {
  const c = Math.max(-1, Math.min(1, dot(norm(d), v)));
  const s = (v[0] * d[1] - v[1] * d[0]) >= 0 ? 1 : -1;
  return s * Math.acos(c);
}

// ---- one pixel ---------------------------------------------------------------------------
// pixel: {u, normal (camera frame, pointing out of the surface)}; method: see below.
function slice(segs, pixel, method, noise) {
  const hit = cast(segs, pixel.u);
  const z = hit.z;
  const P0 = [pixel.u * z, z];
  const P = mul(P0, 0.99920);
  const v = norm(mul(P, -1));
  const nrm = pixel.normal;
  const n = signedAngle(nrm, v); // the normal's angle from the view vector
  const radiusU = EFFECT / z;
  const radiusPx = radiusU / PIXEL_U;
  const minS = PIXEL_TOO_CLOSE / radiusPx;
  const fMul = -1 / (FALLOFF_RANGE * EFFECT), fAdd = EFFECT * (1 - FALLOFF_RANGE) / (FALLOFF_RANGE * EFFECT) + 1;
  const steps = method.steps ?? 3;
  const stretch = 1 + (method.thin ?? 0);

  // the samples of each side, near to far
  const sides = [+1, -1].map(side => {
    const out = [];
    for (let j = 0; j < steps; j++) {
      const stepNoise = (noise + j * 3 * 0.6180339887) % 1;
      let s = (j + stepNoise) / steps;
      s = s * s + minS;
      const offPx = Math.round(s * radiusPx);
      const u = pixel.u + side * offPx * PIXEL_U;
      const h = cast(segs, u);
      if (!h) { out.push(null); continue; }
      out.push({ S: [u * h.z, h.z], seg: h.seg });
    }
    return out;
  });

  if (method.kind === 'gtao' || method.kind === 'decay') {
    // horizons as cosines from v; side +1 → horizon0 (positive angles), -1 → horizon1
    const hz = sides.map((samples, i) => {
      const low = Math.cos(i === 0 ? n + HALF : n - HALF);
      let h = low;
      for (const smp of samples) {
        let c = low, full = false;
        if (smp) {
          const d = sub(smp.S, P);
          const dist = len(d);
          const reach = Math.hypot(d[0], d[1] * stretch); // z stretched (XeGTAO's thin compensation)
          const w = Math.min(1, Math.max(0, reach * fMul + fAdd));
          full = w >= 1;
          if (method.skipThin && smp.seg.thin) c = low;
          else c = low + (dot(d, v) / dist - low) * w;
        }
        // Jimenez's decay: a lower sample pulls the horizon down; with `fullOnly`, only a sample
        // inside the falloff's full range does (a faded sample is not taken for a gap)
        if (method.kind === 'decay' && c < h && (!method.fullOnly || full)) h = h + (c - h) * method.blend;
        else h = Math.max(h, c);
      }
      return h;
    });
    let h1 = Math.acos(Math.max(-1, Math.min(1, hz[0])));
    let h0 = -Math.acos(Math.max(-1, Math.min(1, hz[1])));
    h0 = n + Math.max(-HALF, Math.min(HALF, h0 - n));
    h1 = n + Math.max(-HALF, Math.min(HALF, h1 - n));
    return integrate(h0, h1, n) / integrate(n - HALF, n + HALF, n);
  }

  const weightOf = dist => Math.min(1, Math.max(0, dist * fMul + fAdd));
  // A cosine from v lerped towards a side's low horizon by the falloff, as GTAO does, as an angle.
  const fadedAngle = (d, i) => {
    const low = Math.cos(i === 0 ? n + HALF : n - HALF);
    const c = low + (dot(norm(d), v) - low) * weightOf(len(d));
    const a = Math.acos(Math.max(-1, Math.min(1, c)));
    return i === 0 ? a : -a;
  };

  if (method.kind === 'hybrid') {
    // GTAO's horizons from the solid samples; each thin sample marks only the sectors between
    // its front and its back (its own thickness), faded by the same falloff; the visible part is
    // the arc between the horizons minus the thin sectors inside it.
    const hz = [n + HALF, n - HALF];
    const thinRuns = [];
    for (let i = 0; i < 2; i++) {
      let h = i === 0 ? n + HALF : n - HALF; // as an angle: the arc's end on this side
      for (const smp of sides[i]) {
        if (!smp) continue;
        const d = sub(smp.S, P);
        if (!smp.seg.thin) {
          const a = fadedAngle(d, i);
          h = i === 0 ? Math.min(h, a) : Math.max(h, a);
        } else {
          const w = weightOf(len(d));
          if (w <= 0) continue;
          const back = sub(add(smp.S, mul(norm(smp.S), method.thin_t)), P);
          const a = signedAngle(d, v), b = signedAngle(back, v);
          // fade: the run shrinks to nothing with the weight (keeps its front, loses its width)
          const lo2 = Math.min(a, b), hi2 = Math.max(a, b);
          thinRuns.push(i === 0 ? [lo2, lo2 + (hi2 - lo2) * w] : [hi2 - (hi2 - lo2) * w, hi2]);
        }
      }
      hz[i] = h;
    }
    const h1 = Math.max(n - HALF, Math.min(n + HALF, hz[0])), h0 = Math.max(n - HALF, Math.min(n + HALF, hz[1]));
    // visible = [h0, h1] minus the union of thin runs; integrate on a fine grid
    const K = 720; let vis = 0;
    for (let k = 0; k < K; k++) {
      const th = n - HALF + (k + 0.5) * PI / K;
      if (th < h0 || th > h1) continue;
      if (thinRuns.some(([a, b]) => th >= a && th <= b)) continue;
      vis += integrand(th, n);
    }
    return vis * (PI / K) / integrate(n - HALF, n + HALF, n);
  }

  if (method.kind === 'bitmask') {
    // sector k covers [n - π/2 + kπ/32, ...]
    let mask = 0n;
    for (let i = 0; i < 2; i++) {
      for (const smp of sides[i]) {
        if (!smp) continue;
        const d = sub(smp.S, P);
        const dist = len(d);
        if (dist > EFFECT) continue; // the paper: samples beyond the radius ignored
        if (method.falloff && weightOf(dist) <= 0) continue;
        const t = typeof method.thickness === 'function' ? method.thickness(smp.seg) : method.thickness;
        const back = sub(add(smp.S, mul(norm(smp.S), Math.min(t, 1e4))), P);
        let a = signedAngle(d, v), b = signedAngle(back, v);
        if (method.falloff) {
          if (t >= 1e4) a = fadedAngle(d, i);
          else { const w = weightOf(dist); b = a + (b - a) * w; }
        }
        // keep the arc on this side: a sample on side +1 has positive angles
        let lo2, hi2;
        if (i === 0) { lo2 = a; hi2 = (t >= 1e4 || b < a) ? n + HALF : b; }
        else { hi2 = a; lo2 = (t >= 1e4 || b > a) ? n - HALF : b; }
        const fa = (lo2 - (n - HALF)) / PI, fb = (hi2 - (n - HALF)) / PI;
        const k0 = Math.max(0, Math.min(SECTORS, Math.floor(fa * SECTORS)));
        const k1 = Math.max(0, Math.min(SECTORS, Math.ceil(fb * SECTORS)));
        for (let k = k0; k < k1; k++) mask |= 1n << BigInt(k);
      }
    }
    let vis = 0, all = 0;
    for (let k = 0; k < SECTORS; k++) {
      const a = n - HALF + k * PI / SECTORS, b = a + PI / SECTORS;
      const w = integrate(a, b, n, 8);
      all += w;
      if (!((mask >> BigInt(k)) & 1n)) vis += w;
    }
    return vis / all;
  }

  if (method.kind === 'reference') {
    // rays in the slice, binary occlusion within the effect radius (no falloff)
    let vis = 0, all = 0;
    const K = 2000;
    for (let i = 0; i < K; i++) {
      const th = n - HALF + (i + 0.5) * PI / K;
      const w = integrand(th, n);
      // direction at angle th from v, positive towards +x
      const c = Math.cos(th), s = Math.sin(th);
      // rotate v by th: positive towards +x
      const perp = [-v[1], v[0]]; // v turned a quarter towards +x
      const d = add(mul(v, c), mul(perp, s));
      const tHit = castFrom(segs, add(P, mul(nrm, 1e-3)), d);
      all += w;
      if (method.falloff) vis += w * (1 - (tHit < Infinity ? weightOf(tHit) : 0));
      else if (!(tHit < EFFECT)) vis += w;
    }
    return vis / all;
  }
}

function ao(segs, pixel, method, samples = 64) {
  let s = 0;
  for (let i = 0; i < samples; i++) s += Math.pow(slice(segs, pixel, method, (i + 0.5) / samples), POWER);
  return s / samples;
}

// ---- scenes ------------------------------------------------------------------------------
// Rotate a world 2-D scene into the camera frame: camera at `eye`, looking at `target`.
function cameraFrame(eye, target) {
  const f = norm(sub(target, eye));
  const r = [f[1], -f[0]]; // lateral axis
  return {
    point: p => { const d = sub(p, eye); return [dot(d, r), dot(d, f)]; },
    dir: d => [dot(d, r), dot(d, f)],
  };
}
// Scene A: the railing. A wall along world x at y = 0 (out of it +y), square bars 3 cm wide every
// 12 cm at 0.8 m before it (thin); the camera in the street `dist` from the wall, looking at a
// wall point seen through the middle of a gap, `angle` from the wall's normal.
function railingScene(dist, angleDeg, withBars = true) {
  const a = angleDeg * PI / 180;
  const eye = [-dist * Math.tan(a), dist];
  const k = 0.8 / dist;
  const target = [-eye[0] * k / (1 - k), 0]; // its eye ray crosses the bars' line at x = 0, a gap's middle
  const cf = cameraFrame(eye, target);
  const segs = [];
  const seg = (p, q, thin) => segs.push({ a: cf.point(p), b: cf.point(q), thin });
  seg([-40, 0], [40, 0], false);
  if (withBars) for (let j = -60; j <= 60; j++) {
    const cx = 0.06 + j * 0.12, h = 0.015;
    seg([cx - h, 0.8 - h], [cx + h, 0.8 - h], true);
    seg([cx + h, 0.8 - h], [cx + h, 0.8 + h], true);
    seg([cx + h, 0.8 + h], [cx - h, 0.8 + h], true);
    seg([cx - h, 0.8 + h], [cx - h, 0.8 - h], true);
  }
  return { segs, pixel: { u: 0, normal: norm(cf.dir([0, 1])) } };
}

// Scene B: the hall's corner, in the slice through the eye and a floor pixel near a wall (screen
// x): the floor seen face on at view depth L, the wall along the view axis at x = -halfWidth,
// the pixel `d` from the corner.
function cornerScene(L, halfWidth, d) {
  const segs = [
    { a: [-halfWidth, L], b: [50, L], thin: false },
    { a: [-halfWidth, 0.05], b: [-halfWidth, L], thin: false },
  ];
  return { segs, pixel: { u: (-halfWidth + d) / L, normal: [0, -1] } };
}

// ---- runs --------------------------------------------------------------------------------
const methods = [
  ['reference: rays in the slice, GTAO falloff', { kind: 'reference', falloff: true }],
  ['reference: rays in the slice, hard radius', { kind: 'reference' }],
  ['GTAO as built (3 steps)', { kind: 'gtao' }],
  ['GTAO, r.ao.thin 1.5', { kind: 'gtao', thin: 1.5 }],
  ['GTAO, horizon decay 0.1', { kind: 'decay', blend: 0.1 }],
  ['GTAO, horizon decay 0.3', { kind: 'decay', blend: 0.3 }],
  ['GTAO, horizon decay 0.3, full-weight samples only', { kind: 'decay', blend: 0.3, fullOnly: true }],
  ['GTAO, horizon decay 0.6, full-weight samples only', { kind: 'decay', blend: 0.6, fullOnly: true }],
  ['GTAO, horizon decay 0.6, full-weight samples only, 8 steps', { kind: 'decay', blend: 0.6, fullOnly: true, steps: 8 }],
  ['GTAO as built, 8 steps', { kind: 'gtao', steps: 8 }],
  ['A: GTAO, thin samples left out', { kind: 'gtao', skipThin: true }],
  ['B: GTAO horizons + thin samples own sectors (0.03 m), 3 steps', { kind: 'hybrid', thin_t: 0.03, steps: 3 }],
  ['C: bitmask+falloff, per surface (bars 0.03, walls inf), 3 steps', { kind: 'bitmask', falloff: true, thickness: b => (b.thin ? 0.03 : 1e9), steps: 3 }],
  ['C, 8 steps', { kind: 'bitmask', falloff: true, thickness: b => (b.thin ? 0.03 : 1e9), steps: 8 }],
  ['C, bars 0.10, 3 steps', { kind: 'bitmask', falloff: true, thickness: b => (b.thin ? 0.10 : 1e9), steps: 3 }],
];
for (const t of [0.05, 0.1, 0.25, 0.5, 1.0, 1e9]) for (const st of [3, 6, 12, 24])
  methods.push([`D: paper-style bitmask, t ${t > 1e4 ? 'inf' : t}, ${st} steps`, { kind: 'bitmask', thickness: t, steps: st }]);

const scenes = [
  ['bars, 3 m from the wall, 50°', railingScene(3, 50)],
  ['bars, 6 m from the wall, 30°', railingScene(6, 30)],
  ['no bars (control), 3 m, 50°', railingScene(3, 50, false)],
  ['hall corner, floor 3.5 m, 0.1 m from the wall', cornerScene(3.5, 0.6, 0.1)],
  ['hall corner, floor 3.5 m, 0.3 m from the wall', cornerScene(3.5, 0.6, 0.3)],
  ['hall corner, floor 6 m, 0.2 m from the wall', cornerScene(6, 0.6, 0.2)],
];

const header = ['method', ...scenes.map(s => s[0])];
const rows = methods.map(([name, m]) => [name, ...scenes.map(([, sc]) => ao(sc.segs, sc.pixel, m).toFixed(3))]);
console.log(header.join(' | '));
for (const r of rows) console.log(r.join(' | '));
