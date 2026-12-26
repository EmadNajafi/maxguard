//! Running the sing-box core and talking to its clash API.

use crate::winsys::Job;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Core {
    pub child: Child,
    _job: Option<Job>,
    pub clash_port: u16,
    pub secret: String,
}

impl Core {
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.kill();
    }
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(19090)
}

pub fn port_in_use(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_err()
}

pub fn random_secret() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Validates a config with `sing-box check`. Returns the error text on failure.
pub fn check(exe: &Path, config: &Path, workdir: &Path) -> Result<(), String> {
    let mut cmd = Command::new(exe);
    cmd.args(["check", "-c"]).arg(config).arg("-D").arg(workdir);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().map_err(|e| tr!("اجرای هسته ممکن نشد: {e}", "Couldn't run the core: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let mut s = String::from_utf8_lossy(&out.stderr).into_owned();
        s.push_str(&String::from_utf8_lossy(&out.stdout));
        Err(clean_ansi(s.trim()))
    }
}

pub fn clean_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for n in chars.by_ref() {
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn spawn(
    exe: &Path,
    config: &Path,
    workdir: &Path,
    clash_port: u16,
    secret: String,
    on_line: impl Fn(String) + Send + Sync + Clone + 'static,
) -> Result<Core, String> {
    let mut cmd = Command::new(exe);
    cmd.args(["run", "--disable-color", "-c"]).arg(config).arg("-D").arg(workdir);
    spawn_cmd(cmd, clash_port, secret, on_line)
}

/// Starts Xray with a config from `xray::client_config` / `tester_config`.
pub fn spawn_xray(exe: &Path, config: &Path, on_line: impl Fn(String) + Send + Sync + Clone + 'static) -> Result<Core, String> {
    let mut cmd = Command::new(exe);
    cmd.args(["run", "-c"]).arg(config);
    // Xray looks for geo files next to itself; we don't use them.
    cmd.env("XRAY_LOCATION_ASSET", exe.parent().unwrap_or(Path::new(".")));
    spawn_cmd(cmd, 0, String::new(), on_line)
}

/// Waits until every port is accepting connections, or the process dies.
pub async fn wait_ports(core: &std::sync::Mutex<Option<Core>>, ports: &[u16]) -> Result<(), String> {
    let start = Instant::now();
    loop {
        {
            let mut g = core.lock().unwrap();
            if !g.as_mut().map(|c| c.alive()).unwrap_or(false) {
                return Err(tr!("Xray بلافاصله بسته شد", "Xray exited right away"));
            }
        }
        if ports.iter().all(|p| std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], *p).into(), Duration::from_millis(300)).is_ok()) {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(10) {
            return Err(tr!("Xray در زمان مقرر آماده نشد", "Xray wasn't ready in time"));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn spawn_cmd(mut cmd: Command, clash_port: u16, secret: String, on_line: impl Fn(String) + Send + Sync + Clone + 'static) -> Result<Core, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn().map_err(|e| tr!("اجرای هسته ممکن نشد: {e}", "Couldn't run the core: {e}"))?;
    let job = Job::new();
    if let Some(j) = &job {
        j.assign(&child);
    }
    for stream in [child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>)]
        .into_iter()
        .flatten()
    {
        let cb = on_line.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                cb(clean_ansi(&line));
            }
        });
    }
    Ok(Core { child, _job: job, clash_port, secret })
}

/// HTTP client builder for the whole app. On Android, certificates are
/// checked against Mozilla's root list bundled in the app (the system
/// verifier would need Java-side setup).
pub fn client_builder() -> reqwest::ClientBuilder {
    #[cfg(target_os = "android")]
    {
        use std::sync::Arc;
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let mut cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        reqwest::Client::builder().tls_backend_preconfigured(cfg)
    }
    #[cfg(not(target_os = "android"))]
    reqwest::Client::builder()
}

pub fn http() -> reqwest::Client {
    client_builder().no_proxy().timeout(Duration::from_secs(12)).build().unwrap()
}

