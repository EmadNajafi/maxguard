// Turns Natural Earth land polygons into a dot grid for the map.
// Usage: node scripts/gen-land.mjs <land.geojson> <out.json>
import fs from "node:fs";
const [, , src, out] = process.argv;
const geo = JSON.parse(fs.readFileSync(src, "utf8"));
const STEP = 2.5, TOP = 80, BOTTOM = -58;
const polys = [];
for (const f of geo.features) {
  const g = f.geometry;
  if (g.type === "Polygon") polys.push(g.coordinates);
  else if (g.type === "MultiPolygon") polys.push(...g.coordinates);
}
function inRing(x, y, ring) {
  let inside = false;
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const [xi, yi] = ring[i], [xj, yj] = ring[j];
    if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}
const inPoly = (x, y, p) => inRing(x, y, p[0]) && !p.slice(1).some((h) => inRing(x, y, h));
const cols = Math.round(360 / STEP), rows = Math.round((TOP - BOTTOM) / STEP);
const dots = [];
for (let r = 0; r < rows; r++)
  for (let c = 0; c < cols; c++) {
    const lon = -180 + (c + 0.5) * STEP, lat = TOP - (r + 0.5) * STEP;
    if (polys.some((p) => inPoly(lon, lat, p))) dots.push([c, r]);
  }
fs.writeFileSync(out, JSON.stringify({ step: STEP, top: TOP, bottom: BOTTOM, cols, rows, dots }));
console.log(`${dots.length} dots, ${cols}x${rows}`);
