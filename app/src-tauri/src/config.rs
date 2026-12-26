//! Builds sing-box 1.14 configuration files.

use serde::{Deserialize, Serialize};
use crate::second;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Proxy,
    Tun,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    pub bypass_iran: bool,
    pub tls_fragment: bool,
    /// One of: cloudflare, google, quad9
    pub remote_dns: String,
    pub mixed_port: u16,
    pub allow_lan: bool,
    pub auto_connect: bool,
    /// "auto": sing-box, and Xray only for links sing-box can't run.
    /// "xray": Xray for every link it supports (VLESS, VMess, Trojan, Shadowsocks).
    pub core: String,
    /// UI and message language: "fa" or "en".
    pub lang: String,
    /// False until the user picks a language on first launch.
    pub lang_chosen: bool,
    /// graphite, aurora, sunset, ocean, neon, cloud or "system".
    pub theme: String,
    /// Proxy mode only: leave the Windows proxy alone so only browsers with
    /// the MaxGuard extension use the connection.
    pub browser_only: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: Mode::Proxy,
            bypass_iran: true,
            tls_fragment: false,
            remote_dns: "cloudflare".into(),
            mixed_port: 10820,
            allow_lan: false,
            auto_connect: false,
            core: "auto".into(),
            lang: "en".into(),
            lang_chosen: false,
            theme: "graphite".into(),
            browser_only: false,
        }
    }
}

impl Settings {
    /// Themes before 1.2 (dark, light, midnight, emerald, nebula) become the
    /// closest new palette. True when it changed.
    pub fn migrate_theme(&mut self) -> bool {
        let new = match self.theme.as_str() {
            "dark" => "graphite",
            "light" => "cloud",
            "midnight" => "ocean",
            "emerald" => "aurora",
            "nebula" => "sunset",
            _ => return false,
        };
        self.theme = new.into();
        true
    }
}

pub struct RulePaths<'a> {
    pub geoip_ir: &'a Path,
    pub geosite_ir: &'a Path,
}

fn remote_dns_server(name: &str) -> (&'static str, &'static str) {
    match name {
        "google" => ("8.8.8.8", "dns.google"),
        "quad9" => ("9.9.9.9", "dns.quad9.net"),
        _ => ("1.1.1.1", "cloudflare-dns.com"),
    }
}

pub const XRAY_EXE: &str = "xray.exe";

pub fn clash_api(port: u16, secret: &str) -> Value {
    json!({"clash_api": {"external_controller": format!("127.0.0.1:{port}"), "secret": secret}})
}

/// Splits the TLS handshake with the server into several records. This has to
/// be set on the outbound: the route option of the same name only touches the
/// handshakes of apps, inside the tunnel. QUIC protocols have no TLS records.
fn fragment_handshake(outbound: &mut Value) {
    let over_tcp = matches!(outbound["type"].as_str(), Some("vless" | "vmess" | "trojan"));
    if over_tcp && outbound["tls"]["enabled"] == true {
        outbound["tls"]["record_fragment"] = json!(true);
    }
}

