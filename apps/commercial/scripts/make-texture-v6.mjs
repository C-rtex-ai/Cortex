/**
 * Generates the film grain plate for the V6 commercial.
 *
 * A single 512x512 tile of neutral monochrome noise, written as a real PNG with
 * no dependencies (zlib is in Node's standard library). The tile is seamless by
 * construction -- it is only ever used scaled up and offset, never tiled by the
 * renderer -- and neutral grey, because it is composited with `overlay`, where
 * 128 is the no-op value.
 *
 * The noise is seeded, so re-running this script reproduces the exact same
 * plate and the render stays deterministic.
 *
 *   node scripts/make-texture-v6.mjs
 */
import { deflateSync } from "node:zlib";
import { writeFileSync, mkdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const OUT = path.join(HERE, "..", "public", "img", "grain-v6.png");

const SIZE = 512;
/** Peak deviation from mid grey. Kept modest so the grain reads as film. */
const AMPLITUDE = 46;

/** mulberry32 -- small, fast, and fully reproducible. */
const mulberry32 = (a) => () => {
  a |= 0;
  a = (a + 0x6d2b79f5) | 0;
  let t = Math.imul(a ^ (a >>> 15), 1 | a);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

const rand = mulberry32(0x5eed_1234);

// --- build the raw RGBA scanlines (filter byte 0 on every row) --------------
const stride = SIZE * 4 + 1;
const raw = Buffer.alloc(stride * SIZE);
for (let y = 0; y < SIZE; y++) {
  const row = y * stride;
  raw[row] = 0; // no filtering: the noise is unpredictable anyway
  for (let x = 0; x < SIZE; x++) {
    const i = row + 1 + x * 4;
    // Two samples averaged: slightly softer than single-pixel hash noise, which
    // would alias into a harsh digital look when scaled up by the renderer.
    const v = 128 + ((rand() + rand()) - 1) * AMPLITUDE;
    const g = Math.max(0, Math.min(255, Math.round(v)));
    raw[i] = g;
    raw[i + 1] = g;
    raw[i + 2] = g;
    raw[i + 3] = 255;
  }
}

// --- minimal PNG writer ------------------------------------------------------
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

const chunk = (type, data) => {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body), 0);
  return Buffer.concat([len, body, crc]);
};

const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(SIZE, 0);
ihdr.writeUInt32BE(SIZE, 4);
ihdr[8] = 8; // bit depth
ihdr[9] = 6; // RGBA
ihdr[10] = 0; // deflate
ihdr[11] = 0; // adaptive filtering
ihdr[12] = 0; // no interlace

const png = Buffer.concat([
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
  chunk("IHDR", ihdr),
  chunk("IDAT", deflateSync(raw, { level: 9 })),
  chunk("IEND", Buffer.alloc(0)),
]);

mkdirSync(path.dirname(OUT), { recursive: true });
writeFileSync(OUT, png);
console.log(`grain  public/img/grain-v6.png  ${SIZE}x${SIZE}  ${png.length} bytes`);
