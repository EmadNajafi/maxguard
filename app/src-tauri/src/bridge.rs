//! Link between the browser extension and the running app.
//!
//! Chrome (or Edge, Brave) starts `MaxGuard.exe chrome-extension://<id>/` as
//! a Native Messaging host: messages arrive on stdin as a 4-byte length plus
//! JSON, answers go to stdout the same way. That process doesn't start the
//! app; it relays each message to the running app over a local TCP control
//! socket. The socket only takes requests carrying the token the app writes
//! (with its port) to `run/control.json` in the user's data folder, so web
//! pages can't drive it. Only our extension id may start the host.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::Stdio;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Native Messaging host name (also in the extension's background script).
pub const HOST_NAME: &str = "com.maxguard.app";
/// Extension ids allowed to start the host. The first is fixed by the `key`
/// in extension/manifest.json; a Web Store id gets added here.
pub const EXTENSION_IDS: &[&str] = &["dlknpncphomcndanmdkbpcnpkaekojjl"];

/// Registry keys under HKCU where each browser looks for hosts.
const BROWSER_KEYS: &[&str] = &[
    r"Software\Google\Chrome\NativeMessagingHosts",
    r"Software\Microsoft\Edge\NativeMessagingHosts",
    r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts",
    r"Software\Chromium\NativeMessagingHosts",
];

fn control_file(data_dir: &Path) -> PathBuf {
    data_dir.join("run").join("control.json")
}

/// True when this process was started by a browser as the extension's host.
pub fn is_host_launch() -> bool {
    std::env::args().skip(1).any(|a| a.starts_with("chrome-extension://"))
}

