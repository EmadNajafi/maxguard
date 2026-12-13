//! Parsing share links (vless://, vmess://, trojan://, ss://, hy2://, tuic://, ssh://)
//! into sing-box outbound objects.

use base64::Engine;
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ParsedLink {
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: u16,
    /// sing-box outbound without `tag`; null when only Xray can run this link.
    pub outbound: Value,
    /// Xray outbound without `tag`, when Xray can run this link.
    pub xray: Option<Value>,
    /// SSH only: badvpn-udpgw port on the server, for UDP (games, calls).
    #[serde(default)]
    pub udpgw: Option<u16>,
    /// The share link this came from (set by `parse_link`), kept for editing.
    #[serde(default)]
    pub link: Option<String>,
}

pub fn decode_b64(s: &str) -> Option<Vec<u8>> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let trimmed = clean.trim_end_matches('=');
    let engines = [
        base64::engine::general_purpose::STANDARD_NO_PAD,
        base64::engine::general_purpose::URL_SAFE_NO_PAD,
    ];
    engines.iter().find_map(|e| e.decode(trimmed).ok())
}

pub(crate) fn pct(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().into_owned()
}

/// Splits `scheme://userinfo@host:port/path?query#fragment` without relying on
/// URL normalisation (which would mangle some links).
pub(crate) struct RawUrl {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<String>,
    pub query: HashMap<String, String>,
    pub name: Option<String>,
}

pub(crate) fn split_url(rest: &str) -> Result<RawUrl, String> {
    let (rest, frag) = match rest.split_once('#') {
        Some((a, b)) => (a, Some(pct(b).trim().to_string())),
        None => (rest, None),
    };
    let (rest, query_str) = match rest.split_once('?') {
        Some((a, b)) => (a, b),
        None => (rest, ""),
    };
    let rest = rest.trim_end_matches('/');
    let (user, hostport) = match rest.rsplit_once('@') {
        Some((u, h)) => (Some(u.to_string()), h),
        None => (None, rest),
    };
    let hostport = hostport.split('/').next().unwrap_or("");
    let (host, port) = if let Some(stripped) = hostport.strip_prefix('[') {
        let (h, after) = stripped.split_once(']').ok_or_else(|| tr!("آدرس IPv6 نامعتبر است", "Invalid IPv6 address"))?;
        (h.to_string(), after.strip_prefix(':').map(|p| p.to_string()))
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), Some(p.to_string())),
            None => (hostport.to_string(), None),
        }
    };
    if host.is_empty() {
        return Err(tr!("آدرس سرور خالی است", "Server address is empty"));
    }
    let mut query = HashMap::new();
    for pair in query_str.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        query.insert(pct(k).to_lowercase(), pct(&v.replace('+', "%20")));
    }
    Ok(RawUrl { user, host, port, query, name: frag.filter(|n| !n.is_empty()) })
}

pub(crate) fn parse_port(p: Option<&str>) -> Result<u16, String> {
    let p = p.ok_or_else(|| tr!("پورت مشخص نشده", "Port is missing"))?;
    p.trim().parse::<u16>().map_err(|_| tr!("پورت نامعتبر: {p}", "Invalid port: {p}"))
}

pub(crate) fn truthy(v: Option<&String>) -> bool {
    matches!(v.map(|s| s.to_lowercase()), Some(ref s) if s == "1" || s == "true")
}

