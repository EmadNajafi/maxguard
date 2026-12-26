import "./styles.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { readText } from "@tauri-apps/plugin-clipboard-manager";
import { enable as enableAutostart, disable as disableAutostart, isEnabled as autostartEnabled } from "@tauri-apps/plugin-autostart";
import { getVersion } from "@tauri-apps/api/app";
import jsQR from "jsqr";
import land from "./land.json";
import { parseLink, buildLink, PARAM_OPTIONS, PARAM_LABELS, SS_METHODS, type LinkParts } from "./linkedit";
import { t, setLang, getLang, countryNameEn, type Key, type Lang } from "./i18n";

/** Android build: phone layout, no Windows-only settings. */
const MOBILE = /Android/i.test(navigator.userAgent);
if (MOBILE) document.documentElement.classList.add("mobile");

// ---------- types ----------
type Phase = "off" | "connecting" | "on";
interface Profile {
  id: string; name: string; protocol: string; server: string; port: number;
  country?: string | null; country_src?: string | null; sub_id?: string | null; delay?: number | null;
  outbound?: unknown; xray?: unknown;
  udpgw?: number | null;
  link?: string | null;
}
interface Sub {
  id: string; name: string; url: string; updated_at?: number | null; upload?: number | null;
  download?: number | null; total?: number | null; expire?: number | null; error?: string | null;
}
interface Settings {
  mode: "proxy" | "tun"; bypass_iran: boolean; tls_fragment: boolean; remote_dns: string;
  mixed_port: number; allow_lan: boolean; auto_connect: boolean; browser_only?: boolean; core: "auto" | "xray";
  lang: Lang; lang_chosen: boolean; theme: ThemeName | "system";
}
interface IpInfo { ip: string; country?: string | null; city?: string | null; lat?: number | null; lon?: number | null; }
interface Country { code: string; lat: number; lon: number; fa: string; }
interface Snapshot {
  phase: Phase; error?: string | null; selected?: string | null; connected_id?: string | null;
  stalled?: boolean; connected_at?: number | null; profiles: Profile[]; subs: Sub[]; settings: Settings; elevated: boolean;
  home?: IpInfo | null; exit?: IpInfo | null; engine?: string | null; countries: Country[];
}

let snap: Snapshot | null = null;
let stats = { up: 0, down: 0, upTotal: 0, downTotal: 0 };
type Quality = { ping: number | null; jitter: number | null; loss: number; n: number };
let quality: Quality | null = null;
let liveDelay: number | null = null;

/** Live ping and the stability line under the status, while connected. */
function renderQuality() {
  const box = $("quality");
  const on = snap?.phase === "on";
  box.classList.toggle("hidden", !on);
  $("stPingBox").title = on ? t("stat.ping") : t("stat.pingOff");
  $("stDelayBox").title = t("stat.delay");
  $("stDelay").textContent = on && liveDelay ? `${liveDelay}ms` : "—";
  if (!on) return;
  box.title = t("q.tip");
  if (!quality) {
    box.className = "quality";
    box.textContent = t("q.measuring");
    return;
  }
  const { ping, jitter, loss } = quality;
  $("stPing").textContent = ping ? `${ping}ms` : "—";
  const level = loss >= 20 || (jitter ?? 0) > 150 ? "bad" : loss > 0 || (jitter ?? 0) > 60 ? "fair" : "good";
  box.className = "quality q-" + level;
  const j = jitter == null ? "—" : `\u2066±${jitter}ms\u2069`;
  box.innerHTML = `<span>${t(("q." + level) as Key)}</span><span class="qd">${esc(t("q.detail", { j, l: loss }))}</span>`;
}
let filterCountry: string | null = null;
let testing = false;
let logLines: string[] = [];

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const esc = (s: unknown) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

// ---------- helpers ----------
function fmtSpeed(b: number) {
  if (b < 1024) return `${b} B/s`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(0)} KB/s`;
  return `${(b / 1024 / 1024).toFixed(1)} MB/s`;
}
function fmtBytes(b: number) {
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(0)} KB`;
  if (b < 1024 ** 3) return `${(b / 1024 / 1024).toFixed(1)} MB`;
  return `${(b / 1024 ** 3).toFixed(2)} GB`;
}
function fmtDelay(d?: number | null) {
  if (d == null) return { t: "—", c: "" };
  if (d === -2) return { t: t("delay.invalid"), c: "d-bad" };
  if (d < 0) return { t: t("delay.down"), c: "d-bad" };
  return { t: `${d}ms`, c: d < 600 ? "d-good" : d < 1300 ? "d-mid" : "d-bad" };
}
function country(code?: string | null): Country | undefined {
  if (!code || !snap) return undefined;
  return snap.countries.find((c) => c.code === code.toUpperCase());
}
/** Rectangle flag (flag-icons, copied to /flags by scripts/copy-flags.mjs). */
function flag(code?: string | null, cls = "") {
  if (!code || !/^[a-z]{2}$/i.test(code)) return `<span class="flag none ${cls}" aria-hidden="true"></span>`;
  return `<img class="flag ${cls}" src="/flags/${code.toLowerCase()}.svg" alt="" draggable="false" />`;
}
/** Server name without emoji flags (Windows shows those as two letters). */
function cleanName(name: string) {
  return name.replace(/[\u{1F1E6}-\u{1F1FF}]{2}\s*/gu, "").trim() || name;
}
/** Text with one name in it: the name gets its country's flag in front. */
function withFlag(text: string, name: string, code?: string | null) {
  const i = text.indexOf(name);
  if (i < 0) return esc(text);
  return esc(text.slice(0, i)) + `<span class="nf">${flag(code, "inl")}${esc(name)}</span>` + esc(text.slice(i + name.length));
}
function countryName(code?: string | null) {
  if (!code) return t("country.unknown");
  if (getLang() === "en") return countryNameEn(code);
  return country(code)?.fa ?? code.toUpperCase();
}
function project(lat: number, lon: number): [number, number] {
  return [((lon + 180) / land.step) * 10, ((land.top - lat) / land.step) * 10];
}
function selectedProfile() {
  return snap?.profiles.find((p) => p.id === snap?.selected);
}
let toastTimer = 0;
function toast(msg: string, isErr = false) {
  const box = $("toast");
  box.textContent = msg;
  box.classList.toggle("err", isErr);
  box.classList.remove("hidden");
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => box.classList.add("hidden"), isErr ? 7000 : 3500);
}
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T | undefined> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    handleError(String(e));
    return undefined;
  }
}
/** Picks a server; while connected only the current one may be picked. */
function pickServer(id: string | undefined) {
  if (!id || !snap) return;
  if (snap.phase !== "off" && id !== snap.selected) return toast(t("switch.locked"), true);
  call("select_profile", { id });
}
function handleError(e: string) {
  if (e === "need_admin") showAdminModal();
  else toast(e, true);
}

// ---------- modal ----------
function closeModal() {
  $("modal").classList.add("hidden");
  $("modal").innerHTML = "";
  $("modal").onkeydown = null;
}
function showAdminModal() {
  const m = $("modal");
  m.innerHTML = `<div class="box" role="dialog" aria-modal="true" aria-labelledby="mt">
    <h3 id="mt">${t("admin.title")}</h3>
    <p>${t("admin.text")}</p>
    <div class="actions">
      <button class="primary" id="mAdmin">${t("admin.restart")}</button>
      <button id="mProxy">${t("admin.useProxy")}</button>
      <button id="mClose">${t("btn.close")}</button>
    </div></div>`;
  m.classList.remove("hidden");
  $("mAdmin").onclick = () => call("restart_as_admin");
  $("mProxy").onclick = async () => {
    closeModal();
    if (!snap) return;
    await call("save_settings", { settings: { ...snap.settings, mode: "proxy" } });
    await call("connect");
  };
  $("mClose").onclick = closeModal;
}
function promptModal(title: string, value: string): Promise<string | null> {
  return new Promise((resolve) => {
    const m = $("modal");
    m.innerHTML = `<div class="box" role="dialog" aria-modal="true" aria-labelledby="mt">
      <h3 id="mt">${esc(title)}</h3>
      <input type="text" id="mInput" value="${esc(value)}" />
      <div class="actions"><button class="primary" id="mOk">${t("btn.save")}</button><button id="mCancel">${t("btn.dismiss")}</button></div></div>`;
    m.classList.remove("hidden");
    const input = $<HTMLInputElement>("mInput");
    input.focus();
    input.select();
    const done = (v: string | null) => { closeModal(); resolve(v); };
    $("mOk").onclick = () => done(input.value.trim() || null);
    $("mCancel").onclick = () => done(null);
    input.onkeydown = (e) => { if (e.key === "Enter") done(input.value.trim() || null); if (e.key === "Escape") done(null); };
  });
}
/** Country picker with flags. Resolves the code, null for "find it
 *  automatically", or undefined when cancelled. */
