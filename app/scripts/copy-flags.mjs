// Copies the rectangle country flags (flag-icons, MIT) into the app's public
// folder and the browser extension. Runs before `npm run dev` and `npm run build`.
import { cpSync, existsSync, mkdirSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const app = join(dirname(fileURLToPath(import.meta.url)), "..");
const src = join(app, "node_modules", "flag-icons", "flags", "4x3");
const license = join(app, "node_modules", "flag-icons", "LICENSE");
for (const dest of [join(app, "public", "flags"), join(app, "..", "extension", "flags")]) {
  if (existsSync(dest) && readdirSync(dest).length > 200) continue;
  mkdirSync(dest, { recursive: true });
  cpSync(src, dest, { recursive: true });
  cpSync(license, join(dest, "LICENSE"));
}
