// MaxGuard popup. Everything goes through background.js, which talks to the app.

const STR = {
  fa: {
    connected: "متصل", connecting: "در حال اتصال…", off: "محافظت نشده",
    exitIp: "IP خروجی", yourIp: "IP شما",
    connect: "اتصال", disconnect: "قطع اتصال", cancel: "لغو", fastest: "اتصال به سریع‌ترین", testing: "در حال تست سرورها…",
    noServer: "سروری انتخاب نشده", pickServer: "انتخاب سرور", switchHint: "برای عوض کردن، اول قطع کن",
    thisSite: "این سایت", viaVpn: "از VPN", direct: "مستقیم",
    directHint: "این سایت بدون VPN باز می‌شود.", tunHint: "در حالت TUN همهٔ سایت‌ها از VPN رد می‌شوند؛ انتخاب سایت فقط در حالت پراکسی کار می‌کند.",
    noSite: "برای صفحه‌های داخلی مرورگر قابل تنظیم نیست.",
    browserOnly: "فقط مرورگر از VPN رد شود", browserOnlySub: "ویندوز و برنامه‌های دیگر مستقیم می‌مانند",
    browserOnlyTun: "فقط در حالت پراکسی (نه TUN) در دسترس است",
    stable: "اتصال پایدار", fair: "اتصال کمی ناپایدار", bad: "اتصال ناپایدار", jitter: "نوسان", loss: "از دست رفته",
    measuring: "در حال اندازه‌گیری کیفیت…",
    servers: "سرورها", search: "جست‌وجوی سرور…", all: "همه", single: "تکی", testAll: "تست پینگ همه",
    nothing: "سروری پیدا نشد", noServers: "هنوز سروری اضافه نشده. از داخل برنامه اضافه کن.",
    mustOff: "برای تغییر سرور اول اتصال را قطع کن.",
    openSettings: "باز کردن برنامه",
    noApp: "برنامهٔ MaxGuard باز نیست", noAppSub: "اکستنشن از طریق خود برنامه کار می‌کند. برنامه را باز کن تا این‌جا وصل شوی.",
    openApp: "باز کردن MaxGuard", opening: "در حال باز کردن…",
    noHost: "برنامهٔ MaxGuard پیدا نشد", noHostSub: "برای کار کردن این اکستنشن، MaxGuard نسخهٔ ۱٫۴ یا جدیدتر باید روی ویندوز نصب باشد. بعد از نصب، یک بار برنامه را باز کن.",
    download: "دانلود MaxGuard از گیت‌هاب", retry: "دوباره امتحان کن",
    failed: "ناموفق", invalid: "نامعتبر", connecting2: "در حال وصل شدن به برنامه…",
  },
  en: {
    connected: "Connected", connecting: "Connecting…", off: "Not protected",
    exitIp: "Exit IP", yourIp: "Your IP",
    connect: "Connect", disconnect: "Disconnect", cancel: "Cancel", fastest: "Connect to fastest", testing: "Testing servers…",
    noServer: "No server selected", pickServer: "Choose a server", switchHint: "Disconnect first to switch",
    thisSite: "This site", viaVpn: "Via VPN", direct: "Direct",
    directHint: "This site opens without the VPN.", tunHint: "In TUN mode every site goes through the VPN; per-site choice works in proxy mode.",
    noSite: "Not available on the browser's own pages.",
    browserOnly: "Only the browser uses the VPN", browserOnlySub: "Windows and other apps stay direct",
    browserOnlyTun: "Available in proxy mode (not TUN)",
    stable: "Stable connection", fair: "Slightly unstable", bad: "Unstable connection", jitter: "jitter", loss: "loss",
    measuring: "Measuring quality…",
    servers: "Servers", search: "Search servers…", all: "All", single: "Single", testAll: "Test all",
    nothing: "No server found", noServers: "No servers yet. Add them in the app.",
    mustOff: "Disconnect first to switch servers.",
    openSettings: "Open the app",
    noApp: "MaxGuard isn't running", noAppSub: "The extension works through the MaxGuard app. Open the app to connect from here.",
    openApp: "Open MaxGuard", opening: "Opening…",
    noHost: "MaxGuard app not found", noHostSub: "This extension needs MaxGuard 1.4 or newer installed on Windows. After installing, open the app once.",
    download: "Download MaxGuard from GitHub", retry: "Try again",
    failed: "failed", invalid: "invalid", connecting2: "Reaching the app…",
  },
};
const RELEASES = "https://github.com/EmadNajafi/maxguard/releases/latest";