function countryModal(current: string | null): Promise<string | null | undefined> {
  return new Promise((resolve) => {
    const m = $("modal");
    const all = [...(snap?.countries ?? [])].sort((a, b) => countryName(a.code).localeCompare(countryName(b.code), getLang()));
    m.innerHTML = `<div class="box wide" role="dialog" aria-modal="true" aria-labelledby="mt">
      <h3 id="mt">${esc(t("country.pick"))}</h3>
      <input type="search" id="mInput" placeholder="${esc(t("country.search"))}" autocomplete="off" />
      <div class="clist" id="clist"></div>
      <div class="actions"><button id="mAuto">${esc(t("country.auto"))}</button><button id="mCancel">${t("btn.dismiss")}</button></div></div>`;
    m.classList.remove("hidden");
    const input = $<HTMLInputElement>("mInput");
    const list = $("clist");
    const done = (v: string | null | undefined) => { closeModal(); resolve(v); };
    const draw = () => {
      const q = input.value.trim().toLowerCase();
      const hits = all.filter((c) => !q || c.code.toLowerCase() === q || countryName(c.code).toLowerCase().includes(q) || countryNameEn(c.code).toLowerCase().includes(q));
      // A two-letter code that isn't in the list can still be used.
      const extra = /^[a-z]{2}$/.test(q) && !hits.some((c) => c.code.toLowerCase() === q) ? [q.toUpperCase()] : [];
      list.innerHTML = [...hits.map((c) => c.code), ...extra]
        .map((code) => `<button class="citem ${code === current?.toUpperCase() ? "sel" : ""}" data-code="${code}">${flag(code)}<span>${esc(countryName(code))}</span><small>${code}</small></button>`)
        .join("") || `<div class="muted">${esc(t("country.none"))}</div>`;
    };
    draw();
    input.focus();
    input.oninput = draw;
    input.onkeydown = (e) => {
      if (e.key === "Escape") done(undefined);
      if (e.key === "Enter") list.querySelector<HTMLButtonElement>(".citem")?.click();
    };
    list.onclick = (e) => {
      const b = (e.target as HTMLElement).closest<HTMLButtonElement>(".citem");
      if (b) done(b.dataset.code!);
    };
    $("mAuto").onclick = () => done(null);
    $("mCancel").onclick = () => done(undefined);
  });
}
function confirmModal(title: string, text: string, okLabel: string): Promise<boolean> {
  return new Promise((resolve) => {
    const m = $("modal");
    m.innerHTML = `<div class="box" role="dialog" aria-modal="true" aria-labelledby="mt">
      <h3 id="mt">${esc(title)}</h3><p>${esc(text)}</p>
      <div class="actions"><button class="primary" id="mOk">${esc(okLabel)}</button><button id="mCancel">${t("btn.dismiss")}</button></div></div>`;
    m.classList.remove("hidden");
    $("mOk").onclick = () => { closeModal(); resolve(true); };
    $("mCancel").onclick = () => { closeModal(); resolve(false); };
  });
}

// ---------- navigation ----------
function showView(v: string) {
  document.querySelectorAll<HTMLButtonElement>("#tabs button").forEach((b) => b.classList.toggle("active", b.dataset.view === v));
  document.querySelectorAll<HTMLElement>(".view").forEach((el) => el.classList.toggle("hidden", el.id !== `view-${v}`));
  if (v === "logs") renderLogs();
}
document.querySelectorAll<HTMLButtonElement>("#tabs button").forEach((b) => (b.onclick = () => showView(b.dataset.view!)));

// ---------- map ----------
const SVGNS = "http://www.w3.org/2000/svg";
function drawLand() {
  const svg = $("map");
  const g = document.createElementNS(SVGNS, "g");
  g.setAttribute("class", "land");
  let d = "";
  for (const [c, r] of land.dots) d += `M${c * 10 + 5},${r * 10 + 5}m-2.6,0a2.6,2.6 0 1,0 5.2,0a2.6,2.6 0 1,0 -5.2,0`;
  const path = document.createElementNS(SVGNS, "path");
  path.setAttribute("d", d);
  g.appendChild(path);
  svg.appendChild(g);
  const layer = document.createElementNS(SVGNS, "g");
  layer.id = "mapLayer";
  svg.appendChild(layer);
}

// Map zoom: the visible part of the map (viewBox) and the factor that keeps
// pins and labels the same size on screen while zoomed in.
const MAP_W = 1440, MAP_H = 550;
const mapView = { x: 0, y: 0, w: MAP_W, h: MAP_H };
let mapK = 1;
/** Pin and label positions. Zoomed in, pins grow with the map but more
 * slowly (up to 2.4x at full zoom), so they stay visible without covering
 * each other; labels grow less so text stays readable. */
const pinGrow = () => Math.min(2.4, Math.pow(1 / mapK, 0.45));
const labelGrow = () => Math.min(1.5, Math.pow(1 / mapK, 0.25));
const at = (x: number, y: number, label = false) =>
  `transform="translate(${x},${y}) scale(${mapK * (label ? labelGrow() : pinGrow())})"`;
/** Label distance from its pin, in the label's own (scaled) units. */
const labelOff = (d: number) => (d * pinGrow()) / labelGrow();

function setMapView(x: number, y: number, w: number) {
  w = Math.min(MAP_W, Math.max(MAP_W / 8, w));
  const h = (w * MAP_H) / MAP_W;
  mapView.w = w; mapView.h = h;
  mapView.x = Math.min(MAP_W - w, Math.max(0, x));
  mapView.y = Math.min(MAP_H - h, Math.max(0, y));
  $("map").setAttribute("viewBox", `${mapView.x} ${mapView.y} ${w} ${h}`);
  const k = w / MAP_W;
  if (k !== mapK) { mapK = k; renderMap(); }
}

/** Pinch or wheel to zoom, drag to move while zoomed, double tap to reset. */
function mapGestures() {
  const svg = $("map") as unknown as SVGSVGElement;
  const pts = new Map<number, { x: number; y: number }>();
  let moved = 0, lastTap = 0;
  // Screen point -> map point (viewBox uses "meet": scaled and centered).
  const toMap = (cx: number, cy: number) => {
    const r = svg.getBoundingClientRect();
    const s = Math.min(r.width / mapView.w, r.height / mapView.h);
    const ox = (r.width - mapView.w * s) / 2, oy = (r.height - mapView.h * s) / 2;
    return { x: mapView.x + (cx - r.left - ox) / s, y: mapView.y + (cy - r.top - oy) / s, s };
  };
  const zoomAt = (factor: number, cx: number, cy: number) => {
    const p = toMap(cx, cy);
    const w = Math.min(MAP_W, Math.max(MAP_W / 8, mapView.w / factor));
    const f = w / mapView.w;
    setMapView(p.x - (p.x - mapView.x) * f, p.y - (p.y - mapView.y) * f, w);
  };
  svg.addEventListener("pointerdown", (e) => {
    pts.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pts.size === 1) moved = 0;
  });
  svg.addEventListener("pointermove", (e) => {
    const prev = pts.get(e.pointerId);
    if (!prev) return;
    if (pts.size === 2) {
      const [a, b] = [...pts.values()];
      const other = a === prev ? b : a;
      const d0 = Math.hypot(prev.x - other.x, prev.y - other.y);
      const d1 = Math.hypot(e.clientX - other.x, e.clientY - other.y);
      if (d0 > 0) zoomAt(d1 / d0, (e.clientX + other.x) / 2, (e.clientY + other.y) / 2);
      moved += 20;
    } else if (pts.size === 1 && mapView.w < MAP_W) {
      const s = toMap(0, 0).s;
      setMapView(mapView.x - (e.clientX - prev.x) / s, mapView.y - (e.clientY - prev.y) / s, mapView.w);
      moved += Math.abs(e.clientX - prev.x) + Math.abs(e.clientY - prev.y);
    }
    pts.set(e.pointerId, { x: e.clientX, y: e.clientY });
  });
  const up = (e: PointerEvent) => {
    pts.delete(e.pointerId);
    if (e.type === "pointerup" && pts.size === 0 && moved < 8) {
      const now = Date.now();
      if (now - lastTap < 300) setMapView(0, 0, MAP_W);
      lastTap = now;
    }
  };
  svg.addEventListener("pointerup", up);
  svg.addEventListener("pointercancel", up);
  svg.addEventListener("pointerleave", up);
  // A drag or pinch doesn't count as tapping a pin.
  svg.addEventListener("click", (e) => { if (moved >= 8) { e.stopPropagation(); e.preventDefault(); } }, true);
  svg.addEventListener("wheel", (e) => { e.preventDefault(); zoomAt(e.deltaY < 0 ? 1.25 : 0.8, e.clientX, e.clientY); }, { passive: false });
}