/// Waits until the clash API answers, or the process dies.
pub async fn wait_ready(core: &std::sync::Mutex<Option<Core>>, port: u16, secret: &str) -> Result<(), String> {
    let client = http();
    let start = Instant::now();
    loop {
        {
            let mut g = core.lock().unwrap();
            if !g.as_mut().map(|c| c.alive()).unwrap_or(false) {
                return Err(tr!("هسته بلافاصله بسته شد", "The core exited right away"));
            }
        }
        let r = client
            .get(format!("http://127.0.0.1:{port}/version"))
            .bearer_auth(secret)
            .timeout(Duration::from_millis(800))
            .send()
            .await;
        if matches!(r, Ok(ref resp) if resp.status().is_success()) {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err(tr!("هسته در زمان مقرر آماده نشد", "The core wasn't ready in time"));
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

pub async fn traffic_totals(client: &reqwest::Client, port: u16, secret: &str) -> Option<(u64, u64)> {
    let v: Value = client
        .get(format!("http://127.0.0.1:{port}/connections"))
        .bearer_auth(secret)
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    Some((v["uploadTotal"].as_u64().unwrap_or(0), v["downloadTotal"].as_u64().unwrap_or(0)))
}

pub const TEST_URL: &str = "https://www.gstatic.com/generate_204";

/// Real delay (ms) through one outbound, or None on failure.
pub async fn delay(client: &reqwest::Client, port: u16, secret: &str, tag: &str) -> Option<u32> {
    let url = format!(
        "http://127.0.0.1:{port}/proxies/{}/delay?timeout=6000&url={}",
        urlencoding::encode(tag),
        urlencoding::encode(TEST_URL)
    );
    let v: Value = client.get(url).bearer_auth(secret).timeout(Duration::from_secs(8)).send().await.ok()?.json().await.ok()?;
    v["delay"].as_u64().filter(|d| *d > 0).map(|d| d as u32)
}

/// One small request over a new connection through the local proxy.
pub async fn request_once(port: u16) -> std::io::Result<()> {
    RttProbe::open(port).await.map(|_| ())
}

/// Real round-trip time: one small request at a time over a connection that
/// stays open through the local proxy, so connection setup isn't in the
/// number — what games and calls feel. Unlike `delay`, which dials anew.
pub struct RttProbe {
    port: u16,
    conn: Option<tokio::net::TcpStream>,
}

const RTT_HOST: &str = "www.gstatic.com";

impl RttProbe {
    /// `port`: the local mixed (HTTP/SOCKS) inbound.
    pub fn new(port: u16) -> Self {
        Self { port, conn: None }
    }

    /// CONNECT through the proxy, then one untimed request so the server's own
    /// connection onward is set up too.
    pub async fn open(port: u16) -> std::io::Result<tokio::net::TcpStream> {
        use tokio::io::AsyncWriteExt;
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
        s.set_nodelay(true)?;
        s.write_all(format!("CONNECT {RTT_HOST}:80 HTTP/1.1\r\nHost: {RTT_HOST}:80\r\n\r\n").as_bytes()).await?;
        let head = read_head(&mut s).await?;
        if !head.starts_with(b"HTTP/1.1 200") && !head.starts_with(b"HTTP/1.0 200") {
            return Err(std::io::Error::other("proxy refused"));
        }
        Self::request(&mut s).await?;
        Ok(s)
    }

    pub async fn request(s: &mut tokio::net::TcpStream) -> std::io::Result<()> {
        use tokio::io::AsyncWriteExt;
        s.write_all(format!("HEAD /generate_204 HTTP/1.1\r\nHost: {RTT_HOST}\r\nConnection: keep-alive\r\n\r\n").as_bytes()).await?;
        read_head(s).await.map(|_| ())
    }

    /// One sample in ms; None when it timed out or the connection can't be made.
    pub async fn sample(&mut self) -> Option<u32> {
        for attempt in 0..2 {
            if self.conn.is_none() {
                self.conn = tokio::time::timeout(Duration::from_secs(8), Self::open(self.port)).await.ok().and_then(Result::ok);
            }
            let s = self.conn.as_mut()?;
            let start = Instant::now();
            match tokio::time::timeout(Duration::from_secs(3), Self::request(s)).await {
                Ok(Ok(())) => return Some(start.elapsed().as_millis().max(1) as u32),
                // The far end closed an idle connection: open a new one and
                // measure again rather than count it as loss.
                Ok(Err(_)) if attempt == 0 => self.conn = None,
                _ => {
                    self.conn = None;
                    return None;
                }
            }
        }
        None
    }
}

/// Reads an HTTP response head (HEAD and 204 answers carry no body).
async fn read_head(s: &mut tokio::net::TcpStream) -> std::io::Result<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let n = s.read(&mut chunk).await?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            return Ok(buf);
        }
        if buf.len() > 32 * 1024 {
            return Err(std::io::Error::other("response head too long"));
        }
    }
}

