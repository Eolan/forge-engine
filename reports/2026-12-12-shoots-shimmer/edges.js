// What the flickering pixels are: node edges.js "x,y,w,h" A.png B.png
// Of the region's pixels that differ by more than 2 levels between A and B: the share that sit
// on a leaf-and-sky edge (a 3 x 3 neighbourhood in A holding both a bluish or pale pixel and a
// green one), on a light-and-dark edge among leaves (luma range over 3 x 3 above 40 levels),
// and the rest; and the share of ALL the region's pixels in each class, for the rate per class.
const fs = require('fs'), zlib = require('zlib');
function png(path) {
  const b = fs.readFileSync(path);
  let p = 8, w = 0, h = 0, ct = 0, parts = [];
  while (p < b.length) {
    const n = b.readUInt32BE(p), t = b.toString('latin1', p + 4, p + 8);
    if (t === 'IHDR') { w = b.readUInt32BE(p + 8); h = b.readUInt32BE(p + 12); ct = b[p + 17]; }
    if (t === 'IDAT') parts.push(b.subarray(p + 8, p + 8 + n));
    p += 12 + n;
  }
  const bpp = ct === 6 ? 4 : 3, raw = zlib.inflateSync(Buffer.concat(parts)), stride = w * bpp;
  const out = Buffer.alloc(h * stride);
  for (let y = 0; y < h; y++) {
    const f = raw[y * (stride + 1)], src = y * (stride + 1) + 1, dst = y * stride;
    for (let x = 0; x < stride; x++) {
      const a = x >= bpp ? out[dst + x - bpp] : 0, u = y ? out[dst + x - stride] : 0, c = x >= bpp && y ? out[dst + x - stride - bpp] : 0;
      let v = raw[src + x];
      if (f === 1) v += a; else if (f === 2) v += u; else if (f === 3) v += (a + u) >> 1;
      else if (f === 4) { const q = a + u - c, pa = Math.abs(q - a), pb = Math.abs(q - u), pc = Math.abs(q - c); v += pa <= pb && pa <= pc ? a : pb <= pc ? u : c; }
      out[dst + x] = v & 255;
    }
  }
  return { w, h, bpp, px: out };
}
const [x0, y0, rw, rh] = process.argv[2].split(',').map(Number);
const A = png(process.argv[3]), B = png(process.argv[4]);
const at = (im, x, y) => { const i = (y * im.w + x) * im.bpp; return [im.px[i], im.px[i + 1], im.px[i + 2]]; };
const count = { sky: [0, 0], shade: [0, 0], flat: [0, 0] };
for (let y = y0 + 1; y < y0 + rh - 1; y++) for (let x = x0 + 1; x < x0 + rw - 1; x++) {
  let sky = false, green = false, lo = 255, hi = 0;
  for (let j = -1; j <= 1; j++) for (let i = -1; i <= 1; i++) {
    const [r, g, b] = at(A, x + i, y + j), l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if (b >= g - 2 && l > 60) sky = true; else green = true;
    lo = Math.min(lo, l); hi = Math.max(hi, l);
  }
  const kind = sky && green ? 'sky' : hi - lo > 40 ? 'shade' : 'flat';
  const a = at(A, x, y), b = at(B, x, y);
  const differs = Math.max(Math.abs(a[0] - b[0]), Math.abs(a[1] - b[1]), Math.abs(a[2] - b[2])) > 2;
  count[kind][0]++; if (differs) count[kind][1]++;
}
const all = count.sky[0] + count.shade[0] + count.flat[0], bad = count.sky[1] + count.shade[1] + count.flat[1];
const line = Object.entries(count).map(([k, [n, d]]) => `${k}: ${(100 * n / all).toFixed(1)} % of the region, ${(100 * d / Math.max(bad, 1)).toFixed(0)} % of the flicker, ${(100 * d / Math.max(n, 1)).toFixed(1)} % of its pixels flicker`).join(' | ');
console.log(`${(100 * bad / all).toFixed(2)} % flicker | ${line}`);