/// Writes the host manifest and registers it with each browser (current user
/// only). Runs at every start so the path follows the installed exe.
#[cfg(windows)]
pub fn register(data_dir: &Path) {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    // Browsers must keep starting the installed app, not a debug build.
    if cfg!(debug_assertions) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let manifest = data_dir.join("native-host.json");
    let body = json!({
        "name": HOST_NAME,
        "description": "MaxGuard",
        "path": exe,
        "type": "stdio",
        "allowed_origins": EXTENSION_IDS.iter().map(|id| format!("chrome-extension://{id}/")).collect::<Vec<_>>(),
    });
    let _ = std::fs::create_dir_all(data_dir);
    if std::fs::write(&manifest, serde_json::to_vec_pretty(&body).unwrap()).is_err() {
        return;
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for k in BROWSER_KEYS {
        if let Ok((key, _)) = hkcu.create_subkey(format!(r"{k}\{HOST_NAME}")) {
            let _ = key.set_value("", &manifest.to_string_lossy().to_string());
        }
    }
}
#[cfg(not(windows))]
pub fn register(_: &Path) {}

/// Removes the control file when the app exits, so no request goes to
/// whatever takes the port next.
pub fn stop(data_dir: &Path) {
    let _ = std::fs::remove_file(control_file(data_dir));
}

// ---------- app side ----------

/// Starts the control socket. `handle(cmd, args)` answers each request.
pub fn serve<F, Fut>(data_dir: PathBuf, handle: F)
where
    F: Fn(String, Value) -> Fut + Send + Sync + Clone + 'static,
    Fut: std::future::Future<Output = Result<Value, String>> + Send + 'static,
{
    tauri::async_runtime::spawn(async move {
        let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await else { return };
        let Ok(addr) = listener.local_addr() else { return };
        let token = crate::core::random_secret();
        let file = control_file(&data_dir);
        let _ = std::fs::create_dir_all(file.parent().unwrap());
        if std::fs::write(&file, json!({"port": addr.port(), "token": token, "pid": std::process::id()}).to_string()).is_err() {
            return;
        }
        loop {
            let Ok((stream, peer)) = listener.accept().await else { continue };
            if !peer.ip().is_loopback() {
                continue;
            }
            let (token, handle) = (token.clone(), handle.clone());
            tauri::async_runtime::spawn(async move {
                use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
                let (r, mut w) = stream.into_split();
                let mut lines = tokio::io::BufReader::new(r).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let Ok(req) = serde_json::from_str::<Value>(&line) else { break };
                    if req["token"].as_str() != Some(token.as_str()) {
                        break;
                    }
                    let id = req["id"].clone();
                    let cmd = req["cmd"].as_str().unwrap_or_default().to_string();
                    let reply = match handle(cmd, req["args"].clone()).await {
                        Ok(v) => json!({"id": id, "ok": true, "data": v}),
                        Err(e) => json!({"id": id, "ok": false, "error": e}),
                    };
                    if w.write_all(format!("{reply}\n").as_bytes()).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
}

// ---------- host side (started by the browser) ----------

/// Reads one Native Messaging message; None at end of input.
pub fn read_message(r: &mut impl Read) -> Option<Value> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).ok()?;
    let len = u32::from_le_bytes(len) as usize;
    if len > 1 << 20 {
        return None;
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

pub fn write_message(w: &mut impl Write, v: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(v).unwrap();
    w.write_all(&(body.len() as u32).to_le_bytes())?;
    w.write_all(&body)?;
    w.flush()
}

struct Link {
    w: TcpStream,
    r: BufReader<TcpStream>,
    token: String,
}

fn data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("com.pol.vpn"))
}

fn open_link() -> Option<Link> {
    let info: Value = serde_json::from_slice(&std::fs::read(control_file(&data_dir()?)).ok()?).ok()?;
    let port = info["port"].as_u64()? as u16;
    let s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(30))).ok()?;
    Some(Link { r: BufReader::new(s.try_clone().ok()?), w: s, token: info["token"].as_str()?.to_string() })
}

enum Ask {
    Answer(Value),
    /// Writing failed: the request never reached the app.
    NotSent,
    /// Sent, but no answer came back.
    Lost,
}

fn ask(link: &mut Link, msg: &Value) -> Ask {
    let req = json!({"token": link.token, "id": msg["id"], "cmd": msg["cmd"], "args": msg["args"]});
    if link.w.write_all(format!("{req}\n").as_bytes()).is_err() {
        return Ask::NotSent;
    }
    let mut line = String::new();
    match link.r.read_line(&mut line) {
        Ok(n) if n > 0 => serde_json::from_str(&line).map(Ask::Answer).unwrap_or(Ask::Lost),
        // A stale link to a restarted app reads end-of-stream at once.
        Ok(_) => Ask::NotSent,
        Err(_) => Ask::Lost,
    }
}

/// The host loop: relay every message from the browser to the app.
pub fn run_host() {
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    let mut link: Option<Link> = None;
    while let Some(msg) = read_message(&mut stdin) {
        let id = msg["id"].clone();
        let reply = if msg["cmd"] == "open_app" {
            // Start the app normally (it shows its window), detached from the
            // browser's pipes and outside the browser's job.
            match std::env::current_exe().and_then(|exe| {
                let mut c = std::process::Command::new(exe);
                c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    // DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB
                    c.creation_flags(0x0000_0008 | 0x0100_0000);
                }
                c.spawn()
            }) {
                Ok(_) => json!({"id": id, "ok": true, "data": null}),
                Err(e) => json!({"id": id, "ok": false, "error": e.to_string()}),
            }
        } else {
            // A kept link may be stale (the app restarted): if sending on it
            // fails, send once more on a fresh one. A request that was sent
            // but got no answer is not repeated.
            let mut answer = None;
            for _ in 0..2 {
                if link.is_none() {
                    link = open_link();
                }
                let Some(l) = link.as_mut() else { break };
                match ask(l, &msg) {
                    Ask::Answer(a) => {
                        answer = Some(a);
                        break;
                    }
                    Ask::NotSent => link = None,
                    Ask::Lost => {
                        link = None;
                        break;
                    }
                }
            }
            answer.unwrap_or_else(|| json!({"id": id, "ok": false, "error": "app_not_running"}))
        };
        if write_message(&mut stdout, &reply).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_framing_round_trip() {
        let mut buf = vec![];
        write_message(&mut buf, &json!({"cmd": "state", "id": 7})).unwrap();
        assert_eq!(u32::from_le_bytes(buf[..4].try_into().unwrap()) as usize, buf.len() - 4);
        let back = read_message(&mut &buf[..]).unwrap();
        assert_eq!(back["id"], 7);
        assert!(read_message(&mut &buf[..2]).is_none());
    }
}
