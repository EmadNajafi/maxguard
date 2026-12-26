//! Android: the VPN tunnel and where things live on the phone.
//!
//! The cores (sing-box, Xray) run as child processes of the app, exactly as on
//! Windows, but from the app's native library folder (Android only lets apps
//! execute files there). Kotlin's `MaxGuardVpnService` owns the VPN: it opens
//! the tunnel, excludes this app's own traffic from it (so the cores reach the
//! servers directly) and hands the tunnel to hev-socks5-tunnel, which sends
//! every connection to sing-box's local SOCKS port.

use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime, Wry};

pub struct Vpn(PluginHandle<Wry>);

pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new("maxguard")
        .setup(|app, api| {
            let handle = api.register_android_plugin("com.maxguard.vpn", "VpnPlugin")?;
            app.manage(Vpn(handle));
            Ok(())
        })
        .build()
}

fn call<T: DeserializeOwned, R: Runtime>(app: &AppHandle<R>, cmd: &str, args: Value) -> Result<T, String> {
    let vpn = app.try_state::<Vpn>().ok_or("VPN plugin missing")?;
    vpn.0.run_mobile_plugin::<T>(cmd, args).map_err(|e| e.to_string())
}

static BRIDGE: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

/// Kotlin's `VpnBridge` hands itself over when the app starts.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_maxguard_vpn_VpnBridge_register(env: JNIEnv, class: JClass) {
    if let (Ok(vm), Ok(class)) = (env.get_java_vm(), env.new_global_ref(class)) {
        let _ = BRIDGE.set((vm, class));
    }
}

/// Calls a static function of `VpnBridge` and returns its text ("" when it
/// returns nothing). Unlike `call` this needs no open screen.
fn bridge(method: &str, port: Option<u16>, texts: &[&str]) -> Result<String, String> {
    let (vm, class) = BRIDGE.get().ok_or("VPN bridge missing")?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let returns_text = matches!(method, "start" | "status" | "installApk");
    let r = env.with_local_frame(16, |env| -> jni::errors::Result<String> {
        let texts: Vec<JObject> = texts.iter().map(|t| env.new_string(t).map(JObject::from)).collect::<Result<_, _>>()?;
        let mut args: Vec<JValue> = port.iter().map(|p| JValue::Int(*p as i32)).collect();
        args.extend(texts.iter().map(JValue::Object));
        let sig = format!(
            "({}{}){}",
            if port.is_some() { "I" } else { "" },
            "Ljava/lang/String;".repeat(texts.len()),
            if returns_text { "Ljava/lang/String;" } else { "V" }
        );
        let class: &JClass = class.as_obj().into();
        let v = env.call_static_method(class, method, sig, &args)?;
        if !returns_text {
            return Ok(String::new());
        }
        let s = JString::from(v.l()?);
        Ok(env.get_string(&s)?.into())
    });
    if r.is_err() {
        let _ = env.exception_clear();
    }
    r.map_err(|e| e.to_string())
}

/// Asks for VPN permission when needed (Android shows its own dialog the first
/// time). Waits for the user's answer, so call it off the main thread.
pub async fn prepare(app: &AppHandle) -> Result<bool, String> {
    let a = app.clone();
    let v: Value = tauri::async_runtime::spawn_blocking(move || call::<Value, _>(&a, "prepare", json!({})))
        .await
        .map_err(|e| e.to_string())??;
    Ok(v["granted"].as_bool().unwrap_or(false))
}

/// Starts the tunnel to sing-box's SOCKS port.
/// Waits for it, so not for the main thread.
pub fn start(socks_port: u16, title: &str, text: &str, stop_label: &str) -> Result<(), String> {
    match bridge("start", Some(socks_port), &[title, text, stop_label])? {
        e if e.is_empty() => Ok(()),
        e => Err(e),
    }
}

pub fn set_bar_color(app: &AppHandle, color: &str, light: bool) {
    let _ = call::<Value, _>(app, "setBarColor", json!({"color": color, "light": light}));
}

pub fn stop() {
    let _ = bridge("stop", None, &[]);
}

/// Whether the app was on screen when the status was last read.
static VISIBLE: AtomicBool = AtomicBool::new(true);

static NETWORK: AtomicI64 = AtomicI64::new(0);
static PACKETS: AtomicI64 = AtomicI64::new(0);

pub fn visible() -> bool {
    VISIBLE.load(Ordering::Relaxed)
}

