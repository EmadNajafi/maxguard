// Share links ⇄ editable fields, for the config editor. The backend parses the
// rebuilt link with the same code as importing, so this only has to split and
// join the link text faithfully.

export interface LinkParts {
  scheme: string; // vless, vmess, trojan, ss, hy2, hysteria2, tuic, ssh
  name: string;
  host: string;
  port: string;
  /** Credentials, per scheme: id (UUID), password, method (ss). */
  cred: Record<string, string>;
  /** Query parameters (or, for vmess, the other JSON fields), in order. */
  params: [string, string][];
}

const dec = (s: string) => {
  try { return decodeURIComponent(s); } catch { return s; }
};
/** In query values "+" means a space; in passwords and names it is a plus
 *  sign (the backend's parser does the same). */
const decQuery = (s: string) => dec(s.replace(/\+/g, "%20"));
const enc = encodeURIComponent;

function b64decode(s: string): string | null {
  try {
    let t = s.trim().replace(/-/g, "+").replace(/_/g, "/");
    while (t.length % 4) t += "=";
    const bin = atob(t);
    return new TextDecoder().decode(Uint8Array.from(bin, (c) => c.charCodeAt(0)));
  } catch {
    return null;
  }
}
function b64encode(s: string, url = false): string {
  const bytes = new TextEncoder().encode(s);
  let bin = "";
  bytes.forEach((b) => (bin += String.fromCharCode(b)));
  const out = btoa(bin);
  return url ? out.replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "") : out;
}

/** `user@host:port?query#name` without URL normalisation. */
function splitUrl(rest: string) {
  let name = "";
  const h = rest.indexOf("#");
  if (h >= 0) { name = dec(rest.slice(h + 1)); rest = rest.slice(0, h); }
  let query = "";
  const q = rest.indexOf("?");
  if (q >= 0) { query = rest.slice(q + 1); rest = rest.slice(0, q); }
  rest = rest.replace(/\/+$/, "");
  let user = "";
  const at = rest.lastIndexOf("@");
  if (at >= 0) { user = rest.slice(0, at); rest = rest.slice(at + 1); }
  rest = rest.split("/")[0];
  let host = rest, port = "";
  if (rest.startsWith("[")) {
    const e = rest.indexOf("]");
    host = rest.slice(1, e);
    port = rest.slice(e + 1).replace(/^:/, "");
  } else {
    const c = rest.lastIndexOf(":");
    if (c >= 0) { host = rest.slice(0, c); port = rest.slice(c + 1); }
  }
  const params: [string, string][] = query
    ? query.split("&").filter(Boolean).map((p) => {
        const i = p.indexOf("=");
        return i < 0 ? [dec(p), ""] : [dec(p.slice(0, i)), decQuery(p.slice(i + 1))];
      })
    : [];
  return { user, host, port, params, name };
}

const hostPart = (h: string) => (h.includes(":") && !h.startsWith("[") ? `[${h}]` : h);
const queryOf = (params: [string, string][]) => {
  const q = params.filter(([k]) => k.trim()).map(([k, v]) => `${enc(k.trim())}=${enc(v)}`).join("&");
  return q ? "?" + q : "";
};

export function parseLink(link: string): LinkParts | null {
  const m = /^([a-z0-9]+):\/\/(.*)$/is.exec(link.trim());
  if (!m) return null;
  const scheme = m[1].toLowerCase();
  const rest = m[2];
  if (scheme === "vmess") {
    const json = b64decode(rest.split("#")[0]);
    if (!json) return null;
    let o: Record<string, unknown>;
    try { o = JSON.parse(json); } catch { return null; }
    const params: [string, string][] = Object.entries(o)
      .filter(([k]) => !["ps", "add", "port", "id"].includes(k))
      .map(([k, v]) => [k, v == null ? "" : String(v)]);
    return { scheme, name: String(o.ps ?? ""), host: String(o.add ?? ""), port: String(o.port ?? ""), cred: { id: String(o.id ?? "") }, params };
  }
  if (scheme === "ss") {
    let r = rest;
    // Legacy form: the whole `method:password@host:port` is base64.
    if (!r.split("#")[0].split("?")[0].includes("@")) {
      const [body, ...tail] = r.split("#");
      const decoded = b64decode(body.split("?")[0]);
      if (!decoded) return null;
      r = decoded + (body.includes("?") ? "?" + body.split("?")[1] : "") + (tail.length ? "#" + tail.join("#") : "");
    }
    const u = splitUrl(r);
    let info = dec(u.user);
    if (!info.includes(":")) info = b64decode(u.user) ?? info;
    const i = info.indexOf(":");
    return { scheme, name: u.name, host: u.host, port: u.port, cred: { method: i < 0 ? info : info.slice(0, i), password: i < 0 ? "" : info.slice(i + 1) }, params: u.params };
  }
  const u = splitUrl(rest);
  const user = dec(u.user);
  let cred: Record<string, string>;
  if (scheme === "vless") cred = { id: user };
  else if (scheme === "tuic" || scheme === "ssh") {
    const i = u.user.indexOf(":");
    cred = scheme === "tuic"
      ? { id: dec(i < 0 ? u.user : u.user.slice(0, i)), password: i < 0 ? "" : dec(u.user.slice(i + 1)) }
      : { user: dec(i < 0 ? u.user : u.user.slice(0, i)), password: i < 0 ? "" : dec(u.user.slice(i + 1)) };
  } else cred = { password: user };
  return { scheme, name: u.name, host: u.host, port: u.port, cred, params: u.params };
}