function renderMap() {
  if (!snap) return;
  const layer = $("mapLayer") as unknown as SVGGElement;
  const sel = selectedProfile();
  const phase = snap.phase;
  // Group profiles by country.
  const groups = new Map<string, Profile[]>();
  for (const p of snap.profiles) {
    if (!p.country || !country(p.country)) continue;
    const k = p.country.toUpperCase();
    groups.set(k, [...(groups.get(k) ?? []), p]);
  }
  const home = snap.home?.lat != null && snap.home?.lon != null ? project(snap.home.lat, snap.home.lon) : project(35.7, 51.4);
  const selCountry = sel?.country ? country(sel.country) : undefined;
  let html = "";
  if (selCountry && phase !== "off") {
    const [sx, sy] = project(selCountry.lat, selCountry.lon);
    const [hx, hy] = home;
    const dist = Math.hypot(sx - hx, sy - hy);
    const cx = (sx + hx) / 2, cy = Math.min(sy, hy) - Math.max(40, dist * 0.35);
    html += `<path class="arc ${phase === "on" ? "flow" : "wait"}" d="M${hx},${hy} Q${cx},${cy} ${sx},${sy}"></path>`;
  }
  for (const [code, list] of groups) {
    const c = country(code)!;
    const [x, y] = project(c.lat, c.lon);
    const isSel = selCountry?.code === code;
    const allDead = list.every((p) => p.delay != null && p.delay < 0);
    const r = isSel ? 11 : list.length > 1 ? 10 : 7.5;
    html += `<g class="pin ${isSel ? "sel" : ""} ${allDead ? "dead" : ""}" ${at(x, y)} data-cc="${code}" tabindex="0" role="button" aria-label="${esc(countryName(code))}, ${t("map.servers", { n: list.length })}">`;
    if (isSel && phase === "on") html += `<circle class="ring" cx="0" cy="0" r="6"></circle>`;
    html += `<circle class="dot" cx="0" cy="0" r="${r}"></circle>`;
    if (list.length > 1) html += `<text class="count" x="0" y="0">${list.length}</text>`;
    html += `<title>${esc(countryName(code))} · ${t("map.servers", { n: list.length })}</title></g>`;
    if (isSel) html += `<text class="label" ${at(x, y, true)} y="${-labelOff(18)}" text-anchor="middle">${esc(countryName(code))}</text>`;
  }
  html += `<circle class="homepin" ${at(home[0], home[1])} cx="0" cy="0" r="7"></circle>`;
  html += `<text class="homelabel" ${at(home[0], home[1], true)} y="${labelOff(24)}" text-anchor="middle">${t("map.you")}</text>`;
  layer.innerHTML = html;
  layer.querySelectorAll<SVGGElement>(".pin").forEach((pin) => {
    const pick = () => {
      const cc = pin.dataset.cc!;
      filterCountry = filterCountry === cc ? null : cc;
      // Select the fastest known server in that country.
      const list = snap!.profiles.filter((p) => p.country?.toUpperCase() === cc);
      if (filterCountry && list.length && !list.some((p) => p.id === snap!.selected)) {
        const best = [...list].sort((a, b) => score(a) - score(b))[0];
        if (snap!.phase === "off") call("select_profile", { id: best.id });
      }
      renderChips();
    };
    pin.addEventListener("click", pick);
    pin.addEventListener("keydown", (e) => { if ((e as KeyboardEvent).key === "Enter") pick(); });
  });
}
const score = (p: Profile) => (p.delay != null && p.delay > 0 ? p.delay : p.delay == null ? 50_000 : 100_000);

// ---------- home panel ----------
function renderHome() {
  if (!snap) return;
  const sel = selectedProfile();
  const phase = snap.phase;
  const title = $("statusTitle");
  const sub = $("statusSub");
  title.className = "status-title";
  if (phase === "on") {
    title.classList.add(snap.stalled ? "wait" : "on");
    const cc = snap.exit?.country ?? sel?.country;
    title.textContent = cc ? t("status.connectedTo", { c: countryName(cc) }) : t("status.connected");
    const nm = sel ? cleanName(sel.name) : "";
    sub.innerHTML = withFlag(`${nm} · ${sel?.protocol ?? ""} · ${MOBILE ? "VPN" : snap.settings.mode === "tun" ? t("mode.tun") : t("mode.proxy")}${snap.phase === "on" && snap.engine ? ` · ${snap.engine}` : ""}`, nm, sel?.country);
    if (snap.stalled) sub.textContent = t("status.stalled");
  } else if (phase === "connecting") {
    title.classList.add("wait");
    title.textContent = t("status.connecting");
    sub.textContent = sel ? t("status.reaching", { n: cleanName(sel.name) }) : "";
  } else if (snap.error && snap.error !== "need_admin") {
    title.classList.add("err");
    title.textContent = t("status.failed");
    sub.textContent = snap.error;
    sub.title = snap.error;
  } else {
    title.textContent = t("status.off");
    sub.innerHTML = snap.profiles.length ? (sel ? withFlag(t("status.selected", { n: cleanName(sel.name) }), cleanName(sel.name), sel.country) : esc(t("status.pick"))) : esc(t("status.addFirst"));
  }
  const btn = $<HTMLButtonElement>("connectBtn");
  btn.className = "connect" + (phase === "on" ? " on" : phase === "connecting" ? " wait" : "");
  btn.textContent = phase === "on" ? t("btn.disconnect") : phase === "connecting" ? t("btn.cancel") : t("btn.connect");
  if (phase !== "on") { quality = null; liveDelay = null; }
  $("stPing").textContent = sel?.delay && sel.delay > 0 ? `${sel.delay}ms` : "—";
  renderQuality();
  if (phase !== "on") {
    $("stDown").textContent = "—";
    $("stUp").textContent = "—";
    $("stTotal").textContent = "—";
  }
  const ip = phase === "on" ? snap.exit : snap.home;
  $("ipbox").innerHTML = ip
    ? `${phase === "on" ? t("ip.exit") : t("ip.yours")}: <b>${esc(ip.ip)}</b>${ip.country ? ` · <span class="nf">${flag(ip.country, "inl")}${esc(countryName(ip.country))}</span>` : ""}`
    : phase === "on" ? t("ip.checking") : "";
  renderChips();
  renderMap();
}

