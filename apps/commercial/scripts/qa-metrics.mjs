// QA metrics: objective checks on a rendered frame of the monolith.
// Usage: node scripts/qa-metrics.mjs <frame.png> [--frame N]
import { decodePng, luminanceAt } from "./lib/png.mjs";

const BACKGROUND = 16;
const STRUCTURE = 24;

const args = process.argv.slice(2);
const file = args.shift();
const img = decodePng(file);

const bbox = () => {
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (let y = 0; y < img.height; y++) {
    for (let x = 0; x < img.width; x++) {
      if (luminanceAt(img, x, y) > STRUCTURE) {
        minX = Math.min(minX, x);
        maxX = Math.max(maxX, x);
        minY = Math.min(minY, y);
        maxY = Math.max(maxY, y);
      }
    }
  }
  return { minX, maxX, minY, maxY };
};

const symmetry = () => {
  let diff = 0;
  let lit = 0;
  const mid = Math.floor(img.width / 2);
  for (let y = 0; y < img.height; y++) {
    for (let x = 0; x < mid; x++) {
      const a = luminanceAt(img, x, y);
      const b = luminanceAt(img, img.width - 1 - x, y);
      diff += Math.abs(a - b);
      if (a > STRUCTURE || b > STRUCTURE) {
        lit += 1;
      }
    }
  }
  return { meanDiff: diff / ((img.width * img.height) / 2), lit };
};

const column = (x) => {
  const segments = [];
  let start = null;
  for (let y = 0; y < img.height; y++) {
    const lit = luminanceAt(img, x, y) > STRUCTURE;
    if (lit && start === null) {
      start = y;
    }
    if (!lit && start !== null) {
      segments.push([start, y - 1]);
      start = null;
    }
  }
  if (start !== null) {
    segments.push([start, img.height - 1]);
  }
  return segments;
};

const row = (y) => {
  const segments = [];
  let start = null;
  for (let x = 0; x < img.width; x++) {
    const lit = luminanceAt(img, x, y) > STRUCTURE;
    if (lit && start === null) {
      start = x;
    }
    if (!lit && start !== null) {
      segments.push([start, x - 1]);
      start = null;
    }
  }
  if (start !== null) {
    segments.push([start, img.width - 1]);
  }
  return segments;
};

const box = bbox();
const sym = symmetry();
const fmt = (segments) =>
  segments.map(([a, b]) => `${a}-${b}(${b - a + 1})`).join(" ");

console.log(`file            ${file}`);
console.log(
  `silhouette      x ${box.minX}-${box.maxX} (w ${box.maxX - box.minX + 1})  y ${box.minY}-${box.maxY} (h ${box.maxY - box.minY + 1})`,
);
console.log(
  `centre x        ${((box.minX + box.maxX) / 2).toFixed(1)} (frame centre ${img.width / 2})`,
);
console.log(
  `mirror diff     ${sym.meanDiff.toFixed(2)} mean luminance delta across the vertical axis`,
);
console.log(`axis column     ${fmt(column(Math.round(img.width / 2)))}`);
for (const y of [300, 700, 1000, 1200, 1400, 1500, 1650]) {
  console.log(`row ${String(y).padStart(4)}        ${fmt(row(y))}`);
}
console.log(
  `background lum  ${luminanceAt(img, 4, 4).toFixed(1)} (void is ~${BACKGROUND})`,
);