let lang = /^fa\b/.test(navigator.language) ? "fa" : "en";
const t = (k) => STR[lang][k] ?? STR.en[k] ?? k;
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const num = (n) => (lang === "fa" ? String(n).replace(/\d/g, (d) => "۰۱۲۳۴۵۶۷۸۹"[d]) : String(n));

let state = null, reach = "starting";
let view = "main";            // "main" | "servers"
let site = null;              // hostname of the active tab
let direct = [];              // sites that skip the VPN
let filter = { q: "", group: "all" };
let opening = false;
let busy = null;              // command waiting for an answer

const port = chrome.runtime.connect({ name: "popup" });
let seq = 0;
const replies = new Map();
port.onMessage.addListener((m) => {
  if (m.type === "state") {
    state = m.state;
    reach = m.reach;
    if (state?.lang && state.lang !== lang) {
      lang = state.lang === "fa" ? "fa" : "en";
      chrome.storage.local.set({ lang });
    }
    render();
  } else if (m.type === "reply") {
    replies.get(m.id)?.(m);
    replies.delete(m.id);
  }
});

function send(cmd, args) {
  const id = ++seq;
  busy = cmd;
  render();
  return new Promise((res) => {
    replies.set(id, (m) => {
      busy = null;
      res(m);
      render();
    });
    port.postMessage({ type: "cmd", id, cmd, args });
  });
}

// ---------- helpers ----------