function renderChips() {
  if (!snap) return;
  const wrap = $("chips");
  let list = snap.profiles;
  if (filterCountry) list = list.filter((p) => p.country?.toUpperCase() === filterCountry);
  list = [...list].sort((a, b) => score(a) - score(b));
  let html = "";
  if (snap.profiles.length > 1) html += `<button class="chip filter" id="chipBest">${testing ? t("chips.testing") : t("chips.best")}</button>`;
  if (filterCountry) html += `<button class="chip filter" id="chipAll">${esc(countryName(filterCountry))} ✕</button>`;
  for (const p of list.slice(0, 40)) {
    const d = fmtDelay(p.delay);
    html += `<button class="chip ${p.id === snap.selected ? "sel" : ""}" data-id="${esc(p.id)}" title="${esc(cleanName(p.name))} · ${esc(countryName(p.country))}">
      ${flag(p.country)}<span class="nm">${esc(cleanName(p.name))}</span><span class="d ${d.c}">${d.t}</span></button>`;
  }
  wrap.innerHTML = html;
  wrap.querySelectorAll<HTMLButtonElement>(".chip[data-id]").forEach((b) => (b.onclick = () => pickServer(b.dataset.id)));
  const best = document.getElementById("chipBest");
  if (best) best.onclick = async () => { if (testing) return; if (snap!.phase !== "off") return toast(t("switch.locked"), true); testing = true; renderChips(); await call("connect_best"); testing = false; renderChips(); };
  const all = document.getElementById("chipAll");
  if (all) all.onclick = () => { filterCountry = null; renderChips(); };
}

$("connectBtn").onclick = async () => {
  if (!snap) return;
  if (snap.phase === "off") await call("connect");
  else await call("disconnect");
};

function tickTimer() {
  if (snap?.phase === "on" && snap.connected_at) {
    const s = Math.max(0, Math.floor(Date.now() / 1000) - snap.connected_at);
    const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), ss = s % 60;
    $("stTime").textContent = `${h ? h + ":" : ""}${String(m).padStart(2, "0")}:${String(ss).padStart(2, "0")}`;
  } else $("stTime").textContent = "00:00";
}
setInterval(tickTimer, 1000);

// ---------- servers ----------
function renderServers() {
  if (!snap) return;
  const box = $("serverList");
  if (!snap.profiles.length && !snap.subs.length) {
    box.innerHTML = `<div class="empty"><b>${t("empty.title")}</b>${t("empty.text")}</div>`;
    return;
  }
  const row = (p: Profile) => {
    const d = fmtDelay(p.delay);
    return `<div class="row ${p.id === snap!.selected ? "sel" : ""}" data-id="${esc(p.id)}">
      <span class="cc" title="${esc(countryName(p.country))}">${flag(p.country)}</span>
      <div class="nm"><div>${esc(cleanName(p.name))}</div><div class="proto">${esc(p.protocol)}${p.outbound === null ? " · Xray" : ""}${p.udpgw ? " · UDPGW " + p.udpgw : ""} · ${esc(p.server)}:${p.port}</div></div>
      <span class="delay ${d.c}">${d.t}</span>
      <button class="iconbtn" data-act="test" data-id="${esc(p.id)}">${t("row.test")}</button>
      <button class="iconbtn" data-act="country" data-id="${esc(p.id)}">${t("row.country")}</button>
      <button class="iconbtn" data-act="edit" data-id="${esc(p.id)}">${t("row.edit")}</button>
      <button class="iconbtn danger" data-act="del" data-id="${esc(p.id)}">${t("btn.delete")}</button></div>`;
  };
  let html = "";
  for (const s of snap.subs) {
    const items = snap.profiles.filter((p) => p.sub_id === s.id);
    const used = (s.upload ?? 0) + (s.download ?? 0);
    const pct = s.total ? Math.min(100, (used / s.total) * 100) : 0;
    const days = s.expire ? Math.ceil((s.expire * 1000 - Date.now()) / 86400000) : null;
    html += `<div class="group"><div class="group-head">
      <div><div class="title">${esc(s.name)}</div>
      <div class="meta">${t("sub.count", { n: items.length })}${s.updated_at ? t("sub.updated", { d: new Date(s.updated_at * 1000).toLocaleString(getLang() === "en" ? "en-GB" : "fa-IR") }) : ""}</div>
      ${s.error ? `<div class="err">${esc(s.error)}</div>` : ""}</div>
      <span class="grow"></span>
      ${s.total ? `<div><div class="meta">${t("sub.usage", { u: fmtBytes(used), t: fmtBytes(s.total) })}</div><div class="usage"><i style="width:${pct}%"></i></div></div>` : ""}
      ${days != null ? `<div class="meta">${days > 0 ? t("sub.daysLeft", { n: days }) : t("sub.expired")}</div>` : ""}
      <button class="iconbtn" data-sact="update" data-id="${esc(s.id)}">${t("sub.update")}</button>
      <button class="iconbtn" data-sact="rename" data-id="${esc(s.id)}">${t("row.rename")}</button>
      <button class="iconbtn danger" data-sact="del" data-id="${esc(s.id)}">${t("btn.delete")}</button></div>
      ${items.map(row).join("")}</div>`;
  }
  const singles = snap.profiles.filter((p) => !p.sub_id);
  if (singles.length) html += `<div class="group"><div class="group-head"><div class="title">${t("singles")}</div></div>${singles.map(row).join("")}</div>`;
  box.innerHTML = html;
}

$("serverList").addEventListener("click", async (e) => {
  const tgt = e.target as HTMLElement;
  const btn = tgt.closest<HTMLButtonElement>("button");
  if (btn?.dataset.act) {
    const id = btn.dataset.id!;
    const p = snap?.profiles.find((x) => x.id === id);
    if (btn.dataset.act === "del" && p && (await confirmModal(t("del.server.title"), t("del.server.text", { n: p.name }), t("btn.delete")))) call("delete_profile", { id });
    if (btn.dataset.act === "edit" && p) editProfile(p);
    if (btn.dataset.act === "test") { btn.textContent = "…"; await call("test_delays", { ids: [id] }); }
    if (btn.dataset.act === "country" && p) {
      const v = await countryModal(p.country ?? null);
      if (v !== undefined) call("set_profile_country", { id, country: v });
    }
    return;
  }
  if (btn?.dataset.sact) {
    const id = btn.dataset.id!;
    const s = snap?.subs.find((x) => x.id === id);
    if (btn.dataset.sact === "update") {
      btn.textContent = "…";
      const n = await call<number>("update_subscription", { id });
      if (n != null) toast(t("sub.got", { n }));
    }
    if (btn.dataset.sact === "rename" && s) {
      const n = await promptModal(t("rename.sub"), s.name);
      if (n) call("rename_subscription", { id, name: n });
    }
    if (btn.dataset.sact === "del" && s && (await confirmModal(t("del.sub.title"), t("del.sub.text", { n: s.name }), t("btn.delete")))) call("delete_subscription", { id });
    return;
  }
  const rowEl = tgt.closest<HTMLElement>(".row");
  if (rowEl?.dataset.id) pickServer(rowEl.dataset.id);
});

async function importText(text: string) {
  if (!text.trim()) return toast(t("import.empty"), true);
  toast(t("import.adding"));
  const r = await call<{ added: number; subs: number; errors: string[] }>("import_text", { text });
  if (!r) return;
  if (r.added || r.subs) toast(t("import.added", { n: r.added }) + (r.errors.length ? t("import.errors", { n: r.errors.length, e: r.errors[0] }) : ""), false);
  else toast(r.errors[0] ?? t("import.nothing"), true);
}
$("btnAdd").onclick = () => { $("addBox").classList.remove("hidden"); $("addText").focus(); };
$("btnAddCancel").onclick = () => $("addBox").classList.add("hidden");
$("btnAddGo").onclick = async () => {
  const ta = $<HTMLTextAreaElement>("addText");
  await importText(ta.value);
  ta.value = "";
  $("addBox").classList.add("hidden");
};
// ---------- SSH account form ----------
// ---------- config editor ----------
function editProfile(p: Profile) {
  const parts = p.link ? parseLink(p.link) : null;
  if (!parts) return basicEditModal(p);
  if (parts.scheme === "ssh") return sshModal(p);
  linkEditModal(p, parts);
}

const fieldHtml = (id: string, label: string, value: string, type = "text", extra = "") =>
  `<label class="fld"><span>${esc(label)}</span><input type="${type}" id="${id}" value="${esc(value)}" ${extra} /></label>`;