#[cfg(test)]
mod rtt_tests {
    /// Against a running core: RTT_PORT=<mixed port> … rtt_live -- --ignored --nocapture
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn rtt_live() {
        let port: u16 = std::env::var("RTT_PORT").unwrap().parse().unwrap();
        let mut p = super::RttProbe::new(port);
        let mut out = vec![];
        for _ in 0..15 {
            out.push(p.sample().await);
            tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
        }
        println!("RTT {out:?}");
        assert!(out.iter().flatten().count() >= 10);
    }
}

/// The core's list of open connections.
pub async fn connections(client: &reqwest::Client, port: u16, secret: &str) -> Option<Value> {
    let r = client.get(format!("http://127.0.0.1:{port}/connections")).bearer_auth(secret).timeout(Duration::from_secs(2)).send().await.ok()?;
    r.json().await.ok()
}

/// Runs a config check off the async threads. One that hangs is given up on,
/// so the user isn't left at "Connecting…".
pub async fn bounded(check: impl FnOnce() -> Result<(), String> + Send + 'static) -> Result<(), String> {
    match tokio::time::timeout(Duration::from_secs(20), tokio::task::spawn_blocking(check)).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err(tr!("هسته جواب نداد", "The core didn't respond")),
    }
}

/// Delay from up to three samples: a server that fails the first is down;
/// otherwise the median, so one spike or one lucky sample doesn't decide.
pub async fn delay_median(client: &reqwest::Client, port: u16, secret: &str, tag: &str) -> Option<u32> {
    let first = delay(client, port, secret, tag).await?;
    let mut ok = vec![first];
    for _ in 0..2 {
        if let Some(d) = delay(client, port, secret, tag).await {
            ok.push(d);
        }
    }
    ok.sort_unstable();
    Some(ok[ok.len() / 2])
}

/// Connection quality from recent samples (None = failed), oldest first:
/// (latest ping, jitter = mean change between consecutive pings, loss %).
pub fn quality(samples: &[Option<u32>]) -> (Option<u32>, Option<u32>, u32) {
    if samples.is_empty() {
        return (None, None, 0);
    }
    let ok: Vec<u32> = samples.iter().flatten().copied().collect();
    let loss = ((samples.len() - ok.len()) * 100 / samples.len()) as u32;
    let jitter = (ok.len() >= 2).then(|| {
        let sum: u32 = ok.windows(2).map(|w| w[0].abs_diff(w[1])).sum();
        sum / (ok.len() as u32 - 1)
    });
    (samples.last().copied().flatten().or(ok.last().copied()), jitter, loss)
}

#[cfg(test)]
mod quality_tests {
    #[test]
    fn quality_numbers() {
        assert_eq!(super::quality(&[]), (None, None, 0));
        assert_eq!(super::quality(&[Some(300), Some(320), Some(310)]), (Some(310), Some(15), 0));
        assert_eq!(super::quality(&[Some(300), None, Some(500), None]), (Some(500), Some(200), 50));
    }
}

