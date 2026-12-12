// Crops of several captures side by side, one PNG: node strip.js OUT "x,y,w,h" ZOOM FILE...
// (8-bit PNGs; a 4-pixel white gap between the crops; nearest-neighbour zoom.)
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
const crcTable = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
const crc = buf => { let c = 0xffffffff; for (const v of buf) c = crcTable[(c ^ v) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
function chunk(type, body) {
  const head = Buffer.alloc(8); head.writeUInt32BE(body.length, 0); head.write(type, 4, 'latin1');
  const tail = Buffer.alloc(4); tail.writeUInt32BE(crc(Buffer.concat([head.subarray(4), body])), 0);
  return Buffer.concat([head, body, tail]);
}
const [out, region, zoomArg, ...files] = process.argv.slice(2);
const [x0, y0, rw, rh] = region.split(',').map(Number), zoom = Number(zoomArg), gap = 4;
const W = files.length * rw * zoom + (files.length - 1) * gap, H = rh * zoom;
const rows = Buffer.alloc(H * (W * 3 + 1), 255);
files.forEach((file, k) => {
  const im = png(file), left = k * (rw * zoom + gap);
  for (let y = 0; y < H; y++) for (let x = 0; x < rw * zoom; x++) {
    const i = ((y0 + Math.floor(y / zoom)) * im.w + x0 + Math.floor(x / zoom)) * im.bpp, o = y * (W * 3 + 1) + 1 + (left + x) * 3;
    rows[o] = im.px[i]; rows[o + 1] = im.px[i + 1]; rows[o + 2] = im.px[i + 2];
  }
});
for (let y = 0; y < H; y++) rows[y * (W * 3 + 1)] = 0;
const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(W, 0); ihdr.writeUInt32BE(H, 4); ihdr[8] = 8; ihdr[9] = 2;
fs.writeFileSync(out, Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', zlib.deflateSync(rows, { level: 9 })), chunk('IEND', Buffer.alloc(0))]));
console.log(out, W + 'x' + H);
