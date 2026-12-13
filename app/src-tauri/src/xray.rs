//! Xray-core support: share links -> Xray outbounds, and the small Xray
//! configs that sit behind sing-box (sing-box keeps TUN, routing, DNS and
//! stats; Xray only carries the proxy protocol through a local SOCKS port).

use crate::links::{alpn_list, decode_b64, default_name, json_str, non_empty, parse_port, pct, split_url, truthy};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct XrayLink {
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: u16,
    /// Xray outbound without `tag`.
    pub outbound: Value,
    /// True when the link asks to skip certificate checks without pinning a
    /// certificate; Xray 26 has no way to do that.
    pub insecure_unpinned: bool,
}


fn is_private_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(v)) => v.is_private() || v.is_loopback() || v.is_link_local(),
        Ok(IpAddr::V6(v)) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}

/// Reads link parameters in one place for URL links and vmess JSON.
struct Params(HashMap<String, String>);

impl Params {
    fn get(&self, k: &str) -> Option<String> {
        non_empty(self.0.get(k))
    }
    fn flag(&self, k: &str) -> bool {
        truthy(self.0.get(k))
    }
}

/// Builds `streamSettings`. Returns (stream, insecure_unpinned).
fn stream(p: &Params, net: &str, security: &str, address: &str) -> Result<(Value, bool), String> {
    let net = net.to_lowercase();
    let host = p.get("host");
    let path = p.get("path");
    let mut s = Map::new();
    match net.as_str() {
        "" | "tcp" | "raw" => {
            s.insert("network".into(), json!("raw"));
            if p.get("headertype").as_deref() == Some("http") {
                let mut req = json!({"path": [path.clone().unwrap_or_else(|| "/".into())]});
                if let Some(h) = &host {
                    req["headers"] = json!({"Host": h.split(',').map(|x| x.trim()).collect::<Vec<_>>()});
                }
                s.insert("rawSettings".into(), json!({"header": {"type": "http", "request": req}}));
            }
        }
        "ws" | "websocket" => {
            s.insert("network".into(), json!("ws"));
            let mut w = json!({"path": path.clone().unwrap_or_else(|| "/".into())});
            if let Some(h) = &host {
                w["host"] = json!(h);
            }
            s.insert("wsSettings".into(), w);
        }
        "grpc" | "gun" => {
            s.insert("network".into(), json!("grpc"));
            let mut g = json!({"serviceName": p.get("servicename").unwrap_or_default()});
            if p.get("mode").as_deref() == Some("multi") {
                g["multiMode"] = json!(true);
            }
            if let Some(a) = p.get("authority") {
                g["authority"] = json!(a);
            }
            s.insert("grpcSettings".into(), g);
        }
        "httpupgrade" => {
            s.insert("network".into(), json!("httpupgrade"));
            let mut h = json!({"path": path.clone().unwrap_or_else(|| "/".into())});
            if let Some(x) = &host {
                h["host"] = json!(x);
            }
            s.insert("httpupgradeSettings".into(), h);
        }
        "xhttp" | "splithttp" => {
            s.insert("network".into(), json!("xhttp"));
            let mut x = json!({
                "path": path.clone().unwrap_or_else(|| "/".into()),
                "mode": p.get("mode").unwrap_or_else(|| "auto".into()),
            });
            if let Some(h) = &host {
                x["host"] = json!(h);
            }
            if let Some(extra) = p.get("extra") {
                if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(&extra) {
                    x["extra"] = v;
                }
            }
            s.insert("xhttpSettings".into(), x);
        }
        "kcp" | "mkcp" => {
            s.insert("network".into(), json!("kcp"));
            let mut k = json!({"header": {"type": p.get("headertype").unwrap_or_else(|| "none".into())}});
            if let Some(seed) = p.get("seed") {
                k["seed"] = json!(seed);
            }
            s.insert("kcpSettings".into(), k);
        }
        "h2" | "http" | "quic" => return Err(tr!("ترنسپورت {net} در Xray 26 حذف شده است", "The {net} transport was removed in Xray 26")),
        other => return Err(tr!("ترنسپورت ناشناخته: {other}", "Unknown transport: {other}")),
    }

    let mut insecure_unpinned = false;
    match security {
        "tls" | "xtls" => {
            s.insert("security".into(), json!("tls"));
            let mut t = json!({
                "serverName": p.get("sni").or_else(|| p.get("peer")).or_else(|| host.clone().map(|h| h.split(',').next().unwrap_or("").trim().to_string())).filter(|x| !x.is_empty()).unwrap_or_else(|| address.to_string()),
                "fingerprint": p.get("fp").filter(|f| f != "none").unwrap_or_else(|| "chrome".into()),
            });
            if let Some(a) = alpn_list(p.0.get("alpn")) {
                t["alpn"] = a;
            }
            if let Some(pcs) = p.get("pcs") {
                t["pinnedPeerCertSha256"] = json!(pcs);
            } else if p.flag("allowinsecure") || p.flag("insecure") {
                insecure_unpinned = true;
            }
            if let Some(vcn) = p.get("vcn") {
                t["verifyPeerCertByName"] = json!(vcn);
            }
            if let Some(ech) = p.get("ech") {
                t["echConfigList"] = json!(ech);
            }
            s.insert("tlsSettings".into(), t);
        }
        "reality" => {
            s.insert("security".into(), json!("reality"));
            let mut r = json!({
                "serverName": p.get("sni").unwrap_or_else(|| address.to_string()),
                "fingerprint": p.get("fp").filter(|f| f != "none").unwrap_or_else(|| "chrome".into()),
                "publicKey": p.get("pbk").ok_or_else(|| tr!("کلید عمومی Reality (pbk) مشخص نشده", "Reality public key (pbk) is missing"))?,
                "shortId": p.get("sid").unwrap_or_default(),
            });
            if let Some(spx) = p.get("spx") {
                r["spiderX"] = json!(spx);
            }
            if let Some(pqv) = p.get("pqv") {
                r["mldsa65Verify"] = json!(pqv);
            }
            s.insert("realitySettings".into(), r);
        }
        "" | "none" => {}
        other => return Err(tr!("امنیت ناشناخته: {other}", "Unknown security: {other}")),
    }
    Ok((Value::Object(s), insecure_unpinned))
}