/// Live end-to-end test: a local sing-box server, our client config for each
/// protocol, and a real HTTP request through the tunnel.
/// Run with: cargo test --lib live_ -- --ignored --nocapture
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::config::{build, Mode, RulePaths, Settings};
    use crate::links::parse_link;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::path::PathBuf;
    use std::sync::Mutex;

    fn res() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources")
    }

    fn http_target() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut s = s;
                    let mut buf = [0u8; 2048];
                    let _ = s.read(&mut buf);
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\npol-ok");
                });
            }
        });
        port
    }

    #[test]
    #[ignore]
    fn live_all_protocols() {
        let exe = res().join("sing-box.exe");
        let dir = std::env::temp_dir().join("pol-live-test");
        std::fs::create_dir_all(&dir).unwrap();
        // Self-signed certificate for the TLS-based inbounds.
        let out = Command::new(&exe).args(["generate", "tls-keypair", "localhost"]).output().unwrap();
        let pem = String::from_utf8_lossy(&out.stdout).to_string();
        let key_end = pem.find("-----END PRIVATE KEY-----").unwrap() + "-----END PRIVATE KEY-----".len();
        std::fs::write(dir.join("key.pem"), &pem[..key_end]).unwrap();
        std::fs::write(dir.join("cert.pem"), pem[key_end..].trim()).unwrap();
        let tls = json!({"enabled": true, "certificate_path": dir.join("cert.pem"), "key_path": dir.join("key.pem")});
        let uuid = "0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e";
        // Reality answers with a real site's handshake, so it needs the internet.
        let out = Command::new(&exe).args(["generate", "reality-keypair"]).output().unwrap();
        let keys = String::from_utf8_lossy(&out.stdout).to_string();
        let key = |name: &str| keys.lines().find_map(|l| l.strip_prefix(name)).unwrap().trim().to_string();
        let (private, public) = (key("PrivateKey:"), key("PublicKey:"));
        let site = "www.microsoft.com";
        let server = json!({
            "log": {"level": "warn"},
            "inbounds": [
                {"type": "trojan", "listen": "127.0.0.1", "listen_port": 21001, "users": [{"password": "pw"}], "tls": tls},
                {"type": "shadowsocks", "listen": "127.0.0.1", "listen_port": 21002, "method": "chacha20-ietf-poly1305", "password": "secret"},
                {"type": "vless", "listen": "127.0.0.1", "listen_port": 21003, "users": [{"uuid": uuid}], "transport": {"type": "ws", "path": "/ws"}},
                {"type": "vmess", "listen": "127.0.0.1", "listen_port": 21004, "users": [{"uuid": uuid, "alterId": 0}]},
                {"type": "hysteria2", "listen": "127.0.0.1", "listen_port": 21005, "users": [{"password": "pw"}], "tls": tls},
                {"type": "tuic", "listen": "127.0.0.1", "listen_port": 21006, "users": [{"uuid": uuid, "password": "pw"}], "tls": {"enabled": true, "certificate_path": dir.join("cert.pem"), "key_path": dir.join("key.pem"), "alpn": ["h3"]}},
                {"type": "vless", "listen": "127.0.0.1", "listen_port": 21007, "users": [{"uuid": uuid}], "transport": {"type": "grpc", "service_name": "svc"}, "tls": tls},
                {"type": "vless", "listen": "127.0.0.1", "listen_port": 21008, "users": [{"uuid": uuid}], "transport": {"type": "ws", "path": "/ws"}, "tls": tls},
                {"type": "vless", "listen": "127.0.0.1", "listen_port": 21009, "users": [{"uuid": uuid, "flow": "xtls-rprx-vision"}], "tls": {"enabled": true, "server_name": site, "reality": {"enabled": true, "handshake": {"server": site, "server_port": 443}, "private_key": private, "short_id": ["ab12"]}}}
            ],
            "outbounds": [{"type": "direct"}]
        });
        let spath = dir.join("server.json");
        std::fs::write(&spath, serde_json::to_vec_pretty(&server).unwrap()).unwrap();
        let srv = Mutex::new(Some(spawn(&exe, &spath, &dir, 0, String::new(), |l| eprintln!("[server] {l}")).unwrap()));
        std::thread::sleep(Duration::from_millis(1500));
        assert!(srv.lock().unwrap().as_mut().unwrap().alive(), "server died");

        let target = http_target();
        let vmess_json = format!(r#"{{"ps":"vm","add":"127.0.0.1","port":"21004","id":"{uuid}","aid":"0","net":"tcp","tls":""}}"#);
        use base64::Engine;
        let links = vec![
            "trojan://pw@127.0.0.1:21001?sni=localhost&allowInsecure=1#trojan".to_string(),
            "ss://Y2hhY2hhMjAtaWV0Zi1wb2x5MTMwNTpzZWNyZXQ@127.0.0.1:21002#ss".to_string(),
            format!("vless://{uuid}@127.0.0.1:21003?security=none&type=ws&path=%2Fws#vless-ws"),
            format!("vmess://{}", base64::engine::general_purpose::STANDARD.encode(vmess_json)),
            "hy2://pw@127.0.0.1:21005?sni=localhost&insecure=1#hy2".to_string(),
            format!("tuic://{uuid}:pw@127.0.0.1:21006?sni=localhost&alpn=h3&allow_insecure=1#tuic"),
            format!("vless://{uuid}@127.0.0.1:21007?security=tls&sni=localhost&allowInsecure=1&type=grpc&serviceName=svc#vless-grpc"),
            "trojan://pw@127.0.0.1:21001?sni=localhost&allowInsecure=1&fp=chrome#trojan-chrome".to_string(),
            format!("vless://{uuid}@127.0.0.1:21008?security=tls&sni=localhost&allowInsecure=1&fp=chrome&type=ws&path=%2Fws#vless-ws-tls"),
            format!("vless://{uuid}@127.0.0.1:21009?security=reality&sni={site}&fp=chrome&pbk={public}&sid=ab12&flow=xtls-rprx-vision#vless-reality"),
        ];
        let geoip = res().join("geoip-ir.srs");
        let geosite = res().join("geosite-ir.srs");
        let rules = RulePaths { geoip_ir: &geoip, geosite_ir: &geosite };
        let mut failures = vec![];
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let runs = links.iter().flat_map(|l| [(l, false), (l, true)]);
        for (i, (link, frag)) in runs.enumerate() {
            let p = parse_link(link).unwrap();
            let mixed = 22000 + i as u16;
            let s = Settings { mode: Mode::Proxy, mixed_port: mixed, bypass_iran: true, tls_fragment: frag, ..Default::default() };
            let clash = free_port();
            let mut cfg = build(&p.outbound, &s, &rules, clash, "sec", false, None, None);
            // Our target is on localhost, which normally goes direct; force it through the proxy.
            cfg["route"]["rules"].as_array_mut().unwrap().retain(|r| r.get("ip_is_private").is_none());
            let cpath = dir.join(format!("client{i}.json"));
            std::fs::write(&cpath, serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();
            let name = p.name.clone();
            let client = Mutex::new(Some(spawn(&exe, &cpath, &dir, clash, "sec".into(), move |l| eprintln!("[{name}] {l}")).unwrap()));
            let res: Result<String, String> = rt.block_on(async {
                wait_ready(&client, clash, "sec").await?;
                let c = reqwest::Client::builder()
                    .proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{mixed}")).unwrap())
                    .timeout(Duration::from_secs(10))
                    .build()
                    .unwrap();
                let body = c.get(format!("http://127.0.0.1:{target}/")).send().await.map_err(|e| e.to_string())?.text().await.map_err(|e| e.to_string())?;
                let totals = traffic_totals(&http(), clash, "sec").await;
                Ok(format!("{body} totals={totals:?}"))
            });
            match res {
                Ok(b) if b.starts_with("pol-ok") => eprintln!("PASS {} frag={frag}: {b}", p.name),
                Ok(b) => failures.push(format!("{} frag={frag}: unexpected body {b}", p.name)),
                Err(e) => failures.push(format!("{} frag={frag}: {e}", p.name)),
            }
            drop(client);
        }
        drop(srv);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
    /// Live test of the Xray path: sing-box (mixed inbound) -> SOCKS -> Xray
    /// client -> local Xray server (started by hand, see README) -> target.
    #[test]
    #[ignore]
    fn live_xray() {
        let sb = res().join("sing-box.exe");
        let xr = res().join("xray.exe");
        let dir = std::env::temp_dir().join("pol-xray-live");
        std::fs::create_dir_all(&dir).unwrap();
        let uuid = "0b6a1b54-5b2e-4f0a-9c1e-1f2a3b4c5d6e";
        let pin = "cce82ad6b135727178f9cb1682b7561e55b12126d2a5aaf470a5e94b6d7a16d8";
        use base64::Engine;
        let vm = base64::engine::general_purpose::STANDARD.encode(format!(r#"{{"v":"2","ps":"vmess-xhttp","add":"127.0.0.1","port":"23003","id":"{uuid}","aid":"0","net":"xhttp","path":"/vx","tls":""}}"#));
        let links = vec![
            format!("vless://{uuid}@127.0.0.1:23001?type=xhttp&path=%2Fxh#vless-xhttp"),
            format!("vless://{uuid}@127.0.0.1:23002?type=kcp&headerType=wechat-video&seed=s1#vless-kcp"),
            format!("vmess://{vm}"),
            format!("vless://{uuid}@127.0.0.1:23004?type=xhttp&path=%2Ftx&security=tls&sni=localhost&pcs={pin}#vless-xhttp-tls"),
            format!("trojan://pw@127.0.0.1:23005?type=ws&path=%2Ftw&security=tls&sni=localhost&pcs={pin}#trojan-ws-xray"),
        ];
        let geoip = res().join("geoip-ir.srs");
        let geosite = res().join("geosite-ir.srs");
        let rules = RulePaths { geoip_ir: &geoip, geosite_ir: &geosite };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut failures = vec![];
        for (i, link) in links.iter().enumerate() {
            let p = parse_link(link).unwrap_or_else(|e| panic!("{link}: {e}"));
            let xob = p.xray.clone().unwrap_or_else(|| panic!("{}: no xray outbound", p.name));
            for frag in [false, true] {
                let socks = free_port();
                let xpath = dir.join(format!("xc{i}.json"));
                std::fs::write(&xpath, serde_json::to_vec_pretty(&crate::xray::client_config(&xob, socks, frag)).unwrap()).unwrap();
                let name = p.name.clone();
                let xp = Mutex::new(Some(spawn_xray(&xr, &xpath, move |l| eprintln!("[xray {name}] {l}")).unwrap()));
                let mixed = free_port();
                let s = Settings { mode: Mode::Proxy, mixed_port: mixed, tls_fragment: frag, ..Default::default() };
                let clash = free_port();
                let mut cfg = build(&crate::xray::socks_outbound(socks), &s, &rules, clash, "sec", true, None, None);
                cfg["route"]["rules"].as_array_mut().unwrap().retain(|r| r.get("ip_is_private").is_none());
                let cpath = dir.join(format!("sc{i}.json"));
                std::fs::write(&cpath, serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();
                let client = Mutex::new(Some(spawn(&sb, &cpath, &dir, clash, "sec".into(), |_| {}).unwrap()));
                let res: Result<String, String> = rt.block_on(async {
                    wait_ports(&xp, &[socks]).await?;
                    wait_ready(&client, clash, "sec").await?;
                    let c = reqwest::Client::builder().proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{mixed}")).unwrap()).timeout(Duration::from_secs(10)).build().unwrap();
                    // Xray 26 servers refuse private targets, so fetch a public URL.
                    let st = c.get("http://www.gstatic.com/generate_204").send().await.map_err(|e| e.to_string())?.status();
                    let body = if st.as_u16() == 204 { "pol-ok".to_string() } else { format!("status {st}") };
                    // Delay test path: sing-box tester -> SOCKS -> Xray.
                    let tport = free_port();
                    let tpath = dir.join(format!("t{i}.json"));
                    std::fs::write(&tpath, serde_json::to_vec_pretty(&crate::config::build_tester(&[("x".into(), crate::xray::socks_outbound(socks))], false, tport, "sec")).unwrap()).unwrap();
                    let tester = Mutex::new(Some(spawn(&sb, &tpath, &dir, tport, "sec".into(), |_| {}).unwrap()));
                    wait_ready(&tester, tport, "sec").await?;
                    let d = delay(&http(), tport, "sec", "x").await;
                    Ok(format!("{body} delay={d:?} totals={:?}", traffic_totals(&http(), clash, "sec").await))
                });
                match res {
                    Ok(b) if b.starts_with("pol-ok") && !b.contains("delay=None") => eprintln!("PASS {} frag={frag}: {b}", p.name),
                    Ok(b) => failures.push(format!("{} frag={frag}: {b}", p.name)),
                    Err(e) => failures.push(format!("{} frag={frag}: {e}", p.name)),
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