/// Reads the state of the phone: notes whether the app is on screen and which
/// DNS server the phone uses now, and returns whether the VPN is up.
fn read_status() -> bool {
    let v: Value = bridge("status", None, &[]).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    VISIBLE.store(v["visible"].as_bool() != Some(false), Ordering::Relaxed);
    NETWORK.store(v["net"].as_i64().unwrap_or(0), Ordering::Relaxed);
    PACKETS.store(v["packets"].as_i64().unwrap_or(0), Ordering::Relaxed);
    use_dns(&v);
    v["running"].as_bool() == Some(true)
}

/// The phone's current network (0 when there is none; the VPN itself doesn't
/// count) and how many packets apps sent into the tunnel so far.
pub fn link() -> (i64, i64) {
    read_status();
    (NETWORK.load(Ordering::Relaxed), PACKETS.load(Ordering::Relaxed))
}

/// False once the user stopped the VPN from Android (notification, settings,
/// or another VPN app took over).
pub fn running() -> bool {
    read_status()
}

/// Shows a notification that stays after the VPN's own one is gone.
pub fn notify(title: &str, text: &str) {
    let _ = bridge("notifyUser", None, &[title, text]);
}

/// Opens Android's installer for a downloaded APK; Android asks the user.
pub fn install_apk(apk: &Path) -> Result<(), String> {
    match bridge("installApk", None, &[&apk.to_string_lossy()])? {
        e if e.is_empty() => Ok(()),
        e => Err(e),
    }
}

/// The DNS server the relay passes lookups to.
fn upstream() -> &'static crate::dnsrelay::Upstream {
    static UPSTREAM: OnceLock<crate::dnsrelay::Upstream> = OnceLock::new();
    UPSTREAM.get_or_init(|| Arc::new(Mutex::new(SocketAddr::from(([1, 1, 1, 1], 53)))))
}

/// Points the relay at the phone's current DNS server, IPv4 first. Between
/// two networks there is none: the last one stays.
fn use_dns(v: &Value) {
    let ips: Vec<IpAddr> = v["dns"].as_array().map(|a| a.iter().filter_map(|d| d.as_str()?.parse().ok()).collect()).unwrap_or_default();
    if let Some(ip) = ips.iter().find(|i| i.is_ipv4()).or(ips.first()) {
        *upstream().lock().unwrap() = SocketAddr::new(*ip, 53);
    }
}

/// Local port of the DNS relay (started on first use), for lookups that must
/// not use the proxy.
pub async fn dns_port() -> Result<u16, String> {
    static PORT: tokio::sync::OnceCell<u16> = tokio::sync::OnceCell::const_new();
    read_status();
    PORT.get_or_try_init(|| crate::dnsrelay::start(upstream().clone())).await.copied().map_err(|e| format!("DNS: {e}"))
}

/// The folder holding this app's native libraries, where the cores are
/// shipped as `libsingbox.so` and `libxray.so`: the folder of our own library.
pub fn native_lib_dir() -> PathBuf {
    if let Ok(maps) = std::fs::read_to_string("/proc/self/maps") {
        for line in maps.lines() {
            if let Some(i) = line.find('/') {
                let path = &line[i..];
                if path.ends_with("/libapp_lib.so") {
                    return Path::new(path).parent().unwrap().to_path_buf();
                }
            }
        }
    }
    PathBuf::new()
}

pub fn singbox() -> PathBuf {
    native_lib_dir().join("libsingbox.so")
}
pub fn xray() -> PathBuf {
    native_lib_dir().join("libxray.so")
}

static GEOIP_IR: &[u8] = include_bytes!("../resources/geoip-ir.srs");
static GEOSITE_IR: &[u8] = include_bytes!("../resources/geosite-ir.srs");
static COUNTRY_DB: &[u8] = include_bytes!("../resources/dbip-country-lite.mmdb");

/// Android has no resource folder on disk: write the rule files and the
/// country database into the app's data folder (only when they changed) and
/// return that folder, laid out like the Windows one (`resources/...`).
pub fn install_resources(data_dir: &Path) -> PathBuf {
    let root = data_dir.join("res");
    let dir = root.join("resources");
    let _ = std::fs::create_dir_all(&dir);
    for (name, bytes) in [("geoip-ir.srs", GEOIP_IR), ("geosite-ir.srs", GEOSITE_IR), ("dbip-country-lite.mmdb", COUNTRY_DB)] {
        let p = dir.join(name);
        if std::fs::metadata(&p).map(|m| m.len() as usize).ok() != Some(bytes.len()) {
            let _ = std::fs::write(&p, bytes);
        }
    }
    root
}