fn finish(name: Option<String>, protocol: &str, server: String, port: u16, outbound: Value, insecure_unpinned: bool) -> XrayLink {
    XrayLink {
        name: name.unwrap_or_else(|| default_name(&server, port)),
        protocol: protocol.into(),
        server,
        port,
        outbound,
        insecure_unpinned,
    }
}

fn guard_plain_vless(security: &str, encryption: &str, host: &str) -> Result<(), String> {
    if (security.is_empty() || security == "none") && (encryption.is_empty() || encryption == "none") && !is_private_host(host) {
        return Err(tr!("Xray 26 اتصال VLESS بدون TLS را فقط برای آدرس‌های داخلی قبول می‌کند", "Xray 26 accepts VLESS without TLS only for local addresses"));
    }
    Ok(())
}

fn parse_vless(rest: &str) -> Result<XrayLink, String> {
    let u = split_url(rest)?;
    let uuid = pct(u.user.as_deref().ok_or_else(|| tr!("UUID مشخص نشده", "UUID is missing"))?);
    let port = parse_port(u.port.as_deref())?;
    let p = Params(u.query);
    let security = p.get("security").map(|s| s.to_lowercase()).unwrap_or_default();
    let encryption = p.get("encryption").unwrap_or_else(|| "none".into());
    guard_plain_vless(&security, &encryption, &u.host)?;
    let mut user = json!({"id": uuid, "encryption": encryption});
    if let Some(flow) = p.get("flow") {
        user["flow"] = json!(flow);
    }
    let (st, insecure) = stream(&p, &p.get("type").unwrap_or_default(), &security, &u.host)?;
    let ob = json!({
        "protocol": "vless",
        "settings": {"vnext": [{"address": u.host, "port": port, "users": [user]}]},
        "streamSettings": st,
    });
    Ok(finish(u.name, "VLESS", u.host, port, ob, insecure))
}

fn parse_trojan(rest: &str) -> Result<XrayLink, String> {
    let u = split_url(rest)?;
    let password = pct(u.user.as_deref().ok_or_else(|| tr!("رمز مشخص نشده", "Password is missing"))?);
    let port = parse_port(u.port.as_deref())?;
    let p = Params(u.query);
    let security = p.get("security").map(|s| s.to_lowercase()).unwrap_or_else(|| "tls".into());
    let (st, insecure) = stream(&p, &p.get("type").unwrap_or_default(), &security, &u.host)?;
    let ob = json!({
        "protocol": "trojan",
        "settings": {"servers": [{"address": u.host, "port": port, "password": password}]},
        "streamSettings": st,
    });
    Ok(finish(u.name, "Trojan", u.host, port, ob, insecure))
}