/// Main config used while connected.
/// `via_xray`: `outbound` is a SOCKS hop to a local Xray process.
/// `udpgw`: for SSH with badvpn-udpgw, the local ports of the SOCKS inbound
/// that leads back through SSH and of the udpgw bridge (see `udpgw.rs`).
/// `second`: also log in to the SSH server a second time (see `second.rs`).
#[allow(clippy::too_many_arguments)]
pub fn build(outbound: &Value, s: &Settings, rules: &RulePaths, clash_port: u16, secret: &str, via_xray: bool, udpgw: Option<(u16, u16)>, second: Option<second::Ports>) -> Value {
    let mut proxy = outbound.clone();
    proxy["tag"] = json!("proxy");
    // With Xray the TLS handshake happens inside Xray, which fragments it itself.
    if s.tls_fragment && !via_xray {
        fragment_handshake(&mut proxy);
    }

    let mut inbounds = vec![json!({
        "type": "mixed",
        "tag": "mixed-in",
        "listen": if s.allow_lan { "0.0.0.0" } else { "127.0.0.1" },
        "listen_port": s.mixed_port,
    })];
    if s.mode == Mode::Tun {
        inbounds.push(json!({
            "type": "tun",
            "tag": "tun-in",
            "interface_name": "MaxGuard",
            "address": ["172.19.0.1/30", "fdfe:dcba:9876::1/126"],
            "mtu": 9000,
            "auto_route": true,
            "strict_route": true,
            "stack": "mixed",
        }));
    }

    let (dns_ip, _) = remote_dns_server(&s.remote_dns);
    let mut dns_rules = vec![];
    let mut route_rules = vec![json!({"action": "sniff"}), json!({"protocol": "dns", "action": "hijack-dns"})];
    let mut outbounds = vec![proxy, json!({"type": "direct", "tag": "direct"})];
    // Where lookups and UDP go.
    let small = if second.is_some() { second::SWITCH } else { "proxy" };
    if let Some(p) = second {
        outbounds.extend(second::outbounds(&outbounds[0]));
        inbounds.push(json!({"type": "mixed", "tag": "fast-in", "listen": "127.0.0.1", "listen_port": p.probe}));
        route_rules.push(json!({"inbound": ["fast-in"], "outbound": second::TAG}));
    }
    let bulk_udp = second.and_then(|p| p.bulk_udp);
    if let Some((in_port, bridge_port)) = bulk_udp {
        inbounds.push(json!({"type": "socks", "tag": "udpgw-bulk-in", "listen": "127.0.0.1", "listen_port": in_port}));
        route_rules.push(json!({"inbound": ["udpgw-bulk-in"], "outbound": "proxy"}));
        outbounds.push(json!({"type": "socks", "tag": "udpgw-bulk", "server": "127.0.0.1", "server_port": bridge_port, "version": "5"}));
    }
    if let Some((in_port, bridge_port)) = udpgw {
        // The bridge reaches udpgw (on the server's loopback) through SSH,
        // ahead of the rule that keeps private addresses direct.
        inbounds.push(json!({"type": "socks", "tag": "udpgw-in", "listen": "127.0.0.1", "listen_port": in_port}));
        route_rules.push(json!({"inbound": ["udpgw-in"], "outbound": small}));
        outbounds.push(json!({"type": "socks", "tag": "udpgw", "server": "127.0.0.1", "server_port": bridge_port, "version": "5"}));
    }
    if via_xray && s.mode == Mode::Tun {
        // Xray's own connections to the server must leave outside the tunnel,
        // and its lookups of the server name must not need the proxy.
        route_rules.push(json!({"process_name": [XRAY_EXE], "outbound": "direct"}));
        dns_rules.push(json!({"process_name": [XRAY_EXE], "server": "local"}));
    }
    route_rules.push(json!({"ip_is_private": true, "outbound": "direct"}));
    let mut rule_sets = vec![];
    if s.bypass_iran {
        rule_sets.push(json!({"type": "local", "tag": "geoip-ir", "format": "binary", "path": rules.geoip_ir.to_string_lossy()}));
        rule_sets.push(json!({"type": "local", "tag": "geosite-ir", "format": "binary", "path": rules.geosite_ir.to_string_lossy()}));
        dns_rules.push(json!({"rule_set": ["geosite-ir"], "domain_suffix": [".ir"], "server": "local"}));
        route_rules.push(json!({"domain_suffix": [".ir"], "outbound": "direct"}));
        route_rules.push(json!({"rule_set": ["geoip-ir", "geosite-ir"], "outbound": "direct"}));
    }
    if bulk_udp.is_some() {
        // Videos over QUIC and torrents would crowd out what the second login is for.
        route_rules.push(json!({"network": ["udp"], "port": [443], "outbound": "udpgw-bulk"}));
        route_rules.push(json!({"network": ["udp"], "protocol": ["bittorrent"], "outbound": "udpgw-bulk"}));
    }
    if udpgw.is_some() {
        // SSH carries only TCP: UDP that isn't sent direct goes through udpgw.
        route_rules.push(json!({"network": ["udp"], "outbound": "udpgw"}));
    }

    let mut cfg = json!({
        // "info" writes several lines for every connection apps make.
        "log": {"level": "warn", "timestamp": true},
        "dns": {
            "servers": [
                {"type": "https", "tag": "remote", "server": dns_ip, "detour": small},
                {"type": "local", "tag": "local"}
            ],
            "rules": dns_rules,
            "final": "remote",
        },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "route": {
            "rules": route_rules,
            "rule_set": rule_sets,
            "final": "proxy",
            "auto_detect_interface": true,
            "default_domain_resolver": "local",
        },
        "experimental": clash_api(clash_port, secret),
    });
    if s.mode == Mode::Tun {
        // Apps would otherwise get IPv6 addresses that a server without IPv6
        // cannot reach; the tunnel accepts the connection anyway, so they never
        // fall back to IPv4.
        cfg["dns"]["strategy"] = json!("ipv4_only");
    }
    cfg
}

