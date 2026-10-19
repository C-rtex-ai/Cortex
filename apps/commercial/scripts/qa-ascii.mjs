// QA helper: decode small PNG frames and print them as ASCII, so the rendered
// composition can be inspected as text (framing, silhouette, symmetry, gaps).
// Usage: node scripts/qa-ascii.mjs out/qa/proof-001.png out/qa/proof-040.png
import fs from "node:fs";
import zlib from "node:zlib";

const RAMP = " .:-=+*#%@";

const decodePng = (file) => {
  const buf = fs.readFileSync(file);
  let pos = 8;
  let width = 0;
  let height = 0;
  let bitDepth = 0;
  let colorType = 0;
  const idat = [];
  while (pos < buf.length) {
    const length = buf.readUInt32BE(pos);
    const type = buf.toString("ascii", pos + 4, pos + 8);
    const data = buf.subarray(pos + 8, pos + 8 + length);
    if (type === "IHDR") {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      bitDepth = data[8];
      colorType = data[9];
    } else if (type === "IDAT") {
      idat.push(data);
    } else if (type === "IEND") {
      break;
    }
    pos += 12 + length;
  }
  if (bitDepth !== 8) {
    throw new Error(`unsupported bit depth ${bitDepth}`);
  }
  const channels = colorType === 0 ? 1 : colorType === 2 ? 3 : 4;
  const raw = zlib.inflateSync(Buffer.concat(idat));
  const stride = width * channels;
  const out = Buffer.alloc(height * stride);
  let offset = 0;
  for (let y = 0; y < height; y++) {
    const filter = raw[offset++];
    const line = raw.subarray(offset, offset + stride);
    offset += stride;
    const target = out.subarray(y * stride, (y + 1) * stride);
    const prev = y > 0 ? out.subarray((y - 1) * stride, y * stride) : null;
    for (let x = 0; x < stride; x++) {
      const a = x >= channels ? target[x - channels] : 0;
      const b = prev ? prev[x] : 0;
      const c = prev && x >= channels ? prev[x - channels] : 0;
      let value = line[x];
      switch (filter) {
        case 0:
          break;
        case 1:
          value += a;
          break;
        case 2:
          value += b;
          break;
        case 3:
          value += (a + b) >> 1;
          break;
        case 4: {
          const p = a + b - c;
          const pa = Math.abs(p - a);
          const pb = Math.abs(p - b);
          const pc = Math.abs(p - c);
          value += pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
          break;
        }
        default:
          throw new Error(`unknown filter ${filter}`);
      }
      target[x] = value & 0xff;
    }
  }
  return { width, height, channels, data: out };
};

const luminance = (img, x, y) => {
  const i = (y * img.width + x) * img.channels;
  if (img.channels <= 1) {
    return img.data[i];
  }
  return (
    0.2126 * img.data[i] + 0.7152 * img.data[i + 1] + 0.0722 * img.data[i + 2]
  );
};

const files = process.argv.slice(2);
for (const file of files) {
  const img = decodePng(file);
  let max = 0;
  for (let y = 0; y < img.height; y++) {
    for (let x = 0; x < img.width; x++) {
      max = Math.max(max, luminance(img, x, y));
    }
  }
  console.log(
    `\n=== ${file}  ${img.width}x${img.height}  max=${max.toFixed(1)} ===`,
  );
  for (let y = 0; y < img.height; y++) {
    let line = "";
    for (let x = 0; x < img.width; x++) {
      const value = luminance(img, x, y);
      const idx = Math.round((value / Math.max(1, max)) * (RAMP.length - 1));
      line += RAMP[idx];
    }
    console.log(line);
  }
}