fn parse_vmess(rest: &str) -> Result<XrayLink, String> {
    let body = rest.split('#').next().unwrap_or(rest);
    let bytes = decode_b64(body).ok_or_else(|| tr!("محتوای VMess قابل رمزگشایی نیست", "Can't decode the VMess link"))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| tr!("JSON داخل لینک VMess نامعتبر است", "The JSON inside the VMess link is invalid"))?;
    let host = json_str(&v, "add");
    if host.is_empty() {
        return Err(tr!("آدرس سرور خالی است", "Server address is empty"));
    }
    let port: u16 = json_str(&v, "port").parse().map_err(|_| tr!("پورت نامعتبر", "Invalid port"))?;
    let net = json_str(&v, "net");
    let mut q = HashMap::new();
    for (k, key) in [("sni", "sni"), ("alpn", "alpn"), ("fp", "fp"), ("allowinsecure", "allowInsecure"), ("host", "host"), ("path", "path"), ("headertype", "type"), ("pcs", "pcs"), ("vcn", "vcn")] {
        let val = json_str(&v, key);
        if !val.is_empty() {
            q.insert(k.to_string(), val);
        }
    }
    match net.as_str() {
        "grpc" => {
            if let Some(path) = q.get("path").cloned() {
                q.insert("servicename".into(), path);
            }
            if let Some(t) = q.get("headertype").cloned() {
                q.insert("mode".into(), t);
            }
        }
        "kcp" | "mkcp" => {
            if let Some(path) = q.get("path").cloned() {
                q.insert("seed".into(), path);
            }
        }
        "xhttp" | "splithttp" => {
            if let Some(t) = q.get("headertype").cloned() {
                q.insert("mode".into(), t);
            }
        }
        _ => {}
    }
    let p = Params(q);
    let security = json_str(&v, "tls").to_lowercase();
    let (st, insecure) = stream(&p, &net, &security, &host)?;
    let scy = json_str(&v, "scy");
    let ob = json!({
        "protocol": "vmess",
        "settings": {"vnext": [{"address": host, "port": port, "users": [{
            "id": json_str(&v, "id"),
            "alterId": json_str(&v, "aid").parse::<u32>().unwrap_or(0),
            "security": if scy.is_empty() { "auto".to_string() } else { scy },
        }]}]},
        "streamSettings": st,
    });
    let ps = json_str(&v, "ps");
    Ok(finish(Some(ps).filter(|s| !s.is_empty()), "VMess", host, port, ob, insecure))
}

/// Shadowsocks reuses the sing-box parser (same fields), without plugins.
fn parse_ss(link: &str) -> Result<XrayLink, String> {
    let sb = crate::links::parse_singbox(link)?;
    if sb.outbound.get("plugin").is_some() {
        return Err(tr!("پلاگین Shadowsocks در Xray پشتیبانی نمی‌شود", "Shadowsocks plugins are not supported in Xray"));
    }
    let o = &sb.outbound;
    let ob = json!({
        "protocol": "shadowsocks",
        "settings": {"servers": [{"address": o["server"], "port": o["server_port"], "method": o["method"], "password": o["password"]}]},
        "streamSettings": {"network": "raw"},
    });
    Ok(finish(Some(sb.name), "Shadowsocks", sb.server, sb.port, ob, false))
}

pub fn parse(link: &str) -> Result<XrayLink, String> {
    let link = link.trim();
    let (scheme, rest) = link.split_once("://").ok_or_else(|| tr!("این یک لینک کانفیگ نیست", "This is not a config link"))?;
    match scheme.to_lowercase().as_str() {
        "vless" => parse_vless(rest),
        "vmess" => parse_vmess(rest),
        "trojan" => parse_trojan(rest),
        "ss" => parse_ss(link),
        other => Err(tr!("پروتکل {other} در Xray استفاده نمی‌شود", "Protocol {other} is not used with Xray")),
    }
}

// ---------- configs ----------

/// sing-box outbound that hands traffic to a local Xray SOCKS inbound.
pub fn socks_outbound(port: u16) -> Value {
    json!({"type": "socks", "server": "127.0.0.1", "server_port": port, "version": "5", "inet4_bind_address": "127.0.0.1"})
}