const LTR = 'dir="ltr" autocomplete="off" spellcheck="false"';

/** Configs added before links were kept: name, address and port only. */
function basicEditModal(p: Profile) {
  const m = $("modal");
  m.innerHTML = `<div class="box wide" role="dialog" aria-modal="true" aria-labelledby="mt">
    <h3 id="mt">${t("edit.title")} <span class="tag">${esc(p.protocol)}</span></h3>
    ${fieldHtml("eName", t("edit.name"), p.name)}
    <div class="fld-row">${fieldHtml("eHost", t("ssh.host"), p.server, "text", LTR)}${fieldHtml("ePort", t("ssh.port"), String(p.port), "number", 'min="1" max="65535"')}</div>
    <p class="small">${t("edit.legacy")}</p>
    <div class="actions"><button class="primary" id="mOk">${t("btn.save")}</button><button id="mCancel">${t("btn.dismiss")}</button></div></div>`;
  m.classList.remove("hidden");
  $("mCancel").onclick = closeModal;
  m.onkeydown = (e) => { if (e.key === "Escape") closeModal(); };
  $("mOk").onclick = async () => {
    const host = $<HTMLInputElement>("eHost").value.trim(), port = Number($<HTMLInputElement>("ePort").value);
    if (!host || !(port >= 1 && port <= 65535)) return toast(t("edit.need"), true);
    if (await saveEdit(p.id, $<HTMLInputElement>("eName").value, null, host, port)) closeModal();
  };
}

/** VLESS, VMess, Trojan, Shadowsocks, Hysteria2 and TUIC: fields from the link. */
function linkEditModal(p: Profile, parts: LinkParts) {
  const m = $("modal");
  const lang = getLang() === "en" ? 1 : 0;
  const credFields: [string, Key, string][] =
    parts.scheme === "ss" ? [["method", "edit.method", "text"], ["password", "edit.password", "text"]]
    : parts.scheme === "tuic" ? [["id", "edit.id", "text"], ["password", "edit.password", "text"]]
    : parts.scheme === "vless" || parts.scheme === "vmess" ? [["id", "edit.id", "text"]]
    : [["password", "edit.password", "text"]];
  const lists = Object.entries(PARAM_OPTIONS).map(([k, opts]) => `<datalist id="dl-${k}">${opts.map((o) => `<option value="${esc(o)}"></option>`).join("")}</datalist>`).join("")
    + `<datalist id="dl-ssm">${SS_METHODS.map((o) => `<option value="${o}"></option>`).join("")}</datalist>`;
  const paramRow = (k: string, v: string) => {
    const label = PARAM_LABELS[k]?.[lang];
    const list = PARAM_OPTIONS[k] ? `list="dl-${k}"` : "";
    return `<div class="prow" data-k="${esc(k)}">
      ${label ? `<span class="pk" title="${esc(k)}">${esc(label)}<small>${esc(k)}</small></span>` : `<input class="pk-in" placeholder="${t("edit.paramKey")}" value="${esc(k)}" ${LTR} />`}
      <input class="pv" value="${esc(v)}" ${list} ${LTR} />
      <button class="iconbtn danger" data-del title="${t("btn.delete")}">✕</button></div>`;
  };
  m.innerHTML = `<div class="box wide" role="dialog" aria-modal="true" aria-labelledby="mt">${lists}
    <h3 id="mt">${t("edit.title")} <span class="tag">${esc(p.protocol)}</span></h3>
    ${fieldHtml("eName", t("edit.name"), p.name)}
    <div class="fld-row">${fieldHtml("eHost", t("ssh.host"), parts.host, "text", LTR)}${fieldHtml("ePort", t("ssh.port"), parts.port, "number", 'min="1" max="65535"')}</div>
    ${credFields.map(([k, label]) => fieldHtml("eCred-" + k, t(label), parts.cred[k] ?? "", "text", LTR + (k === "method" ? ' list="dl-ssm"' : ""))).join("")}
    <div class="psec"><div class="psec-h"><span>${t("edit.params")}</span><button class="iconbtn" id="eAddParam">${t("edit.addParam")}</button></div>
      <div id="eParams">${parts.params.map(([k, v]) => paramRow(k, v)).join("")}</div></div>
    <details class="adv"><summary>${t("edit.link")}</summary><textarea id="eLink" rows="4" dir="ltr" spellcheck="false"></textarea><p class="small">${t("edit.linkHint")}</p></details>
    ${p.sub_id ? `<p class="small">${t("edit.subNote")}</p>` : ""}
    <div class="actions"><button class="primary" id="mOk">${t("btn.save")}</button><button id="mCancel">${t("btn.dismiss")}</button></div></div>`;
  m.classList.remove("hidden");
  const linkBox = $<HTMLTextAreaElement>("eLink");
  let rawEdited = false;
  const collect = (): LinkParts => ({
    scheme: parts.scheme,
    name: $<HTMLInputElement>("eName").value.trim(),
    host: $<HTMLInputElement>("eHost").value.trim(),
    port: $<HTMLInputElement>("ePort").value.trim(),
    cred: Object.fromEntries(credFields.map(([k]) => [k, $<HTMLInputElement>("eCred-" + k).value.trim()])),
    params: [...m.querySelectorAll<HTMLElement>(".prow")].map((r) => [
      r.querySelector<HTMLInputElement>(".pk-in")?.value.trim() ?? r.dataset.k ?? "",
      r.querySelector<HTMLInputElement>(".pv")!.value,
    ] as [string, string]).filter(([k]) => k),
  });
  const refresh = () => { if (!rawEdited) linkBox.value = buildLink(collect()); };
  refresh();
  m.querySelector(".box")!.addEventListener("input", (e) => { if (e.target === linkBox) rawEdited = true; else refresh(); });
  m.querySelector(".box")!.addEventListener("click", (e) => {
    const del = (e.target as HTMLElement).closest("[data-del]");
    if (del) { del.closest(".prow")!.remove(); refresh(); }
  });
  $("eAddParam").onclick = () => {
    $("eParams").insertAdjacentHTML("beforeend", paramRow("", ""));
    $("eParams").querySelector<HTMLInputElement>(".prow:last-child .pk-in")?.focus();
  };
  $("mCancel").onclick = closeModal;
  m.onkeydown = (e) => { if (e.key === "Escape") closeModal(); };
  $("mOk").onclick = async () => {
    const c = collect();
    if (!rawEdited && (!c.host || !(+c.port >= 1 && +c.port <= 65535))) return toast(t("edit.need"), true);
    if (await saveEdit(p.id, c.name, rawEdited ? linkBox.value.trim() : buildLink(c))) closeModal();
  };
}

/** Saves an edited config; true when it worked (the modal stays open otherwise). */
async function saveEdit(id: string, name: string, link: string | null, server?: string, port?: number): Promise<boolean> {
  try {
    await invoke("update_profile", { id, name, link, server: server ?? null, port: port ?? null });
    toast(snap?.phase !== "off" && snap?.selected === id ? t("edit.savedNext") : t("edit.saved"));
    return true;
  } catch (e) {
    handleError(String(e));
    return false;
  }
}

