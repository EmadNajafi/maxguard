// MaxGuard extension: talks to the MaxGuard app through Native Messaging,
// keeps the toolbar badge current, and sets Chrome's proxy when the user
// wants only the browser on the VPN or some sites to skip it.

const HOST = "com.maxguard.app";

let port = null;        // native port to the app's host process
let seq = 0;
const waiting = new Map();
let state = null;       // last state from the app
let reach = "starting"; // "ok" | "no_app" | "no_host" | "starting"
let timer = null;
const popups = new Set();

// ---------- native link ----------

function openPort() {
  if (port) return;
  try {
    port = chrome.runtime.connectNative(HOST);
  } catch (e) {
    port = null;
    setReach("no_host");
    return;
  }
  port.onMessage.addListener((msg) => {
    const w = waiting.get(msg.id);
    if (w) {
      waiting.delete(msg.id);
      w(msg);
    }
  });
  port.onDisconnect.addListener(() => {
    const err = chrome.runtime.lastError?.message || "";
    port = null;
    for (const w of waiting.values()) w({ ok: false, error: "host_gone" });
    waiting.clear();
    // "Specified native messaging host not found": the app isn't installed
    // (or is older than the extension support).
    setReach(/not found|forbidden/i.test(err) ? "no_host" : "no_app");
  });
}

function call(cmd, args = {}) {
  openPort();
  if (!port) return Promise.resolve({ ok: false, error: "no_host" });
  const id = ++seq;
  return new Promise((resolve) => {
    const give = setTimeout(() => {
      if (waiting.delete(id)) resolve({ ok: false, error: "timeout" });
    }, 40000);
    waiting.set(id, (m) => {
      clearTimeout(give);
      resolve(m);
    });
    try {
      port.postMessage({ id, cmd, args });
    } catch {
      waiting.delete(id);
      resolve({ ok: false, error: "host_gone" });
    }
  });
}

async function command(cmd, args) {
  const r = await call(cmd, args);
  if (r.ok) {
    setReach("ok");
    await setState(r.data);
  } else if (r.error === "app_not_running") {
    setReach("no_app");
    await setState(null);
  }
  return r;
}

function setReach(r) {
  if (reach === r) return;
  reach = r;
  if (r !== "ok") setState(null);
  broadcast();
}

// ---------- state, badge, proxy ----------

async function setState(s) {
  state = s;
  await applyProxy();
  paintBadge();
  broadcast();
}

function broadcast() {
  for (const p of popups) {
    try {
      p.postMessage({ type: "state", state, reach });
    } catch {}
  }
}

let iconOff = null;
async function greyIcon() {
  if (iconOff) return iconOff;
  const img = await createImageBitmap(await (await fetch(chrome.runtime.getURL("icons/32.png"))).blob());
  const c = new OffscreenCanvas(32, 32);
  const g = c.getContext("2d");
  g.filter = "grayscale(1) opacity(.55)";
  g.drawImage(img, 0, 0, 32, 32);
  iconOff = g.getImageData(0, 0, 32, 32);
  return iconOff;
}

async function paintBadge() {
  const phase = state?.phase;
  const ping = state?.live?.ping;
  let text = "", color = "#8a93a3", title = "MaxGuard";
  if (phase === "on") {
    text = ping != null ? String(Math.min(ping, 9999)) : "ON";
    color = ping == null || ping < 200 ? "#1f9d63" : ping < 400 ? "#c27c0e" : "#d64545";
  } else if (phase === "connecting") {
    text = "…";
    color = "#c27c0e";
  } else if (state) {
    text = "OFF";
  }
  try {
    await chrome.action.setBadgeText({ text });
    await chrome.action.setBadgeBackgroundColor({ color });
    await chrome.action.setBadgeTextColor?.({ color: "#ffffff" });
    if (phase === "on") await chrome.action.setIcon({ path: { 32: "icons/32.png" } });
    else await chrome.action.setIcon({ imageData: { 32: await greyIcon() } });
    await chrome.action.setTitle({ title });
  } catch {}
}

/** Chrome's own proxy: only while connected in proxy mode, and only when
 *  the user asked for browser-only or for sites that skip the VPN. */
async function applyProxy() {
  const { direct = [], ours = false } = await chrome.storage.local.get(["direct", "ours"]);
  // Kept while reconnecting, so browser-only traffic waits instead of
  // going out directly.
  const on = (state?.phase === "on" || state?.phase === "connecting") && state?.mode === "proxy";
  const want = on && (state.browser_only || direct.length > 0);
  if (want) {
    const pac = pacScript(state.port, direct);
    const { pac: last } = await chrome.storage.session.get("pac");
    if (last !== pac || !ours) {
      await chrome.proxy.settings.set({ value: { mode: "pac_script", pacScript: { data: pac } }, scope: "regular" });
      await chrome.storage.session.set({ pac });
      await chrome.storage.local.set({ ours: true });
    }
  } else if (ours) {
    await chrome.proxy.settings.clear({ scope: "regular" });
    await chrome.storage.session.remove("pac");
    await chrome.storage.local.set({ ours: false });
  }
}

function pacScript(p, direct) {
  return `function FindProxyForURL(url, host) {
  host = host.toLowerCase();
  if (isPlainHostName(host) || host === "localhost" || shExpMatch(host, "127.*") || shExpMatch(host, "10.*") ||
      shExpMatch(host, "192.168.*") || /^172\\.(1[6-9]|2\\d|3[01])\\./.test(host) || shExpMatch(host, "*.local")) return "DIRECT";
  var d = ${JSON.stringify(direct)};
  for (var i = 0; i < d.length; i++) if (host === d[i] || dnsDomainIs(host, "." + d[i])) return "DIRECT";
  return "PROXY 127.0.0.1:${Number(p)}";
}`;
}

// ---------- polling ----------

function schedule() {
  clearTimeout(timer);
  const fast = popups.size > 0;
  const on = state?.phase === "on" || state?.phase === "connecting" || state?.busy;
  timer = setTimeout(tick, fast ? 1500 : on ? 4000 : 10000);
}

async function tick() {
  await command("state");
  schedule();
}

// ---------- popup ----------

chrome.runtime.onConnect.addListener((p) => {
  if (p.name !== "popup") return;
  popups.add(p);
  p.postMessage({ type: "state", state, reach });
  p.onDisconnect.addListener(() => popups.delete(p));
  p.onMessage.addListener(async (m) => {
    if (m.type === "cmd") {
      if (m.cmd === "open_app") {
        const r = await call("open_app");
        p.postMessage({ type: "reply", id: m.id, ok: r.ok, error: r.error });
        setTimeout(tick, 2500);
        return;
      }
      const r = await command(m.cmd, m.args);
      p.postMessage({ type: "reply", id: m.id, ok: r.ok, error: r.error });
    } else if (m.type === "rules") {
      await applyProxy();
      broadcast();
    }
  });
  tick();
});

// The first answer from the app (or its absence) sets or clears a proxy
// setting left from before.
chrome.runtime.onStartup.addListener(() => {});
chrome.runtime.onInstalled.addListener(() => {});
paintBadge();
tick();
