import "./styles.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { readText } from "@tauri-apps/plugin-clipboard-manager";
import { enable as enableAutostart, disable as disableAutostart, isEnabled as autostartEnabled } from "@tauri-apps/plugin-autostart";
import jsQR from "jsqr";
import land from "./land.json";

// ---------- types ----------
type Phase = "off" | "connecting" | "on";
interface Profile {
  id: string; name: string; protocol: string; server: string; port: number;
  country?: string | null; country_src?: string | null; sub_id?: string | null; delay?: number | null;
  outbound?: unknown; xray?: unknown;
}
interface Sub {
  id: string; name: string; url: string; updated_at?: number | null; upload?: number | null;
  download?: number | null; total?: number | null; expire?: number | null; error?: string | null;
}
interface Settings {
  mode: "proxy" | "tun"; bypass_iran: boolean; tls_fragment: boolean; remote_dns: string;
  mixed_port: number; allow_lan: boolean; auto_connect: boolean; core: "auto" | "xray";
}
interface IpInfo { ip: string; country?: string | null; city?: string | null; lat?: number | null; lon?: number | null; }
interface Country { code: string; lat: number; lon: number; fa: string; }
interface Snapshot {
  phase: Phase; error?: string | null; selected?: string | null; connected_id?: string | null;
  connected_at?: number | null; profiles: Profile[]; subs: Sub[]; settings: Settings; elevated: boolean;
  home?: IpInfo | null; exit?: IpInfo | null; engine?: string | null; countries: Country[];
}

let snap: Snapshot | null = null;
let stats = { up: 0, down: 0, upTotal: 0, downTotal: 0 };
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
  if (d === -2) return { t: "نامعتبر", c: "d-bad" };
  if (d < 0) return { t: "قطع", c: "d-bad" };
  return { t: `${d}ms`, c: d < 600 ? "d-good" : d < 1300 ? "d-mid" : "d-bad" };
}
function country(code?: string | null): Country | undefined {
  if (!code || !snap) return undefined;
  return snap.countries.find((c) => c.code === code.toUpperCase());
}
function countryName(code?: string | null) {
  return country(code)?.fa ?? (code ? code.toUpperCase() : "نامشخص");
}
function project(lat: number, lon: number): [number, number] {
  return [((lon + 180) / land.step) * 10, ((land.top - lat) / land.step) * 10];
}
function selectedProfile() {
  return snap?.profiles.find((p) => p.id === snap?.selected);
}
let toastTimer = 0;
function toast(msg: string, isErr = false) {
  const t = $("toast");
  t.textContent = msg;
  t.classList.toggle("err", isErr);
  t.classList.remove("hidden");
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => t.classList.add("hidden"), isErr ? 7000 : 3500);
}
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T | undefined> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    handleError(String(e));
    return undefined;
  }
}
function handleError(e: string) {
  if (e === "need_admin") showAdminModal();
  else toast(e, true);
}

