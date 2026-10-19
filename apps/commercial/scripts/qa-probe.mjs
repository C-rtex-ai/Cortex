// QA probe: objective structure measurements from a rendered frame.
//
// Usage:
//   node scripts/qa-probe.mjs <frame.png> [--rows 60,400] [--cols 540] [--points 391,754]
//
// Rows and columns report the segments brighter than the background
// (silhouette); points report single-pixel luminance.
import { decodePng, luminanceAt } from "./lib/png.mjs";

const THRESHOLD = 24; // the void (#0D0F0E) measures ~13.6

const args = process.argv.slice(2);
const file = args.shift();
if (!file) {
  console.error(
    "usage: node scripts/qa-probe.mjs <frame.png> [--rows a,b] [--cols c,d] [--points x,y]",
  );
  process.exit(1);
}

const img = decodePng(file);

const readFlag = (name) => {
  const index = args.indexOf(name);
  if (index === -1) {
    return [];
  }
  const raw = args[index + 1] ?? "";
  return raw
    .split(",")
    .map(Number)
    .filter((n) => Number.isFinite(n));
};

const rows = readFlag("--rows");
const cols = readFlag("--cols");
const points = readFlag("--points");

const scan = (fixed, axis) => {
  const length = axis === "row" ? img.width : img.height;
  const found = [];
  let start = null;
  let maxValue = 0;
  let maxAt = -1;
  for (let i = 0; i < length; i++) {
    const value =
      axis === "row" ? luminanceAt(img, i, fixed) : luminanceAt(img, fixed, i);
    if (value > maxValue) {
      maxValue = value;
      maxAt = i;
    }
    const lit = value > THRESHOLD;
    if (lit && start === null) {
      start = i;
    }
    if (!lit && start !== null) {
      found.push([start, i - 1]);
      start = null;
    }
  }
  if (start !== null) {
    found.push([start, length - 1]);
  }
  const text = found.map(([a, b]) => `${a}-${b}(${b - a + 1})`).join(" ");
  return `max=${maxValue.toFixed(0)}@${maxAt}  segs: ${text}`;
};

console.log(`${file}  ${img.width}x${img.height}  channels=${img.channels}`);
for (const y of rows) {
  console.log(`row ${String(y).padStart(4)}  ${scan(y, "row")}`);
}
for (const x of cols) {
  console.log(`col ${String(x).padStart(4)}  ${scan(x, "col")}`);
}
for (const point of points) {
  const x = Math.floor(point / 1920);
  const y = point % 1920;
  console.log(
    `point ${String(x).padStart(4)},${String(y).padStart(4)}  lum=${luminanceAt(
      img,
      x,
      y,
    ).toFixed(1)}`,
  );
}
