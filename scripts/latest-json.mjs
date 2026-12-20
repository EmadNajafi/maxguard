// Writes the update feeds the app reads from
// https://github.com/EmadNajafi/maxguard/releases/latest/download/
// Upload both to EVERY release, together with the installer and the APK: the
// app only looks at the latest release.
//
//   node scripts/latest-json.mjs <installer.exe> [notes-file] > latest.json
//   node scripts/latest-json.mjs <app.apk> [notes-file] > latest-android.json
//
// Each file needs its <file>.sig next to it. The installer gets one when built
// with TAURI_SIGNING_PRIVATE_KEY set, the APK from `npx tauri signer sign`.
import fs from "node:fs";
import path from "node:path";

const [exe, notesFile] = process.argv.slice(2);
if (!exe) {
  console.error("usage: node scripts/latest-json.mjs <installer.exe|app.apk> [notes-file]");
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
    [exe.endsWith(".apk") ? "android-aarch64" : "windows-x86_64"]: {
      signature: fs.readFileSync(exe + ".sig", "utf8").trim(),
      url: `https://github.com/EmadNajafi/maxguard/releases/download/v${version}/${name}`,
    },
  },
};
process.stdout.write(JSON.stringify(feed, null, 2) + "\n");