fn with_fragment(outbound: &Value, fragment: bool) -> Value {
    let mut o = outbound.clone();
    let tls = matches!(o["streamSettings"]["security"].as_str(), Some("tls") | Some("reality"));
    if fragment && tls {
        o["streamSettings"]["finalmask"] = json!({"tcp": [{"type": "fragment", "settings": {"packets": "tlshello", "length": "100-200", "delay": "10-20"}}]});
    }
    o
}

/// Xray config for a connection: one SOCKS inbound on 127.0.0.1, one outbound.
pub fn client_config(outbound: &Value, socks_port: u16, fragment: bool) -> Value {
    tester_config(&[(socks_port, outbound.clone())], fragment)
}

/// Xray config with one SOCKS inbound per outbound, each routed to its own.
pub fn tester_config(list: &[(u16, Value)], fragment: bool) -> Value {
    let mut inbounds = vec![];
    let mut outbounds = vec![];
    let mut rules = vec![];
    for (i, (port, ob)) in list.iter().enumerate() {
        inbounds.push(json!({"tag": format!("in{i}"), "listen": "127.0.0.1", "port": port, "protocol": "socks", "settings": {"auth": "noauth", "udp": true}}));
        let mut o = with_fragment(ob, fragment);
        o["tag"] = json!(format!("out{i}"));
        outbounds.push(o);
        rules.push(json!({"inboundTag": [format!("in{i}")], "outboundTag": format!("out{i}")}));
    }
    json!({
        "log": {"loglevel": "warning"},
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing": {"rules": rules},
    })
}

/// The server address of an Xray outbound (vnext, servers or flat form).
pub fn server_address(ob: &Value) -> Option<&str> {
    let st = &ob["settings"];
    st["vnext"][0]["address"].as_str().or(st["servers"][0]["address"].as_str()).or(st["address"].as_str())
}