/** Add an SSH account, or edit one (`edit`) with its fields filled in. */
function sshModal(edit?: Profile) {
  const m = $("modal");
  const field = (id: string, label: string, type = "text", extra = "") =>
    `<label class="fld"><span>${label}</span><input type="${type}" id="${id}" ${extra} /></label>`;
  m.innerHTML = `<div class="box wide" role="dialog" aria-modal="true" aria-labelledby="mt">
    <h3 id="mt">${edit ? t("edit.title") : t("ssh.title")}</h3>
    <div class="fld-row">${field("sHost", t("ssh.host"), "text", 'dir="ltr" autocomplete="off" spellcheck="false"')}${field("sPort", t("ssh.port"), "number", 'value="22" min="1" max="65535"')}</div>
    ${field("sUser", t("ssh.user"), "text", 'dir="ltr" autocomplete="off" spellcheck="false"')}
    ${field("sPass", t("ssh.pass"), "password", 'dir="ltr" autocomplete="off"')}
    <label class="chk"><input type="checkbox" id="sUseKey" /> ${t("ssh.useKey")}</label>
    <div id="sKeyBox" class="hidden fld-col">
      <label class="fld"><span>${t("ssh.key")}</span><textarea id="sKey" rows="4" dir="ltr" spellcheck="false"></textarea></label>
      <label class="filebtn small">${t("ssh.keyFile")}<input type="file" id="sKeyFile" hidden /></label>
      ${field("sKeyPass", t("ssh.keyPass"), "password", 'dir="ltr" autocomplete="off"')}
    </div>
    ${field("sGw", t("ssh.udpgw"), "number", 'min="1" max="65535" placeholder="7300"')}
    ${field("sName", t("ssh.name"))}
    <p class="small">${t("ssh.udpNote")}</p>
    <div class="actions"><button class="primary" id="mOk">${edit ? t("btn.save") : t("add.go")}</button><button id="mCancel">${t("btn.dismiss")}</button></div></div>`;
  m.classList.remove("hidden");
  const val = (id: string) => $<HTMLInputElement>(id).value.trim();
  const set = (id: string, v: string | undefined) => { if (v != null) $<HTMLInputElement>(id).value = v; };
  // Parameters this form doesn't show (e.g. a pinned host key) are kept as they are.
  let extra: [string, string][] = [];
  const old = edit?.link ? parseLink(edit.link) : null;
  if (old) {
    set("sHost", old.host); set("sPort", old.port || "22"); set("sUser", old.cred.user); set("sPass", old.cred.password);
    set("sName", edit!.name);
    const get = (k: string) => old.params.find(([x]) => x === k)?.[1];
    const key = get("pk") ?? get("private_key");
    if (key) { $<HTMLInputElement>("sUseKey").checked = true; $("sKeyBox").classList.remove("hidden"); $<HTMLTextAreaElement>("sKey").value = key; set("sKeyPass", get("pkp")); }
    set("sGw", edit!.udpgw ? String(edit!.udpgw) : get("udpgw") ?? "");
    extra = old.params.filter(([k]) => !["pk", "private_key", "pkp", "udpgw"].includes(k));
  }
  $<HTMLInputElement>("sUseKey").onchange = (e) => $("sKeyBox").classList.toggle("hidden", !(e.target as HTMLInputElement).checked);
  $<HTMLInputElement>("sKeyFile").onchange = async (e) => {
    const f = (e.target as HTMLInputElement).files?.[0];
    if (f) $<HTMLTextAreaElement>("sKey").value = (await f.text()).trim();
  };
  $("mCancel").onclick = closeModal;
  m.onkeydown = (e) => { if (e.key === "Escape") closeModal(); };
  $("mOk").onclick = async () => {
    let host = val("sHost");
    const user = val("sUser");
    const pass = $<HTMLInputElement>("sPass").value;
    const useKey = $<HTMLInputElement>("sUseKey").checked;
    const key = useKey ? $<HTMLTextAreaElement>("sKey").value.trim() : "";
    // Accept "host:port" typed into the address field too.
    let port = val("sPort") || "22";
    const hp = /^([^:\[\]]+):(\d+)$/.exec(host);
    if (hp) { host = hp[1]; port = hp[2]; }
    if (!host || !user || (!pass && !key)) return toast(t("ssh.need"), true);
    const enc = encodeURIComponent;
    const hostPart = host.includes(":") && !host.startsWith("[") ? `[${host}]` : host;
    const q: string[] = [];
    if (key) {
      q.push("pk=" + enc(key));
      const kp = $<HTMLInputElement>("sKeyPass").value;
      if (kp) q.push("pkp=" + enc(kp));
    }
    const gw = val("sGw");
    if (gw && !(+gw >= 1 && +gw <= 65535)) return toast(t("ssh.udpgw") + ": 1–65535", true);
    if (gw) q.push("udpgw=" + gw);
    for (const [k, v] of extra) q.push(enc(k) + "=" + enc(v));
    const name = val("sName");
    const link = `ssh://${enc(user)}${pass ? ":" + enc(pass) : ""}@${hostPart}:${port}${q.length ? "?" + q.join("&") : ""}${name ? "#" + enc(name) : ""}`;
    if (edit) {
      if (await saveEdit(edit.id, name, link)) closeModal();
      return;
    }
    closeModal();
    await importText(link);
  };
  $("sHost").focus();
}
$("btnSsh").onclick = () => sshModal();

$("btnPaste").onclick = async () => {
  try {
    await importText((await readText()) ?? "");
  } catch {
    toast(t("clip.empty"), true);
  }
};
$<HTMLInputElement>("qrFile").onchange = async (e) => {
  const f = (e.target as HTMLInputElement).files?.[0];
  (e.target as HTMLInputElement).value = "";
  if (!f) return;
  const bmp = await createImageBitmap(f);
  const c = document.createElement("canvas");
  c.width = bmp.width; c.height = bmp.height;
  const ctx = c.getContext("2d")!;
  ctx.drawImage(bmp, 0, 0);
  const data = ctx.getImageData(0, 0, c.width, c.height);
  const code = jsQR(data.data, data.width, data.height);
  if (!code) return toast(t("qr.none"), true);
  await importText(code.data);
};
$("btnTestAll").onclick = async () => {
  if (testing) return;
  testing = true;
  $("btnTestAll").textContent = t("chips.testing");
  await call("test_delays", { ids: null });
  testing = false;
  $("btnTestAll").textContent = t("srv.testAll");
};
$("btnUpdateSubs").onclick = async () => {
  if (!snap?.subs.length) return toast(t("subs.none"), true);
  toast(t("subs.updating"));
  const n = await call<number>("update_subscription", { id: null });
  if (n != null) toast(t("sub.got", { n }));
};

// ---------- settings ----------
let autostartOn = false;
// ---------- updates ----------
let appVersion = "";

type UpdState =
  | { s: "idle" } | { s: "checking" } | { s: "latest" } | { s: "error"; msg: string }
  | { s: "available"; version: string; notes?: string | null; ready?: boolean }
  | { s: "downloading"; version: string; got: number; total: number | null }
  | { s: "installing" };
let upd: UpdState = { s: "idle" };

function renderUpdate() {
  const box = document.getElementById("updBox");
  const btn = document.getElementById("btnUpd") as HTMLButtonElement | null;
  if (!box || !btn) return;
  btn.disabled = upd.s === "checking" || upd.s === "downloading" || upd.s === "installing";
  btn.textContent = upd.s === "checking" ? t("upd.checking") : t("upd.check");
  switch (upd.s) {
    case "latest": box.innerHTML = `<div class="upd ok">${t("upd.latest")}</div>`; break;
    case "error": box.innerHTML = `<div class="upd bad">${esc(upd.msg)}</div>`; break;
    case "available":
      box.innerHTML = `<div class="upd new"><b>${t("upd.available", { v: esc(upd.version) })}</b>
        ${upd.notes ? `<div class="notes" dir="auto">${esc(upd.notes)}</div>` : ""}
        <div class="small">${upd.ready ? t("upd.ready") : `${t(MOBILE ? "upd.noteAndroid" : "upd.note")} ${t("upd.signed")}`}</div>
        <div><button class="primary" id="btnUpdGo">${t(upd.ready ? "upd.installReady" : "upd.install")}</button></div></div>`;
      $("btnUpdGo").onclick = installUpdate;
      break;
    case "downloading": {
      const pct = upd.total ? Math.min(100, Math.round((upd.got / upd.total) * 100)) : null;
      box.innerHTML = `<div class="upd new"><div>${t("upd.downloading", { p: pct != null ? pct + "%" : fmtBytes(upd.got) })}</div>
        <div class="bar"><i style="width:${pct ?? 30}%"></i></div></div>`;
      break;
    }
    case "installing": box.innerHTML = `<div class="upd new">${t("upd.installing")}</div>`; break;
    default: box.innerHTML = "";
  }
}