pub(crate) fn non_empty(v: Option<&String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub(crate) fn alpn_list(v: Option<&String>) -> Option<Value> {
    non_empty(v).map(|s| {
        Value::Array(s.split(',').map(|a| Value::String(a.trim().to_string())).filter(|a| a != "").collect())
    })
}

/// Builds the `tls` object shared by vless/vmess/trojan.
fn build_tls(q: &HashMap<String, String>, security: &str, host: &str, default_sni: Option<&str>) -> Result<Option<Value>, String> {
    if security != "tls" && security != "reality" && security != "xtls" {
        return Ok(None);
    }
    if non_empty(q.get("pcs")).is_some() || non_empty(q.get("vcn")).is_some() {
        // Certificate pinning (Xray links) has no sing-box equivalent.
        return Err(tr!("پین کردن گواهی (pcs) در sing-box پشتیبانی نمی‌شود", "Certificate pinning (pcs) is not supported in sing-box"));
    }
    let mut tls = Map::new();
    tls.insert("enabled".into(), json!(true));
    let sni = non_empty(q.get("sni"))
        .or_else(|| non_empty(q.get("peer")))
        .or_else(|| default_sni.map(|s| s.to_string()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| host.to_string());
    tls.insert("server_name".into(), json!(sni));
    if truthy(q.get("allowinsecure")) || truthy(q.get("insecure")) {
        tls.insert("insecure".into(), json!(true));
    }
    if let Some(a) = alpn_list(q.get("alpn")) {
        tls.insert("alpn".into(), a);
    }
    let fp = non_empty(q.get("fp"));
    if security == "reality" {
        let pbk = non_empty(q.get("pbk")).unwrap_or_default();
        let mut r = Map::new();
        r.insert("enabled".into(), json!(true));
        r.insert("public_key".into(), json!(pbk));
        r.insert("short_id".into(), json!(non_empty(q.get("sid")).unwrap_or_default()));
        tls.insert("reality".into(), Value::Object(r));
        let fp = match fp.as_deref() {
            None | Some("") | Some("none") => "chrome".to_string(),
            Some(f) => f.to_string(),
        };
        tls.insert("utls".into(), json!({"enabled": true, "fingerprint": fp}));
    } else if let Some(fp) = fp.filter(|f| f != "none") {
        tls.insert("utls".into(), json!({"enabled": true, "fingerprint": fp}));
    }
    Ok(Some(Value::Object(tls)))
}

/// Builds a v2ray transport object. `net` is the link's network type.
fn build_transport(net: &str, header_type: &str, host: Option<String>, path: Option<String>, service: Option<String>) -> Result<Option<Value>, String> {
    let net = net.to_lowercase();
    match net.as_str() {
        "" | "tcp" | "raw" => {
            if header_type == "http" {
                let mut t = json!({"type": "http", "method": "GET"});
                if let Some(h) = host {
                    t["host"] = Value::Array(h.split(',').map(|x| json!(x.trim())).collect());
                }
                t["path"] = json!(path.unwrap_or_else(|| "/".into()));
                Ok(Some(t))
            } else {
                Ok(None)
            }
        }
        "ws" | "websocket" => {
            let mut path = path.unwrap_or_else(|| "/".into());
            let mut t = json!({"type": "ws"});
            // ?ed=2048 inside the path means early data.
            if let Some((p, q)) = path.clone().split_once('?') {
                let mut kept = vec![];
                for pair in q.split('&') {
                    if let Some(v) = pair.strip_prefix("ed=") {
                        if let Ok(n) = v.parse::<u32>() {
                            t["max_early_data"] = json!(n);
                            t["early_data_header_name"] = json!("Sec-WebSocket-Protocol");
                            continue;
                        }
                    }
                    kept.push(pair);
                }
                path = if kept.is_empty() { p.to_string() } else { format!("{p}?{}", kept.join("&")) };
            }
            t["path"] = json!(path);
            if let Some(h) = host {
                t["headers"] = json!({"Host": h});
            }
            Ok(Some(t))
        }
        "grpc" | "gun" => Ok(Some(json!({"type": "grpc", "service_name": service.unwrap_or_default()}))),
        "httpupgrade" => {
            let mut t = json!({"type": "httpupgrade", "path": path.unwrap_or_else(|| "/".into())});
            if let Some(h) = host {
                t["host"] = json!(h);
            }
            Ok(Some(t))
        }
        "h2" | "http" => {
            let mut t = json!({"type": "http", "path": path.unwrap_or_else(|| "/".into())});
            if let Some(h) = host {
                t["host"] = Value::Array(h.split(',').map(|x| json!(x.trim())).collect());
            }
            Ok(Some(t))
        }
        "quic" => Ok(Some(json!({"type": "quic"}))),
        "xhttp" | "splithttp" => Err(tr!("ترنسپورت XHTTP در هسته sing-box پشتیبانی نمی‌شود", "The XHTTP transport is not supported in sing-box")),
        "kcp" | "mkcp" => Err(tr!("ترنسپورت mKCP در هسته sing-box پشتیبانی نمی‌شود", "The mKCP transport is not supported in sing-box")),
        other => Err(tr!("ترنسپورت ناشناخته: {other}", "Unknown transport: {other}")),
    }
}

pub(crate) fn default_name(host: &str, port: u16) -> String {
    format!("{host}:{port}")
}

fn parse_vless(rest: &str) -> Result<ParsedLink, String> {
    let u = split_url(rest)?;
    let uuid = pct(u.user.as_deref().ok_or_else(|| tr!("UUID مشخص نشده", "UUID is missing"))?);
    let port = parse_port(u.port.as_deref())?;
    let q = &u.query;
    if let Some(enc) = non_empty(q.get("encryption")) {
        if enc != "none" {
            return Err(tr!("VLESS Encryption در sing-box پشتیبانی نمی‌شود", "VLESS Encryption is not supported in sing-box"));
        }
    }
    let security = q.get("security").map(|s| s.to_lowercase()).unwrap_or_default();
    let mut ob = json!({
        "type": "vless",
        "server": u.host,
        "server_port": port,
        "uuid": uuid,
        "packet_encoding": "xudp",
    });
    if let Some(flow) = non_empty(q.get("flow")) {
        if flow.starts_with("xtls-rprx-vision") {
            ob["flow"] = json!("xtls-rprx-vision");
        }
    }
    if let Some(tls) = build_tls(q, &security, &u.host, None)? {
        ob["tls"] = tls;
    }
    let net = q.get("type").cloned().unwrap_or_default();
    if let Some(t) = build_transport(
        &net,
        q.get("headertype").map(|s| s.as_str()).unwrap_or(""),
        non_empty(q.get("host")),
        non_empty(q.get("path")),
        non_empty(q.get("servicename")),
    )? {
        ob["transport"] = t;
    }
    Ok(ParsedLink {
        name: u.name.unwrap_or_else(|| default_name(&u.host, port)),
        protocol: "VLESS".into(),
        server: u.host,
        port,
        outbound: ob,
        xray: None,
        udpgw: None,
        link: None,
    })
}

fn parse_trojan(rest: &str) -> Result<ParsedLink, String> {
    let u = split_url(rest)?;
    let password = pct(u.user.as_deref().ok_or_else(|| tr!("رمز مشخص نشده", "Password is missing"))?);
    let port = parse_port(u.port.as_deref())?;
    let q = &u.query;
    let security = q.get("security").map(|s| s.to_lowercase()).unwrap_or_else(|| "tls".into());
    let mut ob = json!({"type": "trojan", "server": u.host, "server_port": port, "password": password});
    if let Some(tls) = build_tls(q, if security.is_empty() { "tls" } else { &security }, &u.host, None)? {
        ob["tls"] = tls;
    }
    let net = q.get("type").cloned().unwrap_or_default();
    if let Some(t) = build_transport(
        &net,
        q.get("headertype").map(|s| s.as_str()).unwrap_or(""),
        non_empty(q.get("host")),
        non_empty(q.get("path")),
        non_empty(q.get("servicename")),
    )? {
        ob["transport"] = t;
    }
    Ok(ParsedLink {
        name: u.name.unwrap_or_else(|| default_name(&u.host, port)),
        protocol: "Trojan".into(),
        server: u.host,
        port,
        outbound: ob,
        xray: None,
        udpgw: None,
        link: None,
    })
}

pub(crate) fn json_str(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn parse_vmess(rest: &str) -> Result<ParsedLink, String> {
    let body = rest.split('#').next().unwrap_or(rest);
    let bytes = decode_b64(body).ok_or_else(|| tr!("محتوای VMess قابل رمزگشایی نیست", "Can't decode the VMess link"))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| tr!("JSON داخل لینک VMess نامعتبر است", "The JSON inside the VMess link is invalid"))?;
    let host = json_str(&v, "add");
    if host.is_empty() {
        return Err(tr!("آدرس سرور خالی است", "Server address is empty"));
    }
    let port: u16 = json_str(&v, "port").parse().map_err(|_| tr!("پورت نامعتبر", "Invalid port"))?;
    let uuid = json_str(&v, "id");
    let aid: u32 = json_str(&v, "aid").parse().unwrap_or(0);
    let scy = json_str(&v, "scy");
    let mut ob = json!({
        "type": "vmess",
        "server": host,
        "server_port": port,
        "uuid": uuid,
        "security": if scy.is_empty() { "auto".to_string() } else { scy },
        "alter_id": aid,
        "packet_encoding": "xudp",
    });
    let mut q: HashMap<String, String> = HashMap::new();
    for (k, key) in [("sni", "sni"), ("alpn", "alpn"), ("fp", "fp"), ("allowinsecure", "allowInsecure")] {
        let val = json_str(&v, key);
        if !val.is_empty() {
            q.insert(k.into(), val);
        }
    }
    let tls_mode = json_str(&v, "tls").to_lowercase();
    let host_header = json_str(&v, "host");
    if let Some(tls) = build_tls(&q, &tls_mode, &host, Some(&host_header))? {
        ob["tls"] = tls;
    }
    let net = json_str(&v, "net");
    let path = json_str(&v, "path");
    let typ = json_str(&v, "type");
    let service = if net == "grpc" { Some(path.clone()).filter(|s| !s.is_empty()) } else { None };
    if let Some(t) = build_transport(
        &net,
        &typ,
        Some(host_header).filter(|s| !s.is_empty()),
        Some(path).filter(|s| !s.is_empty()),
        service,
    )? {
        ob["transport"] = t;
    }
    let ps = json_str(&v, "ps");
    Ok(ParsedLink {
        name: if ps.is_empty() { default_name(&host, port) } else { ps },
        protocol: "VMess".into(),
        server: host,
        port,
        outbound: ob,
        xray: None,
        udpgw: None,
        link: None,
    })
}

fn parse_ss(rest: &str) -> Result<ParsedLink, String> {
    let (main, frag) = match rest.split_once('#') {
        Some((a, b)) => (a, Some(pct(b).trim().to_string())),
        None => (rest, None),
    };
    // Legacy form: ss://BASE64(method:password@host:port)
    let normalised = if !main.contains('@') {
        let b = main.split(['?', '/']).next().unwrap_or(main);
        let dec = decode_b64(b).ok_or_else(|| tr!("لینک Shadowsocks قابل رمزگشایی نیست", "Can't decode the Shadowsocks link"))?;
        String::from_utf8(dec).map_err(|_| tr!("لینک Shadowsocks نامعتبر است", "Invalid Shadowsocks link"))?
    } else {
        main.to_string()
    };
    let u = split_url(&normalised)?;
    let user = u.user.clone().ok_or_else(|| tr!("روش رمزنگاری و رمز مشخص نشده", "Cipher and password are missing"))?;
    let userinfo = {
        let p = pct(&user);
        if p.contains(':') {
            p
        } else {
            let dec = decode_b64(&user).ok_or_else(|| tr!("بخش رمز Shadowsocks نامعتبر است", "Invalid Shadowsocks password part"))?;
            String::from_utf8(dec).map_err(|_| tr!("بخش رمز Shadowsocks نامعتبر است", "Invalid Shadowsocks password part"))?
        }
    };
    let (method, password) = userinfo.split_once(':').ok_or_else(|| tr!("روش رمزنگاری نامعتبر است", "Invalid cipher"))?;
    let port = parse_port(u.port.as_deref())?;
    let mut ob = json!({
        "type": "shadowsocks",
        "server": u.host,
        "server_port": port,
        "method": method,
        "password": password,
    });
    if let Some(plugin) = non_empty(u.query.get("plugin")) {
        let (name, opts) = plugin.split_once(';').unwrap_or((plugin.as_str(), ""));
        let name = match name {
            "simple-obfs" | "obfs-local" => "obfs-local",
            "v2ray-plugin" => "v2ray-plugin",
            other => return Err(tr!("پلاگین Shadowsocks پشتیبانی نمی‌شود: {other}", "Shadowsocks plugin not supported: {other}")),
        };
        ob["plugin"] = json!(name);
        ob["plugin_opts"] = json!(opts);
    }
    Ok(ParsedLink {
        name: frag.filter(|s| !s.is_empty()).unwrap_or_else(|| default_name(&u.host, port)),
        protocol: "Shadowsocks".into(),
        server: u.host,
        port,
        outbound: ob,
        xray: None,
        udpgw: None,
        link: None,
    })
}

fn parse_hy2(rest: &str) -> Result<ParsedLink, String> {
    let u = split_url(rest)?;
    let q = &u.query;
    let password = pct(u.user.as_deref().unwrap_or(""));
    // The port may be a list/range like "443,20000-30000".
    let port_str = u.port.clone().unwrap_or_else(|| "443".into());
    let mut ports: Vec<String> = vec![];
    let mut first: Option<u16> = None;
    for part in port_str.split(',') {
        if let Some((a, b)) = part.split_once('-') {
            ports.push(format!("{}:{}", a.trim(), b.trim()));
            first = first.or(a.trim().parse().ok());
        } else if let Ok(p) = part.trim().parse::<u16>() {
            first = first.or(Some(p));
            if port_str.contains(',') || port_str.contains('-') {
                ports.push(format!("{p}:{p}"));
            }
        }
    }
    let port = first.ok_or_else(|| tr!("پورت نامعتبر", "Invalid port"))?;
    if let Some(mp) = non_empty(q.get("mport")) {
        for part in mp.split(',') {
            let r = part.replace('-', ":");
            ports.push(if r.contains(':') { r } else { format!("{r}:{r}") });
        }
    }
    let mut ob = json!({
        "type": "hysteria2",
        "server": u.host,
        "server_port": port,
        "password": password,
    });
    if !ports.is_empty() {
        ob["server_ports"] = json!(ports);
    }
    if let Some(obfs) = non_empty(q.get("obfs")) {
        ob["obfs"] = json!({"type": obfs, "password": non_empty(q.get("obfs-password")).unwrap_or_default()});
    }
    let mut tls = json!({
        "enabled": true,
        "server_name": non_empty(q.get("sni")).unwrap_or_else(|| u.host.clone()),
        "alpn": ["h3"],
    });
    if truthy(q.get("insecure")) || truthy(q.get("allowinsecure")) {
        tls["insecure"] = json!(true);
    }
    if let Some(pin) = non_empty(q.get("pinsha256")) {
        tls["certificate_public_key_sha256"] = json!([pin]);
    }
    ob["tls"] = tls;
    Ok(ParsedLink {
        name: u.name.unwrap_or_else(|| default_name(&u.host, port)),
        protocol: "Hysteria2".into(),
        server: u.host,
        port,
        outbound: ob,
        xray: None,
        udpgw: None,
        link: None,
    })
}

fn parse_tuic(rest: &str) -> Result<ParsedLink, String> {
    let u = split_url(rest)?;
    let q = &u.query;
    let user = pct(u.user.as_deref().ok_or_else(|| tr!("UUID مشخص نشده", "UUID is missing"))?);
    let (uuid, password) = user.split_once(':').unwrap_or((user.as_str(), ""));
    let port = parse_port(u.port.as_deref())?;
    let mut ob = json!({
        "type": "tuic",
        "server": u.host,
        "server_port": port,
        "uuid": uuid,
        "password": password,
        "congestion_control": non_empty(q.get("congestion_control")).unwrap_or_else(|| "bbr".into()),
        "udp_relay_mode": non_empty(q.get("udp_relay_mode")).unwrap_or_else(|| "native".into()),
    });
    let mut tls = json!({
        "enabled": true,
        "server_name": non_empty(q.get("sni")).unwrap_or_else(|| u.host.clone()),
        "alpn": alpn_list(q.get("alpn")).unwrap_or(json!(["h3"])),
    });
    if truthy(q.get("allow_insecure")) || truthy(q.get("insecure")) || truthy(q.get("allowinsecure")) {
        tls["insecure"] = json!(true);
    }
    ob["tls"] = tls;
    Ok(ParsedLink {
        name: u.name.unwrap_or_else(|| default_name(&u.host, port)),
        protocol: "TUIC".into(),
        server: u.host,
        port,
        outbound: ob,
        xray: None,
        udpgw: None,
        link: None,
    })
}

/// `ssh://user:password@host:port#name`. A private key can be given instead of
/// (or with) the password as `?pk=<percent-encoded PEM>`, its passphrase as
/// `pkp`, and a pinned host key as `hostkey` (e.g. "ssh-ed25519 AAAA…").
fn parse_ssh(rest: &str) -> Result<ParsedLink, String> {
    let u = split_url(rest)?;
    let q = &u.query;
    let userinfo = u.user.as_deref().ok_or_else(|| tr!("نام کاربری SSH مشخص نشده", "SSH username is missing"))?;
    let (user, password) = match userinfo.split_once(':') {
        Some((a, b)) => (pct(a), pct(b)),
        None => (pct(userinfo), String::new()),
    };
    if user.is_empty() {
        return Err(tr!("نام کاربری SSH مشخص نشده", "SSH username is missing"));
    }
    let key = non_empty(q.get("pk")).or_else(|| non_empty(q.get("private_key")));
    if password.is_empty() && key.is_none() {
        return Err(tr!("رمز عبور یا کلید SSH مشخص نشده", "SSH password or key is missing"));
    }
    let port = match u.port.as_deref() {
        None | Some("") => 22,
        p => parse_port(p)?,
    };
    let mut ob = json!({ "type": "ssh", "server": u.host, "server_port": port, "user": user });
    if !password.is_empty() {
        ob["password"] = json!(password);
    }
    if let Some(k) = key {
        ob["private_key"] = json!(k.replace("\r\n", "\n"));
        if let Some(pp) = non_empty(q.get("pkp")) {
            ob["private_key_passphrase"] = json!(pp);
        }
    }
    if let Some(hk) = non_empty(q.get("hostkey")) {
        ob["host_key"] = json!([hk]);
    }
    // `udpgw=7300` sends UDP through badvpn-udpgw on the server; 0 or absent: none.
    let udpgw = match non_empty(q.get("udpgw")) {
        Some(p) => Some(p.parse::<u16>().map_err(|_| tr!("پورت UDPGW نامعتبر: {p}", "Invalid UDPGW port: {p}"))?).filter(|p| *p != 0),
        None => None,
    };
    Ok(ParsedLink {
        name: u.name.unwrap_or_else(|| default_name(&u.host, port)),
        protocol: "SSH".into(),
        server: u.host,
        port,
        outbound: ob,
        xray: None,
        udpgw,
        link: None,
    })
}

/// sing-box only.
pub(crate) fn parse_singbox(link: &str) -> Result<ParsedLink, String> {
    let link = link.trim();
    let (scheme, rest) = link.split_once("://").ok_or_else(|| tr!("این یک لینک کانفیگ نیست", "This is not a config link"))?;
    match scheme.to_lowercase().as_str() {
        "vless" => parse_vless(rest),
        "vmess" => parse_vmess(rest),
        "trojan" => parse_trojan(rest),
        "ss" => parse_ss(rest),
        "hy2" | "hysteria2" => parse_hy2(rest),
        "tuic" => parse_tuic(rest),
        "ssh" => parse_ssh(rest),
        other => Err(tr!("پروتکل {other} پشتیبانی نمی‌شود", "Protocol {other} is not supported")),
    }
}

/// Parses a link for both cores. sing-box is used when it can run the link;
/// links only Xray understands (XHTTP, mKCP, VLESS Encryption) get a null
/// sing-box outbound and run through Xray.
pub fn parse_link(link: &str) -> Result<ParsedLink, String> {
    let mut p = parse_link_inner(link)?;
    p.link = Some(link.trim().to_string());
    Ok(p)
}

fn parse_link_inner(link: &str) -> Result<ParsedLink, String> {
    let sb = parse_singbox(link);
    let is_xray_scheme = link.trim().split_once("://").map(|(s, _)| matches!(s.to_lowercase().as_str(), "vless" | "vmess" | "trojan" | "ss")).unwrap_or(false);
    let xr = if is_xray_scheme { Some(crate::xray::parse(link)) } else { None };
    match (sb, xr) {
        (Ok(mut p), Some(Ok(x))) => {
            // Xray 26 can't skip certificate checks; leave such links to sing-box.
            if !x.insecure_unpinned {
                p.xray = Some(x.outbound);
            }
            Ok(p)
        }
        (Ok(p), _) => Ok(p),
        (Err(_), Some(Ok(x))) => Ok(ParsedLink {
            name: x.name,
            protocol: x.protocol,
            server: x.server,
            port: x.port,
            outbound: Value::Null,
            xray: Some(x.outbound),
            udpgw: None,
            link: None,
        }),
        (Err(e), Some(Err(xe))) if e.contains("sing-box") => Err(xe),
        (Err(e), _) => Err(e),
    }
}

pub fn is_link(s: &str) -> bool {
    let s = s.trim().to_lowercase();
    ["vless://", "vmess://", "trojan://", "ss://", "hy2://", "hysteria2://", "tuic://", "ssh://"]
        .iter()
        .any(|p| s.starts_with(p))
}

/// Turns subscription body text (plain or base64) into link lines.
pub fn subscription_lines(body: &str) -> Vec<String> {
    let trimmed = body.trim();
    let text = if trimmed.lines().any(is_link) {
        trimmed.to_string()
    } else {
        decode_b64(trimmed)
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_else(|| trimmed.to_string())
    };
    text.lines().map(|l| l.trim().to_string()).filter(|l| is_link(l)).collect()
}

#[cfg(test)]
mod tests {
    /// The config editor (app/src/linkedit.ts) splits a link into fields and
    /// joins them again; unchanged, the result must parse to the same config.
    /// Run with LINK_PAIRS=<file of "original\trebuilt" lines> … -- --ignored.
    #[test]
    #[ignore]
    fn editor_round_trip() {
        let pairs = std::fs::read_to_string(std::env::var("LINK_PAIRS").unwrap()).unwrap();
        let mut bad = vec![];
        let mut n = 0;
        for line in pairs.lines() {
            let (a, b) = line.split_once('\t').unwrap();
            n += 1;
            match (super::parse_link(a), super::parse_link(b)) {
                (Ok(x), Ok(y)) => {
                    if (x.name.as_str(), &x.protocol, &x.server, x.port, &x.outbound, &x.xray, x.udpgw) != (y.name.as_str(), &y.protocol, &y.server, y.port, &y.outbound, &y.xray, y.udpgw) {
                        bad.push(format!("DIFF\n  {a}\n  {b}\n  {}\n  {}", x.outbound, y.outbound));
                    }
                }
                (Err(_), Err(_)) => {}
                (x, y) => bad.push(format!("RESULT {:?} vs {:?}\n  {a}\n  {b}", x.map(|_| ()), y.map(|_| ()))),
            }
        }
        assert!(bad.is_empty(), "{} of {n} differ:\n{}", bad.len(), bad.join("\n"));
        println!("{n} links round-trip unchanged");
    }

    #[test]
    fn ssh_links() {
        let p = super::parse_link("ssh://ali:p%40ss%3Aw0rd@ssh.example.com:2222#My%20SSH").unwrap();
        assert_eq!((p.protocol.as_str(), p.port, p.name.as_str()), ("SSH", 2222, "My SSH"));
        assert_eq!(p.outbound["type"], "ssh");
        assert_eq!(p.outbound["user"], "ali");
        assert_eq!(p.outbound["password"], "p@ss:w0rd");
        assert!(p.xray.is_none());
        // Port defaults to 22; a key works without a password.
        let k = super::parse_link("ssh://root@1.2.3.4?pk=-----BEGIN%20KEY-----%0Aabc%0A-----END%20KEY-----").unwrap();
        assert_eq!(k.port, 22);
        assert_eq!(k.outbound["private_key"], "-----BEGIN KEY-----\nabc\n-----END KEY-----");
        assert!(k.outbound.get("password").is_none());
        assert!(super::parse_link("ssh://root@1.2.3.4:22").is_err());
        assert!(super::is_link("ssh://a:b@c:22"));
        assert_eq!(p.udpgw, None);
        assert_eq!(p.link.as_deref(), Some("ssh://ali:p%40ss%3Aw0rd@ssh.example.com:2222#My%20SSH"));
        let g = super::parse_link("ssh://a:b@c:22?udpgw=7300").unwrap();
        assert_eq!(g.udpgw, Some(7300));
        assert!(g.outbound.get("udpgw").is_none());
        assert!(super::parse_link("ssh://a:b@c:22?udpgw=x").is_err());
    }

    use super::*;

    #[test]
    fn vless_reality() {
        let l = "vless://0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e@1.2.3.4:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.speedtest.net&fp=firefox&pbk=Abc123_-xyz&sid=6ba85179&type=tcp#%F0%9F%87%A9%F0%9F%87%AA%20Germany";
        let p = parse_link(l).unwrap();
        assert_eq!(p.name, "🇩🇪 Germany");
        assert_eq!(p.port, 443);
        let o = &p.outbound;
        assert_eq!(o["flow"], "xtls-rprx-vision");
        assert_eq!(o["tls"]["server_name"], "www.speedtest.net");
        assert_eq!(o["tls"]["reality"]["public_key"], "Abc123_-xyz");
        assert_eq!(o["tls"]["reality"]["short_id"], "6ba85179");
        assert_eq!(o["tls"]["utls"]["fingerprint"], "firefox");
        assert!(o.get("transport").is_none());
    }

    #[test]
    fn vless_ws_tls_early_data() {
        let l = "vless://uuid@example.com:443?security=tls&type=ws&host=cdn.example.com&path=%2Fws%3Fed%3D2048&sni=cdn.example.com#ws";
        let o = parse_link(l).unwrap().outbound;
        assert_eq!(o["transport"]["type"], "ws");
        assert_eq!(o["transport"]["path"], "/ws");
        assert_eq!(o["transport"]["max_early_data"], 2048);
        assert_eq!(o["transport"]["headers"]["Host"], "cdn.example.com");
        assert_eq!(o["tls"]["server_name"], "cdn.example.com");
    }

    #[test]
    fn vless_xhttp_goes_to_xray() {
        let p = parse_link("vless://0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e@h.com:443?type=xhttp&security=tls#x").unwrap();
        assert!(p.outbound.is_null());
        assert_eq!(p.xray.as_ref().unwrap()["streamSettings"]["network"], "xhttp");
        // Plain VLESS to a public host: neither core can run it.
        assert!(parse_link("vless://0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e@h.com:80?type=xhttp#x").is_err());
        // Links both cores run keep both outbounds; allowInsecure stays on sing-box only.
        let p = parse_link("trojan://pw@h.com:443?sni=h.com#t").unwrap();
        assert!(!p.outbound.is_null() && p.xray.is_some());
        let p = parse_link("trojan://pw@h.com:443?sni=h.com&allowInsecure=1#t").unwrap();
        assert!(p.xray.is_none());
        // A pinned certificate only works in Xray.
        let p = parse_link("trojan://pw@h.com:443?sni=h.com&pcs=abcd#t").unwrap();
        assert!(p.outbound.is_null() && p.xray.is_some());
    }

    #[test]
    fn vless_ipv6() {
        let p = parse_link("vless://u@[2001:db8::1]:8443?security=none&type=grpc&serviceName=svc#v6").unwrap();
        assert_eq!(p.server, "2001:db8::1");
        assert_eq!(p.port, 8443);
        assert_eq!(p.outbound["transport"]["service_name"], "svc");
        assert!(p.outbound.get("tls").is_none());
    }

    #[test]
    fn vmess_ws() {
        let j = r#"{"v":"2","ps":"هلند","add":"nl.example.com","port":"8080","id":"abcd","aid":"0","scy":"auto","net":"ws","type":"none","host":"h.example.com","path":"/vm","tls":"tls","sni":"sni.example.com"}"#;
        let l = format!("vmess://{}", base64::engine::general_purpose::STANDARD.encode(j));
        let p = parse_link(&l).unwrap();
        assert_eq!(p.name, "هلند");
        assert_eq!(p.port, 8080);
        assert_eq!(p.outbound["transport"]["path"], "/vm");
        assert_eq!(p.outbound["tls"]["server_name"], "sni.example.com");
    }

    #[test]
    fn vmess_numeric_port_no_tls() {
        let j = r#"{"ps":"x","add":"1.1.1.1","port":443,"id":"abcd","aid":0,"net":"tcp"}"#;
        let l = format!("vmess://{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(j));
        let p = parse_link(&l).unwrap();
        assert_eq!(p.port, 443);
        assert!(p.outbound.get("tls").is_none());
    }

    #[test]
    fn trojan_default_tls() {
        let p = parse_link("trojan://p%40ss@t.example.com:443?sni=s.example.com&allowInsecure=1#tr").unwrap();
        assert_eq!(p.outbound["password"], "p@ss");
        assert_eq!(p.outbound["tls"]["enabled"], true);
        assert_eq!(p.outbound["tls"]["insecure"], true);
    }

    #[test]
    fn ss_sip002_and_legacy() {
        let ui = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("chacha20-ietf-poly1305:secret");
        let p = parse_link(&format!("ss://{ui}@1.2.3.4:8388#ss1")).unwrap();
        assert_eq!(p.outbound["method"], "chacha20-ietf-poly1305");
        assert_eq!(p.outbound["password"], "secret");
        let legacy = base64::engine::general_purpose::STANDARD.encode("aes-256-gcm:pw@5.6.7.8:443");
        let p = parse_link(&format!("ss://{legacy}#old")).unwrap();
        assert_eq!(p.server, "5.6.7.8");
        assert_eq!(p.outbound["method"], "aes-256-gcm");
        let p = parse_link("ss://2022-blake3-aes-128-gcm:a%2Bb%3D@9.9.9.9:443#n").unwrap();
        assert_eq!(p.outbound["password"], "a+b=");
    }

    #[test]
    fn hy2_ports_and_obfs() {
        let p = parse_link("hy2://pass@h.example.com:443?sni=a.com&insecure=1&obfs=salamander&obfs-password=ob&mport=20000-30000#hy").unwrap();
        let o = p.outbound;
        assert_eq!(o["server_ports"][0], "20000:30000");
        assert_eq!(o["obfs"]["type"], "salamander");
        assert_eq!(o["tls"]["insecure"], true);
        let p = parse_link("hysteria2://pw@h.com:443,5000-6000/?sni=x#m").unwrap();
        assert_eq!(p.port, 443);
        assert_eq!(p.outbound["server_ports"][1], "5000:6000");
    }

    #[test]
    fn tuic() {
        let p = parse_link("tuic://uuid-1:pw@t.com:443?congestion_control=cubic&alpn=h3&sni=t.com&allow_insecure=1#t").unwrap();
        assert_eq!(p.outbound["uuid"], "uuid-1");
        assert_eq!(p.outbound["password"], "pw");
        assert_eq!(p.outbound["congestion_control"], "cubic");
    }

    #[test]
    fn subscription_base64() {
        let body = "vless://u@a.com:443?security=tls#a\ntrojan://p@b.com:443#b\n";
        let enc = base64::engine::general_purpose::STANDARD.encode(body);
        assert_eq!(subscription_lines(&enc).len(), 2);
        assert_eq!(subscription_lines(body).len(), 2);
    }

    #[test]
    fn subscription_json_config_has_no_links() {
        // What some panels send to a v2rayN User-Agent: Pol must then ask again.
        let body = r#"[{"log":{"loglevel":"warning"},"inbounds":[{"tag":"socks","port":10808,"protocol":"socks"}],"outbounds":[{"protocol":"shadowsocks"}]}]"#;
        assert!(subscription_lines(body).is_empty());
    }

    #[test]
    fn ss_2022_padded_userinfo() {
        let ui = base64::engine::general_purpose::STANDARD.encode("2022-blake3-aes-128-gcm:AAAAAAAAAAAAAAAAAAAAAA==");
        let body = base64::engine::general_purpose::STANDARD.encode(format!("ss://{ui}@1.2.3.4:7442#%F0%9F%87%A9%F0%9F%87%AA%20Nodelay
"));
        let lines = subscription_lines(&body);
        let p = parse_link(&lines[0]).unwrap();
        assert_eq!(p.outbound["method"], "2022-blake3-aes-128-gcm");
        assert_eq!(p.outbound["password"], "AAAAAAAAAAAAAAAAAAAAAA==");
        assert_eq!(p.name, "🇩🇪 Nodelay");
    }
}