/// Android: the core runs as a normal app process whose own traffic is
/// excluded from the VPN, so it has no interface to detect and no
/// /etc/resolv.conf. `dns_port` is the local relay that passes lookups to
/// the phone's current DNS server (see `dnsrelay.rs`). Apps' lookups reach the core through the tunnel and are answered with IPv4 only.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn for_android(cfg: &mut Value, dns_port: u16) {
    for ob in ["route"] {
        cfg[ob]["auto_detect_interface"] = json!(false);
    }
    if let Some(servers) = cfg["dns"]["servers"].as_array_mut() {
        for s in servers.iter_mut() {
            if s["type"] == "local" {
                *s = json!({"type": "udp", "tag": s["tag"], "server": "127.0.0.1", "server_port": dns_port});
            }
        }
    }
    if cfg.get("dns").is_some() && cfg["dns"].get("final").is_some() {
        cfg["dns"]["strategy"] = json!("ipv4_only");
    }
}

/// Config with every profile as an outbound and no inbounds, used to
/// measure real delays through the clash API.
pub fn build_tester(outbounds: &[(String, Value)], fragment: bool, clash_port: u16, secret: &str) -> Value {
    let mut obs: Vec<Value> = outbounds
        .iter()
        .map(|(tag, ob)| {
            let mut o = ob.clone();
            o["tag"] = json!(tag);
            if fragment {
                fragment_handshake(&mut o);
            }
            o
        })
        .collect();
    obs.push(json!({"type": "direct", "tag": "direct"}));
    json!({
        "log": {"level": "warn"},
        "dns": {"servers": [{"type": "local", "tag": "local"}]},
        "outbounds": obs,
        "route": {"final": "direct", "auto_detect_interface": true, "default_domain_resolver": "local"},
        "experimental": clash_api(clash_port, secret),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::parse_link;
    use std::path::PathBuf;

    const SAMPLES: &[&str] = &[
        "vless://0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e@1.2.3.4:443?encryption=none&flow=xtls-rprx-vision&security=reality&sni=www.speedtest.net&fp=chrome&pbk=SbVKOEMjK0sIlbwg4akyBg5mL5KZwwB-ed4eEE7YnRc&sid=6ba85179&type=tcp#r",
        "vless://0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e@ex.com:443?security=tls&type=ws&host=cdn.ex.com&path=%2Fws%3Fed%3D2048&sni=cdn.ex.com&alpn=h2,http/1.1&fp=chrome#ws",
        "vless://0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e@ex.com:443?security=tls&type=grpc&serviceName=svc#grpc",
        "vless://0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e@ex.com:80?security=none&type=httpupgrade&host=h.com&path=%2Fup#hu",
        "vless://0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e@ex.com:80?security=none&type=tcp&headerType=http&host=h.com&path=%2F#tcphttp",
        "vmess://eyJ2IjoiMiIsInBzIjoieCIsImFkZCI6ImV4LmNvbSIsInBvcnQiOiI0NDMiLCJpZCI6IjBiNmExYjU0LTViMmUtNGYwYS05YzFlLTFmMmEzYjRjNWQ2ZSIsImFpZCI6IjAiLCJzY3kiOiJhdXRvIiwibmV0Ijoid3MiLCJ0eXBlIjoibm9uZSIsImhvc3QiOiJoLmNvbSIsInBhdGgiOiIvdm0iLCJ0bHMiOiJ0bHMiLCJzbmkiOiJoLmNvbSJ9",
        "trojan://pass@ex.com:443?sni=ex.com&type=tcp&fp=firefox#t",
        "ss://Y2hhY2hhMjAtaWV0Zi1wb2x5MTMwNTpzZWNyZXQ@1.2.3.4:8388#ss",
        "ss://2022-blake3-aes-128-gcm:WFhYWFhYWFhYWFhYWFhYWA%3D%3D@1.2.3.4:443#ss22",
        "hy2://pass@ex.com:443?sni=ex.com&insecure=1&obfs=salamander&obfs-password=ob&mport=20000-30000#hy",
        "tuic://0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e:pw@ex.com:443?congestion_control=bbr&alpn=h3&sni=ex.com#tuic",
        "ssh://ali:pw@ex.com:22#ssh",
        "ssh://ali:pw@ex.com:22?udpgw=7300#ssh-udpgw",
    ];

    fn res() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources")
    }

    /// The handshake that leaves for the server really is split: `sing-box
    /// check` accepts options that do nothing, so this looks at the bytes.
    #[test]
    fn fragment_splits_the_handshake_to_the_server() {
        use std::io::{Read, Write};
        let dir = std::env::temp_dir().join("pol-fragment-test");
        std::fs::create_dir_all(&dir).unwrap();
        let records = |fragment: bool| -> usize {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = server.local_addr().unwrap().port();
            let p = parse_link(&format!("trojan://pw@127.0.0.1:{port}?sni=front.example.org&fp=chrome#t")).unwrap();
            let mixed = crate::core::free_port();
            let s = Settings { tls_fragment: fragment, bypass_iran: false, mixed_port: mixed, ..Default::default() };
            let (none, clash) = (PathBuf::new(), crate::core::free_port());
            let cfg = build(&p.outbound, &s, &RulePaths { geoip_ir: &none, geosite_ir: &none }, clash, "x", false, None, None);
            let path = dir.join(format!("f{fragment}.json"));
            std::fs::write(&path, serde_json::to_vec(&cfg).unwrap()).unwrap();
            let _core = crate::core::spawn(&res().join("sing-box.exe"), &path, &dir, clash, "x".into(), |_| {}).unwrap();
            let mut app = (0..100)
                .find_map(|_| {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    std::net::TcpStream::connect(("127.0.0.1", mixed)).ok()
                })
                .expect("core didn't start");
            app.write_all(b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            app.write_all(b"hello").unwrap();
            let (mut conn, _) = server.accept().unwrap();
            conn.set_read_timeout(Some(std::time::Duration::from_secs(1))).unwrap();
            let (mut got, mut buf) = (vec![], [0u8; 4096]);
            while let Ok(n) = conn.read(&mut buf) {
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            let (mut i, mut count) = (0, 0);
            while i + 5 <= got.len() && got[i] == 22 {
                i += 5 + u16::from_be_bytes([got[i + 3], got[i + 4]]) as usize;
                count += 1;
            }
            count
        };
        assert_eq!(records(false), 1);
        assert!(records(true) > 1, "handshake was not split");
    }

    /// Every generated config must pass `sing-box check` in both modes.
    #[test]
    fn generated_configs_pass_singbox_check() {
        let exe = res().join("sing-box.exe");
        assert!(exe.exists(), "sing-box.exe missing");
        let dir = std::env::temp_dir().join("pol-config-test");
        std::fs::create_dir_all(&dir).unwrap();
        let geoip = res().join("geoip-ir.srs");
        let geosite = res().join("geosite-ir.srs");
        let rules = RulePaths { geoip_ir: &geoip, geosite_ir: &geosite };
        let mut failures = vec![];
        for (i, link) in SAMPLES.iter().enumerate() {
            let p = parse_link(link).unwrap_or_else(|e| panic!("{link}: {e}"));
            for mode in [Mode::Proxy, Mode::Tun] {
                for frag in [false, true] {
                    let s = Settings { mode, tls_fragment: frag, ..Default::default() };
                    let second = (p.outbound["type"] == "ssh").then(|| second::Ports { probe: 20003, bulk_udp: p.udpgw.map(|_| (20004, 20005)) });
                    let cfg = build(&p.outbound, &s, &rules, 19999, "x", false, p.udpgw.map(|_| (20001, 20002)), second);
                    let path = dir.join(format!("c{i}.json"));
                    std::fs::write(&path, serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();
                    if let Err(e) = crate::core::check(&exe, &path, &dir) {
                        failures.push(format!("{} {:?} frag={frag}: {e}", p.name, mode));
                    }
                }
            }
        }
        // The Xray hop (SOCKS to local Xray) in both modes.
        for mode in [Mode::Proxy, Mode::Tun] {
            let s = Settings { mode, tls_fragment: true, ..Default::default() };
            let cfg = build(&crate::xray::socks_outbound(20000), &s, &rules, 19999, "x", true, None, None);
            let path = dir.join("cx.json");
            std::fs::write(&path, serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();
            if let Err(e) = crate::core::check(&exe, &path, &dir) {
                failures.push(format!("xray hop {:?}: {e}", mode));
            }
        }
        let all: Vec<(String, Value)> = SAMPLES.iter().enumerate().map(|(i, l)| (format!("p{i}"), parse_link(l).unwrap().outbound)).collect();
        let path = dir.join("tester.json");
        for android in [false, true] {
            let mut cfg = build_tester(&all, true, 19998, "x");
            if android {
                for_android(&mut cfg, 19997);
            }
            std::fs::write(&path, serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();
            if let Err(e) = crate::core::check(&exe, &path, &dir) {
                failures.push(format!("tester android={android}: {e}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
