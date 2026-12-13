// Writes the MaxGuard logo files (assets/*.svg, app/public/maxguard.svg).
// Run: node scripts/gen-logo.mjs   then: cd app && npx tauri icon ../assets/maxguard-icon.svg
import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const K = "#0A0A0A";
const SIL = "M100 58 L80 52 L52 10 L40 70 L30 84 L38 92 L22 104 L36 110 L24 126 L44 128 L38 146 L60 146 L70 168 L100 182 L130 168 L140 146 L162 146 L156 128 L176 126 L164 110 L178 104 L162 92 L170 84 L160 70 L148 10 L120 52 Z";
const HALF = [
  ["M40 70 L30 84 L38 92 L22 104 L36 110 L58 106 L62 92 L54 80 Z", "#B07A0C"],
  ["M52 10 L40 70 L47 63 L56 24 Z", "#FFD95A"],
  ["M56 24 L47 63 L75 54 Z", "#4A2C06"],
  ["M57 33 L52 57 L68 53 Z", "#7A4A0A"],
  ["M80 52 L75 54 L64 78 L88 76 Z", "#B07A0C"],
  ["M100 58 L86 60 L93 100 L100 106 Z", "#FFD95A"],
  ["M36 110 L24 126 L44 128 L38 146 L60 146 L68 124 L58 108 Z", "#F2BE34"],
  ["M60 146 L70 168 L100 182 L100 170 L80 160 Z", "#7A4A0A"],
  ["M100 104 L88 106 L75 122 L71 140 L84 150 L100 152 Z", "#FFE9A8"],
  ["M88 106 L75 122 L71 140 L77 133 L84 116 Z", "#E3B042"],
  ["M62 94 L90 100 L85 108 L67 105 Z", "#FFF3C4"],
  ["M76 98 L87 100 L83 106 L76 104 Z", "#E08A0C"],
  ["M54 84 L93 91 L91 98 L58 92 Z", K],
  ["M86 124 L100 120 L100 141 L92 139 L86 132 Z", K],
  ["M90 126 L96 124.5 L93.5 129 Z", "#6A6A6A"],
];

function half() {
  const faces = HALF.map(([d, c]) => c === K
    ? `<path d="${d}" fill="${K}" stroke="${K}" stroke-width="1.2" stroke-linejoin="round"/>`
    : `<path d="${d}" fill="${c}"/>`).join("");
  return faces +
    `<ellipse cx="81.5" cy="102.5" rx="1.5" ry="3.2" fill="${K}"/>` +
    `<path d="M100 140 V151 Q91 158 80 150" fill="none" stroke="${K}" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/>` +
    `<path d="M62 94 L90 100 L85 108 L67 105 Z" fill="none" stroke="${K}" stroke-width="2.4" stroke-linejoin="round"/>` +
    `<path d="M30 84 L38 92 M22 104 L36 110 M24 126 L44 128 M38 146 L60 146" stroke="${K}" stroke-width="3" stroke-linecap="round"/>`;
}

/** The dog head in a 200x200 box; `outline` is the black border width. */
export function head(outline = 12) {
  return `<path d="${SIL}" fill="${K}" stroke="${K}" stroke-width="${outline}" stroke-linejoin="round"/>` +
    `<path d="${SIL}" fill="#D9A21C"/>` +
    `<g>${half()}</g><g transform="translate(200,0) scale(-1,1)">${half()}</g>` +
    `<path d="${SIL}" fill="none" stroke="${K}" stroke-width="3.5" stroke-linejoin="round"/>`;
}

function rays() {
  let s = "";
  for (let i = 0; i < 12; i++) {
    const a = i * Math.PI / 6 + Math.PI / 12, p = (t) => `${(100 + 140 * Math.cos(t)).toFixed(1)} ${(100 + 140 * Math.sin(t)).toFixed(1)}`;
    s += `<path d="M100 100 L${p(a - 0.12)} L${p(a + 0.12)} Z" fill="#1E1A10"/>`;
  }
  return s;
}

const svg = (vb, body) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${vb}">${body}</svg>\n`;
const files = {
  // App icon: full-bleed rounded square, used for every Windows icon size.
  "assets/maxguard-icon.svg": svg("0 0 200 200",
    `<defs><clipPath id="c"><rect x="4" y="4" width="192" height="192" rx="44"/></clipPath></defs>` +
    `<rect x="2" y="2" width="196" height="196" rx="46" fill="#141414" stroke="#F5C842" stroke-width="4"/>` +
    `<g clip-path="url(#c)">${rays()}</g><g transform="translate(17,13) scale(0.83)">${head()}</g>`),
  // Emblem on a shield, for the README and the release page.
  "assets/maxguard-shield.svg": svg("0 0 200 210",
    `<path d="M100 22 L184 50 V112 C184 160 148 192 100 208 C52 192 16 160 16 112 V50 Z" fill="${K}" stroke="#F5C842" stroke-width="5" stroke-linejoin="round"/>` +
    `<path d="M100 34 L172 58 V112 C172 152 142 180 100 195 C58 180 28 152 28 112 V58 Z" fill="none" stroke="#7A4A0A" stroke-width="2"/>` +
    `<g transform="translate(14,4) scale(0.86)">${head()}</g>`),
  // Head alone on a transparent background, for the app's title bar.
  "app/public/maxguard.svg": svg("0 0 200 200", `<g transform="translate(0,6)">${head()}</g>`),
};
for (const [rel, body] of Object.entries(files)) {
  const p = join(root, rel);
  mkdirSync(dirname(p), { recursive: true });
  writeFileSync(p, body);
  console.log("wrote", rel);
}