// ---------- modal ----------
function closeModal() {
  $("modal").classList.add("hidden");
  $("modal").innerHTML = "";
}
function showAdminModal() {
  const m = $("modal");
  m.innerHTML = `<div class="box" role="dialog" aria-modal="true" aria-labelledby="mt">
    <h3 id="mt">حالت TUN دسترسی مدیر لازم دارد</h3>
    <p>برای اینکه همه برنامه‌های ویندوز از VPN رد شوند، برنامه باید با دسترسی Administrator اجرا شود. یا می‌توانی حالت «پراکسی سیستم» را انتخاب کنی که این دسترسی را لازم ندارد.</p>
    <div class="actions">
      <button class="primary" id="mAdmin">اجرای مجدد با دسترسی مدیر</button>
      <button id="mProxy">استفاده از پراکسی سیستم</button>
      <button id="mClose">بستن</button>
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
      <div class="actions"><button class="primary" id="mOk">ذخیره</button><button id="mCancel">انصراف</button></div></div>`;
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
function confirmModal(title: string, text: string, okLabel: string): Promise<boolean> {
  return new Promise((resolve) => {
    const m = $("modal");
    m.innerHTML = `<div class="box" role="dialog" aria-modal="true" aria-labelledby="mt">
      <h3 id="mt">${esc(title)}</h3><p>${esc(text)}</p>
      <div class="actions"><button class="primary" id="mOk">${esc(okLabel)}</button><button id="mCancel">انصراف</button></div></div>`;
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
    html += `<g class="pin ${isSel ? "sel" : ""} ${allDead ? "dead" : ""}" data-cc="${code}" tabindex="0" role="button" aria-label="${esc(c.fa)}، ${list.length} سرور">`;
    if (isSel && phase === "on") html += `<circle class="ring" cx="${x}" cy="${y}" r="6"></circle>`;
    html += `<circle class="dot" cx="${x}" cy="${y}" r="${r}"></circle>`;
    if (list.length > 1) html += `<text class="count" x="${x}" y="${y}">${list.length}</text>`;
    html += `<title>${esc(c.fa)} · ${list.length} سرور</title></g>`;
    if (isSel) html += `<text class="label" x="${x}" y="${y - 18}" text-anchor="middle">${esc(c.fa)}</text>`;
  }
  html += `<circle class="homepin" cx="${home[0]}" cy="${home[1]}" r="7"></circle>`;
  html += `<text class="homelabel" x="${home[0]}" y="${home[1] + 24}" text-anchor="middle">شما</text>`;
  layer.innerHTML = html;
  layer.querySelectorAll<SVGGElement>(".pin").forEach((pin) => {
    const pick = () => {
      const cc = pin.dataset.cc!;
      filterCountry = filterCountry === cc ? null : cc;
      // Select the fastest known server in that country.
      const list = snap!.profiles.filter((p) => p.country?.toUpperCase() === cc);
      if (filterCountry && list.length && !list.some((p) => p.id === snap!.selected)) {
        const best = [...list].sort((a, b) => score(a) - score(b))[0];
        call("select_profile", { id: best.id });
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
    title.classList.add("on");
    const cc = snap.exit?.country ?? sel?.country;
    title.textContent = `متصل${cc ? " به " + countryName(cc) : ""}`;
    sub.textContent = `${sel?.name ?? ""} · ${sel?.protocol ?? ""} · ${snap.settings.mode === "tun" ? "حالت TUN" : "پراکسی سیستم"}${snap.phase === "on" && snap.engine ? ` · ${snap.engine}` : ""}`;
  } else if (phase === "connecting") {
    title.classList.add("wait");
    title.textContent = "در حال اتصال…";
    sub.textContent = sel ? `برقراری ارتباط با ${sel.name}` : "";
  } else if (snap.error && snap.error !== "need_admin") {
    title.classList.add("err");
    title.textContent = "اتصال برقرار نشد";
    sub.textContent = snap.error;
    sub.title = snap.error;
  } else {
    title.textContent = "محافظت نشده";
    sub.textContent = snap.profiles.length ? (sel ? `سرور انتخابی: ${sel.name}` : "یک سرور انتخاب کن") : "از بخش «سرورها» کانفیگ یا لینک سابسکریپشن اضافه کن";
  }
  const btn = $<HTMLButtonElement>("connectBtn");
  btn.className = "connect" + (phase === "on" ? " on" : phase === "connecting" ? " wait" : "");
  btn.textContent = phase === "on" ? "قطع اتصال" : phase === "connecting" ? "لغو" : "اتصال";
  $("stPing").textContent = sel?.delay && sel.delay > 0 ? `${sel.delay}ms` : "—";
  if (phase !== "on") {
    $("stDown").textContent = "—";
    $("stUp").textContent = "—";
    $("stTotal").textContent = "—";
  }
  const ip = phase === "on" ? snap.exit : snap.home;
  $("ipbox").innerHTML = ip
    ? `IP ${phase === "on" ? "خروجی" : "شما"}: <b>${esc(ip.ip)}</b>${ip.country ? " · " + esc(countryName(ip.country)) : ""}`
    : phase === "on" ? "در حال بررسی IP خروجی…" : "";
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
  if (snap.profiles.length > 1) html += `<button class="chip filter" id="chipBest">${testing ? "در حال تست…" : "اتصال به سریع‌ترین"}</button>`;
  if (filterCountry) html += `<button class="chip filter" id="chipAll">${esc(countryName(filterCountry))} ✕</button>`;
  for (const p of list.slice(0, 40)) {
    const d = fmtDelay(p.delay);
    html += `<button class="chip ${p.id === snap.selected ? "sel" : ""}" data-id="${esc(p.id)}" title="${esc(p.name)}">
      <span class="cc">${esc(p.country ?? "?")}</span><span class="nm">${esc(p.name)}</span><span class="d ${d.c}">${d.t}</span></button>`;
  }
  wrap.innerHTML = html;
  wrap.querySelectorAll<HTMLButtonElement>(".chip[data-id]").forEach((b) => (b.onclick = () => call("select_profile", { id: b.dataset.id })));
  const best = document.getElementById("chipBest");
  if (best) best.onclick = async () => { if (testing) return; testing = true; renderChips(); await call("connect_best"); testing = false; renderChips(); };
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
    box.innerHTML = `<div class="empty"><b>هنوز سروری اضافه نکرده‌ای</b>لینک کانفیگ (vless، vmess، trojan، ss، hy2، tuic) یا لینک سابسکریپشن را با دکمه «افزودن» یا «از کلیپ‌بورد» وارد کن.</div>`;
    return;
  }
  const row = (p: Profile) => {
    const d = fmtDelay(p.delay);
    return `<div class="row ${p.id === snap!.selected ? "sel" : ""}" data-id="${esc(p.id)}">
      <span class="cc" title="${esc(countryName(p.country))}">${esc(p.country ?? "?")}</span>
      <div class="nm"><div>${esc(p.name)}</div><div class="proto">${esc(p.protocol)}${p.outbound === null ? " · Xray" : ""} · ${esc(p.server)}:${p.port}</div></div>
      <span class="delay ${d.c}">${d.t}</span>
      <button class="iconbtn" data-act="test" data-id="${esc(p.id)}">تست</button>
      <button class="iconbtn" data-act="country" data-id="${esc(p.id)}">کشور</button>
      <button class="iconbtn" data-act="rename" data-id="${esc(p.id)}">تغییر نام</button>
      <button class="iconbtn danger" data-act="del" data-id="${esc(p.id)}">حذف</button></div>`;
  };
  let html = "";
  for (const s of snap.subs) {
    const items = snap.profiles.filter((p) => p.sub_id === s.id);
    const used = (s.upload ?? 0) + (s.download ?? 0);
    const pct = s.total ? Math.min(100, (used / s.total) * 100) : 0;
    const days = s.expire ? Math.ceil((s.expire * 1000 - Date.now()) / 86400000) : null;
    html += `<div class="group"><div class="group-head">
      <div><div class="title">${esc(s.name)}</div>
      <div class="meta">${items.length} سرور${s.updated_at ? " · به‌روزرسانی " + new Date(s.updated_at * 1000).toLocaleString("fa-IR") : ""}</div>
      ${s.error ? `<div class="err">${esc(s.error)}</div>` : ""}</div>
      <span class="grow"></span>
      ${s.total ? `<div><div class="meta">${fmtBytes(used)} از ${fmtBytes(s.total)}</div><div class="usage"><i style="width:${pct}%"></i></div></div>` : ""}
      ${days != null ? `<div class="meta">${days > 0 ? days + " روز مانده" : "منقضی شده"}</div>` : ""}
      <button class="iconbtn" data-sact="update" data-id="${esc(s.id)}">به‌روزرسانی</button>
      <button class="iconbtn" data-sact="rename" data-id="${esc(s.id)}">تغییر نام</button>
      <button class="iconbtn danger" data-sact="del" data-id="${esc(s.id)}">حذف</button></div>
      ${items.map(row).join("")}</div>`;
  }
  const singles = snap.profiles.filter((p) => !p.sub_id);
  if (singles.length) html += `<div class="group"><div class="group-head"><div class="title">کانفیگ‌های تکی</div></div>${singles.map(row).join("")}</div>`;
  box.innerHTML = html;
}

$("serverList").addEventListener("click", async (e) => {
  const t = e.target as HTMLElement;
  const btn = t.closest<HTMLButtonElement>("button");
  if (btn?.dataset.act) {
    const id = btn.dataset.id!;
    const p = snap?.profiles.find((x) => x.id === id);
    if (btn.dataset.act === "del" && p && (await confirmModal("حذف سرور", `«${p.name}» حذف شود؟`, "حذف"))) call("delete_profile", { id });
    if (btn.dataset.act === "rename" && p) {
      const n = await promptModal("نام جدید", p.name);
      if (n) call("rename_profile", { id, name: n });
    }
    if (btn.dataset.act === "test") { btn.textContent = "…"; await call("test_delays", { ids: [id] }); }
    if (btn.dataset.act === "country" && p) {
      const v = await promptModal("کد دو حرفی کشور (مثلاً DE، NL، US) — خالی برای تشخیص خودکار", p.country ?? "");
      call("set_profile_country", { id, country: v ? v.toUpperCase().slice(0, 2) : null });
    }
    return;
  }
  if (btn?.dataset.sact) {
    const id = btn.dataset.id!;
    const s = snap?.subs.find((x) => x.id === id);
    if (btn.dataset.sact === "update") {
      btn.textContent = "…";
      const n = await call<number>("update_subscription", { id });
      if (n != null) toast(`${n} سرور دریافت شد`);
    }
    if (btn.dataset.sact === "rename" && s) {
      const n = await promptModal("نام سابسکریپشن", s.name);
      if (n) call("rename_subscription", { id, name: n });
    }
    if (btn.dataset.sact === "del" && s && (await confirmModal("حذف سابسکریپشن", `«${s.name}» و همه سرورهایش حذف شود؟`, "حذف"))) call("delete_subscription", { id });
    return;
  }
  const rowEl = t.closest<HTMLElement>(".row");
  if (rowEl?.dataset.id) call("select_profile", { id: rowEl.dataset.id });
});

async function importText(text: string) {
  if (!text.trim()) return toast("متنی برای افزودن پیدا نشد", true);
  toast("در حال افزودن…");
  const r = await call<{ added: number; subs: number; errors: string[] }>("import_text", { text });
  if (!r) return;
  if (r.added || r.subs) toast(`${r.added} سرور اضافه شد${r.errors.length ? ` · ${r.errors.length} مورد خطا: ${r.errors[0]}` : ""}`, false);
  else toast(r.errors[0] ?? "چیزی اضافه نشد", true);
}
$("btnAdd").onclick = () => { $("addBox").classList.remove("hidden"); $("addText").focus(); };
$("btnAddCancel").onclick = () => $("addBox").classList.add("hidden");
$("btnAddGo").onclick = async () => {
  const ta = $<HTMLTextAreaElement>("addText");
  await importText(ta.value);
  ta.value = "";
  $("addBox").classList.add("hidden");
};
$("btnPaste").onclick = async () => {
  try {
    await importText((await readText()) ?? "");
  } catch {
    toast("کلیپ‌بورد خالی است یا متن ندارد", true);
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
  if (!code) return toast("QR کدی در این تصویر پیدا نشد", true);
  await importText(code.data);
};
$("btnTestAll").onclick = async () => {
  if (testing) return;
  testing = true;
  $("btnTestAll").textContent = "در حال تست…";
  await call("test_delays", { ids: null });
  testing = false;
  $("btnTestAll").textContent = "تست پینگ همه";
};
$("btnUpdateSubs").onclick = async () => {
  if (!snap?.subs.length) return toast("سابسکریپشنی اضافه نشده", true);
  toast("در حال به‌روزرسانی…");
  const n = await call<number>("update_subscription", { id: null });
  if (n != null) toast(`${n} سرور دریافت شد`);
};

// ---------- settings ----------
let autostartOn = false;
async function renderSettings() {
  if (!snap) return;
  const s = snap.settings;
  try { autostartOn = await autostartEnabled(); } catch { /* ignore */ }
  const sw = (id: string, on: boolean) => `<label class="switch"><input type="checkbox" id="${id}" ${on ? "checked" : ""} /><span></span></label>`;
  $("settingsBox").innerHTML = `
  <div class="card"><h3>حالت اتصال</h3>
    <div class="opt"><div class="txt"><div>نوع اتصال</div><div>پراکسی سیستم برای مرورگر و بیشتر برنامه‌ها کافی است. TUN همه ترافیک ویندوز (حتی بازی‌ها) را رد می‌کند.</div></div>
      <div class="seg"><button data-mode="proxy" class="${s.mode === "proxy" ? "on" : ""}">پراکسی سیستم</button><button data-mode="tun" class="${s.mode === "tun" ? "on" : ""}">TUN</button></div></div>
    <div class="opt"><div class="txt"><div>هسته</div><div>خودکار: sing-box، و Xray فقط برای کانفیگ‌هایی که sing-box نمی‌شناسد (XHTTP، mKCP). Xray: همه کانفیگ‌های VLESS، VMess، Trojan و Shadowsocks با Xray.</div></div>
      <div class="seg"><button data-core="auto" class="${s.core !== "xray" ? "on" : ""}">خودکار</button><button data-core="xray" class="${s.core === "xray" ? "on" : ""}">Xray</button></div></div>
    ${s.mode === "tun" && !snap.elevated ? `<div class="note">حالت TUN دسترسی مدیر لازم دارد. <button id="btnElevate">اجرای مجدد با دسترسی مدیر</button></div>` : ""}
  </div>
  <div class="card"><h3>مسیریابی و ضدفیلتر</h3>
    <div class="opt"><div class="txt"><div>سایت‌های ایرانی مستقیم</div><div>سایت‌ها و IPهای ایران بدون VPN باز می‌شوند (سریع‌تر، و بانک‌ها مشکل نمی‌دهند).</div></div>${sw("optBypass", s.bypass_iran)}</div>
    <div class="opt"><div class="txt"><div>تکه‌تکه کردن TLS (Fragment)</div><div>اگر وصل نمی‌شوی امتحان کن؛ ممکن است کمی سرعت را کم کند.</div></div>${sw("optFrag", s.tls_fragment)}</div>
    <div class="opt"><div class="txt"><div>DNS امن</div><div>DNS از داخل تونل پرسیده می‌شود.</div></div>
      <select id="optDns"><option value="cloudflare">Cloudflare 1.1.1.1</option><option value="google">Google 8.8.8.8</option><option value="quad9">Quad9 9.9.9.9</option></select></div>
  </div>
  <div class="card"><h3>برنامه</h3>
    <div class="opt"><div class="txt"><div>اجرا با روشن شدن ویندوز</div><div>برنامه کنار ساعت ویندوز باز می‌شود.</div></div>${sw("optAutostart", autostartOn)}</div>
    <div class="opt"><div class="txt"><div>اتصال خودکار هنگام باز شدن</div><div>به آخرین سرور انتخابی وصل می‌شود.</div></div>${sw("optAuto", s.auto_connect)}</div>
    <div class="opt"><div class="txt"><div>پورت پراکسی محلی</div><div>HTTP و SOCKS روی 127.0.0.1</div></div><input type="number" id="optPort" min="1024" max="65535" value="${s.mixed_port}" /></div>
    <div class="opt"><div class="txt"><div>اشتراک‌گذاری در شبکه محلی</div><div>دستگاه‌های دیگر همین شبکه بتوانند از این پراکسی استفاده کنند.</div></div>${sw("optLan", s.allow_lan)}</div>
  </div>
  <div class="card"><h3>درباره</h3>
    <div class="muted">پل ۱٫۰ · هسته sing-box 1.14.9 (GPL-3.0) · پایگاه داده کشورها DB-IP Lite (CC BY 4.0، db-ip.com) · قوانین ایران از Chocolate4U/Iran-sing-box-rules (GPL-3.0) · نقشه از Natural Earth</div>
  </div>`;
  ($("optDns") as HTMLSelectElement).value = s.remote_dns;
  const save = (patch: Partial<Settings>) => call("save_settings", { settings: { ...snap!.settings, ...patch } });
  document.querySelectorAll<HTMLButtonElement>(".seg button[data-mode]").forEach((b) => (b.onclick = () => save({ mode: b.dataset.mode as Settings["mode"] })));
  document.querySelectorAll<HTMLButtonElement>(".seg button[data-core]").forEach((b) => (b.onclick = () => save({ core: b.dataset.core as Settings["core"] })));
  const el = document.getElementById("btnElevate");
  if (el) el.onclick = () => call("restart_as_admin");
  ($("optBypass") as HTMLInputElement).onchange = (e) => save({ bypass_iran: (e.target as HTMLInputElement).checked });
  ($("optFrag") as HTMLInputElement).onchange = (e) => save({ tls_fragment: (e.target as HTMLInputElement).checked });
  ($("optDns") as HTMLSelectElement).onchange = (e) => save({ remote_dns: (e.target as HTMLSelectElement).value });
  ($("optAuto") as HTMLInputElement).onchange = (e) => save({ auto_connect: (e.target as HTMLInputElement).checked });
  ($("optLan") as HTMLInputElement).onchange = (e) => save({ allow_lan: (e.target as HTMLInputElement).checked });
  ($("optPort") as HTMLInputElement).onchange = (e) => {
    const v = Number((e.target as HTMLInputElement).value);
    if (v >= 1024 && v <= 65535) save({ mixed_port: Math.round(v) });
    else toast("پورت باید بین 1024 و 65535 باشد", true);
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
  el.textContent = logLines.join("\n") || "هنوز پیامی نیست.";
  if (atBottom) el.scrollTop = el.scrollHeight;
}
$("btnCopyLogs").onclick = async () => {
  await navigator.clipboard.writeText(logLines.join("\n")).catch(() => {});
  toast("کپی شد");
};
$("btnClearLogs").onclick = () => { logLines = []; renderLogs(); };

// ---------- wiring ----------
let lastSettingsJson = "";
function apply(s: Snapshot) {
  const prevPhase = snap?.phase;
  snap = s;
  renderHome();
  renderServers();
  const sj = JSON.stringify([s.settings, s.elevated]);
  if (sj !== lastSettingsJson) { lastSettingsJson = sj; renderSettings(); }
  if (prevPhase === "connecting" && s.phase === "off" && s.error === "need_admin") showAdminModal();
}

async function init() {
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window && (window as any).__TAURI_INTERNALS__?.invoke)) {
    (await import("./devmock")).installMock();
  }
  drawLand();
  await listen<Snapshot>("snapshot", (e) => apply(e.payload));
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
}
init();