async function checkUpdate(): Promise<UpdState> {
  upd = { s: "checking" }; renderUpdate();
  try {
    const r = await invoke<{ available: boolean; version?: string; notes?: string | null }>("check_update");
    upd = r.available ? { s: "available", version: r.version!, notes: r.notes } : { s: "latest" };
  } catch (e) {
    upd = { s: "error", msg: String(e) };
  }
  renderUpdate();
  return upd;
}

async function installUpdate() {
  if (upd.s !== "available") return;
  const found = upd;
  upd = { s: "downloading", version: upd.version, got: 0, total: null }; renderUpdate();
  try {
    await invoke("install_update");
    // Android asks the user now, who may say no: the button stays usable.
    if (MOBILE) { upd = { ...found, ready: true }; renderUpdate(); }
  } catch (e) {
    upd = { s: "error", msg: String(e) }; renderUpdate();
  }
}

/** Phones: looks for a new version by itself, at most twice a day, and offers
 *  it. Without internet it stays quiet and tries again at the next chance. */
const AUTO_CHECK_MS = 12 * 3600e3, LATER_MS = 3 * 24 * 3600e3;
let lastAutoCheck = 0;
async function autoCheckUpdate() {
  if (!MOBILE || document.hidden || Date.now() - lastAutoCheck < AUTO_CHECK_MS) return;
  if (upd.s !== "idle" && upd.s !== "latest" && upd.s !== "error") return;
  lastAutoCheck = Date.now();
  const r = await checkUpdate();
  if (r.s === "error") { lastAutoCheck = 0; upd = { s: "idle" }; renderUpdate(); }
  else if (r.s === "available") offerUpdate(r.version, r.notes);
}

function offerUpdate(version: string, notes?: string | null) {
  const later = JSON.parse(localStorage.getItem("updLater") ?? "null") as { version: string; at: number } | null;
  if (later?.version === version && Date.now() - later.at < LATER_MS) return;
  const m = $("modal");
  // Something else is being asked: Settings shows the update anyway.
  if (!m.classList.contains("hidden")) return;
  m.innerHTML = `<div class="box" role="dialog" aria-modal="true" aria-labelledby="mt">
    <h3 id="mt">${t("upd.available", { v: esc(version) })}</h3>
    ${notes ? `<p dir="auto" style="white-space:pre-wrap">${esc(notes)}</p>` : ""}
    <p class="small">${t("upd.noteAndroid")}</p>
    <div class="actions">
      <button class="primary" id="mUpdGo">${t("upd.install")}</button>
      <button id="mUpdLater">${t("upd.later")}</button>
    </div></div>`;
  m.classList.remove("hidden");
  $("mUpdGo").onclick = () => {
    closeModal();
    showView("settings");
    document.getElementById("updBox")?.scrollIntoView({ block: "center" });
    installUpdate();
  };
  $("mUpdLater").onclick = () => {
    localStorage.setItem("updLater", JSON.stringify({ version, at: Date.now() }));
    closeModal();
  };
}
document.addEventListener("visibilitychange", () => { autoCheckUpdate(); });

async function renderSettings() {
  if (!snap) return;
  const s = snap.settings;
  if (!MOBILE) try { autostartOn = await autostartEnabled(); } catch { /* ignore */ }
  const sw = (id: string, on: boolean) => `<label class="switch"><input type="checkbox" id="${id}" ${on ? "checked" : ""} /><span></span></label>`;
  const opt = (title: Key, hint: Key, control: string) =>
    `<div class="opt"><div class="txt"><div>${t(title)}</div><div>${t(hint)}</div></div>${control}</div>`;
  const seg = (attr: string, cur: string, items: [string, string][]) =>
    `<div class="seg">${items.map(([v, label]) => `<button data-${attr}="${v}" class="${cur === v ? "on" : ""}">${label}</button>`).join("")}</div>`;
  $("settingsBox").innerHTML = `
  <div class="card"><h3>${t("set.connection")}</h3>
    ${MOBILE ? "" : opt("set.mode", "set.modeHint", seg("mode", s.mode, [["proxy", t("mode.proxy")], ["tun", "TUN"]]))}
    ${opt("set.core", "set.coreHint", seg("core", s.core === "xray" ? "xray" : "auto", [["auto", t("set.auto")], ["xray", "Xray"]]))}
    ${!MOBILE && s.mode === "proxy" ? opt("set.browserOnly", "set.browserOnlyHint", sw("optBrowserOnly", !!s.browser_only)) : ""}
    ${!MOBILE && s.mode === "tun" && !snap.elevated ? `<div class="note">${t("set.tunNote")} <button id="btnElevate">${t("admin.restart")}</button></div>` : ""}
  </div>
  <div class="card"><h3>${t("set.routing")}</h3>
    ${opt("set.bypass", "set.bypassHint", sw("optBypass", s.bypass_iran))}
    ${opt("set.frag", "set.fragHint", sw("optFrag", s.tls_fragment))}
    ${opt("set.dns", "set.dnsHint", `<select id="optDns"><option value="cloudflare">Cloudflare 1.1.1.1</option><option value="google">Google 8.8.8.8</option><option value="quad9">Quad9 9.9.9.9</option></select>`)}
  </div>
  <div class="card"><h3>${t("set.app")}</h3>
    ${opt("set.lang", "set.langHint", seg("lang", s.lang === "en" ? "en" : "fa", [["fa", "فارسی"], ["en", "English"]]))}
    <div class="opt opt-col"><div class="txt"><div>${t("set.theme")}</div><div>${t("set.themeHint")}</div></div>
      <div class="themes">${THEMES.map(([id, label, bg, ac]) => `<button data-theme="${id}" class="${(s.theme ?? "graphite") === id ? "on" : ""}" aria-pressed="${(s.theme ?? "graphite") === id}"><i style="background:${bg}"><b style="background:${ac}"></b></i>${t(label)}</button>`).join("")}</div></div>
    ${MOBILE ? "" : opt("set.autostart", "set.autostartHint", sw("optAutostart", autostartOn))}
    ${opt("set.autoConnect", "set.autoConnectHint", sw("optAuto", s.auto_connect))}
    ${MOBILE ? "" : opt("set.port", "set.portHint", `<input type="number" id="optPort" min="1024" max="65535" value="${s.mixed_port}" />`)}
    ${MOBILE ? "" : opt("set.lan", "set.lanHint", sw("optLan", s.allow_lan))}
  </div>
  <div class="card"><h3>${t("set.about")}</h3>
    <div class="muted">${t("set.aboutText")}</div>
    <div class="opt"><div class="txt"><div>${t("upd.version")}</div><div dir="ltr" class="ver" id="appVer">${esc(appVersion)}</div></div>
      <button class="primary" id="btnUpd">${t("upd.check")}</button></div>
    <div id="updBox"></div>
  </div>`;
  const ub = document.getElementById("btnUpd");
  if (ub) ub.onclick = () => { checkUpdate(); };
  if (!appVersion) getVersion().then((v) => { appVersion = v; const el = document.getElementById("appVer"); if (el) el.textContent = v; }).catch(() => {});
  renderUpdate();
  ($("optDns") as HTMLSelectElement).value = s.remote_dns;
  const save = (patch: Partial<Settings>) => call("save_settings", { settings: { ...snap!.settings, ...patch } });
  document.querySelectorAll<HTMLButtonElement>(".seg button[data-mode]").forEach((b) => (b.onclick = () => save({ mode: b.dataset.mode as Settings["mode"] })));
  document.querySelectorAll<HTMLButtonElement>(".seg button[data-core]").forEach((b) => (b.onclick = () => save({ core: b.dataset.core as Settings["core"] })));
  document.querySelectorAll<HTMLButtonElement>(".seg button[data-lang]").forEach((b) => (b.onclick = () => save({ lang: b.dataset.lang as Lang, lang_chosen: true })));
  document.querySelectorAll<HTMLButtonElement>(".themes button[data-theme]").forEach((b) => (b.onclick = () => save({ theme: b.dataset.theme as Settings["theme"] })));
  const el = document.getElementById("btnElevate");
  if (el) el.onclick = () => call("restart_as_admin");
  ($("optBypass") as HTMLInputElement).onchange = (e) => save({ bypass_iran: (e.target as HTMLInputElement).checked });
  ($("optFrag") as HTMLInputElement).onchange = (e) => save({ tls_fragment: (e.target as HTMLInputElement).checked });
  ($("optDns") as HTMLSelectElement).onchange = (e) => save({ remote_dns: (e.target as HTMLSelectElement).value });
  ($("optAuto") as HTMLInputElement).onchange = (e) => save({ auto_connect: (e.target as HTMLInputElement).checked });
  const bo = document.getElementById("optBrowserOnly") as HTMLInputElement | null;
  if (bo) bo.onchange = () => save({ browser_only: bo.checked });
  if (MOBILE) return;
  ($("optLan") as HTMLInputElement).onchange = (e) => save({ allow_lan: (e.target as HTMLInputElement).checked });
  ($("optPort") as HTMLInputElement).onchange = (e) => {
    const v = Number((e.target as HTMLInputElement).value);
    if (v >= 1024 && v <= 65535) save({ mixed_port: Math.round(v) });
    else toast(t("set.portRange"), true);
  };
  ($("optAutostart") as HTMLInputElement).onchange = async (e) => {
    try {
      if ((e.target as HTMLInputElement).checked) await enableAutostart();
      else await disableAutostart();
    } catch (err) { toast(String(err), true); }
  };
}