/** Rectangle flag (flag-icons, copied to flags/ by app/scripts/copy-flags.mjs). */
function flag(cc, cls = "") {
  if (!cc || !/^[a-z]{2}$/i.test(cc)) return `<span class="flag none ${cls}" aria-hidden="true"></span>`;
  return `<img class="flag ${cls}" src="flags/${cc.toLowerCase()}.svg" alt="" draggable="false" />`;
}
/** Server name without emoji flags (Windows shows those as two letters). */
function cleanName(n) {
  return String(n).replace(/[\u{1F1E6}-\u{1F1FF}]{2}\s*/gu, "").trim() || n;
}
function regionName(cc) {
  if (!cc) return "";
  try {
    return new Intl.DisplayNames([lang], { type: "region" }).of(cc.toUpperCase()) || cc;
  } catch {
    return cc;
  }
}
function speed(b) {
  if (b == null) return "—";
  if (b < 1024) return `${b} B/s`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(0)} KB/s`;
  return `${(b / 1048576).toFixed(1)} MB/s`;
}
function clock(sec) {
  sec = Math.max(0, sec | 0);
  const h = Math.floor(sec / 3600), m = Math.floor(sec / 60) % 60, s = sec % 60;
  const p = (x) => String(x).padStart(2, "0");
  return num(h ? `${h}:${p(m)}:${p(s)}` : `${p(m)}:${p(s)}`);
}
function delayCls(d) {
  return d == null ? "" : d < 0 ? "b" : d < 350 ? "g" : d < 800 ? "w" : "b";
}
function delayText(d) {
  if (d == null) return "";
  if (d === -2) return t("invalid");
  if (d < 0) return t("failed");
  return `${d}ms`;
}
function selected() {
  return state?.servers.find((s) => s.id === (state.connected_id || state.selected));
}
function groupName(id) {
  return id ? state.groups.find((g) => g.id === id)?.name || "" : t("single");
}
function siteKey(host) {
  return host.replace(/^www\./, "");
}
function isDirect() {
  return site && direct.some((d) => site === d || site.endsWith("." + d));
}

// ---------- views ----------

let lastHtml = "";
function render() {
  if (holding) {
    pending = true;
    return;
  }
  pending = false;
  document.documentElement.lang = lang;
  document.documentElement.dir = lang === "fa" ? "rtl" : "ltr";
  let theme = state?.theme || "graphite";
  if (theme === "system") theme = matchMedia("(prefers-color-scheme: light)").matches ? "cloud" : "graphite";
  document.documentElement.dataset.theme = theme;

  const back = $("back"), brand = $("brand"), right = $("btnRight");
  const showServers = view === "servers" && state;
  back.classList.toggle("hidden", !showServers);
  brand.classList.toggle("hidden", !!showServers);
  if (showServers) {
    back.innerHTML = `<span aria-hidden="true">${lang === "fa" ? "›" : "‹"}</span>${esc(t("servers"))}`;
    right.textContent = "⟳";
    right.title = right.ariaLabel = t("testAll");
    right.disabled = !!state.busy || state.phase !== "off";
    right.classList.remove("hidden");
  } else {
    right.textContent = "⚙";
    right.title = right.ariaLabel = t("openSettings");
    right.disabled = false;
    right.classList.toggle("hidden", !state);
  }

  const v = $("view");
  if (reach === "no_host") v.innerHTML = noHostView();
  else if (!state && reach === "no_app") v.innerHTML = noAppView();
  else if (!state) v.innerHTML = `<p class="hint" style="text-align:center;padding:30px 0">${esc(t("connecting2"))}</p>`;
  else if (showServers) {
    lastHtml = "";
    renderServers(v);
    return;
  } else return put(v, mainView());
  lastHtml = v.innerHTML;
}
function put(v, html) {
  if (html === lastHtml) return;
  const f = document.activeElement?.id;
  v.innerHTML = lastHtml = html;
  if (f) $(f)?.focus();
}

function mainView() {
  const s = state, sel = selected();
  const on = s.phase === "on", wait = s.phase === "connecting";
  let h = "";
  const ip = on ? s.exit : s.home;
  const where = ip ? `${esc(on ? t("exitIp") : t("yourIp"))}: <b class="ltr">${esc(ip.ip)}</b>${ip.country ? ` · <span class="nf">${flag(ip.country, "inl")}${esc(regionName(ip.country))}</span>` : ""}` : "";
  const since = on && s.connected_at ? ` · <span id="since">${elapsed()}</span>` : "";
  h += `<div class="hero"><div class="ring ${on ? "on" : wait ? "wait" : ""}"><i></i></div>
    <div><div class="st ${on ? "on" : ""}" role="status">${esc(on ? t("connected") : wait ? t("connecting") : t("off"))}</div>
    <div class="sub">${where}${since}</div></div></div>`;

  if (on) {
    const l = s.live || {};
    h += `<div class="stats"><div><span>PING</span><b>${l.ping != null ? l.ping + "ms" : "—"}</b></div>
      <div><span>DOWN</span><b>${speed(l.down)}</b></div><div><span>UP</span><b>${speed(l.up)}</b></div></div>`;
    if (l.jitter == null) h += `<div class="q fair">${esc(t("measuring"))}</div>`;
    else {
      const lvl = l.loss < 2 && l.jitter < 30 ? "" : l.loss < 10 && l.jitter < 80 ? "fair" : "bad";
      const word = lvl === "" ? t("stable") : lvl === "fair" ? t("fair") : t("bad");
      h += `<div class="q ${lvl}">${esc(word)} · ${esc(t("jitter"))} <span class="ltr">±${l.jitter}ms</span> · ${esc(t("loss"))} ${num(l.loss)}${lang === "fa" ? "٪" : "%"}</div>`;
    }
  }
  if (s.error && !on && !wait) h += `<div class="err">${esc(s.error)}</div>`;

  const locked = s.phase !== "off";
  h += `<button class="server" id="openServers" type="button" ${locked ? "disabled" : ""}>
    ${flag(sel?.country, "big")}
    <span class="nm"><div>${esc(sel ? cleanName(sel.name) : t("noServer"))}</div><small>${esc(locked ? t("switchHint") : sel ? [sel.protocol, delayText(sel.delay)].filter(Boolean).join(" · ") : t("pickServer"))}</small></span>
    <span class="chev" aria-hidden="true">${lang === "fa" ? "‹" : "›"}</span></button>`;

  if (on || wait) h += `<button class="btn ghost" id="disconnect" type="button">${esc(on ? t("disconnect") : t("cancel"))}</button>`;
  else {
    const testing = s.busy;
    h += `<button class="btn primary" id="connect" type="button" ${!sel || testing ? "disabled" : ""}>${esc(t("connect"))}</button>
      <button class="btn ghost small" id="fastest" type="button" ${testing || !s.servers.length ? "disabled" : ""}>${esc(testing ? t("testing") : t("fastest"))}</button>`;
  }

  h += `<div class="site">`;
  if (s.mode === "tun") h += `<p class="hint">${esc(t("tunHint"))}</p>`;
  else {
    if (site) {
      const d = isDirect();
      h += `<div class="h"><span>${esc(t("thisSite"))}</span><span class="dom">${esc(site)}</span></div>
        <div class="seg" role="radiogroup"><button type="button" role="radio" aria-checked="${!d}" class="${d ? "" : "on"}" data-site="vpn">${esc(t("viaVpn"))}</button><button type="button" role="radio" aria-checked="${d}" class="${d ? "on" : ""}" data-site="direct">${esc(t("direct"))}</button></div>`;
      if (d) h += `<p class="hint">${esc(t("directHint"))}</p>`;
    } else h += `<p class="hint">${esc(t("noSite"))}</p>`;
    h += `<button class="opt" id="browserOnly" type="button" role="switch" aria-checked="${!!s.browser_only}" ${busy === "browser_only" ? "disabled" : ""}>
      <span class="t"><div>${esc(t("browserOnly"))}</div><div>${esc(t("browserOnlySub"))}</div></span><span class="switch ${s.browser_only ? "on" : ""}"></span></button>`;
  }
  h += `</div>`;
  return h;
}

function renderServers(v) {
  const s = state;
  const q = filter.q.trim().toLowerCase();
  const groups = [...s.groups.map((g) => g.id)];
  if (s.servers.some((x) => !x.group || !groups.includes(x.group))) groups.push(null);
  const list = s.servers.filter((x) => {
    const g = groups.includes(x.group) ? x.group : null;
    if (filter.group !== "all" && g !== filter.group) return false;
    return !q || x.name.toLowerCase().includes(q) || (x.country || "").toLowerCase() === q || regionName(x.country).toLowerCase().includes(q);
  });
  let h = "";
  if (s.phase !== "off") h += `<div class="err">${esc(t("mustOff"))}</div>`;
  h += `<input class="search" id="q" type="search" placeholder="${esc(t("search"))}" value="${esc(filter.q)}" autocomplete="off" />`;
  if (groups.length > 1) {
    h += `<div class="chips"><button type="button" data-g="all" class="${filter.group === "all" ? "on" : ""}">${esc(t("all"))}</button>`;
    for (const g of groups) h += `<button type="button" data-g="${esc(g ?? "")}" class="${filter.group === g ? "on" : ""}">${esc(groupName(g))}</button>`;
    h += `</div>`;
  }
  h += `<div class="list" id="list">`;
  if (!s.servers.length) h += `<div class="empty-list">${esc(t("noServers"))}</div>`;
  else if (!list.length) h += `<div class="empty-list">${esc(t("nothing"))}</div>`;
  const cur = s.connected_id || s.selected;
  for (const g of groups) {
    const items = list.filter((x) => (groups.includes(x.group) ? x.group : null) === g);
    if (!items.length) continue;
    if (groups.length > 1) h += `<div class="grp">${esc(groupName(g))} · ${num(items.length)}</div>`;
    for (const x of items) {
      h += `<button type="button" class="it ${x.id === cur ? "sel" : ""}" data-id="${esc(x.id)}" ${s.phase !== "off" ? "disabled" : ""}>
        ${flag(x.country)}<span class="nm" title="${esc(regionName(x.country))}">${esc(cleanName(x.name))}</span>
        <span class="d ${delayCls(x.delay)}">${esc(delayText(x.delay))}</span></button>`;
    }
  }
  h += `</div>`;
  const had = document.activeElement?.id === "q";
  const pos = had ? document.activeElement.selectionStart : 0;
  const scroll = $("list")?.scrollTop || 0;
  v.innerHTML = h;
  $("list").scrollTop = scroll;
  if (had) {
    $("q").focus();
    $("q").setSelectionRange(pos, pos);
  }
}

function noAppView() {
  return `<div class="empty"><div class="big"><img src="icons/logo.svg" alt="" /></div>
    <h4>${esc(t("noApp"))}</h4><p>${esc(t("noAppSub"))}</p>
    <button class="btn primary" id="openApp" type="button" ${opening ? "disabled" : ""}>${esc(opening ? t("opening") : t("openApp"))}</button>
    <a class="link" href="${RELEASES}" target="_blank" rel="noopener">${esc(t("download"))}</a></div>`;
}
function noHostView() {
  return `<div class="empty"><div class="big"><img src="icons/logo.svg" alt="" /></div>
    <h4>${esc(t("noHost"))}</h4><p>${esc(t("noHostSub"))}</p>
    <a class="btn primary" style="display:grid;place-items:center;text-decoration:none" href="${RELEASES}" target="_blank" rel="noopener">${esc(t("download"))}</a>
    <button class="link" style="background:none;border:0" id="retry" type="button">${esc(t("retry"))}</button></div>`;
}

// ---------- events ----------

document.addEventListener("click", async (e) => {
  const el = e.target.closest("button, a");
  if (!el || el.disabled) return;
  if (el.id === "btnRight") {
    if (view === "servers") send("test");
    else send("show").then(() => window.close());
  } else if (el.id === "back") {
    view = "main";
    render();
  } else if (el.id === "openServers") {
    view = "servers";
    render();
  } else if (el.id === "connect") send("connect");
  else if (el.id === "fastest") send("connect_best");
  else if (el.id === "disconnect") send("disconnect");
  else if (el.id === "browserOnly") send("browser_only", { on: !state.browser_only });
  else if (el.id === "openApp") {
    opening = true;
    render();
    await send("open_app");
    setTimeout(() => { opening = false; render(); }, 8000);
  } else if (el.id === "retry") send("state");
  else if (el.dataset.id) {
    await send("select", { id: el.dataset.id });
    view = "main";
    render();
  } else if (el.dataset.g !== undefined) {
    filter.group = el.dataset.g === "all" ? "all" : el.dataset.g || null;
    render();
  } else if (el.dataset.site) {
    const key = siteKey(site);
    direct = direct.filter((d) => d !== key && !(site === d || site.endsWith("." + d)));
    if (el.dataset.site === "direct") direct.push(key);
    await chrome.storage.local.set({ direct });
    port.postMessage({ type: "rules" });
    render();
  }
});
document.addEventListener("input", (e) => {
  if (e.target.id === "q") {
    filter.q = e.target.value;
    render();
  }
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && view === "servers") {
    view = "main";
    render();
  }
});

// Elapsed time ticks between state updates.
let stateAt = Date.now() / 1000;
port.onMessage.addListener((m) => {
  if (m.type === "state") stateAt = Date.now() / 1000;
});
function elapsed() {
  return clock(state.now - state.connected_at + (Date.now() / 1000 - stateAt));
}
setInterval(() => {
  const el = $("since");
  if (el && state?.connected_at) el.textContent = elapsed();
}, 1000);

// Don't swap the page under a pressed mouse button (the click would be lost).
let holding = false, pending = false;
document.addEventListener("pointerdown", () => (holding = true));
document.addEventListener("pointerup", () => {
  holding = false;
  if (pending) setTimeout(render);
});

(async () => {
  const saved = await chrome.storage.local.get(["direct", "lang"]);
  direct = saved.direct || [];
  if (!state && saved.lang) lang = saved.lang;
  try {
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    const u = new URL(tab?.url || "");
    if (u.protocol === "http:" || u.protocol === "https:") site = siteKey(u.hostname);
  } catch {}
  render();
})();