/// Server names (not IP literals) that a config needs resolved.
pub fn server_names<'a>(obs: impl IntoIterator<Item = &'a Value>) -> Vec<String> {
    let mut v: Vec<String> = obs
        .into_iter()
        .filter_map(server_address)
        .filter(|h| h.trim_matches(|c| c == '[' || c == ']').parse::<std::net::IpAddr>().is_err())
        .map(str::to_string)
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Gives Xray the server addresses resolved beforehand. Without this Xray asks
/// the Windows DNS service, whose queries come from another process and in TUN
/// mode would go into the tunnel, which needs Xray itself: a loop. The server
/// name stays in the outbound, so SNI and Host headers are unchanged.
pub fn add_hosts(cfg: &mut Value, hosts: &std::collections::BTreeMap<String, Vec<String>>) {
    if hosts.is_empty() {
        return;
    }
    cfg["dns"] = json!({"hosts": hosts});
    if let Some(obs) = cfg["outbounds"].as_array_mut() {
        for o in obs {
            if server_address(o).is_some_and(|a| hosts.contains_key(a)) {
                o["streamSettings"]["sockopt"]["domainStrategy"] = json!("UseIP");
            }
        }
    }
}

/// Validates a config with `xray run -test`.
pub fn check(exe: &Path, config: &Path) -> Result<(), String> {
    let mut cmd = Command::new(exe);
    cmd.args(["run", "-test", "-c"]).arg(config);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().map_err(|e| tr!("اجرای Xray ممکن نشد: {e}", "Couldn't run Xray: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    // Keep the useful tail ("... > reason").
    let line = text.lines().rev().find(|l| l.contains("Failed") || l.contains("failed")).unwrap_or(text.trim());
    Err(line.rsplit(" > ").next().unwrap_or(line).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const UUID: &str = "0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e";

    fn samples() -> Vec<String> {
        use base64::Engine;
        let vm_kcp = base64::engine::general_purpose::STANDARD.encode(format!(r#"{{"v":"2","ps":"vm-kcp","add":"ex.com","port":"443","id":"{UUID}","aid":"0","net":"kcp","type":"wechat-video","path":"seed1","tls":""}}"#));
        let vm_xh = base64::engine::general_purpose::STANDARD.encode(format!(r#"{{"v":"2","ps":"vm-xhttp","add":"ex.com","port":"443","id":"{UUID}","aid":"0","net":"xhttp","type":"packet-up","host":"h.com","path":"/x","tls":"tls","sni":"h.com"}}"#));
        vec![
            format!("vless://{UUID}@ex.com:443?security=tls&type=xhttp&host=h.com&path=%2Fxh&mode=auto&sni=h.com&fp=chrome&alpn=h2#xhttp-tls"),
            format!("vless://{UUID}@ex.com:443?security=reality&type=xhttp&path=%2F&sni=www.speedtest.net&pbk=SbVKOEMjK0sIlbwg4akyBg5mL5KZwwB-ed4eEE7YnRc&sid=6ba85179&extra=%7B%22xPaddingBytes%22%3A%22100-1000%22%7D#xhttp-reality"),
            format!("vless://{UUID}@1.2.3.4:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.speedtest.net&fp=chrome&pbk=SbVKOEMjK0sIlbwg4akyBg5mL5KZwwB-ed4eEE7YnRc&sid=6ba85179&type=tcp#vision"),
            format!("vless://{UUID}@ex.com:443?security=tls&type=ws&host=cdn.ex.com&path=%2Fws%3Fed%3D2048&sni=cdn.ex.com#ws"),
            format!("vless://{UUID}@ex.com:443?security=tls&type=grpc&serviceName=svc&mode=multi#grpc"),
            format!("vless://{UUID}@10.0.0.5:2083?type=kcp&headerType=dtls&seed=s#kcp-private"),
            format!("vmess://{vm_kcp}"),
            format!("vmess://{vm_xh}"),
            "trojan://pass@ex.com:443?sni=ex.com&type=xhttp&path=%2Ft#trojan-xhttp".into(),
            "ss://Y2hhY2hhMjAtaWV0Zi1wb2x5MTMwNTpzZWNyZXQ@1.2.3.4:8388#ss".into(),
        ]
    }

    #[test]
    fn plain_vless_to_public_host_is_rejected() {
        assert!(parse(&format!("vless://{UUID}@ex.com:80?type=xhttp&path=%2F#p")).is_err());
        assert!(parse(&format!("vless://{UUID}@127.0.0.1:80?type=xhttp&path=%2F#p")).is_ok());
    }

    #[test]
    fn insecure_without_pin_is_flagged() {
        let l = parse(&format!("vless://{UUID}@ex.com:443?security=tls&type=xhttp&allowInsecure=1#i")).unwrap();
        assert!(l.insecure_unpinned);
        let l = parse(&format!("vless://{UUID}@ex.com:443?security=tls&type=xhttp&allowInsecure=1&pcs=abcd#i")).unwrap();
        assert!(!l.insecure_unpinned);
    }

    /// Every generated Xray config must pass `xray run -test`, with and without fragment.
    #[test]
    fn generated_configs_pass_xray_test() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources").join("xray.exe");
        assert!(exe.exists(), "xray.exe missing");
        let dir = std::env::temp_dir().join("pol-xray-test");
        std::fs::create_dir_all(&dir).unwrap();
        let mut failures = vec![];
        let mut all = vec![];
        for (i, link) in samples().iter().enumerate() {
            let x = match parse(link) {
                Ok(x) => x,
                Err(e) => {
                    failures.push(format!("{link}: {e}"));
                    continue;
                }
            };
            all.push((30000 + i as u16, x.outbound.clone()));
            for frag in [false, true] {
                let path = dir.join(format!("x{i}.json"));
                std::fs::write(&path, serde_json::to_vec_pretty(&client_config(&x.outbound, 20000, frag)).unwrap()).unwrap();
                if let Err(e) = check(&exe, &path) {
                    failures.push(format!("{} frag={frag}: {e}", x.name));
                }
            }
        }
        let path = dir.join("tester.json");
        let mut tcfg = tester_config(&all, false);
        let names = server_names(all.iter().map(|(_, o)| o));
        assert!(!names.is_empty());
        let hosts: std::collections::BTreeMap<String, Vec<String>> = names.into_iter().map(|n| (n, vec!["203.0.113.7".to_string()])).collect();
        add_hosts(&mut tcfg, &hosts);
        assert_eq!(tcfg["outbounds"][0]["streamSettings"]["sockopt"]["domainStrategy"], "UseIP");
        std::fs::write(&path, serde_json::to_vec_pretty(&tcfg).unwrap()).unwrap();
        if let Err(e) = check(&exe, &path) {
            failures.push(format!("tester: {e}"));
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
