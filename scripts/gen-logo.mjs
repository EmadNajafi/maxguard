// Writes the MaxGuard logo files: a black M on banana yellow.
// Run: node scripts/gen-logo.mjs   then make the icons (see README, "لوگو").
import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const YELLOW = "#FFE135", BLACK = "#17130A";
/** The M in a 512x512 box, centered on 256,256. */
const M = "M112 380V132H198L256 226 314 132H400V380H318V266L256 362 194 266V380Z";

const svg = (body) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">${body}</svg>\n`;
const m = (fill, scale = 1) => scale === 1
  ? `<path fill="${fill}" d="${M}"/>`
  : `<path fill="${fill}" transform="translate(256 256) scale(${scale}) translate(-256 -256)" d="${M}"/>`;
const tile = svg(`<rect width="512" height="512" rx="112" fill="${YELLOW}"/>${m(BLACK)}`);

const files = {
  // The logo. Source of every Windows icon size.
  "assets/maxguard-icon.svg": tile,
  // The same for the app's title bar and the extension's popup.
  "app/public/maxguard.svg": tile,
  "extension/icons/logo.svg": tile,
  // Android cuts the icon to its own shape: it shows the middle two thirds of
  // two full-size layers, so the M is drawn at two thirds of its size.
  "assets/android-icon-bg.svg": svg(`<rect width="512" height="512" fill="${YELLOW}"/>`),
  "assets/android-icon-fg.svg": svg(m(BLACK, 0.67)),
};
for (const [rel, body] of Object.entries(files)) {
  const p = join(root, rel);
  mkdirSync(dirname(p), { recursive: true });
  writeFileSync(p, body);
  console.log("wrote", rel);
}
