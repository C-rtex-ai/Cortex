/**
 * Builds a contact sheet from a list of PNG frames.
 *
 *   node scripts/contact-sheet.mjs out/v6/sheet1.png 5 4 out/v6/sel1/f-0000.png ...
 *
 * Remotion ships a deliberately minimal ffmpeg build on this machine -- it has
 * no `tile` filter (and no `silenceremove`, which is why script
 * prepare-v6-audio.mjs seeks instead). Rather than reach for a system ffmpeg
 * that is not installed, the sheet is composed here directly: PNGs are decoded
 * with zlib, the scanline filters are unrolled, and the grid is re-encoded with
 * the same writer the grain plate uses.
 *
 * Inputs may be any mix of RGB or RGBA, 8-bit, non-interlaced PNG -- which
 * covers everything ffmpeg and this project's own encoder produce.
 */
import { inflateSync, deflateSync } from "node:zlib";
import { readFileSync, writeFileSync } from "node:fs";

// --- decode --------------------------------------------------------------------

const CRC_TABLE = (() => {
  const t = new Int32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c;
  }
  return t;
})();

const crc32 = (buf) => {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
};

const paeth = (a, b, c) => {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  if (pa <= pb && pa <= pc) return a;
  if (pb <= pc) return b;
  return c;
};

const decode = (file) => {
  const buf = readFileSync(file);
  let off = 8;
  let w = 0;
  let h = 0;
  let bitDepth = 8;
  let colorType = 6;
  const idat = [];
  while (off < buf.length) {
    const len = buf.readUInt32BE(off);
    const type = buf.toString("ascii", off + 4, off + 8);
    const data = buf.subarray(off + 8, off + 8 + len);
    if (type === "IHDR") {
      w = data.readUInt32BE(0);
      h = data.readUInt32BE(4);
      bitDepth = data[8];
      colorType = data[9];
      if (data[12] !== 0) throw new Error(`${file}: interlaced PNGs are not supported`);
      if (bitDepth !== 8) throw new Error(`${file}: only 8-bit PNGs are supported`);
    } else if (type === "IDAT") {
      idat.push(data);
    } else if (type === "IEND") {
      break;
    }
    off += 12 + len;
  }
  const bpp = colorType === 6 ? 4 : 3;
  const raw = inflateSync(Buffer.concat(idat));
  const stride = w * bpp;
  const out = Buffer.alloc(stride * h);
  for (let y = 0; y < h; y++) {
    const filter = raw[y * (stride + 1)];
    const src = y * (stride + 1) + 1;
    const dst = y * stride;
    for (let x = 0; x < stride; x++) {
      const v = raw[src + x];
      const a = x >= bpp ? out[dst + x - bpp] : 0;
      const b = y > 0 ? out[dst - stride + x] : 0;
      const c = x >= bpp && y > 0 ? out[dst - stride + x - bpp] : 0;
      let val;
      switch (filter) {
        case 0: val = v; break;
        case 1: val = v + a; break;
        case 2: val = v + b; break;
        case 3: val = v + ((a + b) >> 1); break;
        case 4: val = v + paeth(a, b, c); break;
        default: throw new Error(`${file}: unknown PNG filter ${filter}`);
      }
      out[dst + x] = val & 0xff;
    }
  }
  // Normalise to RGB.
  const rgb = Buffer.alloc(w * h * 3);
  for (let i = 0; i < w * h; i++) {
    rgb[i * 3] = out[i * bpp];
    rgb[i * 3 + 1] = out[i * bpp + 1];
    rgb[i * 3 + 2] = out[i * bpp + 2];
  }
  return { w, h, rgb };
};

// --- encode --------------------------------------------------------------------

const chunk = (type, data) => {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body), 0);
  return Buffer.concat([len, body, crc]);
};

const encode = (w, h, rgb) => {
  const stride = w * 3;
  const raw = Buffer.alloc((stride + 1) * h);
  for (let y = 0; y < h; y++) {
    raw[y * (stride + 1)] = 0;
    rgb.copy(raw, y * (stride + 1) + 1, y * stride, y * stride + stride);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 2; // RGB
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw, { level: 6 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
};

// --- grid ----------------------------------------------------------------------

const [out, colsArg, rowsArg, ...files] = process.argv.slice(2);
if (!out || !colsArg || !rowsArg || files.length === 0) {
  console.error("usage: node scripts/contact-sheet.mjs <out.png> <cols> <rows> <a.png> [b.png ...]");
  process.exit(1);
}

const cols = Number(colsArg);
const rows = Number(rowsArg);
const gap = 8;
const bg = [8, 9, 9];

const images = files.map(decode);
const cellW = Math.max(...images.map((i) => i.w));
const cellH = Math.max(...images.map((i) => i.h));
const W = cols * cellW + (cols + 1) * gap;
const H = rows * cellH + (rows + 1) * gap;

const sheet = Buffer.alloc(W * H * 3);
for (let i = 0; i < W * H; i++) {
  sheet[i * 3] = bg[0];
  sheet[i * 3 + 1] = bg[1];
  sheet[i * 3 + 2] = bg[2];
}

images.forEach((img, i) => {
  const cx = gap + (i % cols) * (cellW + gap);
  const cy = gap + Math.floor(i / cols) * (cellH + gap);
  for (let y = 0; y < img.h; y++) {
    const dst = ((cy + y) * W + cx) * 3;
    img.rgb.copy(sheet, dst, y * img.w * 3, y * img.w * 3 + img.w * 3);
  }
});

writeFileSync(out, encode(W, H, sheet));
console.log(`${out}  ${W}x${H}  ${images.length} frames`);
