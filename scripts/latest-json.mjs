// Writes latest.json, the update feed the app reads from
// https://github.com/EmadNajafi/maxguard/releases/latest/download/latest.json
// Upload it to each release together with the installer.
//
//   node scripts/latest-json.mjs <installer.exe> [notes-file] > latest.json
//
// The installer must have been built with TAURI_SIGNING_PRIVATE_KEY set, so
// that <installer.exe>.sig exists next to it.
import fs from "node:fs";
import path from "node:path";

const [exe, notesFile] = process.argv.slice(2);
if (!exe) {
  console.error("usage: node scripts/latest-json.mjs <installer.exe> [notes-file]");
  process.exit(1);
}
const conf = JSON.parse(fs.readFileSync(new URL("../app/src-tauri/tauri.conf.json", import.meta.url), "utf8"));
const version = conf.version;
const name = path.basename(exe);
if (!name.includes(`_${version}_`)) {
  console.error(`${name} does not match version ${version} in tauri.conf.json`);
  process.exit(1);
}
const feed = {
  version,
  notes: notesFile ? fs.readFileSync(notesFile, "utf8").trim() : "",
  pub_date: new Date().toISOString(),
  platforms: {
    "windows-x86_64": {
      signature: fs.readFileSync(exe + ".sig", "utf8").trim(),
      url: `https://github.com/EmadNajafi/maxguard/releases/download/v${version}/${name}`,
    },
  },
};
process.stdout.write(JSON.stringify(feed, null, 2) + "\n");