export function buildLink(p: LinkParts): string {
  const name = p.name ? "#" + enc(p.name) : "";
  const hp = `${hostPart(p.host.trim())}:${p.port.trim()}`;
  switch (p.scheme) {
    case "vmess": {
      const o: Record<string, string> = { v: "2", ps: p.name, add: p.host.trim(), port: p.port.trim(), id: p.cred.id ?? "" };
      for (const [k, v] of p.params) if (k.trim() && k !== "v") o[k.trim()] = v;
      return "vmess://" + b64encode(JSON.stringify(o));
    }
    case "ss": {
      const method = p.cred.method ?? "", pw = p.cred.password ?? "";
      // SIP002: 2022 ciphers take the plain (percent-encoded) form, others base64.
      const info = method.startsWith("2022-") ? `${enc(method)}:${enc(pw)}` : b64encode(`${method}:${pw}`, true);
      return `ss://${info}@${hp}${queryOf(p.params)}${name}`;
    }
    case "tuic":
      return `tuic://${enc(p.cred.id ?? "")}:${enc(p.cred.password ?? "")}@${hp}${queryOf(p.params)}${name}`;
    case "ssh":
      return `ssh://${enc(p.cred.user ?? "")}${p.cred.password ? ":" + enc(p.cred.password) : ""}@${hp}${queryOf(p.params)}${name}`;
    case "vless":
      return `vless://${enc(p.cred.id ?? "")}@${hp}${queryOf(p.params)}${name}`;
    default:
      return `${p.scheme}://${enc(p.cred.password ?? "")}@${hp}${queryOf(p.params)}${name}`;
  }
}

/** Suggestions for common parameter values. */
export const PARAM_OPTIONS: Record<string, string[]> = {
  type: ["tcp", "ws", "grpc", "http", "httpupgrade", "xhttp", "kcp", "quic", "h2"],
  net: ["tcp", "ws", "grpc", "http", "httpupgrade", "xhttp", "kcp", "quic", "h2"],
  security: ["none", "tls", "reality"],
  tls: ["", "tls", "reality"],
  fp: ["chrome", "firefox", "safari", "edge", "ios", "android", "random", "randomized"],
  flow: ["", "xtls-rprx-vision"],
  headerType: ["none", "http"],
  alpn: ["h2,http/1.1", "h3", "http/1.1", "h2"],
  congestion_control: ["bbr", "cubic", "new_reno"],
  udp_relay_mode: ["native", "quic"],
  obfs: ["salamander"],
  mode: ["auto", "packet-up", "stream-up", "stream-one", "gun", "multi"],
};

/** Friendly names for parameters: [Persian, English]. Others show their key. */
export const PARAM_LABELS: Record<string, [string, string]> = {
  type: ["نوع انتقال", "Transport"], net: ["نوع انتقال", "Transport"],
  security: ["امنیت", "Security"], tls: ["امنیت", "Security"],
  sni: ["SNI", "SNI"], host: ["Host", "Host"], path: ["Path", "Path"],
  serviceName: ["سرویس gRPC", "gRPC service"], fp: ["Fingerprint", "Fingerprint"], alpn: ["ALPN", "ALPN"],
  pbk: ["کلید عمومی Reality", "Reality public key"], sid: ["Short ID ریالیتی", "Reality short ID"], spx: ["SpiderX ریالیتی", "Reality SpiderX"],
  flow: ["Flow", "Flow"], encryption: ["رمزنگاری", "Encryption"], headerType: ["نوع هدر", "Header type"],
  allowInsecure: ["بدون بررسی گواهی (0/1)", "Skip certificate check (0/1)"], insecure: ["بدون بررسی گواهی (0/1)", "Skip certificate check (0/1)"],
  allow_insecure: ["بدون بررسی گواهی (0/1)", "Skip certificate check (0/1)"],
  aid: ["Alter ID", "Alter ID"], scy: ["رمزنگاری", "Cipher"], obfs: ["Obfs", "Obfs"], "obfs-password": ["رمز Obfs", "Obfs password"],
  mport: ["پرش پورت", "Port hopping"], congestion_control: ["کنترل ازدحام", "Congestion control"], udp_relay_mode: ["حالت UDP", "UDP relay mode"],
  plugin: ["پلاگین", "Plugin"], mode: ["حالت", "Mode"], extra: ["تنظیمات اضافه XHTTP", "XHTTP extra"],
};

export const SS_METHODS = ["aes-128-gcm", "aes-256-gcm", "chacha20-ietf-poly1305", "xchacha20-ietf-poly1305", "2022-blake3-aes-128-gcm", "2022-blake3-aes-256-gcm", "2022-blake3-chacha20-poly1305"];