// ---------- logs ----------
function renderLogs() {
  const el = $("logs");
  const atBottom = el.scrollTop + el.clientHeight >= el.scrollHeight - 30;
  el.textContent = logLines.join("\n") || t("logs.none");
  if (atBottom) el.scrollTop = el.scrollHeight;
}
$("btnCopyLogs").onclick = async () => {
  await navigator.clipboard.writeText(logLines.join("\n")).catch(() => {});
  toast(t("copied"));
};
$("btnClearLogs").onclick = () => { logLines = []; renderLogs(); };

// ---------- wiring ----------
let lastSettingsJson = "";
// ---------- language and theme ----------
type ThemeName = "graphite" | "aurora" | "sunset" | "ocean" | "neon" | "cloud";
/** Theme picker entries: id, label key, background and accent swatches. */
const THEMES: [ThemeName | "system", Key, string, string][] = [
  ["graphite", "theme.graphite", "#0d0f13", "#4d8dff"],
  ["aurora", "theme.aurora", "#071316", "#2dd4bf"],
  ["sunset", "theme.sunset", "#121012", "#ff7a59"],
  ["ocean", "theme.ocean", "#08111f", "#38bdf8"],
  ["neon", "theme.neon", "#0a0a0a", "#c6f432"],
  ["cloud", "theme.cloud", "#f3f5f9", "#4f5bff"],
  ["system", "theme.system", "linear-gradient(135deg,#0d0f13 50%,#f3f5f9 50%)", "#4d8dff"],
];
/** Asked once, on first launch. English is the default and listed first. */
let langAsked = false;
function askLanguage() {
  langAsked = true;
  const m = $("modal");
  m.innerHTML = `<div class="box langpick" role="dialog" aria-modal="true" aria-labelledby="mt">
    <img src="/maxguard.svg" width="56" height="56" alt="" />
    <h3 id="mt">Choose your language<span lang="fa" dir="rtl">زبان برنامه را انتخاب کن</span></h3>
    <div class="langbtns">
      <button class="primary" data-pick="en" lang="en">English</button>
      <button data-pick="fa" lang="fa">فارسی</button>
    </div>
    <p>You can change it later in Settings.<span lang="fa" dir="rtl">بعداً از «تنظیمات» هم می‌توانی عوضش کنی.</span></p></div>`;
  m.classList.remove("hidden");
  const pick = (lang: Lang) => {
    closeModal();
    call("save_settings", { settings: { ...snap!.settings, lang, lang_chosen: true } });
  };
  m.querySelectorAll<HTMLButtonElement>("[data-pick]").forEach((b) => (b.onclick = () => pick(b.dataset.pick as Lang)));
  m.onkeydown = (e) => { if (e.key === "Escape") pick("en"); };
  m.querySelector<HTMLButtonElement>("[data-pick=en]")!.focus();
}

const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");
let lookKey = "";
function applyLook(st: Settings) {
  const lang: Lang = st.lang === "en" ? "en" : "fa";
  const known = THEMES.some(([id]) => id === st.theme);
  const theme = st.theme === "system" ? (darkQuery.matches ? "graphite" : "cloud") : known ? st.theme : "graphite";
  const key = lang + theme;
  if (key === lookKey) return;
  const langChanged = !lookKey.startsWith(lang);
  lookKey = key;
  setLang(lang);
  document.documentElement.lang = lang;
  document.documentElement.dir = lang === "en" ? "ltr" : "rtl";
  document.documentElement.dataset.theme = theme;
  if (MOBILE) {
    // Phone status and navigation bars take the theme's background.
    const bg = getComputedStyle(document.documentElement).getPropertyValue("--bg").trim();
    invoke("set_bar_color", { color: bg, light: theme === "cloud" }).catch(() => {});
  }
  document.querySelectorAll<HTMLElement>("[data-i18n]").forEach((el) => (el.textContent = t(el.dataset.i18n as Key)));
  document.querySelectorAll<HTMLElement>("[data-i18n-aria]").forEach((el) => el.setAttribute("aria-label", t(el.dataset.i18nAria as Key)));
  document.querySelectorAll<HTMLTextAreaElement>("[data-i18n-ph]").forEach((el) => (el.placeholder = t(el.dataset.i18nPh as Key)));
  if (langChanged) renderLogs();
}
darkQuery.addEventListener("change", () => {
  if (snap?.settings.theme === "system") { lookKey = ""; applyLook(snap.settings); }
});

function apply(s: Snapshot) {
  const prevPhase = snap?.phase;
  snap = s;
  applyLook(s.settings);
  if (!s.settings.lang_chosen && !langAsked) askLanguage();
  document.body.classList.toggle("locked", s.phase !== "off");
  renderHome();
  renderServers();
  const sj = JSON.stringify([s.settings, s.elevated]);
  if (sj !== lastSettingsJson) { lastSettingsJson = sj; renderSettings(); }
  if (prevPhase === "connecting" && s.phase === "off" && s.error === "need_admin") showAdminModal();
  // GitHub may be reachable only now.
  if (prevPhase && prevPhase !== "on" && s.phase === "on") setTimeout(autoCheckUpdate, 3000);
}

async function init() {
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window && (window as any).__TAURI_INTERNALS__?.invoke)) {
    (await import("./devmock")).installMock();
  }
  drawLand();
  mapGestures();
  await listen<Snapshot>("snapshot", (e) => apply(e.payload));
  await listen<{ delay: number | null }>("live_delay", (e) => {
    liveDelay = e.payload.delay;
    renderQuality();
  });
  await listen<{ got?: number; total?: number | null; installing?: boolean }>("update_progress", (e) => {
    if (e.payload.installing) upd = { s: "installing" };
    else if (upd.s === "downloading") upd = { ...upd, got: e.payload.got ?? 0, total: e.payload.total ?? null };
    renderUpdate();
  });
  await listen<Quality>("quality", (e) => {
    quality = e.payload;
    renderQuality();
  });
  await listen<typeof stats>("stats", (e) => {
    stats = e.payload;
    if (snap?.phase === "on") {
      $("stDown").textContent = fmtSpeed(stats.down);
      $("stUp").textContent = fmtSpeed(stats.up);
      $("stTotal").textContent = fmtBytes(stats.upTotal + stats.downTotal);
    }
  });
  await listen<string>("log", (e) => {
    logLines.push(e.payload);
    if (logLines.length > 500) logLines.shift();
    if (!$("view-logs").classList.contains("hidden")) renderLogs();
  });
  await listen<{ id: string; delay: number }>("delay", (e) => {
    const p = snap?.profiles.find((x) => x.id === e.payload.id);
    if (p) { p.delay = e.payload.delay; renderChips(); renderServers(); }
  });
  logLines = (await call<string[]>("get_logs")) ?? [];
  const s = await call<Snapshot>("get_snapshot");
  if (s) apply(s);
  setTimeout(autoCheckUpdate, 4000);
}
init();
