import { emit } from "@tauri-apps/api/event";
// Browser-only preview with fake data (never used inside the real app).
import { mockIPC } from "@tauri-apps/api/mocks";

const countries = [
  { code: "NL", lat: 52.2, lon: 5.3, fa: "هلند" }, { code: "DE", lat: 51, lon: 10, fa: "آلمان" },
  { code: "FI", lat: 61.9, lon: 25.7, fa: "فنلاند" }, { code: "US", lat: 39, lon: -98, fa: "آمریکا" },
  { code: "TR", lat: 39, lon: 35, fa: "ترکیه" }, { code: "IR", lat: 35.7, lon: 51.4, fa: "ایران" },
];
const snap: any = {
  phase: new URLSearchParams(location.search).get("phase") ?? "off", error: null, selected: "a", connected_id: "a",
  connected_at: Math.floor(Date.now() / 1000) - 83, elevated: false,
  home: { ip: "5.120.44.17", country: "IR", lat: 35.7, lon: 51.4 },
  exit: { ip: "185.107.56.23", country: "NL" },
  settings: { mode: "proxy", bypass_iran: true, tls_fragment: false, remote_dns: "cloudflare", mixed_port: 10820, allow_lan: false, auto_connect: false, core: "auto", lang: "en", lang_chosen: false, theme: "graphite" },
  subs: [{ id: "s1", name: "سرویس من", url: "https://x", updated_at: Math.floor(Date.now() / 1000) - 3600, upload: 2e9, download: 18e9, total: 50e9, expire: Math.floor(Date.now() / 1000) + 86400 * 12 }],
  profiles: [
    { id: "a", name: "🇳🇱 Netherlands-1", protocol: "VLESS", server: "nl1.example.com", port: 443, country: "NL", sub_id: "s1", delay: 182, outbound: null, xray: {}, link: "vless://b831381d-6324-4d53-ad4f-8cda48b30811@nl1.example.com:443?type=xhttp&security=reality&pbk=Z84J2IelR9ch3k8VtlVhhs5ycBUlXA7wHBWcBrjqnAw&sid=6ba85179e30d4fc2&sni=www.speedtest.net&fp=chrome&path=%2Fapi&mode=auto#%F0%9F%87%B3%F0%9F%87%B1%20Netherlands-1" },
    { id: "b", name: "🇳🇱 Netherlands-2", protocol: "VLESS", server: "nl2.example.com", port: 443, country: "NL", sub_id: "s1", delay: 240 },
    { id: "c", name: "🇩🇪 Germany Reality", protocol: "VLESS", server: "de.example.com", port: 443, country: "DE", sub_id: "s1", delay: 310 },
    { id: "d", name: "Finland TUIC", protocol: "TUIC", server: "fi.example.com", port: 443, country: "FI", sub_id: "s1", delay: 520 },
    { id: "e", name: "US Trojan", protocol: "Trojan", server: "us.example.com", port: 443, country: "US", sub_id: "s1", delay: 1290 },
    { id: "g", name: "SSH آلمان", protocol: "SSH", server: "ssh.example.com", port: 22, country: "DE", sub_id: null, delay: 95, outbound: { type: "ssh" }, udpgw: 7300, link: "ssh://ali:secret@ssh.example.com:22?udpgw=7300#SSH" },
    { id: "f", name: "ترکیه شخصی", protocol: "Shadowsocks", server: "1.2.3.4", port: 8388, country: "TR", sub_id: null, delay: -1 },
  ],
  countries,
};
// Palette previews (palettes.html): ?lang=fa&pal=<id> applies the parent page's colors.
{
  const q = new URLSearchParams(location.search);
  if (q.get("lang")) { snap.settings.lang = q.get("lang"); snap.settings.lang_chosen = true; }
  const vars = q.get("pal") && (window.parent as any).PALETTES?.[q.get("pal")!];
  if (vars) {
    const st = document.createElement("style");
    st.textContent = ":root:root:root{" + Object.entries(vars).map(([k, v]) => `--${k}:${v};`).join("") + "}";
    document.head.appendChild(st);
  }
}
export function installMock() {
  mockIPC((cmd, args: any) => {
    if (cmd === "get_snapshot") return snap;
    if (cmd === "get_logs") return ["+0330 2026-12-12 19:40:01 INFO router: updated default interface Ethernet", "+0330 2026-12-12 19:40:01 INFO inbound/mixed[mixed-in]: tcp server started at 127.0.0.1:10820", "+0330 2026-12-12 19:40:01 INFO sing-box started (0.31s)"];
    if (cmd === "select_profile") {
      if (snap.phase !== "off" && args.id !== snap.selected) throw "برای تغییر سرور اول «قطع اتصال» را بزن";
      snap.selected = args.id; setTimeout(() => emit("snapshot", { ...snap })); return null;
    }
    if (cmd === "plugin:app|version") return "1.3.0";
    if (cmd === "check_update") return new Promise((r) => setTimeout(() => r({ current: "1.3.0", available: true, version: "1.3.1", notes: "• رفع مشکل تست سرورها\n• پینگ واقعی" }), 700));
    if (cmd === "install_update") return new Promise((r) => { let got = 0; const iv = setInterval(() => { got += 7e6; emit("update_progress", { got: Math.min(got, 34e6), total: 34e6 }); if (got >= 34e6) { clearInterval(iv); if (!/Android/i.test(navigator.userAgent)) emit("update_progress", { installing: true }); r(null); } }, 400); });
    if (cmd === "update_profile") { const p = snap.profiles.find((x: any) => x.id === args.id); if (p) { if (args.name) p.name = args.name; if (args.link) p.link = args.link; } setTimeout(() => emit("snapshot", { ...snap })); return null; }
    if (cmd === "connect" || cmd === "disconnect") { snap.phase = cmd === "connect" ? "on" : "off"; setTimeout(() => emit("snapshot", { ...snap })); if (cmd === "connect") { let n = 0; const iv = setInterval(() => { if (n > 3) return clearInterval(iv); const q = [[116, null, 0], [118, 2, 0], [115, 3, 0], [114, 3, 0]]; emit("live_delay", { delay: 262 }); emit("quality", { ping: q[n][0], jitter: q[n][1], loss: q[n][2], n: n + 1 }); n++; }, 1500); } return null; }
    if (cmd === "save_settings") { snap.settings = args.settings; setTimeout(() => emit("snapshot", { ...snap })); return null; }
    if (cmd === "plugin:autostart|is_enabled") return false;
    return null;
  }, { shouldMockEvents: true });
}
